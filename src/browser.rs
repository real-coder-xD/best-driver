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

/// Checks whether a Chromium instance is actively serving CDP on loopback `port`.
pub async fn probe_cdp_port(port: u16) -> Option<String> {
    fetch_browser_ws_url(port).await
}

/// Cross-platform OS advisory file locks (Windows `LockFileEx`, Unix `flock`) used to coordinate
/// `start(..., user_data_dir=..., reuse_existing=True)` across threads and OS processes with zero crates.
pub mod profile_lock {
    use std::fs::{File, OpenOptions};
    use std::path::{Path, PathBuf};

    #[cfg(target_os = "windows")]
    #[allow(clippy::upper_case_acronyms)]
    mod imp {
        use std::ffi::c_void;
        use std::fs::File;
        use std::os::windows::io::AsRawHandle;

        const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
        const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;

        #[repr(C)]
        struct OVERLAPPED {
            internal: usize,
            internal_high: usize,
            offset: u32,
            offset_high: u32,
            h_event: *mut c_void,
        }

        const SYNCHRONIZE: u32 = 0x0010_0000;
        const WAIT_TIMEOUT: u32 = 0x0000_0102;

        #[link(name = "kernel32")]
        extern "system" {
            fn LockFileEx(
                h_file: *mut c_void,
                dw_flags: u32,
                dw_reserved: u32,
                n_number_of_bytes_to_lock_low: u32,
                n_number_of_bytes_to_lock_high: u32,
                lp_overlapped: *mut OVERLAPPED,
            ) -> i32;
            fn UnlockFileEx(
                h_file: *mut c_void,
                dw_reserved: u32,
                n_number_of_bytes_to_unlock_low: u32,
                n_number_of_bytes_to_unlock_high: u32,
                lp_overlapped: *mut OVERLAPPED,
            ) -> i32;
            fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> *mut c_void;
            fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
            fn CloseHandle(h_object: *mut c_void) -> i32;
        }

        pub fn is_pid_alive(pid: u32) -> bool {
            if pid == 0 {
                return false;
            }
            unsafe {
                let h = OpenProcess(SYNCHRONIZE, 0, pid);
                if h.is_null() {
                    return false;
                }
                let alive = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
                let _ = CloseHandle(h);
                alive
            }
        }

        fn zero_overlapped() -> OVERLAPPED {
            OVERLAPPED {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: std::ptr::null_mut(),
            }
        }

        pub fn lock_exclusive(file: &File) -> std::io::Result<()> {
            let mut ov = zero_overlapped();
            let ok = unsafe {
                LockFileEx(file.as_raw_handle(), LOCKFILE_EXCLUSIVE_LOCK, 0, 1, 0, &mut ov)
            };
            if ok == 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        }

        pub fn try_lock_exclusive(file: &File) -> std::io::Result<bool> {
            let mut ov = zero_overlapped();
            let ok = unsafe {
                LockFileEx(
                    file.as_raw_handle(),
                    LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                    0,
                    1,
                    0,
                    &mut ov,
                )
            };
            if ok != 0 {
                Ok(true)
            } else {
                let err = std::io::Error::last_os_error();
                // ERROR_LOCK_VIOLATION (33) or ERROR_IO_PENDING (997)
                if matches!(err.raw_os_error(), Some(33) | Some(997)) {
                    Ok(false)
                } else {
                    Err(err)
                }
            }
        }

        pub fn lock_shared(file: &File) -> std::io::Result<()> {
            let mut ov = zero_overlapped();
            let ok = unsafe { LockFileEx(file.as_raw_handle(), 0, 0, 1, 0, &mut ov) };
            if ok == 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        }

        pub fn unlock(file: &File) {
            let mut ov = zero_overlapped();
            unsafe {
                let _ = UnlockFileEx(file.as_raw_handle(), 0, 1, 0, &mut ov);
            }
        }
    }

    #[cfg(unix)]
    mod imp {
        use std::fs::File;
        use std::os::unix::io::AsRawFd;

        const LOCK_SH: i32 = 1;
        const LOCK_EX: i32 = 2;
        const LOCK_NB: i32 = 4;
        const LOCK_UN: i32 = 8;

        extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
            fn kill(pid: i32, sig: i32) -> i32;
        }

        pub fn is_pid_alive(pid: u32) -> bool {
            if pid == 0 || pid > i32::MAX as u32 {
                return false;
            }
            let rc = unsafe { kill(pid as i32, 0) };
            if rc == 0 {
                return true;
            }
            std::io::Error::last_os_error().kind() == std::io::ErrorKind::PermissionDenied
        }

        fn call_flock(fd: i32, op: i32) -> std::io::Result<()> {
            loop {
                let rc = unsafe { flock(fd, op) };
                if rc == 0 {
                    return Ok(());
                }
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
        }

        pub fn lock_exclusive(file: &File) -> std::io::Result<()> {
            call_flock(file.as_raw_fd(), LOCK_EX)
        }

        pub fn try_lock_exclusive(file: &File) -> std::io::Result<bool> {
            match call_flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) {
                Ok(()) => Ok(true),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(false),
                Err(e) => Err(e),
            }
        }

        pub fn lock_shared(file: &File) -> std::io::Result<()> {
            call_flock(file.as_raw_fd(), LOCK_SH)
        }

        pub fn unlock(file: &File) {
            let _ = unsafe { flock(file.as_raw_fd(), LOCK_UN) };
        }
    }

    #[cfg(not(any(target_os = "windows", unix)))]
    mod imp {
        use std::fs::File;
        pub fn lock_exclusive(_file: &File) -> std::io::Result<()> { Ok(()) }
        pub fn try_lock_exclusive(_file: &File) -> std::io::Result<bool> { Ok(true) }
        pub fn lock_shared(_file: &File) -> std::io::Result<()> { Ok(()) }
        pub fn unlock(_file: &File) {}
        pub fn is_pid_alive(_pid: u32) -> bool { false }
    }

    pub struct FileLockGuard {
        file: File,
    }

    impl Drop for FileLockGuard {
        fn drop(&mut self) {
            imp::unlock(&self.file);
        }
    }

    fn open_lock_file(path: &Path) -> std::io::Result<File> {
        OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
    }

    /// Acquires an exclusive OS lock on `<data_dir>/.best_driver.lock` to serialize launch/attach/shutdown.
    pub fn acquire_init_lock(data_dir: &Path) -> std::io::Result<FileLockGuard> {
        std::fs::create_dir_all(data_dir)?;
        let file = open_lock_file(&data_dir.join(".best_driver.lock"))?;
        imp::lock_exclusive(&file)?;
        Ok(FileLockGuard { file })
    }

    /// Shared OS-level lease held by every client sharing a persistent `user_data_dir`.
    /// When the handle is released (including on crash/`kill -9`), the kernel releases `LOCK_SH`,
    /// allowing the last remaining client to detect it is alone via `try_lock_exclusive()`.
    pub struct SharedProfileLease {
        data_dir: PathBuf,
        user_lock: Option<FileLockGuard>,
    }

    impl SharedProfileLease {
        pub fn acquire(data_dir: &Path) -> std::io::Result<Self> {
            std::fs::create_dir_all(data_dir)?;
            let file = open_lock_file(&data_dir.join(".best_driver.users"))?;
            imp::lock_shared(&file)?;
            Ok(Self {
                data_dir: data_dir.to_path_buf(),
                user_lock: Some(FileLockGuard { file }),
            })
        }

        pub fn data_dir(&self) -> &Path {
            &self.data_dir
        }

        /// Releases this client's shared lock and returns `true` iff no other client currently
        /// holds a shared lease on the same profile directory.
        pub fn release_and_check_is_last(&mut self) -> bool {
            // Release & close our shared lock handle first
            self.user_lock.take();
            let users_path = self.data_dir.join(".best_driver.users");
            match open_lock_file(&users_path) {
                Ok(probe) => match imp::try_lock_exclusive(&probe) {
                    Ok(true) => {
                        imp::unlock(&probe);
                        true
                    }
                    Ok(false) => false,
                    Err(_) => false,
                },
                Err(_) => true,
            }
        }
    }

    pub fn write_shared_pid(data_dir: &Path, pid: u32) {
        let _ = std::fs::write(data_dir.join(".best_driver.pid"), pid.to_string());
    }

    pub fn read_shared_pid(data_dir: &Path) -> Option<u32> {
        std::fs::read_to_string(data_dir.join(".best_driver.pid"))
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|&p| p > 0)
    }

    pub fn is_pid_alive(pid: u32) -> bool {
        imp::is_pid_alive(pid)
    }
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

/// Builds authentic `Emulation.setUserAgentOverride` parameters for an Android Chrome mobile
/// device derived from the live Chromium build version (`Browser.getVersion().product`).
///
/// Uses Chrome 110+ reduced Android UA (`Android 10; K`, `Chrome/<major>.0.0.0 Mobile`) paired
/// with matching GREASE brand permutation, `navigator.platform = "Linux armv81"`, and full
/// high-entropy `userAgentMetadata` (`mobile: true`, `platform: "Android"`, `platformVersion`,
/// `model`) so UA, Client Hints, and V8/TLS build version stay consistent.
pub fn build_android_ua_override(
    product: Option<&str>,
    model: &str,
    android_version: &str,
    accept_language: Option<&str>,
) -> Value {
    let full_ver = product
        .and_then(extract_product_version)
        .unwrap_or_else(|| "130.0.0.0".to_string());
    let major_str = full_ver.split('.').next().unwrap_or("130").to_string();
    let major_num = major_str.parse::<u32>().unwrap_or(130);

    let (grease_brand, grease_ver, order) = chromium_grease_and_order(major_num);
    let grease_full = format!("{grease_ver}.0.0.0");
    let primary_brand = if product.map(|p| p.contains("Edg")).unwrap_or(false) {
        "Microsoft Edge"
    } else {
        "Google Chrome"
    };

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

    let v_trim = android_version.trim();
    let platform_ver = match v_trim.matches('.').count() {
        0 if !v_trim.is_empty() => format!("{v_trim}.0.0"),
        1 => format!("{v_trim}.0"),
        _ if !v_trim.is_empty() => v_trim.to_string(),
        _ => "14.0.0".to_string(),
    };
    let clean_model = model.trim();
    let ua = format!(
        "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major_str}.0.0.0 Mobile Safari/537.36"
    );

    let mut params = serde_json::Map::new();
    params.insert("userAgent".into(), json!(ua));
    params.insert("platform".into(), json!("Linux armv81"));
    if let Some(lang) = accept_language {
        let clean_lang: Vec<&str> = lang
            .split(',')
            .map(|tok| tok.split(';').next().unwrap_or("").trim())
            .filter(|s| !s.is_empty())
            .collect();
        if !clean_lang.is_empty() {
            params.insert("acceptLanguage".into(), json!(clean_lang.join(",")));
        }
    }
    params.insert(
        "userAgentMetadata".into(),
        json!({
            "brands": brands_json,
            "fullVersionList": full_list_json,
            "fullVersion": full_ver,
            "platform": "Android",
            "platformVersion": platform_ver,
            "architecture": "",
            "model": clean_model,
            "mobile": true,
            "bitness": "",
            "wow64": false
        }),
    );
    Value::Object(params)
}

/// Builds `Emulation.setUserAgentOverride` parameters for an iPhone iOS Safari mobile device.
///
/// Sets iOS Safari `User-Agent`, `navigator.platform = "iPhone"`, and optional sanitized
/// `acceptLanguage`. Omits `userAgentMetadata` to avoid advertising Chromium/Windows Client Hints.
pub fn build_ios_ua_override(ios_version: &str, accept_language: Option<&str>) -> Value {
    let raw = ios_version.trim();
    let v_dot = if raw.is_empty() { "18.3" } else { raw };
    let v_us = v_dot.replace('.', "_");
    let ua = format!(
        "Mozilla/5.0 (iPhone; CPU iPhone OS {v_us} like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{v_dot} Mobile/15E148 Safari/604.1"
    );
    let mut params = serde_json::Map::new();
    params.insert("userAgent".into(), json!(ua));
    params.insert("platform".into(), json!("iPhone"));
    if let Some(lang) = accept_language {
        let clean_lang: Vec<&str> = lang
            .split(',')
            .map(|tok| tok.split(';').next().unwrap_or("").trim())
            .filter(|s| !s.is_empty())
            .collect();
        if !clean_lang.is_empty() {
            params.insert("acceptLanguage".into(), json!(clean_lang.join(",")));
        }
    }
    Value::Object(params)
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

/// Options for customizing native OS window chrome on a Chromium browser process.
///
/// On Windows this applies `frameless`, custom `.ico` icon, `AppUserModelID`, and window title
/// via raw Win32/COM FFI (`user32`, `shell32`, `ole32`) with original state saved for clean restore.
/// On non-Windows platforms all chrome operations are safe no-ops returning `Ok(0)`.
#[derive(Debug, Clone, Default)]
pub(crate) struct WindowChromeOptions {
    pub frameless: bool,
    pub icon_path: Option<String>,
    pub app_id: Option<String>,
    pub title: Option<String>,
}

impl WindowChromeOptions {
    pub fn is_empty(&self) -> bool {
        !self.frameless
            && self.icon_path.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self.app_id.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self.title.as_deref().is_none()
    }
}

#[cfg(any(target_os = "windows", test))]
pub(crate) const WIN_WS_CAPTION: isize = 0x00C0_0000;
#[cfg(any(target_os = "windows", test))]
pub(crate) const WIN_WS_THICKFRAME: isize = 0x0004_0000;

/// Removes title-bar (`WS_CAPTION`) and sizing-frame (`WS_THICKFRAME`) flags from a Win32 style mask.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn compute_frameless_style(style: isize) -> isize {
    style & !(WIN_WS_CAPTION | WIN_WS_THICKFRAME)
}

#[cfg(target_os = "windows")]
pub(crate) fn apply_window_chrome(
    pid: u32,
    opts: &WindowChromeOptions,
    wait_ms: u64,
) -> Result<usize, String> {
    win32_cloak::apply_window_chrome(pid, opts, wait_ms)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn apply_window_chrome(
    _pid: u32,
    opts: &WindowChromeOptions,
    _wait_ms: u64,
) -> Result<usize, String> {
    if let Some(ref icon) = opts.icon_path {
        let trimmed = icon.trim();
        if !trimmed.is_empty() && !std::path::Path::new(trimmed).is_file() {
            return Err(format!("Không tìm thấy file icon: {trimmed}"));
        }
    }
    Ok(0)
}

#[cfg(target_os = "windows")]
pub(crate) fn restore_window_chrome(pid: u32) -> usize {
    win32_cloak::restore_window_chrome(pid)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn restore_window_chrome(_pid: u32) -> usize {
    0
}

#[cfg(target_os = "windows")]
pub(crate) fn release_saved_chrome(pid: u32) {
    win32_cloak::release_saved_chrome(pid);
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn release_saved_chrome(_pid: u32) {}

#[cfg(target_os = "windows")]
#[allow(clippy::upper_case_acronyms)]
pub(crate) mod win32_cloak {
    use super::{compute_frameless_style, WindowChromeOptions};
    use std::collections::{HashMap, HashSet};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{Arc, Mutex as StdMutex, OnceLock};
    use std::time::Duration;

    type HWND = *mut c_void;
    type BOOL = i32;
    type LPARAM = isize;
    type DWORD = u32;
    type HRESULT = i32;
    type EnumWindowsProc = unsafe extern "system" fn(HWND, LPARAM) -> BOOL;

    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TRANSPARENT: isize = 0x0000_0020;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const WS_EX_APPWINDOW: isize = 0x0004_0000;
    const WS_EX_LAYERED: isize = 0x0008_0000;
    const WS_EX_NOACTIVATE: isize = 0x0800_0000;
    const LWA_ALPHA: DWORD = 0x0000_0002;
    const HWND_BOTTOM: HWND = 1isize as HWND;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_ASYNCWINDOWPOS: u32 = 0x4000;

    const IMAGE_ICON: u32 = 1;
    const LR_LOADFROMFILE: u32 = 0x0010;
    const WM_GETICON: u32 = 0x007F;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const SM_CXICON: i32 = 11;
    const SM_CYICON: i32 = 12;
    const SM_CXSMICON: i32 = 49;
    const SM_CYSMICON: i32 = 50;
    const SMTO_ABORTIFHUNG: u32 = 0x0002;
    const VT_EMPTY: u16 = 0;
    const VT_LPWSTR: u16 = 31;

    const CLSCTX_INPROC_SERVER: DWORD = 0x1;
    const COINIT_APARTMENTTHREADED: DWORD = 0x2;
    const STARTF_FORCEOFFFEEDBACK: DWORD = 0x0000_0080;
    const WAIT_TIMEOUT: DWORD = 0x0000_0102;

    #[repr(C)]
    struct STARTUPINFOW {
        cb: DWORD,
        lp_reserved: *mut u16,
        lp_desktop: *mut u16,
        lp_title: *mut u16,
        dw_x: DWORD,
        dw_y: DWORD,
        dw_x_size: DWORD,
        dw_y_size: DWORD,
        dw_x_count_chars: DWORD,
        dw_y_count_chars: DWORD,
        dw_fill_attribute: DWORD,
        dw_flags: DWORD,
        w_show_window: u16,
        cb_reserved2: u16,
        lp_reserved2: *mut u8,
        h_std_input: *mut c_void,
        h_std_output: *mut c_void,
        h_std_error: *mut c_void,
    }

    #[repr(C)]
    struct PROCESS_INFORMATION {
        h_process: *mut c_void,
        h_thread: *mut c_void,
        dw_process_id: DWORD,
        dw_thread_id: DWORD,
    }

    #[repr(C)]
    struct RECT {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct GUID {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // CLSID_TaskbarList = {56FDF344-FD6D-11d0-958A-006097C9A090}
    const CLSID_TASKBAR_LIST: GUID = GUID {
        data1: 0x56FD_F344,
        data2: 0xFD6D,
        data3: 0x11D0,
        data4: [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
    };
    // IID_ITaskbarList = {56FDF342-FD6D-11d0-958A-006097C9A090}
    const IID_ITASKBAR_LIST: GUID = GUID {
        data1: 0x56FD_F342,
        data2: 0xFD6D,
        data3: 0x11D0,
        data4: [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
    };
    // IID_IPropertyStore = {886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99}
    const IID_IPROPERTY_STORE: GUID = GUID {
        data1: 0x886D_8EEB,
        data2: 0x8CF2,
        data3: 0x4446,
        data4: [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
    };
    // PKEY_AppUserModel_ID = {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}, pid = 5
    const PKEY_APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID {
            data1: 0x9F4C_2855,
            data2: 0x9F79,
            data3: 0x4B39,
            data4: [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
        },
        pid: 5,
    };

    #[repr(C)]
    struct PROPERTYKEY {
        fmtid: GUID,
        pid: DWORD,
    }

    // Matches Windows SDK PROPVARIANT layout: 16 bytes on x86, 24 bytes on x64.
    #[repr(C)]
    struct PROPVARIANT {
        vt: u16,
        w_reserved1: u16,
        w_reserved2: u16,
        w_reserved3: u16,
        data: [usize; 2],
    }

    #[repr(C)]
    struct IPropertyStoreVtbl {
        query_interface: unsafe extern "system" fn(*mut IPropertyStore, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut IPropertyStore) -> u32,
        release: unsafe extern "system" fn(*mut IPropertyStore) -> u32,
        get_count: unsafe extern "system" fn(*mut IPropertyStore, *mut DWORD) -> HRESULT,
        get_at: unsafe extern "system" fn(*mut IPropertyStore, DWORD, *mut PROPERTYKEY) -> HRESULT,
        get_value: unsafe extern "system" fn(*mut IPropertyStore, *const PROPERTYKEY, *mut PROPVARIANT) -> HRESULT,
        set_value: unsafe extern "system" fn(*mut IPropertyStore, *const PROPERTYKEY, *const PROPVARIANT) -> HRESULT,
        commit: unsafe extern "system" fn(*mut IPropertyStore) -> HRESULT,
    }

    #[repr(C)]
    struct IPropertyStore {
        vtbl: *const IPropertyStoreVtbl,
    }

    #[repr(C)]
    struct ITaskbarListVtbl {
        query_interface: unsafe extern "system" fn(*mut ITaskbarList, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut ITaskbarList) -> u32,
        release: unsafe extern "system" fn(*mut ITaskbarList) -> u32,
        hr_init: unsafe extern "system" fn(*mut ITaskbarList) -> HRESULT,
        add_tab: unsafe extern "system" fn(*mut ITaskbarList, HWND) -> HRESULT,
        delete_tab: unsafe extern "system" fn(*mut ITaskbarList, HWND) -> HRESULT,
    }

    #[repr(C)]
    struct ITaskbarList {
        vtbl: *const ITaskbarListVtbl,
    }

    // UTF-16 prefix "Chrome_WidgetWin_"
    const CHROME_CLASS_PREFIX: [u16; 17] = [
        b'C' as u16, b'h' as u16, b'r' as u16, b'o' as u16, b'm' as u16, b'e' as u16,
        b'_' as u16, b'W' as u16, b'i' as u16, b'd' as u16, b'g' as u16, b'e' as u16,
        b't' as u16, b'W' as u16, b'i' as u16, b'n' as u16, b'_' as u16,
    ];

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(lp_enum_func: EnumWindowsProc, l_param: LPARAM) -> BOOL;
        fn GetWindowThreadProcessId(hwnd: HWND, lpdw_process_id: *mut DWORD) -> DWORD;
        fn IsWindow(hwnd: HWND) -> BOOL;
        fn IsWindowVisible(hwnd: HWND) -> BOOL;
        fn GetForegroundWindow() -> HWND;
        fn SetForegroundWindow(hwnd: HWND) -> BOOL;
        fn GetClassNameW(hwnd: HWND, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn GetWindowRect(hwnd: HWND, lp_rect: *mut RECT) -> BOOL;
        fn SetLayeredWindowAttributes(
            hwnd: HWND,
            cr_key: DWORD,
            b_alpha: u8,
            dw_flags: DWORD,
        ) -> BOOL;
        fn SetWindowPos(
            hwnd: HWND,
            hwnd_insert_after: HWND,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> BOOL;
        #[cfg(target_pointer_width = "64")]
        fn GetWindowLongPtrW(hwnd: HWND, n_index: i32) -> isize;
        #[cfg(target_pointer_width = "64")]
        fn SetWindowLongPtrW(hwnd: HWND, n_index: i32, dw_new_long: isize) -> isize;
        #[cfg(target_pointer_width = "32")]
        fn GetWindowLongW(hwnd: HWND, n_index: i32) -> i32;
        #[cfg(target_pointer_width = "32")]
        fn SetWindowLongW(hwnd: HWND, n_index: i32, dw_new_long: i32) -> i32;
        fn LoadImageW(
            h_inst: *mut c_void,
            name: *const u16,
            img_type: u32,
            cx: i32,
            cy: i32,
            fu_load: u32,
        ) -> *mut c_void;
        fn DestroyIcon(h_icon: *mut c_void) -> BOOL;
        fn GetSystemMetrics(n_index: i32) -> i32;
        fn SendMessageTimeoutW(
            hwnd: HWND,
            msg: u32,
            w_param: usize,
            l_param: isize,
            fu_flags: u32,
            u_timeout: u32,
            lpdw_result: *mut usize,
        ) -> isize;
        fn GetWindowTextLengthW(hwnd: HWND) -> i32;
        fn GetWindowTextW(hwnd: HWND, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn SetWindowTextW(hwnd: HWND, lp_string: *const u16) -> BOOL;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHGetPropertyStoreForWindow(
            hwnd: HWND,
            riid: *const GUID,
            ppv: *mut *mut c_void,
        ) -> HRESULT;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateProcessW(
            lp_application_name: *const u16,
            lp_command_line: *mut u16,
            lp_process_attributes: *mut c_void,
            lp_thread_attributes: *mut c_void,
            b_inherit_handles: BOOL,
            dw_creation_flags: DWORD,
            lp_environment: *mut c_void,
            lp_current_directory: *const u16,
            lp_startup_info: *const STARTUPINFOW,
            lp_process_information: *mut PROCESS_INFORMATION,
        ) -> BOOL;
        fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: DWORD) -> DWORD;
        fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> BOOL;
        fn CloseHandle(h_object: *mut c_void) -> BOOL;
    }

    pub fn quote_win_arg(arg: &str, out: &mut Vec<u16>) {
        let needs_quotes = arg.is_empty() || arg.bytes().any(|b| b == b' ' || b == b'\t' || b == b'"');
        if !needs_quotes {
            out.extend(arg.encode_utf16());
            return;
        }
        out.push(b'"' as u16);
        let mut backslashes = 0usize;
        for ch in arg.encode_utf16() {
            if ch == b'\\' as u16 {
                backslashes += 1;
            } else if ch == b'"' as u16 {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push(b'\\' as u16);
                }
                out.push(b'"' as u16);
                backslashes = 0;
            } else {
                for _ in 0..backslashes {
                    out.push(b'\\' as u16);
                }
                backslashes = 0;
                out.push(ch);
            }
        }
        for _ in 0..(backslashes * 2) {
            out.push(b'\\' as u16);
        }
        out.push(b'"' as u16);
    }

    /// Spawns Chromium via `CreateProcessW` with `STARTF_FORCEOFFFEEDBACK` so Windows never turns
    /// the user's mouse cursor into the spinning "app starting" busy ring during background launch.
    pub fn spawn_no_feedback(
        binary: &std::path::Path,
        args: &[String],
    ) -> std::io::Result<(*mut c_void, u32)> {
        let bin_str = binary.to_string_lossy();
        let mut app_wide: Vec<u16> = bin_str.encode_utf16().collect();
        app_wide.push(0);

        let mut cmdline: Vec<u16> = Vec::with_capacity(512);
        quote_win_arg(&bin_str, &mut cmdline);
        for a in args {
            cmdline.push(b' ' as u16);
            quote_win_arg(a, &mut cmdline);
        }
        cmdline.push(0);

        let si = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as DWORD,
            lp_reserved: std::ptr::null_mut(),
            lp_desktop: std::ptr::null_mut(),
            lp_title: std::ptr::null_mut(),
            dw_x: 0,
            dw_y: 0,
            dw_x_size: 0,
            dw_y_size: 0,
            dw_x_count_chars: 0,
            dw_y_count_chars: 0,
            dw_fill_attribute: 0,
            dw_flags: STARTF_FORCEOFFFEEDBACK,
            w_show_window: 0,
            cb_reserved2: 0,
            lp_reserved2: std::ptr::null_mut(),
            h_std_input: std::ptr::null_mut(),
            h_std_output: std::ptr::null_mut(),
            h_std_error: std::ptr::null_mut(),
        };
        let mut pi = PROCESS_INFORMATION {
            h_process: std::ptr::null_mut(),
            h_thread: std::ptr::null_mut(),
            dw_process_id: 0,
            dw_thread_id: 0,
        };
        let ok = unsafe {
            CreateProcessW(
                app_wide.as_ptr(),
                cmdline.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null(),
                &si,
                &mut pi,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        if !pi.h_thread.is_null() {
            unsafe {
                let _ = CloseHandle(pi.h_thread);
            }
        }
        Ok((pi.h_process, pi.dw_process_id))
    }

    pub fn is_handle_alive(handle: *mut c_void) -> bool {
        if handle.is_null() {
            return false;
        }
        unsafe { WaitForSingleObject(handle, 0) == WAIT_TIMEOUT }
    }

    pub fn kill_handle(handle: *mut c_void) {
        if handle.is_null() {
            return;
        }
        unsafe {
            let _ = TerminateProcess(handle, 1);
            let _ = WaitForSingleObject(handle, 3000);
        }
    }

    pub fn close_handle(handle: *mut c_void) {
        if !handle.is_null() {
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }

    static CLOAKED_PIDS: OnceLock<StdMutex<HashSet<u32>>> = OnceLock::new();
    static LAST_USER_FG: AtomicIsize = AtomicIsize::new(0);

    fn cloaked_pids() -> &'static StdMutex<HashSet<u32>> {
        CLOAKED_PIDS.get_or_init(|| StdMutex::new(HashSet::new()))
    }

    fn is_cloaked_pid(pid: u32) -> bool {
        cloaked_pids()
            .lock()
            .map(|set| set.contains(&pid))
            .unwrap_or(false)
    }

    unsafe fn is_cloaked_hwnd(hwnd: HWND) -> bool {
        const CLOAK_MASK: isize = WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE;
        (get_ex_style(hwnd) & CLOAK_MASK) == CLOAK_MASK
    }

    pub fn capture_foreground_hwnd() -> isize {
        unsafe {
            let fg = GetForegroundWindow();
            if !fg.is_null() && IsWindow(fg) != 0 {
                let mut fg_pid: DWORD = 0;
                let _ = GetWindowThreadProcessId(fg, &mut fg_pid);
                if !is_cloaked_pid(fg_pid) && !is_cloaked_hwnd(fg) {
                    let v = fg as isize;
                    LAST_USER_FG.store(v, Ordering::Relaxed);
                    return v;
                }
            }
            LAST_USER_FG.load(Ordering::Relaxed)
        }
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: DWORD) -> HRESULT;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const GUID,
            p_unk_outer: *mut c_void,
            dw_cls_context: DWORD,
            riid: *const GUID,
            ppv: *mut *mut c_void,
        ) -> HRESULT;
        fn CoTaskMemAlloc(cb: usize) -> *mut c_void;
        fn CoTaskMemFree(pv: *mut c_void);
        fn PropVariantClear(pvar: *mut PROPVARIANT) -> HRESULT;
    }

    #[inline]
    unsafe fn get_style(hwnd: HWND) -> isize {
        #[cfg(target_pointer_width = "64")]
        {
            GetWindowLongPtrW(hwnd, GWL_STYLE)
        }
        #[cfg(target_pointer_width = "32")]
        {
            GetWindowLongW(hwnd, GWL_STYLE) as isize
        }
    }

    #[inline]
    unsafe fn set_style(hwnd: HWND, style: isize) {
        #[cfg(target_pointer_width = "64")]
        {
            let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        }
        #[cfg(target_pointer_width = "32")]
        {
            let _ = SetWindowLongW(hwnd, GWL_STYLE, style as i32);
        }
    }

    #[inline]
    unsafe fn get_ex_style(hwnd: HWND) -> isize {
        #[cfg(target_pointer_width = "64")]
        {
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE)
        }
        #[cfg(target_pointer_width = "32")]
        {
            GetWindowLongW(hwnd, GWL_EXSTYLE) as isize
        }
    }

    #[inline]
    unsafe fn set_ex_style(hwnd: HWND, style: isize) {
        #[cfg(target_pointer_width = "64")]
        {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        }
        #[cfg(target_pointer_width = "32")]
        {
            let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, style as i32);
        }
    }

    struct EnumCtx {
        pid: DWORD,
        matches: Vec<HWND>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, l_param: LPARAM) -> BOOL {
        let ctx = &mut *(l_param as *mut EnumCtx);
        let mut proc_id: DWORD = 0;
        let _ = GetWindowThreadProcessId(hwnd, &mut proc_id);
        if proc_id == ctx.pid && IsWindowVisible(hwnd) != 0 {
            let mut buf = [0u16; 64];
            let len = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if len >= CHROME_CLASS_PREFIX.len() as i32
                && buf[..CHROME_CLASS_PREFIX.len()] == CHROME_CLASS_PREFIX
            {
                ctx.matches.push(hwnd);
            }
        }
        1
    }

    struct TaskbarGuard {
        ptr: *mut ITaskbarList,
        com_inited: bool,
    }

    impl TaskbarGuard {
        fn new() -> Self {
            unsafe {
                let hr = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
                let com_inited = hr == 0 || hr == 1; // S_OK or S_FALSE
                let mut raw: *mut c_void = std::ptr::null_mut();
                let mut ptr: *mut ITaskbarList = std::ptr::null_mut();
                if CoCreateInstance(
                    &CLSID_TASKBAR_LIST,
                    std::ptr::null_mut(),
                    CLSCTX_INPROC_SERVER,
                    &IID_ITASKBAR_LIST,
                    &mut raw,
                ) >= 0
                    && !raw.is_null()
                {
                    let tb = raw as *mut ITaskbarList;
                    if ((*(*tb).vtbl).hr_init)(tb) >= 0 {
                        ptr = tb;
                    } else {
                        let _ = ((*(*tb).vtbl).release)(tb);
                    }
                }
                Self { ptr, com_inited }
            }
        }

        fn delete_tab(&self, hwnd: HWND) {
            if !self.ptr.is_null() {
                unsafe {
                    let _ = ((*(*self.ptr).vtbl).delete_tab)(self.ptr, hwnd);
                }
            }
        }
    }

    impl Drop for TaskbarGuard {
        fn drop(&mut self) {
            unsafe {
                if !self.ptr.is_null() {
                    let _ = ((*(*self.ptr).vtbl).release)(self.ptr);
                    self.ptr = std::ptr::null_mut();
                }
                if self.com_inited {
                    CoUninitialize();
                }
            }
        }
    }

    fn cloak_pid_windows(
        pid: u32,
        reposition_offscreen: bool,
        cloaked: &mut HashSet<isize>,
        taskbar: &TaskbarGuard,
    ) -> bool {
        let mut ctx = EnumCtx {
            pid,
            matches: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(enum_cb, (&mut ctx as *mut EnumCtx) as LPARAM);
        }
        const REQUIRED_EX: isize =
            WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;

        for hwnd in ctx.matches {
            let key = hwnd as isize;
            unsafe {
                let cur = get_ex_style(hwnd);
                let target = (cur & !WS_EX_APPWINDOW) | REQUIRED_EX;
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                let got_rect = GetWindowRect(hwnd, &mut rect) != 0;
                let needs_move =
                    reposition_offscreen && got_rect && (rect.left < -10000 || rect.top < -10000);
                let is_new = !cloaked.contains(&key);
                let style_drifted = (cur & REQUIRED_EX) != REQUIRED_EX || (cur & WS_EX_APPWINDOW) != 0;

                if is_new || style_drifted || needs_move {
                    // Never call synchronous `ShowWindow(SW_HIDE)`: it can stall concurrent `Target.createTarget`.
                    // Instead: make fully transparent first, remove from Explorer Taskbar via `ITaskbarList::DeleteTab`,
                    // and reposition off-screen startup window onto (10, 10) at HWND_BOTTOM asynchronously.
                    set_ex_style(hwnd, target);
                    let _ = SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
                    taskbar.delete_tab(hwnd);
                    let mut flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_ASYNCWINDOWPOS;
                    let (nx, ny) = if needs_move {
                        (10, 10)
                    } else {
                        flags |= SWP_NOMOVE;
                        (0, 0)
                    };
                    let _ = SetWindowPos(hwnd, HWND_BOTTOM, nx, ny, 0, 0, flags);
                    cloaked.insert(key);
                }
            }
        }
        !cloaked.is_empty()
    }

    fn restore_focus_if_stolen(pid: u32, last_other_fg: &mut isize, last_restored_from: &mut isize) {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_null() {
                if *last_restored_from != -1 {
                    let shared = LAST_USER_FG.load(Ordering::Relaxed);
                    let target = if shared != 0 { shared } else { *last_other_fg } as HWND;
                    if !target.is_null() && IsWindow(target) != 0 && !is_cloaked_hwnd(target) {
                        let _ = SetForegroundWindow(target);
                        *last_restored_from = -1;
                    }
                }
                return;
            }
            let mut fg_pid: DWORD = 0;
            let _ = GetWindowThreadProcessId(fg, &mut fg_pid);
            if fg_pid != pid {
                if !is_cloaked_pid(fg_pid) && !is_cloaked_hwnd(fg) {
                    let v = fg as isize;
                    *last_other_fg = v;
                    LAST_USER_FG.store(v, Ordering::Relaxed);
                    *last_restored_from = 0;
                }
                return;
            }
            // Chrome stole foreground focus — restore the user's previous non-cloaked window
            // WITHOUT `AttachThreadInput` (which can stall Chrome's UI thread or spin the cursor).
            let fg_key = fg as isize;
            if *last_restored_from == fg_key {
                return;
            }
            let shared = LAST_USER_FG.load(Ordering::Relaxed);
            let target = if shared != 0 { shared } else { *last_other_fg } as HWND;
            if !target.is_null() && IsWindow(target) != 0 && !is_cloaked_hwnd(target) {
                let _ = SetForegroundWindow(target);
                *last_restored_from = fg_key;
            }
        }
    }

    pub struct CloakWatcher {
        pid: u32,
        stop: Arc<AtomicBool>,
        ready: Arc<AtomicBool>,
    }

    impl CloakWatcher {
        pub fn spawn(pid: u32, reposition_offscreen: bool, initial_fg: isize) -> Self {
            if let Ok(mut set) = cloaked_pids().lock() {
                set.insert(pid);
            }
            let stop = Arc::new(AtomicBool::new(false));
            let ready = Arc::new(AtomicBool::new(false));
            let stop_c = Arc::clone(&stop);
            let ready_c = Arc::clone(&ready);
            // Run on a dedicated lightweight OS thread so Win32/COM calls never block Tokio workers.
            let _ = std::thread::Builder::new()
                .name(format!("bd-cloak-{pid}"))
                .spawn(move || {
                    let taskbar = TaskbarGuard::new();
                    let mut cloaked: HashSet<isize> = HashSet::new();
                    let mut last_other_fg = initial_fg;
                    let mut last_restored_from: isize = 0;
                    let fast_until = std::time::Instant::now() + Duration::from_secs(3);
                    while !stop_c.load(Ordering::Relaxed) {
                        let has_cloaked =
                            cloak_pid_windows(pid, reposition_offscreen, &mut cloaked, &taskbar);
                        restore_focus_if_stolen(pid, &mut last_other_fg, &mut last_restored_from);
                        if has_cloaked {
                            ready_c.store(true, Ordering::Release);
                        }
                        let delay = if std::time::Instant::now() < fast_until {
                            Duration::from_millis(10)
                        } else {
                            Duration::from_millis(120)
                        };
                        std::thread::sleep(delay);
                    }
                    if let Ok(mut set) = cloaked_pids().lock() {
                        set.remove(&pid);
                    }
                });
            Self { pid, stop, ready }
        }

        pub fn is_ready(&self) -> bool {
            self.ready.load(Ordering::Acquire)
        }

        pub fn stop(&self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Ok(mut set) = cloaked_pids().lock() {
                set.remove(&self.pid);
            }
        }
    }

    impl Drop for CloakWatcher {
        fn drop(&mut self) {
            self.stop();
        }
    }

    struct SavedWindowChrome {
        pid: u32,
        orig_style: Option<isize>,
        orig_title: Option<Vec<u16>>,
        orig_icon_small: Option<isize>,
        orig_icon_big: Option<isize>,
        owned_icon_small: isize,
        owned_icon_big: isize,
        app_id_saved: bool,
        orig_app_id: Option<Vec<u16>>,
    }

    impl SavedWindowChrome {
        fn destroy_owned_icons(&mut self) {
            unsafe {
                if self.owned_icon_small != 0 {
                    let _ = DestroyIcon(self.owned_icon_small as *mut c_void);
                    self.owned_icon_small = 0;
                }
                if self.owned_icon_big != 0 {
                    let _ = DestroyIcon(self.owned_icon_big as *mut c_void);
                    self.owned_icon_big = 0;
                }
            }
        }
    }

    static SAVED_CHROME: OnceLock<StdMutex<HashMap<isize, SavedWindowChrome>>> = OnceLock::new();

    fn saved_chrome() -> &'static StdMutex<HashMap<isize, SavedWindowChrome>> {
        SAVED_CHROME.get_or_init(|| StdMutex::new(HashMap::new()))
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        let mut w: Vec<u16> = s.encode_utf16().collect();
        w.push(0);
        w
    }

    unsafe fn send_msg_timeout(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> Option<usize> {
        let mut result: usize = 0;
        let ok = SendMessageTimeoutW(hwnd, msg, wparam, lparam, SMTO_ABORTIFHUNG, 500, &mut result);
        if ok != 0 { Some(result) } else { None }
    }

    unsafe fn read_window_title(hwnd: HWND) -> Vec<u16> {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return vec![0];
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        buf.truncate((copied.max(0) as usize) + 1);
        if let Some(last) = buf.last_mut() {
            *last = 0;
        }
        buf
    }

    unsafe fn wide_ptr_to_vec(ptr: *const u16) -> Option<Vec<u16>> {
        if ptr.is_null() {
            return None;
        }
        let mut len = 0usize;
        while *ptr.add(len) != 0 && len < 1024 {
            len += 1;
        }
        let mut out = Vec::with_capacity(len + 1);
        out.extend_from_slice(std::slice::from_raw_parts(ptr, len));
        out.push(0);
        Some(out)
    }

    fn propvariant_empty() -> PROPVARIANT {
        PROPVARIANT {
            vt: VT_EMPTY,
            w_reserved1: 0,
            w_reserved2: 0,
            w_reserved3: 0,
            data: [0, 0],
        }
    }

    unsafe fn propvariant_lpwstr(wide: &[u16]) -> Option<PROPVARIANT> {
        let bytes = wide.len().checked_mul(std::mem::size_of::<u16>())?;
        let mem = CoTaskMemAlloc(bytes) as *mut u16;
        if mem.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), mem, wide.len());
        Some(PROPVARIANT {
            vt: VT_LPWSTR,
            w_reserved1: 0,
            w_reserved2: 0,
            w_reserved3: 0,
            data: [mem as usize, 0],
        })
    }

    struct ComGuard {
        inited: bool,
    }

    impl ComGuard {
        unsafe fn new() -> Self {
            let hr = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
            Self {
                inited: hr == 0 || hr == 1,
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.inited {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    unsafe fn load_icon_pair(wicon: &[u16]) -> Result<(isize, isize), String> {
        let cx_sm = GetSystemMetrics(SM_CXSMICON).max(16);
        let cy_sm = GetSystemMetrics(SM_CYSMICON).max(16);
        let cx_lg = GetSystemMetrics(SM_CXICON).max(32);
        let cy_lg = GetSystemMetrics(SM_CYICON).max(32);
        let h_sm = LoadImageW(
            std::ptr::null_mut(),
            wicon.as_ptr(),
            IMAGE_ICON,
            cx_sm,
            cy_sm,
            LR_LOADFROMFILE,
        );
        let h_lg = LoadImageW(
            std::ptr::null_mut(),
            wicon.as_ptr(),
            IMAGE_ICON,
            cx_lg,
            cy_lg,
            LR_LOADFROMFILE,
        );
        if h_sm.is_null() && h_lg.is_null() {
            return Err("LoadImageW không load được file icon (.ico)".to_string());
        }
        Ok((h_sm as isize, h_lg as isize))
    }

    unsafe fn destroy_icon_pair(pair: (isize, isize)) {
        if pair.0 != 0 {
            let _ = DestroyIcon(pair.0 as *mut c_void);
        }
        if pair.1 != 0 {
            let _ = DestroyIcon(pair.1 as *mut c_void);
        }
    }

    unsafe fn set_window_app_id(
        hwnd: HWND,
        new_id: Option<&[u16]>,
        capture_orig: bool,
    ) -> Option<Option<Vec<u16>>> {
        let mut raw_store: *mut c_void = std::ptr::null_mut();
        let mut orig: Option<Option<Vec<u16>>> = None;

        if SHGetPropertyStoreForWindow(hwnd, &IID_IPROPERTY_STORE, &mut raw_store) >= 0
            && !raw_store.is_null()
        {
            let store = raw_store as *mut IPropertyStore;
            if capture_orig {
                let mut cur = propvariant_empty();
                if ((*(*store).vtbl).get_value)(store, &PKEY_APP_USER_MODEL_ID, &mut cur) >= 0 {
                    let saved = if cur.vt == VT_LPWSTR && cur.data[0] != 0 {
                        wide_ptr_to_vec(cur.data[0] as *const u16)
                    } else {
                        None
                    };
                    let _ = PropVariantClear(&mut cur);
                    orig = Some(saved);
                }
            }
            let pv = match new_id {
                Some(w) => propvariant_lpwstr(w).unwrap_or_else(propvariant_empty),
                None => propvariant_empty(),
            };
            if ((*(*store).vtbl).set_value)(store, &PKEY_APP_USER_MODEL_ID, &pv) >= 0 {
                let _ = ((*(*store).vtbl).commit)(store);
            }
            if pv.vt == VT_LPWSTR && pv.data[0] != 0 {
                CoTaskMemFree(pv.data[0] as *mut c_void);
            }
            let _ = ((*(*store).vtbl).release)(store);
        }

        orig
    }

    pub fn apply_window_chrome(
        pid: u32,
        opts: &WindowChromeOptions,
        wait_ms: u64,
    ) -> Result<usize, String> {
        if opts.is_empty() {
            return Ok(0);
        }
        let icon_wide = match opts.icon_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(path) => {
                if !std::path::Path::new(path).is_file() {
                    return Err(format!("Không tìm thấy file icon: {path}"));
                }
                Some(to_wide_null(path))
            }
            None => None,
        };
        // Pre-validate and load the first icon pair BEFORE touching any HWND so corrupt `.ico`
        // files fail atomically without leaving windows half-modified.
        let mut prefetched_icon = match icon_wide {
            Some(ref w) => Some(unsafe { load_icon_pair(w)? }),
            None => None,
        };
        let app_id_wide = opts
            .app_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(to_wide_null);
        let title_wide = opts.title.as_deref().map(to_wide_null);

        let deadline = std::time::Instant::now() + Duration::from_millis(wait_ms);
        let mut ctx = EnumCtx {
            pid,
            matches: Vec::new(),
        };
        loop {
            ctx.matches.clear();
            unsafe {
                let _ = EnumWindows(enum_cb, (&mut ctx as *mut EnumCtx) as LPARAM);
            }
            if !ctx.matches.is_empty() || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        if ctx.matches.is_empty() {
            if let Some(pair) = prefetched_icon.take() {
                unsafe { destroy_icon_pair(pair); }
            }
            return Ok(0);
        }

        let _com = if app_id_wide.is_some() {
            Some(unsafe { ComGuard::new() })
        } else {
            None
        };

        let mut updated = 0usize;
        let mut guard = match saved_chrome().lock() {
            Ok(g) => g,
            Err(_) => {
                if let Some(pair) = prefetched_icon.take() {
                    unsafe { destroy_icon_pair(pair); }
                }
                return Err("Mutex SAVED_CHROME bị poison".to_string());
            }
        };

        for hwnd in ctx.matches {
            unsafe {
                if IsWindow(hwnd) == 0 {
                    continue;
                }
                let key = hwnd as isize;
                let entry = guard.entry(key).or_insert(SavedWindowChrome {
                    pid,
                    orig_style: None,
                    orig_title: None,
                    orig_icon_small: None,
                    orig_icon_big: None,
                    owned_icon_small: 0,
                    owned_icon_big: 0,
                    app_id_saved: false,
                    orig_app_id: None,
                });

                if opts.frameless && !is_cloaked_hwnd(hwnd) {
                    let cur = get_style(hwnd);
                    if entry.orig_style.is_none() {
                        entry.orig_style = Some(cur);
                    }
                    let next = compute_frameless_style(cur);
                    if next != cur {
                        set_style(hwnd, next);
                        let _ = SetWindowPos(
                            hwnd,
                            std::ptr::null_mut(),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                        );
                    }
                }

                if let Some(ref wtitle) = title_wide {
                    if entry.orig_title.is_none() {
                        entry.orig_title = Some(read_window_title(hwnd));
                    }
                    let _ = SetWindowTextW(hwnd, wtitle.as_ptr());
                }

                if let Some(ref wicon) = icon_wide {
                    let pair = match prefetched_icon.take() {
                        Some(p) => p,
                        None => load_icon_pair(wicon)?,
                    };
                    let (h_sm, h_lg) = pair;
                    if entry.orig_icon_small.is_none() && h_sm != 0 {
                        entry.orig_icon_small =
                            Some(send_msg_timeout(hwnd, WM_GETICON, ICON_SMALL, 0).unwrap_or(0) as isize);
                    }
                    if entry.orig_icon_big.is_none() && h_lg != 0 {
                        entry.orig_icon_big =
                            Some(send_msg_timeout(hwnd, WM_GETICON, ICON_BIG, 0).unwrap_or(0) as isize);
                    }
                    entry.destroy_owned_icons();
                    if h_sm != 0 {
                        let _ = send_msg_timeout(hwnd, WM_SETICON, ICON_SMALL, h_sm);
                        entry.owned_icon_small = h_sm;
                    }
                    if h_lg != 0 {
                        let _ = send_msg_timeout(hwnd, WM_SETICON, ICON_BIG, h_lg);
                        entry.owned_icon_big = h_lg;
                    }
                }

                if let Some(ref wapp) = app_id_wide {
                    let captured =
                        set_window_app_id(hwnd, Some(wapp.as_slice()), !entry.app_id_saved);
                    if !entry.app_id_saved {
                        if let Some(orig) = captured {
                            entry.app_id_saved = true;
                            entry.orig_app_id = orig;
                        }
                    }
                }

                updated += 1;
            }
        }

        if let Some(pair) = prefetched_icon.take() {
            unsafe { destroy_icon_pair(pair); }
        }

        Ok(updated)
    }

    pub fn restore_window_chrome(pid: u32) -> usize {
        let entries: Vec<(isize, SavedWindowChrome)> = {
            let Ok(mut guard) = saved_chrome().lock() else {
                return 0;
            };
            let keys: Vec<isize> = guard
                .iter()
                .filter(|(_, v)| v.pid == pid)
                .map(|(k, _)| *k)
                .collect();
            keys.into_iter()
                .filter_map(|k| guard.remove(&k).map(|v| (k, v)))
                .collect()
        };

        let _com = if entries.iter().any(|(_, s)| s.app_id_saved) {
            Some(unsafe { ComGuard::new() })
        } else {
            None
        };

        let mut restored = 0usize;
        for (key, mut saved) in entries {
            let hwnd = key as HWND;
            unsafe {
                if IsWindow(hwnd) != 0 {
                    if let Some(style) = saved.orig_style {
                        set_style(hwnd, style);
                        let _ = SetWindowPos(
                            hwnd,
                            std::ptr::null_mut(),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                        );
                    }
                    if let Some(ref title) = saved.orig_title {
                        let _ = SetWindowTextW(hwnd, title.as_ptr());
                    }
                    if let Some(h_sm) = saved.orig_icon_small {
                        let _ = send_msg_timeout(hwnd, WM_SETICON, ICON_SMALL, h_sm);
                    }
                    if let Some(h_lg) = saved.orig_icon_big {
                        let _ = send_msg_timeout(hwnd, WM_SETICON, ICON_BIG, h_lg);
                    }
                    if saved.app_id_saved {
                        let _ = set_window_app_id(
                            hwnd,
                            saved.orig_app_id.as_deref(),
                            false,
                        );
                    }
                    restored += 1;
                }
            }
            saved.destroy_owned_icons();
        }
        restored
    }

    pub fn release_saved_chrome(pid: u32) {
        let Ok(mut guard) = saved_chrome().lock() else {
            return;
        };
        let keys: Vec<isize> = guard
            .iter()
            .filter(|(_, v)| v.pid == pid)
            .map(|(k, _)| *k)
            .collect();
        for k in keys {
            if let Some(mut saved) = guard.remove(&k) {
                saved.destroy_owned_icons();
            }
        }
    }
}

enum ManagedChild {
    Std(Child),
    #[cfg(target_os = "windows")]
    Win32 { handle: isize, pid: u32 },
}

impl ManagedChild {
    fn id(&self) -> u32 {
        match self {
            Self::Std(c) => c.id(),
            #[cfg(target_os = "windows")]
            Self::Win32 { pid, .. } => *pid,
        }
    }

    fn is_alive(&mut self) -> bool {
        match self {
            Self::Std(c) => matches!(c.try_wait(), Ok(None)),
            #[cfg(target_os = "windows")]
            Self::Win32 { handle, .. } => win32_cloak::is_handle_alive(*handle as *mut std::ffi::c_void),
        }
    }

    fn kill(&mut self) {
        match self {
            Self::Std(c) => {
                let _ = c.kill();
                let _ = c.wait();
            }
            #[cfg(target_os = "windows")]
            Self::Win32 { handle, .. } => {
                win32_cloak::kill_handle(*handle as *mut std::ffi::c_void);
            }
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ManagedChild {
    fn drop(&mut self) {
        if let Self::Win32 { handle, .. } = self {
            win32_cloak::close_handle(*handle as *mut std::ffi::c_void);
            *handle = 0;
        }
    }
}

pub struct BrowserProcess {
    child: ManagedChild,
    pub port: u16,
    pub ws_url: String,
    // Held for RAII: the temp profile is removed when the process struct drops unless detached
    _temp_dir: Option<TempDir>,
    pub user_data_dir: PathBuf,
    detached: Arc<AtomicBool>,
    /// True when we injected `--user-agent=` at launch for headless ServiceWorker parity.
    pub auto_ua_applied: bool,
    /// Optional background Win32 window cloak watcher (stopped cleanly on drop/kill).
    #[cfg(target_os = "windows")]
    cloak_watcher: Option<win32_cloak::CloakWatcher>,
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
    pub fn read_devtools_active_port(data_dir: &std::path::Path) -> Option<(u16, String)> {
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

    /// Probes whether an existing Chromium instance on `data_dir` is actively serving CDP.
    pub async fn probe_existing_cdp(data_dir: &std::path::Path) -> Option<(u16, String)> {
        let (port, _) = Self::read_devtools_active_port(data_dir)?;
        let live_ws = fetch_browser_ws_url(port).await?;
        Some((port, live_ws))
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn launch(
        headless: bool,
        user_data_dir: Option<String>,
        browser_path: Option<String>,
        extra_args: Option<Vec<String>>,
        detached: Arc<AtomicBool>,
        start_url: Option<String>,
        hide_window: bool,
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

        let disable_features = if cfg!(target_os = "windows") && hide_window && !headless {
            // Keep Chromium's compositor & rAF active when the headful Win32 window is cloaked
            "--disable-features=IsolateOrigins,site-per-process,TLSTrustAnchorIDs,CalculateNativeWinOcclusion"
        } else {
            "--disable-features=IsolateOrigins,site-per-process,TLSTrustAnchorIDs"
        };

        let mut args = vec![
            format!("--user-data-dir={}", data_dir.display()),
            "--no-first-run".to_string(),
            "--no-default-browser-check".to_string(),
            "--test-type".to_string(),
            "--disable-infobars".to_string(),
            "--silent-debugger-extension-api".to_string(),
            "--disable-blink-features=AutomationControlled".to_string(),
            disable_features.to_string(),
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

        #[cfg(target_os = "windows")]
        let mut reposition_offscreen = false;
        #[cfg(target_os = "windows")]
        if hide_window && !headless {
            let has_win_pos = extra_args
                .as_ref()
                .map(|list| list.iter().any(|a| a.starts_with("--window-position=")))
                .unwrap_or(false);
            if !has_win_pos {
                // Launch off-screen so there is 0ms flash on monitor; win32_cloak sets alpha=0 first,
                // then snaps the transparent window back to (10, 10) for authentic `screenX`/`screenY`.
                args.push("--window-position=-32000,-32000".to_string());
                reposition_offscreen = true;
            }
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

        #[cfg(target_os = "windows")]
        let initial_fg = if hide_window && !headless {
            win32_cloak::capture_foreground_hwnd()
        } else {
            0
        };

        // On Windows, spawn background (`headless` or `hide_window`) Chrome with `STARTF_FORCEOFFFEEDBACK`
        // so Windows never turns the user's cursor into the spinning "app starting" busy ring.
        let mut child: ManagedChild = {
            #[cfg(target_os = "windows")]
            {
                if headless || hide_window {
                    match win32_cloak::spawn_no_feedback(&binary, &args) {
                        Ok((handle, pid)) => ManagedChild::Win32 {
                            handle: handle as isize,
                            pid,
                        },
                        Err(_) => ManagedChild::Std(
                            Command::new(&binary)
                                .args(&args)
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .spawn()
                                .map_err(|e| {
                                    DriverError::Launch(format!(
                                        "Lỗi khi khởi chạy process trình duyệt: {}",
                                        e
                                    ))
                                })?,
                        ),
                    }
                } else {
                    ManagedChild::Std(
                        Command::new(&binary)
                            .args(&args)
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()
                            .map_err(|e| {
                                DriverError::Launch(format!(
                                    "Lỗi khi khởi chạy process trình duyệt: {}",
                                    e
                                ))
                            })?,
                    )
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                ManagedChild::Std(
                    Command::new(&binary)
                        .args(&args)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .map_err(|e| {
                            DriverError::Launch(format!(
                                "Lỗi khi khởi chạy process trình duyệt: {}",
                                e
                            ))
                        })?,
                )
            }
        };

        #[cfg(target_os = "windows")]
        let cloak_watcher = if hide_window && !headless {
            Some(win32_cloak::CloakWatcher::spawn(
                child.id(),
                reposition_offscreen,
                initial_fg,
            ))
        } else {
            None
        };
        #[cfg(not(target_os = "windows"))]
        {
            let _ = hide_window;
        }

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
            if !child.is_alive() {
                #[cfg(target_os = "windows")]
                if let Some(w) = cloak_watcher {
                    w.stop();
                }
                return Err(DriverError::Launch(
                    "Trình duyệt thoát sớm trước khi mở cổng CDP".to_string(),
                ));
            }
        }

        if browser_ws_url.is_empty() || bound_port == 0 {
            #[cfg(target_os = "windows")]
            if let Some(w) = cloak_watcher {
                w.stop();
            }
            child.kill();
            return Err(DriverError::Timeout(
                "Timeout khi kết nối remote debugging port của Chrome".to_string(),
            ));
        }

        // Wait briefly (up to 400ms) for the initial window to be cloaked & snapped to (10, 10)
        // so the very first JS probe sees authentic `screenX`/`screenY`.
        #[cfg(target_os = "windows")]
        if let Some(ref w) = cloak_watcher {
            let wait_end = tokio::time::Instant::now() + Duration::from_millis(400);
            while !w.is_ready() && tokio::time::Instant::now() < wait_end {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }

        Ok(Self {
            child,
            port: bound_port,
            ws_url: browser_ws_url,
            _temp_dir: temp_dir,
            user_data_dir: data_dir,
            detached,
            auto_ua_applied,
            #[cfg(target_os = "windows")]
            cloak_watcher,
        })
    }

    /// Checks whether the Chromium child process is still running.
    pub fn is_alive(&mut self) -> bool {
        self.child.is_alive()
    }

    /// Non-blocking async graceful shutdown so stopping many browsers in parallel never starves Tokio workers.
    pub async fn wait_graceful_or_kill_async(mut self, max_wait: Duration) {
        let deadline = tokio::time::Instant::now() + max_wait;
        while tokio::time::Instant::now() < deadline {
            if !self.child.is_alive() {
                let _ = tokio::task::spawn_blocking(move || drop(self)).await;
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let _ = tokio::task::spawn_blocking(move || {
            self.kill();
            drop(self);
        })
        .await;
    }

    /// Kill and reap so Chrome releases the profile directory before it is deleted.
    pub fn kill(&mut self) {
        #[cfg(target_os = "windows")]
        if let Some(ref w) = self.cloak_watcher {
            w.stop();
        }
        self.child.kill();
    }
}

impl Drop for BrowserProcess {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        if let Some(ref w) = self.cloak_watcher {
            w.stop();
        }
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

    #[test]
    fn profile_lock_shared_lease_tracks_last_holder() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = tmp.path();

        let _init = profile_lock::acquire_init_lock(dir).expect("init lock");
        let mut lease1 = profile_lock::SharedProfileLease::acquire(dir).expect("lease1");
        let mut lease2 = profile_lock::SharedProfileLease::acquire(dir).expect("lease2");
        drop(_init);

        // Dropping lease1 while lease2 is still held must report NOT last
        assert!(!lease1.release_and_check_is_last());
        // Dropping lease2 when no other holder remains must report IS last
        assert!(lease2.release_and_check_is_last());
    }

    #[test]
    fn window_chrome_options_is_empty_and_frameless_style_math() {
        let empty = WindowChromeOptions::default();
        assert!(empty.is_empty());

        let blank_fields = WindowChromeOptions {
            frameless: false,
            icon_path: Some("   ".to_string()),
            app_id: Some("".to_string()),
            title: None,
        };
        assert!(blank_fields.is_empty());

        assert!(!WindowChromeOptions {
            frameless: true,
            ..Default::default()
        }
        .is_empty());
        assert!(!WindowChromeOptions {
            title: Some("".to_string()),
            ..Default::default()
        }
        .is_empty());
        assert!(!WindowChromeOptions {
            app_id: Some("com.example.app".to_string()),
            ..Default::default()
        }
        .is_empty());

        // Typical Chrome WS_OVERLAPPEDWINDOW = WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX
        let ws_sysmenu: isize = 0x0008_0000;
        let ws_minimizebox: isize = 0x0002_0000;
        let ws_maximizebox: isize = 0x0001_0000;
        let overlapped = WIN_WS_CAPTION | WIN_WS_THICKFRAME | ws_sysmenu | ws_minimizebox | ws_maximizebox;
        let stripped = compute_frameless_style(overlapped);
        assert_eq!(stripped & WIN_WS_CAPTION, 0);
        assert_eq!(stripped & WIN_WS_THICKFRAME, 0);
        assert_eq!(stripped & ws_sysmenu, ws_sysmenu);
        assert_eq!(stripped & ws_minimizebox, ws_minimizebox);
        assert_eq!(stripped & ws_maximizebox, ws_maximizebox);
        // Idempotent
        assert_eq!(compute_frameless_style(stripped), stripped);
    }

    #[test]
    fn apply_window_chrome_rejects_missing_icon_safely() {
        let opts = WindowChromeOptions {
            icon_path: Some("__definitely_missing_icon_best_driver__.ico".to_string()),
            ..Default::default()
        };
        let err = apply_window_chrome(0, &opts, 0).expect_err("missing icon must return Err");
        assert!(err.contains("icon"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn apply_window_chrome_rejects_corrupt_icon_before_mutating_windows() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let bad_ico = tmp.path().join("corrupt.ico");
        std::fs::write(&bad_ico, b"not a valid ico payload").expect("write");
        let opts = WindowChromeOptions {
            frameless: true,
            icon_path: Some(bad_ico.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let err = apply_window_chrome(0, &opts, 0).expect_err("corrupt icon must fail upfront");
        assert!(err.contains("LoadImageW"));
    }

    #[test]
    fn restore_window_chrome_unknown_pid_is_noop() {
        assert_eq!(restore_window_chrome(u32::MAX), 0);
        release_saved_chrome(u32::MAX);
    }

    #[test]
    fn build_android_ua_override_matches_chrome_version_and_grease() {
        let ov = build_android_ua_override(
            Some("Chrome/143.0.7499.169"),
            "Pixel 8",
            "14",
            Some("en-US,en;q=0.9,vi;q=0.8"),
        );
        let ua = ov["userAgent"].as_str().expect("userAgent");
        assert!(ua.contains("Linux; Android 10; K"));
        assert!(ua.contains("Chrome/143.0.0.0 Mobile Safari/537.36"));
        assert_eq!(ov["platform"].as_str(), Some("Linux armv81"));
        assert_eq!(ov["acceptLanguage"].as_str(), Some("en-US,en,vi"));

        let meta = &ov["userAgentMetadata"];
        assert_eq!(meta["mobile"].as_bool(), Some(true));
        assert_eq!(meta["platform"].as_str(), Some("Android"));
        assert_eq!(meta["platformVersion"].as_str(), Some("14.0.0"));
        assert_eq!(meta["model"].as_str(), Some("Pixel 8"));
        assert_eq!(meta["fullVersion"].as_str(), Some("143.0.7499.169"));
        assert_eq!(meta["architecture"].as_str(), Some(""));
        assert_eq!(meta["bitness"].as_str(), Some(""));
        assert_eq!(meta["brands"].as_array().map(|a| a.len()), Some(3));
        assert_eq!(meta["fullVersionList"].as_array().map(|a| a.len()), Some(3));
    }

    #[test]
    fn build_ios_ua_override_formats_iphone_safari_and_platform() {
        let ov = build_ios_ua_override("18.3", Some("en-US,en;q=0.9"));
        let ua = ov["userAgent"].as_str().expect("userAgent");
        assert!(ua.contains("iPhone; CPU iPhone OS 18_3 like Mac OS X"));
        assert!(ua.contains("Version/18.3 Mobile/15E148 Safari/604.1"));
        assert_eq!(ov["platform"].as_str(), Some("iPhone"));
        assert_eq!(ov["acceptLanguage"].as_str(), Some("en-US,en"));
        assert!(ov.get("userAgentMetadata").is_none());
    }
}
