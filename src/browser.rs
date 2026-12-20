// src/browser.rs — Rust 2021: Chromium process launcher + pure-Tokio loopback DevTools discovery (zero reqwest/TLS)
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use serde::Deserialize;
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::error::{DriverError, DriverResult};

#[derive(Deserialize, Debug, Clone)]
struct VersionInfo {
    #[serde(rename = "webSocketDebuggerUrl")]
    web_socket_debugger_url: Option<String>,
}

/// Pure-Tokio HTTP GET `/json/version` — parses Content-Length directly (never hangs on HTTP/1.1 keep-alive).
async fn fetch_browser_ws_url_host(host: &str, port: u16) -> Option<String> {
    let host = host.to_string();
    let fut = async move {
        let mut stream = TcpStream::connect((host.as_str(), port)).await.ok()?;
        let req = format!(
            "GET /json/version HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\n\r\n",
            host, port
        );
        stream.write_all(req.as_bytes()).await.ok()?;

        let mut buf = Vec::with_capacity(2048);
        let mut tmp = [0u8; 1024];
        loop {
            let n = stream.read(&mut tmp).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(hdr_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&buf[..hdr_end]);
                let content_len = headers.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    if k.trim().eq_ignore_ascii_case("content-length") {
                        v.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                });
                let body_bytes = &buf[hdr_end + 4..];
                if let Some(cl) = content_len {
                    if body_bytes.len() >= cl {
                        let body = std::str::from_utf8(&body_bytes[..cl]).ok()?;
                        let info: VersionInfo = serde_json::from_str(body.trim()).ok()?;
                        return info.web_socket_debugger_url;
                    }
                } else if let Ok(body) = std::str::from_utf8(body_bytes) {
                    if let (Some(s), Some(e)) = (body.find('{'), body.rfind('}')) {
                        if let Ok(info) = serde_json::from_str::<VersionInfo>(&body[s..=e]) {
                            return info.web_socket_debugger_url;
                        }
                    }
                }
            }
        }
        let text = String::from_utf8_lossy(&buf);
        let body = text.split("\r\n\r\n").nth(1)?;
        let start = body.find('{')?;
        let end = body.rfind('}')?;
        let info: VersionInfo = serde_json::from_str(&body[start..=end]).ok()?;
        info.web_socket_debugger_url
    };
    tokio::time::timeout(Duration::from_secs(3), fut).await.ok().flatten()
}

async fn fetch_browser_ws_url(port: u16) -> Option<String> {
    fetch_browser_ws_url_host("127.0.0.1", port).await
}

/// Parses a port number, `host:port`, or `http://host:port` endpoint into `(host, port)`.
pub fn parse_cdp_host_port(endpoint: &str) -> Option<(String, u16)> {
    let s = endpoint.trim();
    if let Ok(p) = s.parse::<u16>() {
        return Some(("127.0.0.1".to_string(), p));
    }
    let stripped = s
        .strip_prefix("http://")
        .or_else(|| s.strip_prefix("https://"))
        .unwrap_or(s);
    let authority = stripped.split('/').next().unwrap_or("");
    let (host, port_str) = authority.rsplit_once(':')?;
    let port = port_str.parse::<u16>().ok()?;
    let host = host.trim_matches(|c| c == '[' || c == ']');
    if host.is_empty() {
        return None;
    }
    Some((host.to_string(), port))
}

/// Resolves a CDP endpoint (`ws://...`, port `"9222"`, `"127.0.0.1:9222"`, or `"http://127.0.0.1:9222"`)
/// into `(browser_ws_url, port)`.
pub async fn resolve_cdp_ws_url(endpoint: &str) -> DriverResult<(String, u16)> {
    let trimmed = endpoint.trim();
    if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        let authority = trimmed
            .split("://")
            .nth(1)
            .unwrap_or("")
            .split('/')
            .next()
            .unwrap_or("");
        let port = authority
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse::<u16>().ok())
            .unwrap_or(0);
        return Ok((trimmed.to_string(), port));
    }
    let (host, port) = parse_cdp_host_port(trimmed).ok_or_else(|| {
        DriverError::InvalidInput(format!(
            "Endpoint CDP không hợp lệ '{}'; hỗ trợ port (9222), http://host:port, hoặc ws://...",
            endpoint
        ))
    })?;
    let ws_url = fetch_browser_ws_url_host(&host, port).await.ok_or_else(|| {
        DriverError::Connection(format!(
            "Không lấy được /json/version từ Chromium tại {}:{}",
            host, port
        ))
    })?;
    Ok((ws_url, port))
}

/// Computes authentic Chromium GREASE brand, version, and 3-brand permutation order
/// matching `components/embedder_support/user_agent_utils.cc` (`GenerateBrandVersionList`).
fn chromium_grease_and_order(major: u32) -> (String, &'static str, [usize; 3]) {
    const GREASY_CHARS: [char; 11] = [' ', '(', ':', '-', '.', '/', ')', ';', '=', '?', '_'];
    const GREASED_VERSIONS: [&str; 3] = ["8", "99", "24"];
    const ORDERS: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let idx = major as usize;
    let brand = format!(
        "Not{}A{}Brand",
        GREASY_CHARS[idx % GREASY_CHARS.len()],
        GREASY_CHARS[(idx + 1) % GREASY_CHARS.len()]
    );
    let ver = GREASED_VERSIONS[idx % GREASED_VERSIONS.len()];
    let order = ORDERS[idx % ORDERS.len()];
    (brand, ver, order)
}

/// Extracts the exact Chromium build version (e.g. `"159.0.8154.108"`) from `Browser.getVersion().product`
/// such as `"Chrome/159.0.8154.108"` or `"HeadlessChrome/159.0.8154.108"`.
fn extract_product_version(product: &str) -> Option<String> {
    let (_, ver) = product.rsplit_once('/')?;
    let v = ver.split_whitespace().next()?.trim();
    if v.split('.').count() >= 2 && v.chars().all(|c| c.is_ascii_digit() || c == '.') {
        Some(v.to_string())
    } else {
        None
    }
}

/// Builds `Emulation.setUserAgentOverride` params when Chrome reports `HeadlessChrome/`
/// (or when we injected a clean `--user-agent=` CLI flag for headless ServiceWorkers, which
/// clears Chrome's default high-entropy UA-CH metadata unless restored via CDP).
pub fn build_headless_ua_override(
    raw_ua: &str,
    product: Option<&str>,
    force_metadata: bool,
) -> Option<Value> {
    if !force_metadata && !raw_ua.contains("HeadlessChrome/") {
        return None;
    }
    let clean_ua = raw_ua.replace("HeadlessChrome/", "Chrome/");
    let ua_ver = clean_ua
        .split("Chrome/")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .unwrap_or("130.0.0.0")
        .to_string();
    let full_ver = product
        .and_then(extract_product_version)
        .unwrap_or_else(|| ua_ver.clone());
    let major_str = full_ver.split('.').next().unwrap_or("130").to_string();
    let major_num = major_str.parse::<u32>().unwrap_or(130);

    let (grease_brand, grease_ver, order) = chromium_grease_and_order(major_num);
    let grease_full = format!("{grease_ver}.0.0.0");
    let primary_brand = if clean_ua.contains("Edg/") {
        "Microsoft Edge"
    } else {
        "Google Chrome"
    };

    // Slot 0 = GREASE, Slot 1 = Chromium, Slot 2 = primary brand; placed at `order[slot]`
    let base_brands = [
        (grease_brand.as_str(), grease_ver, grease_full.as_str()),
        ("Chromium", major_str.as_str(), full_ver.as_str()),
        (primary_brand, major_str.as_str(), full_ver.as_str()),
    ];
    let mut ordered_brands = [("", "", ""); 3];
    for (slot, &pos) in order.iter().enumerate() {
        ordered_brands[pos] = base_brands[slot];
    }

    let brands_json: Vec<Value> = ordered_brands
        .iter()
        .map(|(b, v, _)| json!({ "brand": b, "version": v }))
        .collect();
    let full_list_json: Vec<Value> = ordered_brands
        .iter()
        .map(|(b, _, fv)| json!({ "brand": b, "version": fv }))
        .collect();

    let (platform, platform_ver, arch) = if clean_ua.contains("Windows") {
        ("Windows", "10.0.0", "x86")
    } else if clean_ua.contains("Mac OS X") {
        let mac_arch = if cfg!(target_arch = "aarch64") { "arm" } else { "x86" };
        ("macOS", "14.0.0", mac_arch)
    } else {
        let linux_arch = if cfg!(target_arch = "aarch64") { "arm" } else { "x86" };
        ("Linux", "6.5.0", linux_arch)
    };
    Some(json!({
        "userAgent": clean_ua,
        "userAgentMetadata": {
            "brands": brands_json,
            "fullVersionList": full_list_json,
            "fullVersion": full_ver,
            "platform": platform,
            "platformVersion": platform_ver,
            "architecture": arch,
            "model": "",
            "mobile": false,
            "bitness": "64",
            "wow64": false
        }
    }))
}

/// Derives the matching `http_tls` BoringSSL impersonation preset (e.g. `chrome_157`, `chrome_149_macos`, `edge_148`)
/// from the live Chromium `User-Agent` and platform string.
pub fn derive_tls_preset(ua: &str, platform: &str) -> String {
    let lower_plat = platform.to_lowercase();
    let os_suffix = if lower_plat.contains("mac") || ua.contains("Mac OS X") {
        "_macos"
    } else if lower_plat.contains("android") || ua.contains("Android") {
        "_android"
    } else if lower_plat.contains("linux") || ua.contains("Linux") {
        "_linux"
    } else {
        ""
    };

    if let Some(after_edge) = ua.split("Edg/").nth(1) {
        let major = after_edge
            .split(['.', ' '])
            .next()
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .unwrap_or("148");
        return format!("edge_{major}{os_suffix}");
    }

    let major = ua
        .split("Chrome/")
        .nth(1)
        .and_then(|s| s.split(['.', ' ']).next())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or("149");
    format!("chrome_{major}{os_suffix}")
}

/// Merges caller `extra_args` into base Chromium flags, combining multiple `--disable-features=` flags
/// into one comma-separated list so Chromium never silently drops earlier disabled features.
fn merge_browser_args(mut base: Vec<String>, extras: Option<Vec<String>>) -> Vec<String> {
    let Some(extras) = extras else {
        return base;
    };
    let mut extra_disabled: Vec<String> = Vec::new();
    let mut passthrough: Vec<String> = Vec::new();
    for arg in extras {
        if let Some(feats) = arg.strip_prefix("--disable-features=") {
            for f in feats.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                extra_disabled.push(f.to_string());
            }
        } else {
            passthrough.push(arg);
        }
    }
    if !extra_disabled.is_empty() {
        if let Some(existing) = base.iter_mut().find(|a| a.starts_with("--disable-features=")) {
            for f in extra_disabled {
                let current = existing.strip_prefix("--disable-features=").unwrap_or("");
                if !current.split(',').any(|x| x == f) {
                    existing.push(',');
                    existing.push_str(&f);
                }
            }
        } else {
            base.push(format!("--disable-features={}", extra_disabled.join(",")));
        }
    }
    base.extend(passthrough);
    base
}

pub struct BrowserProcess {
    pub child: Child,
    pub port: u16,
    pub ws_url: String,
    // Held for RAII: the temp profile is removed when the process struct drops unless detached
    _temp_dir: Option<TempDir>,
    pub user_data_dir: PathBuf,
    detached: Arc<AtomicBool>,
    /// True when we injected `--user-agent=` at launch for headless ServiceWorker parity.
    pub auto_ua_applied: bool,
}

/// Detects the installed Chromium major version (cached per binary path) and builds an authentic
/// reduced User-Agent string (`Chrome/<major>.0.0.0`) so headless ServiceWorkers never leak `HeadlessChrome/`.
fn detect_headless_clean_ua(binary: &std::path::Path) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex as StdMutex, OnceLock};

    static CACHE: OnceLock<StdMutex<HashMap<PathBuf, Option<String>>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| StdMutex::new(HashMap::new()));
    if let Ok(guard) = map.lock() {
        if let Some(cached) = guard.get(binary) {
            return cached.clone();
        }
    }

    let major: Option<u32> = {
        #[cfg(target_os = "windows")]
        {
            // Fast path on Windows (~0.1 ms, zero subprocess): Chrome/Edge/Brave place a `<major>.0.x.y`
            // directory directly alongside the executable.
            binary.parent().and_then(|dir| {
                std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()).filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    let mut parts = name.split('.');
                    let maj = parts.next()?.parse::<u32>().ok()?;
                    let _min = parts.next()?.parse::<u32>().ok()?;
                    let _bld = parts.next()?.parse::<u32>().ok()?;
                    if maj >= 80 && e.file_type().ok()?.is_dir() {
                        Some(maj)
                    } else {
                        None
                    }
                }).max()
            })
        }
        #[cfg(not(target_os = "windows"))]
        {
            Command::new(binary)
                .arg("--version")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output()
                .ok()
                .and_then(|out| {
                    let text = String::from_utf8_lossy(&out.stdout);
                    text.split_whitespace().find_map(|tok| {
                        let mut parts = tok.split('.');
                        let maj = parts.next()?.parse::<u32>().ok()?;
                        let _min = parts.next()?.parse::<u32>().ok()?;
                        if maj >= 80 { Some(maj) } else { None }
                    })
                })
        }
    };

    let ua = major.map(|maj| {
        let os_token = if cfg!(target_os = "windows") {
            "Windows NT 10.0; Win64; x64"
        } else if cfg!(target_os = "macos") {
            "Macintosh; Intel Mac OS X 10_15_7"
        } else if cfg!(target_arch = "aarch64") {
            "X11; Linux aarch64"
        } else {
            "X11; Linux x86_64"
        };
        let is_edge = binary
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.to_ascii_lowercase().contains("edge"))
            .unwrap_or(false);
        if is_edge {
            format!(
                "Mozilla/5.0 ({os_token}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{maj}.0.0.0 Safari/537.36 Edg/{maj}.0.0.0"
            )
        } else {
            format!(
                "Mozilla/5.0 ({os_token}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{maj}.0.0.0 Safari/537.36"
            )
        }
    });

    if let Ok(mut guard) = map.lock() {
        guard.insert(binary.to_path_buf(), ua.clone());
    }
    ua
}

impl BrowserProcess {
    pub fn find_chrome(custom_path: Option<&str>) -> DriverResult<PathBuf> {
        if let Some(p) = custom_path {
            let path = PathBuf::from(p);
            if path.exists() {
                return Ok(path);
            }
            return Err(DriverError::Launch(format!(
                "Đường dẫn Chrome chỉ định không tồn tại: {}",
                p
            )));
        }

        let candidates = [
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ];

        for path in &candidates {
            let p = PathBuf::from(path);
            if p.exists() {
                return Ok(p);
            }
        }

        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let user_chrome = PathBuf::from(local_app_data)
                .join(r"Google\Chrome\Application\chrome.exe");
            if user_chrome.exists() {
                return Ok(user_chrome);
            }
        }

        which::which("chrome")
            .or_else(|_| which::which("chromium"))
            .or_else(|_| which::which("google-chrome"))
            .or_else(|_| which::which("msedge"))
            .map_err(|_| {
                DriverError::Launch("Không tìm thấy trình duyệt Chromium trên hệ thống".to_string())
            })
    }

    /// Parses `<user_data_dir>/DevToolsActivePort` written atomically by Chromium when launched with
    /// `--remote-debugging-port=0` (line 1 = bound port, line 2 = `/devtools/browser/<uuid>`).
    fn read_devtools_active_port(data_dir: &std::path::Path) -> Option<(u16, String)> {
        let content = std::fs::read_to_string(data_dir.join("DevToolsActivePort")).ok()?;
        let mut lines = content.lines().map(str::trim).filter(|l| !l.is_empty());
        let port: u16 = lines.next()?.parse().ok()?;
        if port == 0 {
            return None;
        }
        let ws_path = lines.next()?;
        if !ws_path.starts_with('/') {
            return None;
        }
        Some((port, format!("ws://127.0.0.1:{}{}", port, ws_path)))
    }

    pub async fn launch(
        headless: bool,
        user_data_dir: Option<String>,
        browser_path: Option<String>,
        extra_args: Option<Vec<String>>,
        detached: Arc<AtomicBool>,
        start_url: Option<String>,
    ) -> DriverResult<Self> {
        let binary = Self::find_chrome(browser_path.as_deref())?;

        let (temp_dir, data_dir) = match user_data_dir {
            Some(d) => (None, PathBuf::from(d)),
            None => {
                let tmp = tempfile::Builder::new()
                    .prefix("best_driver_profile_")
                    .tempdir()
                    .map_err(|e| DriverError::Io(format!("Không thể tạo temp profile: {}", e)))?;
                let path = tmp.path().to_path_buf();
                (Some(tmp), path)
            }
        };

        // Check whether caller explicitly pinned `--remote-debugging-port=N` in `extra_args`.
        // Otherwise use `--remote-debugging-port=0` so Chromium's own kernel bind avoids TOCTOU port races
        // across concurrent threads and OS processes.
        let explicit_port: Option<u16> = extra_args.as_ref().and_then(|list| {
            list.iter().find_map(|a| {
                a.strip_prefix("--remote-debugging-port=")
                    .and_then(|v| v.trim().parse::<u16>().ok())
                    .filter(|&p| p > 0)
            })
        });

        // Remove any stale DevToolsActivePort from a previous crashed run on a persistent profile
        let _ = std::fs::remove_file(data_dir.join("DevToolsActivePort"));

        let mut args = vec![
            format!("--user-data-dir={}", data_dir.display()),
            "--no-first-run".to_string(),
            "--no-default-browser-check".to_string(),
            "--test-type".to_string(),
            "--disable-infobars".to_string(),
            "--silent-debugger-extension-api".to_string(),
            "--disable-blink-features=AutomationControlled".to_string(),
            "--disable-features=IsolateOrigins,site-per-process,TLSTrustAnchorIDs".to_string(),
            "--disable-quic".to_string(),
            "--password-store=basic".to_string(),
            "--use-mock-keychain".to_string(),
            "--disable-prompt-on-repost".to_string(),
            "--disable-background-networking".to_string(),
            "--disable-component-update".to_string(),
            "--disable-domain-reliability".to_string(),
            "--disable-sync".to_string(),
            "--window-size=1280,800".to_string(),
        ];
        if explicit_port.is_none() {
            args.insert(0, "--remote-debugging-port=0".to_string());
        }

        let mut auto_ua_applied = false;
        if headless {
            args.push("--headless=new".to_string());
            let has_screen_info = extra_args
                .as_ref()
                .map(|list| list.iter().any(|a| a.starts_with("--screen-info=")))
                .unwrap_or(false);
            if !has_screen_info {
                // Ensure headless virtual display is always larger than the window (default 1280x800)
                // with a realistic 40px taskbar inset (`availHeight = height - 40`).
                let (mut sw, mut sh) = (1920u32, 1080u32);
                if let Some(list) = extra_args.as_ref() {
                    if let Some((w, h)) = list.iter().rev().find_map(|a| {
                        let raw = a.strip_prefix("--window-size=")?;
                        let (ws, hs) = raw.split_once(',')?;
                        Some((ws.trim().parse::<u32>().ok()?, hs.trim().parse::<u32>().ok()?))
                    }) {
                        sw = sw.max(w);
                        sh = sh.max(h.saturating_add(40));
                    }
                }
                args.push(format!("--screen-info={{{}x{} workAreaBottom=40}}", sw, sh));
            }
            let has_custom_ua = extra_args
                .as_ref()
                .map(|list| list.iter().any(|a| a.starts_with("--user-agent=")))
                .unwrap_or(false);
            if !has_custom_ua {
                if let Some(clean_ua) = detect_headless_clean_ua(&binary) {
                    args.push(format!("--user-agent={}", clean_ua));
                    auto_ua_applied = true;
                }
            }
        }

        // Auto-add `--no-sandbox` / `--disable-dev-shm-usage` on Linux containers, root, CI,
        // or Ubuntu 24.04+ hosts where AppArmor restricts unprivileged user namespaces.
        #[cfg(target_os = "linux")]
        {
            let is_container = std::path::Path::new("/.dockerenv").exists()
                || std::path::Path::new("/run/.containerenv").exists();
            let is_ci = std::env::var_os("CI").is_some();
            let is_root = std::fs::read_to_string("/proc/self/status")
                .ok()
                .and_then(|s| {
                    s.lines()
                        .find(|l| l.starts_with("Uid:"))
                        .and_then(|l| l.split_whitespace().nth(1))
                        .map(|uid| uid == "0")
                })
                .unwrap_or(false);
            let apparmor_restricted =
                std::fs::read_to_string("/proc/sys/kernel/apparmor_restrict_unprivileged_userns")
                    .ok()
                    .map(|s| s.trim() == "1")
                    .unwrap_or(false);
            if is_container || is_ci || is_root || apparmor_restricted {
                if !args.iter().any(|a| a == "--no-sandbox") {
                    args.push("--no-sandbox".to_string());
                }
                if !args.iter().any(|a| a == "--disable-dev-shm-usage") {
                    args.push("--disable-dev-shm-usage".to_string());
                }
            }
        }

        args = merge_browser_args(args, extra_args);

        if let Some(url) = start_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            args.push(url.to_string());
        }

        let mut child = Command::new(&binary)
            .args(&args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| DriverError::Launch(format!("Lỗi khi khởi chạy process trình duyệt: {}", e)))?;

        let mut bound_port: u16 = explicit_port.unwrap_or(0);
        let mut browser_ws_url = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if let Some(ep) = explicit_port {
                if let Some(ws) = fetch_browser_ws_url(ep).await {
                    bound_port = ep;
                    browser_ws_url = ws;
                    break;
                }
            } else if let Some((p, _active_ws)) = Self::read_devtools_active_port(&data_dir) {
                // Confirm the DevTools HTTP/WS listener on this profile's kernel-bound port is accepting connections
                if let Some(ws) = fetch_browser_ws_url(p).await {
                    bound_port = p;
                    browser_ws_url = ws;
                    break;
                }
            }
            if let Ok(Some(status)) = child.try_wait() {
                return Err(DriverError::Launch(format!(
                    "Trình duyệt thoát sớm trước khi mở cổng CDP (status={})",
                    status
                )));
            }
        }

        if browser_ws_url.is_empty() || bound_port == 0 {
            let mut proc = child;
            let _ = proc.kill();
            let _ = proc.wait();
            return Err(DriverError::Timeout(
                "Timeout khi kết nối remote debugging port của Chrome".to_string(),
            ));
        }

        Ok(Self {
            child,
            port: bound_port,
            ws_url: browser_ws_url,
            _temp_dir: temp_dir,
            user_data_dir: data_dir,
            detached,
            auto_ua_applied,
        })
    }

    /// Checks whether the Chromium child process is still running.
    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Non-blocking async graceful shutdown so stopping many browsers in parallel never starves Tokio workers.
    pub async fn wait_graceful_or_kill_async(&mut self, max_wait: Duration) {
        let deadline = tokio::time::Instant::now() + max_wait;
        while tokio::time::Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => tokio::time::sleep(Duration::from_millis(50)).await,
                Err(_) => break,
            }
        }
        self.kill();
    }

    /// Kill and reap so Chrome releases the profile directory before it is deleted.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for BrowserProcess {
    fn drop(&mut self) {
        if self.detached.load(Ordering::SeqCst) {
            // Preserve the profile directory on disk while Chromium keeps running independently
            if let Some(td) = self._temp_dir.take() {
                let _ = td.keep();
            }
        } else {
            self.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_ua_override_strips_headless_and_sets_metadata() {
        let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/159.0.0.0 Safari/537.36";
        let ov = build_headless_ua_override(ua, Some("Chrome/159.0.8154.108"), false)
            .expect("should override headless UA");
        assert_eq!(
            ov["userAgent"].as_str().unwrap(),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"
        );
        assert_eq!(ov["userAgentMetadata"]["platform"].as_str().unwrap(), "Windows");
        assert_eq!(
            ov["userAgentMetadata"]["fullVersion"].as_str().unwrap(),
            "159.0.8154.108"
        );
        // Matches Chromium's exact GREASE brand and permutation for major 159
        let brands = ov["userAgentMetadata"]["brands"].as_array().unwrap();
        assert_eq!(brands[0]["brand"].as_str().unwrap(), "Google Chrome");
        assert_eq!(brands[1]["brand"].as_str().unwrap(), "Not/A)Brand");
        assert_eq!(brands[1]["version"].as_str().unwrap(), "8");
        assert_eq!(brands[2]["brand"].as_str().unwrap(), "Chromium");
        let full_list = ov["userAgentMetadata"]["fullVersionList"].as_array().unwrap();
        assert_eq!(full_list[0]["version"].as_str().unwrap(), "159.0.8154.108");
        assert_eq!(full_list[1]["version"].as_str().unwrap(), "8.0.0.0");

        // When auto `--user-agent=` stripped HeadlessChrome at launch, force_metadata=true still restores UA-CH
        let clean_ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";
        let forced = build_headless_ua_override(clean_ua, Some("Chrome/159.0.8154.108"), true)
            .expect("should restore UA-CH metadata when forced");
        assert_eq!(forced["userAgentMetadata"]["fullVersion"].as_str().unwrap(), "159.0.8154.108");
    }

    #[test]
    fn headful_ua_is_not_overridden() {
        let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";
        assert!(build_headless_ua_override(ua, Some("Chrome/159.0.8154.108"), false).is_none());
    }

    #[test]
    fn derive_tls_preset_matches_browser_and_os() {
        assert_eq!(
            derive_tls_preset(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/157.0.0.0 Safari/537.36",
                "Windows"
            ),
            "chrome_157"
        );
        assert_eq!(
            derive_tls_preset(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/149.0.0.0 Safari/537.36",
                "macOS"
            ),
            "chrome_149_macos"
        );
        assert_eq!(
            derive_tls_preset(
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/145.0.0.0 Safari/537.36",
                "Linux"
            ),
            "chrome_145_linux"
        );
        assert_eq!(
            derive_tls_preset(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/148.0.0.0 Safari/537.36 Edg/148.0.0.0",
                "Windows"
            ),
            "edge_148"
        );
    }

    #[test]
    fn merge_browser_args_combines_disable_features() {
        let base = vec![
            "--disable-features=IsolateOrigins,TLSTrustAnchorIDs".to_string(),
            "--disable-quic".to_string(),
        ];
        let merged = merge_browser_args(
            base,
            Some(vec![
                "--disable-features=TLSTrustAnchorIDs,Translate".to_string(),
                "--lang=en-US".to_string(),
            ]),
        );
        assert_eq!(
            merged,
            vec![
                "--disable-features=IsolateOrigins,TLSTrustAnchorIDs,Translate".to_string(),
                "--disable-quic".to_string(),
                "--lang=en-US".to_string(),
            ]
        );
    }

    #[test]
    fn parse_cdp_host_port_handles_all_formats() {
        assert_eq!(parse_cdp_host_port("9222"), Some(("127.0.0.1".to_string(), 9222)));
        assert_eq!(parse_cdp_host_port("http://127.0.0.1:9222"), Some(("127.0.0.1".to_string(), 9222)));
        assert_eq!(parse_cdp_host_port("http://localhost:9333/json/version"), Some(("localhost".to_string(), 9333)));
        assert_eq!(parse_cdp_host_port("127.0.0.1:9444"), Some(("127.0.0.1".to_string(), 9444)));
        assert_eq!(parse_cdp_host_port("not-valid"), None);
    }
}
