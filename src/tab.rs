// src/tab.rs — Rust 2021: per-tab CDP controller over a flattened CdpSession
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use base64::prelude::*;
use serde_json::{json, Map, Value};
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinHandle;

use crate::adblock::{
    build_css_injector_js, build_pre_doc_cosmetic_js, extract_host, AdblockAction, AdblockConfig,
    CosmeticPlan, COLLECT_CLASSES_IDS_JS,
};
use crate::browser::derive_tls_preset;
use crate::cdp::{CdpSession, SessionEventRx};
use crate::error::{DriverError, DriverResult};
use crate::input::{
    bezier_trajectory, char_key_spec, jitter, natural_mouse_origin, parse_key_chord,
    swipe_trajectory,
};
use crate::locator::{
    child_sel_all_fn, child_sel_fn, find_pierced_backend_node_ids,
    find_pierced_text_backend_node_ids, js_str, sel_all_expr, sel_expr, sel_text_expr,
    NODE_META_FN,
};

pub const EVASION_JS: &str = include_str!("evasion.js");
pub const EVASION_NOISE_JS: &str = include_str!("evasion_noise.js");

pub struct Tab {
    pub target_id: String,
    pub cdp: Arc<CdpSession>,
    rt: tokio::runtime::Handle,
    proxy: Option<String>,
    browser_context_id: Option<String>,
    frame_chain: Vec<String>,
    top_cdp: Option<Arc<CdpSession>>,
    oopif_ancestors: Vec<(Arc<CdpSession>, String)>,
    detach_on_drop: bool,
    mouse: StdMutex<Option<(f64, f64)>>,
    last_remote_ip: StdMutex<Option<String>>,
    dialog_task: StdMutex<Option<JoinHandle<()>>>,
    auth_task: StdMutex<Option<JoinHandle<()>>>,
    proxy_auth_creds: StdMutex<Option<(String, String)>>,
    adblock_config: StdMutex<Option<AdblockConfig>>,
    cosmetic_script_id: Arc<AsyncMutex<Option<String>>>,
    prepared_cosmetic_host: Arc<StdMutex<Option<String>>>,
    last_cosmetic_meta: Arc<StdMutex<(bool, HashSet<String>)>>,
    needs_dom_domain_css: Arc<AtomicBool>,
    last_doc_url: Arc<StdMutex<String>>,
    fetch_suspended_for_route: StdMutex<bool>,
    overlay_enabled: Arc<AtomicBool>,
    overlay_gen: Arc<std::sync::atomic::AtomicU64>,
    ios_script_id: Arc<AsyncMutex<Option<String>>>,
}

impl Drop for Tab {
    fn drop(&mut self) {
        for slot in [&self.dialog_task, &self.auth_task] {
            if let Ok(mut g) = slot.lock() {
                if let Some(h) = g.take() {
                    h.abort();
                }
            }
        }
        if self.detach_on_drop {
            let cdp = Arc::clone(&self.cdp);
            let sid = self.cdp.session_id.clone();
            self.rt.spawn(async move {
                let _ = cdp
                    .call_browser("Target.detachFromTarget", json!({ "sessionId": sid }))
                    .await;
            });
        }
    }
}

impl Tab {
    pub async fn new(
        target_id: String,
        cdp: Arc<CdpSession>,
        proxy: Option<String>,
        browser_context_id: Option<String>,
    ) -> DriverResult<Self> {
        // Intentionally omit `Runtime.enable` so V8 never fires console serialization hooks
        // probed by anti-bot scripts (`console.debug(err)` / `Error.stack` getter traps).
        cdp.call("Page.enable", json!({})).await?;
        cdp.call("DOM.enable", json!({})).await?;
        cdp.call("Network.enable", json!({})).await?;

        Ok(Self {
            target_id,
            cdp,
            rt: tokio::runtime::Handle::current(),
            proxy,
            browser_context_id,
            frame_chain: Vec::new(),
            top_cdp: None,
            oopif_ancestors: Vec::new(),
            detach_on_drop: false,
            mouse: StdMutex::new(None),
            last_remote_ip: StdMutex::new(None),
            dialog_task: StdMutex::new(None),
            auth_task: StdMutex::new(None),
            proxy_auth_creds: StdMutex::new(None),
            adblock_config: StdMutex::new(None),
            cosmetic_script_id: Arc::new(AsyncMutex::new(None)),
            ios_script_id: Arc::new(AsyncMutex::new(None)),
            prepared_cosmetic_host: Arc::new(StdMutex::new(None)),
            last_cosmetic_meta: Arc::new(StdMutex::new((false, HashSet::new()))),
            needs_dom_domain_css: Arc::new(AtomicBool::new(false)),
            last_doc_url: Arc::new(StdMutex::new(String::new())),
            fetch_suspended_for_route: StdMutex::new(false),
            overlay_enabled: Arc::new(AtomicBool::new(false)),
            overlay_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        })
    }

    pub fn session_id(&self) -> &str {
        &self.cdp.session_id
    }

    pub fn frame_id(&self) -> Option<&str> {
        self.frame_chain.last().map(String::as_str)
    }

    pub fn proxy(&self) -> Option<&str> {
        self.proxy.as_deref()
    }

    pub fn context_id(&self) -> Option<&str> {
        self.browser_context_id.as_deref()
    }

    // ───────────────────────────── Navigation ─────────────────────────────

    fn record_remote_ip(&self, method: &str, params: &Value) {
        if method == "Network.responseReceived"
            && params.get("type").and_then(|v| v.as_str()) == Some("Document")
        {
            if let Some(ip) = params.pointer("/response/remoteIPAddress").and_then(|v| v.as_str()) {
                if !ip.is_empty() {
                    if let Ok(mut g) = self.last_remote_ip.lock() {
                        *g = Some(ip.to_string());
                    }
                }
            }
        }
    }

    pub async fn get(&self, url: &str, timeout_ms: Option<u64>, wait_until: &str) -> DriverResult<()> {
        let t_ms = timeout_ms.unwrap_or(30000);
        if let Ok(mut g) = self.last_remote_ip.lock() {
            *g = None;
        }
        // Pre-register per-host cosmetic CSS + scriptlets BEFORE Page.navigate so they execute
        // ahead of the page's very first inline <script> without blocking Fetch.requestPaused.
        self.prepare_cosmetic_for_navigation(url).await;
        // Subscribe before navigating so fast load events are never missed
        let mut rx = self.cdp.subscribe();
        let res = self.cdp.call("Page.navigate", json!({ "url": url })).await?;
        if let Some(err) = res.get("errorText").and_then(|v| v.as_str()) {
            if !err.is_empty() {
                return Err(DriverError::Connection(format!(
                    "Điều hướng thất bại '{}': {}",
                    url, err
                )));
            }
        }
        // Same-document navigation (hash change) fires no load event
        let Some(loader_id) = res
            .get("loaderId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        else {
            return Ok(());
        };
        self.wait_events_for_loader(&mut rx, Some(loader_id), wait_until, t_ms)
            .await
    }

    async fn wait_events(&self, rx: &mut SessionEventRx, wait_until: &str, t_ms: u64) -> DriverResult<()> {
        self.wait_events_for_loader(rx, None, wait_until, t_ms).await
    }

    async fn wait_events_for_loader(
        &self,
        rx: &mut SessionEventRx,
        expected_loader: Option<&str>,
        wait_until: &str,
        t_ms: u64,
    ) -> DriverResult<()> {
        // Gate on `Page.frameNavigated` matching `expected_loader` so a stale `Page.loadEventFired`
        // from the previous document (e.g. `chrome://new-tab-page/` finishing right after launch)
        // never prematurely resolves `Tab::get()`.
        let mut committed = expected_loader.is_none();
        let check_commit = |m: &str, p: &Value, committed: &mut bool| {
            if !*committed && m == "Page.frameNavigated" {
                let is_main = p.pointer("/frame/parentId").is_none();
                let lid = p.pointer("/frame/loaderId").and_then(|v| v.as_str());
                if lid == expected_loader || (is_main && expected_loader.is_none()) {
                    *committed = true;
                }
            }
        };
        match wait_until {
            "none" | "commit" => Ok(()),
            "domcontentloaded" => {
                let _ = CdpSession::wait_until(rx, t_ms, |m, p| {
                    self.record_remote_ip(m, p);
                    check_commit(m, p, &mut committed);
                    committed && m == "Page.domContentEventFired"
                })
                .await;
                Ok(())
            }
            "networkidle" => {
                let start = Instant::now();
                let _ = CdpSession::wait_until(rx, t_ms, |m, p| {
                    self.record_remote_ip(m, p);
                    check_commit(m, p, &mut committed);
                    committed && m == "Page.loadEventFired"
                })
                .await;
                let left = t_ms.saturating_sub(start.elapsed().as_millis() as u64);
                self.wait_network_idle_rx(rx, 500, left).await
            }
            _ => {
                let _ = CdpSession::wait_until(rx, t_ms, |m, p| {
                    self.record_remote_ip(m, p);
                    check_commit(m, p, &mut committed);
                    committed && m == "Page.loadEventFired"
                })
                .await;
                Ok(())
            }
        }
    }

    /// Resolves once no Network.* event has arrived for `idle_ms`.
    async fn wait_network_idle_rx(
        &self,
        rx: &mut SessionEventRx,
        idle_ms: u64,
        timeout_ms: u64,
    ) -> DriverResult<()> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            let window = Duration::from_millis(idle_ms).min(deadline - now);
            match tokio::time::timeout(window, rx.recv()).await {
                Err(_) => return Ok(()),
                Ok(Ok((m, p))) if m.starts_with("Network.") => {
                    self.record_remote_ip(&m, &p);
                    continue;
                }
                Ok(Ok(_)) => continue,
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(_)) => return Err(DriverError::Connection("Kênh sự kiện CDP đã đóng".to_string())),
            }
        }
    }

    pub async fn wait_for_load(&self, state: &str, timeout_ms: u64) -> DriverResult<()> {
        let mut rx = self.cdp.subscribe();
        let ready = self.evaluate_string("document.readyState").await.unwrap_or_default();
        match state {
            "networkidle" => self.wait_network_idle_rx(&mut rx, 500, timeout_ms).await,
            "domcontentloaded" if ready != "loading" => Ok(()),
            "load" if ready == "complete" => Ok(()),
            other => self.wait_events(&mut rx, other, timeout_ms).await,
        }
    }

    pub async fn reload(&self, ignore_cache: bool, timeout_ms: u64) -> DriverResult<()> {
        let mut rx = self.cdp.subscribe();
        self.cdp.call("Page.reload", json!({ "ignoreCache": ignore_cache })).await?;
        self.wait_events(&mut rx, "load", timeout_ms).await
    }

    async fn history_step(&self, delta: i64, timeout_ms: u64) -> DriverResult<bool> {
        let hist = self.cdp.call("Page.getNavigationHistory", json!({})).await?;
        let idx = hist.get("currentIndex").and_then(|v| v.as_i64()).unwrap_or(0) + delta;
        let entries = hist.get("entries").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        if idx < 0 || idx as usize >= entries.len() {
            return Ok(false);
        }
        let entry_id = entries[idx as usize].get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let mut rx = self.cdp.subscribe();
        self.cdp.call("Page.navigateToHistoryEntry", json!({ "entryId": entry_id })).await?;
        // Same-document SPA `pushState`/`#hash` fires `Page.navigatedWithinDocument` and BFCache
        // restores fire `Page.frameNavigated(type="BackForwardCacheRestore")`, never `Page.loadEventFired`.
        let _ = CdpSession::wait_until(&mut rx, timeout_ms, |m, p| {
            self.record_remote_ip(m, p);
            m == "Page.loadEventFired"
                || m == "Page.navigatedWithinDocument"
                || (m == "Page.frameNavigated"
                    && p.get("type").and_then(|v| v.as_str()) == Some("BackForwardCacheRestore"))
        })
        .await;
        Ok(true)
    }

    pub async fn back(&self, timeout_ms: u64) -> DriverResult<bool> {
        self.history_step(-1, timeout_ms).await
    }

    pub async fn forward(&self, timeout_ms: u64) -> DriverResult<bool> {
        self.history_step(1, timeout_ms).await
    }

    pub async fn bring_to_front(&self) -> DriverResult<()> {
        self.cdp.call("Page.bringToFront", json!({})).await.map(|_| ())
    }

    pub async fn close(&self) -> DriverResult<()> {
        if !self.frame_chain.is_empty() || self.top_cdp.is_some() {
            return Err(DriverError::InvalidInput(
                "Không thể gọi close() trên handle iframe; hãy đóng tab chứa iframe".to_string(),
            ));
        }
        for slot in [&self.dialog_task, &self.auth_task] {
            if let Ok(mut g) = slot.lock() {
                if let Some(h) = g.take() {
                    h.abort();
                }
            }
        }
        self.cdp
            .call_browser("Target.closeTarget", json!({ "targetId": self.target_id }))
            .await
            .map(|_| ())
    }

    // ───────────────────────────── JS / Reading ─────────────────────────────

    /// Resolves the active frame ID for isolated-world execution (iframe handle or top-level page).
    async fn resolve_isolated_frame_id(&self) -> DriverResult<String> {
        if let Some(fid) = self.frame_id() {
            return Ok(fid.to_string());
        }
        // In Chromium CDP, a page target's main frameId equals its targetId; verify via getFrameTree only if needed.
        if !self.target_id.is_empty() {
            return Ok(self.target_id.clone());
        }
        let tree = self.cdp.call("Page.getFrameTree", json!({})).await?;
        tree.pointer("/frameTree/frame/id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| DriverError::NotFound("Không lấy được main frameId cho isolated world".into()))
    }

    /// Evaluates JS in the top document or inside an isolated world (always isolated for in-process iframe handles).
    async fn eval_raw_in_world(
        &self,
        expression: &str,
        return_by_value: bool,
        isolated: bool,
        world_name: Option<&str>,
    ) -> DriverResult<Value> {
        let mut params = Map::new();
        params.insert("expression".into(), json!(expression));
        params.insert("returnByValue".into(), json!(return_by_value));
        params.insert("awaitPromise".into(), json!(true));
        params.insert("userGesture".into(), json!(true));

        let use_isolated = isolated || world_name.is_some() || self.frame_id().is_some();
        if use_isolated {
            let wname = world_name.unwrap_or("");
            let fid = self.resolve_isolated_frame_id().await?;
            let world = match self
                .cdp
                .call(
                    "Page.createIsolatedWorld",
                    json!({
                        "frameId": fid,
                        "worldName": wname,
                        "grantUniveralAccess": true
                    }),
                )
                .await
            {
                Ok(w) => w,
                Err(_) if self.frame_id().is_none() => {
                    // Fallback: fetch live main frameId if targetId differed from main frameId
                    let tree = self.cdp.call("Page.getFrameTree", json!({})).await?;
                    let live_fid = tree
                        .pointer("/frameTree/frame/id")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| DriverError::NotFound("Không lấy được main frameId".into()))?;
                    self.cdp
                        .call(
                            "Page.createIsolatedWorld",
                            json!({
                                "frameId": live_fid,
                                "worldName": wname,
                                "grantUniveralAccess": true
                            }),
                        )
                        .await?
                }
                Err(e) => return Err(e),
            };
            let ctx_id = world
                .get("executionContextId")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| DriverError::NotFound(format!("Không tạo được executionContext cho frame '{}'", fid)))?;
            params.insert("contextId".into(), json!(ctx_id));
        }

        let res = self.cdp.call("Runtime.evaluate", Value::Object(params)).await?;
        if let Some(ex) = res.get("exceptionDetails") {
            let msg = ex
                .pointer("/exception/description")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| ex.to_string());
            return Err(DriverError::JsException(msg));
        }
        Ok(res)
    }

    async fn eval_raw(&self, expression: &str, return_by_value: bool) -> DriverResult<Value> {
        self.eval_raw_in_world(expression, return_by_value, false, None).await
    }

    pub async fn evaluate(&self, expression: &str) -> DriverResult<Value> {
        self.evaluate_in_world(expression, false, None).await
    }

    pub async fn evaluate_in_world(
        &self,
        expression: &str,
        isolated: bool,
        world_name: Option<&str>,
    ) -> DriverResult<Value> {
        let res = self.eval_raw_in_world(expression, true, isolated, world_name).await?;
        Ok(res.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }

    pub async fn evaluate_string(&self, expression: &str) -> DriverResult<String> {
        Ok(match self.evaluate(expression).await? {
            Value::String(s) => s,
            Value::Null => String::new(),
            other => other.to_string(),
        })
    }

    pub async fn content(&self) -> DriverResult<String> {
        self.evaluate_string("document.documentElement.outerHTML").await
    }

    pub async fn title(&self) -> DriverResult<String> {
        self.evaluate_string("document.title").await
    }

    pub async fn current_url(&self) -> DriverResult<String> {
        self.evaluate_string("window.location.href").await
    }

    pub async fn exists(&self, selector: &str) -> DriverResult<bool> {
        if self.evaluate(&format!("{} !== null", sel_expr(selector))).await? == Value::Bool(true) {
            return Ok(true);
        }
        Ok(!self.pierce_find_ids(selector).await.unwrap_or_default().is_empty())
    }

    pub async fn count(&self, selector: &str) -> DriverResult<i64> {
        let v = self.evaluate(&format!("{}.length", sel_all_expr(selector))).await?;
        let n = v.as_i64().unwrap_or(0);
        if n > 0 {
            return Ok(n);
        }
        Ok(self.pierce_find_ids(selector).await.unwrap_or_default().len() as i64)
    }

    pub async fn text(&self, selector: &str) -> DriverResult<Option<String>> {
        let v = self.evaluate(&format!(
            "(() => {{ const el = {}; return el ? (el.innerText ?? el.textContent ?? '').trim() : null; }})()",
            sel_expr(selector)
        )).await?;
        if let Some(s) = v.as_str() {
            return Ok(Some(s.to_string()));
        }
        if let Some(&nid) = self.pierce_find_ids(selector).await.unwrap_or_default().first() {
            let txt = self.call_on_node(
                nid,
                "function() { return (this.innerText ?? this.textContent ?? '').trim(); }",
                vec![],
            ).await?;
            return Ok(txt.as_str().map(str::to_string));
        }
        Ok(None)
    }

    pub async fn text_all(&self, selector: &str) -> DriverResult<Vec<String>> {
        let v = self.evaluate(&format!(
            "{}.map(e => (e.innerText ?? e.textContent ?? '').trim())",
            sel_all_expr(selector)
        )).await?;
        let list: Vec<String> = v
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        if !list.is_empty() {
            return Ok(list);
        }
        let ids = self.pierce_find_ids(selector).await.unwrap_or_default();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let futs: Vec<_> = ids
            .into_iter()
            .map(|nid| {
                self.call_on_node(
                    nid,
                    "function() { return (this.innerText ?? this.textContent ?? '').trim(); }",
                    vec![],
                )
            })
            .collect();
        Ok(futures_util::future::join_all(futs)
            .await
            .into_iter()
            .flatten()
            .filter_map(|val| val.as_str().map(str::to_string))
            .collect())
    }

    pub async fn attr(&self, selector: &str, name: &str) -> DriverResult<Option<String>> {
        let v = self.evaluate(&format!(
            "(() => {{ const el = {}; return el ? el.getAttribute({}) : null; }})()",
            sel_expr(selector),
            js_str(name)
        )).await?;
        if let Some(s) = v.as_str() {
            return Ok(Some(s.to_string()));
        }
        if let Some(&nid) = self.pierce_find_ids(selector).await.unwrap_or_default().first() {
            return self.attr_node(nid, name).await;
        }
        Ok(None)
    }

    pub async fn attr_all(&self, selector: &str, name: &str) -> DriverResult<Vec<Option<String>>> {
        let v = self.evaluate(&format!(
            "{}.map(e => e.getAttribute({}))",
            sel_all_expr(selector),
            js_str(name)
        )).await?;
        let list: Vec<Option<String>> = v
            .as_array()
            .map(|a| a.iter().map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        if !list.is_empty() {
            return Ok(list);
        }
        let ids = self.pierce_find_ids(selector).await.unwrap_or_default();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let futs: Vec<_> = ids.into_iter().map(|nid| self.attr_node(nid, name)).collect();
        Ok(futures_util::future::join_all(futs)
            .await
            .into_iter()
            .flatten()
            .collect())
    }

    pub async fn value(&self, selector: &str) -> DriverResult<Option<String>> {
        let v = self.evaluate(&format!(
            "(() => {{ const el = {}; return el && 'value' in el ? String(el.value) : null; }})()",
            sel_expr(selector)
        )).await?;
        if let Some(s) = v.as_str() {
            return Ok(Some(s.to_string()));
        }
        if let Some(&nid) = self.pierce_find_ids(selector).await.unwrap_or_default().first() {
            let val = self.call_on_node(
                nid,
                "function() { return 'value' in this ? String(this.value) : null; }",
                vec![],
            ).await?;
            return Ok(val.as_str().map(str::to_string));
        }
        Ok(None)
    }

    pub async fn inner_html(&self, selector: &str) -> DriverResult<Option<String>> {
        let v = self.evaluate(&format!(
            "(() => {{ const el = {}; return el ? el.innerHTML : null; }})()",
            sel_expr(selector)
        )).await?;
        if let Some(s) = v.as_str() {
            return Ok(Some(s.to_string()));
        }
        if let Some(&nid) = self.pierce_find_ids(selector).await.unwrap_or_default().first() {
            return self.inner_html_node(nid).await;
        }
        Ok(None)
    }

    // ───────────────────────────── Waiting ─────────────────────────────

    /// Polls a JS expression until it is truthy; returns its value.
    pub async fn wait_for_function(&self, expression: &str, timeout_ms: u64, poll_ms: u64) -> DriverResult<Value> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let wrapped = format!(
            "(() => {{ try {{ return ({}); }} catch (e) {{ return null; }} }})()",
            expression
        );
        loop {
            if let Ok(v) = self.evaluate(&wrapped).await {
                let truthy = match &v {
                    Value::Null => false,
                    Value::Bool(b) => *b,
                    Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
                    Value::String(s) => !s.is_empty(),
                    _ => true,
                };
                if truthy {
                    return Ok(v);
                }
            }
            if Instant::now() >= deadline {
                return Err(DriverError::Timeout(format!(
                    "{}ms chờ điều kiện: {}",
                    timeout_ms, expression
                )));
            }
            tokio::time::sleep(Duration::from_millis(poll_ms)).await;
        }
    }

    pub async fn wait_for_selector(&self, selector: &str, timeout_ms: u64, visible: bool) -> DriverResult<()> {
        let expr = if visible {
            format!(
                "(() => {{ const el = {}; if (!el) return false; const s = getComputedStyle(el); \
                 return s.visibility !== 'hidden' && s.display !== 'none' && parseFloat(s.opacity) !== 0 && el.getClientRects().length > 0; }})()",
                sel_expr(selector)
            )
        } else {
            format!("{} !== null", sel_expr(selector))
        };
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            if self.evaluate(&expr).await.ok() == Some(Value::Bool(true)) {
                return Ok(());
            }
            if let Ok(ids) = self.pierce_find_ids(selector).await {
                if !ids.is_empty() {
                    if !visible {
                        return Ok(());
                    }
                    for nid in ids {
                        if self.is_visible_node(nid).await.unwrap_or(false) {
                            return Ok(());
                        }
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(DriverError::Timeout(format!(
                    "Chờ phần tử '{}' quá {}ms",
                    selector, timeout_ms
                )));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn wait_for_hidden(&self, selector: &str, timeout_ms: u64) -> DriverResult<()> {
        let expr = format!(
            "(() => {{ const el = {}; if (!el) return true; const s = getComputedStyle(el); \
             return s.visibility === 'hidden' || s.display === 'none' || parseFloat(s.opacity) === 0 || el.getClientRects().length === 0; }})()",
            sel_expr(selector)
        );
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            if self.evaluate(&expr).await.ok() == Some(Value::Bool(true)) {
                let mut pierced_visible = false;
                if let Ok(ids) = self.pierce_find_ids(selector).await {
                    for nid in ids {
                        if self.is_visible_node(nid).await.unwrap_or(false) {
                            pierced_visible = true;
                            break;
                        }
                    }
                }
                if !pierced_visible {
                    return Ok(());
                }
            }
            if Instant::now() >= deadline {
                return Err(DriverError::Timeout(format!(
                    "Chờ phần tử '{}' biến mất quá {}ms",
                    selector, timeout_ms
                )));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn wait_for_text(&self, text: &str, timeout_ms: u64) -> DriverResult<()> {
        let expr = format!(
            "(() => {{ \
                const needle = {}; \
                if (document.body && document.body.innerText && document.body.innerText.includes(needle)) return true; \
                const walk = (root) => {{ \
                    if (!root) return false; \
                    for (const el of root.querySelectorAll('*')) {{ \
                        const sr = el.shadowRoot; \
                        if (sr) {{ \
                            if ((sr.textContent || '').includes(needle)) return true; \
                            if (walk(sr)) return true; \
                        }} \
                    }} \
                    return false; \
                }}; \
                return walk(document); \
            }})()",
            js_str(text)
        );
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            if self.evaluate(&expr).await.ok() == Some(Value::Bool(true)) {
                return Ok(());
            }
            if let Ok(ids) = self.pierce_find_text_ids(text, false).await {
                if !ids.is_empty() {
                    return Ok(());
                }
            }
            if Instant::now() >= deadline {
                return Err(DriverError::Timeout(format!(
                    "Chờ văn bản '{}' quá {}ms",
                    text, timeout_ms
                )));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn wait_for_url(&self, contains: &str, timeout_ms: u64) -> DriverResult<String> {
        let expr = format!("location.href.includes({}) ? location.href : null", js_str(contains));
        self.wait_for_function(&expr, timeout_ms, 150)
            .await
            .map(|v| v.as_str().unwrap_or_default().to_string())
            .map_err(|_| DriverError::Timeout(format!("Chờ URL chứa '{}' quá {}ms", contains, timeout_ms)))
    }

    // ───────────────────────────── Mouse ─────────────────────────────

    fn jittered_center(pos: &Value) -> Option<(f64, f64)> {
        let x = pos.get("x").and_then(|v| v.as_f64())?;
        let y = pos.get("y").and_then(|v| v.as_f64())?;
        let w = pos.get("w").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let h = pos.get("h").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let ox = (jitter(0, 1000).as_millis() as f64 / 1000.0 - 0.5) * (w * 0.3).min(10.0);
        let oy = (jitter(0, 1000).as_millis() as f64 / 1000.0 - 0.5) * (h * 0.3).min(6.0);
        Some((x + ox, y + oy))
    }

    /// Accumulates top-level viewport offsets of ancestor `<iframe>` elements so mouse events land accurately inside nested frames.
    async fn frame_viewport_offset(&self) -> (f64, f64) {
        if self.frame_chain.is_empty() {
            return (0.0, 0.0);
        }
        let mut ox = 0.0;
        let mut oy = 0.0;
        for fid in &self.frame_chain {
            let Ok(owner) = self.cdp.call("DOM.getFrameOwner", json!({ "frameId": fid })).await else {
                continue;
            };
            let Some(nid) = owner.get("backendNodeId").and_then(|v| v.as_i64()) else {
                continue;
            };
            if let Ok(rect) = self.call_on_node(
                nid,
                "function() { \
                    this.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); \
                    const r = this.getBoundingClientRect(); \
                    const s = getComputedStyle(this); \
                    const bl = parseFloat(s.borderLeftWidth) || 0; \
                    const bt = parseFloat(s.borderTopWidth) || 0; \
                    const pl = parseFloat(s.paddingLeft) || 0; \
                    const pt = parseFloat(s.paddingTop) || 0; \
                    return { x: r.left + bl + pl, y: r.top + bt + pt }; \
                }",
                vec![],
            ).await {
                ox += rect.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
                oy += rect.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
            }
        }
        (ox, oy)
    }

    async fn element_center(&self, el_expr: &str, what: &str) -> DriverResult<(f64, f64)> {
        let (ox, oy) = self.frame_viewport_offset().await;
        let expr = format!(
            "(() => {{ const el = {}; if (!el) return null; \
             el.scrollIntoView({{ block: 'center', inline: 'center', behavior: 'instant' }}); \
             const r = el.getBoundingClientRect(); \
             if (r.width === 0 && r.height === 0) return null; \
             return {{ x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height }}; }})()",
            el_expr
        );
        let pos = self.evaluate(&expr).await?;
        let (x, y) = Self::jittered_center(&pos).ok_or_else(|| DriverError::NotFound(what.to_string()))?;
        Ok((x + ox, y + oy))
    }

    /// Activates the tab via `Page.bringToFront` ONLY when it is a background tab (`document.hidden === true`),
    /// preventing Chromium's 60s `Input.dispatchMouseEvent` / `Input.dispatchKeyEvent` compositor stall
    /// without stealing OS window focus during normal single-tab `headless=False` runs.
    async fn ensure_input_active(&self) {
        if let Ok(res) = self
            .cdp
            .call(
                "Runtime.evaluate",
                json!({ "expression": "document.hidden === true", "returnByValue": true }),
            )
            .await
        {
            if res.pointer("/result/value") == Some(&Value::Bool(true)) {
                let _ = self.cdp.call("Page.bringToFront", json!({})).await;
            }
        }
    }

    /// Moves the cursor along a biological cubic Bézier curve with speed easing and micro-tremors.
    pub async fn mouse_move(&self, x: f64, y: f64) -> DriverResult<()> {
        self.ensure_input_active().await;
        let (sx, sy) = {
            let prev = *self.mouse.lock().map_err(|e| DriverError::Connection(e.to_string()))?;
            prev.unwrap_or_else(|| natural_mouse_origin(x, y))
        };
        let points = bezier_trajectory(sx, sy, x, y);
        for (bx, by, base_sleep) in points {
            self.cdp.call("Input.dispatchMouseEvent", json!({
                "type": "mouseMoved",
                "x": bx,
                "y": by
            })).await?;
            tokio::time::sleep(jitter(base_sleep, 10)).await;
        }
        *self.mouse.lock().map_err(|e| DriverError::Connection(e.to_string()))? = Some((x, y));
        Ok(())
    }

    pub async fn mouse_click(&self, x: f64, y: f64, button: &str, click_count: i64) -> DriverResult<()> {
        self.ensure_input_active().await;
        self.mouse_move(x, y).await?;
        tokio::time::sleep(jitter(40, 60)).await;
        let buttons_mask: i64 = match button {
            "left" => 1,
            "right" => 2,
            "middle" => 4,
            "back" => 8,
            "forward" => 16,
            _ => 1,
        };
        for n in 1..=click_count {
            self.cdp.call("Input.dispatchMouseEvent", json!({
                "type": "mousePressed", "button": button, "buttons": buttons_mask, "clickCount": n, "x": x, "y": y
            })).await?;
            tokio::time::sleep(jitter(50, 50)).await;
            self.cdp.call("Input.dispatchMouseEvent", json!({
                "type": "mouseReleased", "button": button, "buttons": 0, "clickCount": n, "x": x, "y": y
            })).await?;
            if n < click_count {
                tokio::time::sleep(jitter(60, 40)).await;
            }
        }
        Ok(())
    }

    /// Probes visibility, enabled state, 2-frame layout stability, and hit-test unobscured status in one async JS pass.
    const ACTIONABILITY_HELPER_JS: &'static str = r#"
        async function __bdCheckActionable(el, force) {
            if (!el || !el.isConnected) return { ok: false, found: false, reason: 'detached' };
            const s = getComputedStyle(el);
            if (s.visibility === 'hidden' || s.display === 'none' || parseFloat(s.opacity) === 0 || el.getClientRects().length === 0) {
                return { ok: false, found: true, reason: 'hidden' };
            }
            if (!force && (el.disabled || el.getAttribute('aria-disabled') === 'true')) {
                return { ok: false, found: true, reason: 'disabled' };
            }
            el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
            const nextTick = () => new Promise(res => {
                let done = false;
                const fin = () => { if (!done) { done = true; res(); } };
                if (typeof requestAnimationFrame === 'function') requestAnimationFrame(fin);
                setTimeout(fin, 35);
            });
            const r1 = el.getBoundingClientRect();
            if (r1.width === 0 || r1.height === 0) {
                return { ok: false, found: true, reason: 'zero-size' };
            }
            if (!force) {
                await nextTick();
                const r2 = el.getBoundingClientRect();
                await nextTick();
                const r3 = el.getBoundingClientRect();
                if (Math.abs(r2.left - r1.left) > 1.5 || Math.abs(r2.top - r1.top) > 1.5 ||
                    Math.abs(r3.left - r2.left) > 1.5 || Math.abs(r3.top - r2.top) > 1.5 ||
                    Math.abs(r3.width - r1.width) > 1.5 || Math.abs(r3.height - r1.height) > 1.5) {
                    return { ok: false, found: true, reason: 'moving' };
                }
            }
            const r = el.getBoundingClientRect();
            const cx = r.left + r.width / 2;
            const cy = r.top + r.height / 2;
            if (!force) {
                const doc = el.ownerDocument || document;
                const root = el.getRootNode ? el.getRootNode() : doc;
                let topHost = el;
                while (topHost && topHost.getRootNode && topHost.getRootNode().host) {
                    topHost = topHost.getRootNode().host;
                }
                const docHit = doc.elementFromPoint(cx, cy);
                if (docHit && docHit !== topHost && !topHost.contains(docHit) && !docHit.contains(topHost) && docHit.control !== el) {
                    return { ok: false, found: true, reason: 'obscured' };
                }
                if (root && root !== doc && typeof root.elementFromPoint === 'function') {
                    const rHit = root.elementFromPoint(cx, cy);
                    if (rHit && rHit !== el && !el.contains(rHit) && !rHit.contains(el) && rHit.control !== el) {
                        return { ok: false, found: true, reason: 'obscured' };
                    }
                }
            }
            return { ok: true, found: true, x: cx, y: cy, w: r.width, h: r.height };
        }
    "#;

    pub async fn click(
        &self,
        selector: &str,
        button: &str,
        click_count: i64,
        timeout_ms: u64,
        force: bool,
    ) -> DriverResult<()> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let probe_expr = format!(
            "(async () => {{ {} const el = {}; return await __bdCheckActionable(el, {}); }})()",
            Self::ACTIONABILITY_HELPER_JS,
            sel_expr(selector),
            force
        );
        let mut last_reason = String::from("not-found");
        loop {
            if let Ok(res) = self.evaluate(&probe_expr).await {
                if res.get("ok") == Some(&Value::Bool(true)) {
                    let (ox, oy) = self.frame_viewport_offset().await;
                    if let Some((x, y)) = Self::jittered_center(&res) {
                        self.mouse_move(x + ox, y + oy).await?;
                        // Re-verify target stayed in place during the Bézier arc; re-aim cleanly if it shifted
                        let (mut fx, mut fy) = (x + ox, y + oy);
                        if !force {
                            if let Ok(res2) = self.evaluate(&probe_expr).await {
                                if res2.get("ok") == Some(&Value::Bool(true)) {
                                    if let Some((nx, ny)) = Self::jittered_center(&res2) {
                                        let (ox2, oy2) = self.frame_viewport_offset().await;
                                        if (nx + ox2 - fx).abs() > 3.0 || (ny + oy2 - fy).abs() > 3.0 {
                                            fx = nx + ox2;
                                            fy = ny + oy2;
                                            self.mouse_move(fx, fy).await?;
                                        }
                                    }
                                } else {
                                    if let Some(reason) = res2.get("reason").and_then(|v| v.as_str()) {
                                        last_reason = reason.to_string();
                                    }
                                    if Instant::now() >= deadline {
                                        return Err(DriverError::Timeout(format!(
                                            "Chờ phần tử '{}' sẵn sàng để click quá {}ms (trạng thái cuối: {})",
                                            selector, timeout_ms, last_reason
                                        )));
                                    }
                                    tokio::time::sleep(Duration::from_millis(80)).await;
                                    continue;
                                }
                            }
                        }
                        return self.mouse_click(fx, fy, button, click_count).await;
                    }
                }
                let found = res.get("found") == Some(&Value::Bool(true));
                if let Some(reason) = res.get("reason").and_then(|v| v.as_str()) {
                    last_reason = reason.to_string();
                }
                if !found {
                    if let Ok(ids) = self.pierce_find_ids(selector).await {
                        for nid in ids {
                            if self.click_node(nid, button, click_count, force).await.is_ok() {
                                return Ok(());
                            }
                        }
                    }
                }
            } else if let Ok(ids) = self.pierce_find_ids(selector).await {
                for nid in ids {
                    if self.click_node(nid, button, click_count, force).await.is_ok() {
                        return Ok(());
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(DriverError::Timeout(format!(
                    "Chờ phần tử '{}' sẵn sàng để click quá {}ms (trạng thái cuối: {})",
                    selector, timeout_ms, last_reason
                )));
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }

    /// Finds the deepest visible element (including open & closed Shadow DOM) whose text matches `text`,
    /// verifies full actionability, and clicks it cleanly.
    pub async fn click_text(&self, text: &str, exact: bool, timeout_ms: u64) -> DriverResult<()> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let probe_expr = format!(
            "(async () => {{ {} const el = {}; return await __bdCheckActionable(el, false); }})()",
            Self::ACTIONABILITY_HELPER_JS,
            sel_text_expr(text, exact)
        );
        let mut last_reason = String::from("not-found");
        loop {
            if let Ok(res) = self.evaluate(&probe_expr).await {
                if res.get("ok") == Some(&Value::Bool(true)) {
                    let (ox, oy) = self.frame_viewport_offset().await;
                    if let Some((x, y)) = Self::jittered_center(&res) {
                        let (mut fx, mut fy) = (x + ox, y + oy);
                        self.mouse_move(fx, fy).await?;
                        if let Ok(res2) = self.evaluate(&probe_expr).await {
                            if res2.get("ok") == Some(&Value::Bool(true)) {
                                if let Some((nx, ny)) = Self::jittered_center(&res2) {
                                    let (ox2, oy2) = self.frame_viewport_offset().await;
                                    if (nx + ox2 - fx).abs() > 3.0 || (ny + oy2 - fy).abs() > 3.0 {
                                        fx = nx + ox2;
                                        fy = ny + oy2;
                                        self.mouse_move(fx, fy).await?;
                                    }
                                }
                            } else {
                                if let Some(reason) = res2.get("reason").and_then(|v| v.as_str()) {
                                    last_reason = reason.to_string();
                                }
                                if Instant::now() >= deadline {
                                    return Err(DriverError::Timeout(format!(
                                        "Tìm phần tử chứa văn bản '{}' quá {}ms (trạng thái cuối: {})",
                                        text, timeout_ms, last_reason
                                    )));
                                }
                                tokio::time::sleep(Duration::from_millis(80)).await;
                                continue;
                            }
                        }
                        return self.mouse_click(fx, fy, "left", 1).await;
                    }
                }
                let found = res.get("found") == Some(&Value::Bool(true));
                if let Some(reason) = res.get("reason").and_then(|v| v.as_str()) {
                    last_reason = reason.to_string();
                }
                if !found {
                    if let Ok(ids) = self.pierce_find_text_ids(text, exact).await {
                        for nid in ids {
                            if self.click_node(nid, "left", 1, false).await.is_ok() {
                                return Ok(());
                            }
                        }
                    }
                }
            } else if let Ok(ids) = self.pierce_find_text_ids(text, exact).await {
                for nid in ids {
                    if self.click_node(nid, "left", 1, false).await.is_ok() {
                        return Ok(());
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(DriverError::Timeout(format!(
                    "Tìm phần tử chứa văn bản '{}' quá {}ms (trạng thái cuối: {})",
                    text, timeout_ms, last_reason
                )));
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }

    async fn selector_center(&self, selector: &str) -> DriverResult<(f64, f64)> {
        if let Ok(pos) = self.element_center(&sel_expr(selector), selector).await {
            return Ok(pos);
        }
        if let Ok(ids) = self.pierce_find_ids(selector).await {
            for nid in ids {
                if let Ok(pos) = self.node_center(nid).await {
                    return Ok(pos);
                }
            }
        }
        Err(DriverError::NotFound(selector.to_string()))
    }

    pub async fn hover(&self, selector: &str, timeout_ms: u64) -> DriverResult<()> {
        self.wait_for_selector(selector, timeout_ms, true).await?;
        let (x, y) = self.selector_center(selector).await?;
        self.mouse_move(x, y).await
    }

    pub async fn drag(&self, from_selector: &str, to_selector: &str, timeout_ms: u64) -> DriverResult<()> {
        self.wait_for_selector(from_selector, timeout_ms, true).await?;
        self.wait_for_selector(to_selector, timeout_ms, true).await?;
        let (fx, fy) = self.selector_center(from_selector).await?;
        self.mouse_move(fx, fy).await?;
        self.cdp.call("Input.dispatchMouseEvent", json!({
            "type": "mousePressed", "button": "left", "buttons": 1, "clickCount": 1, "x": fx, "y": fy
        })).await?;
        let (tx, ty) = self.selector_center(to_selector).await?;
        let steps = 15;
        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            self.cdp.call("Input.dispatchMouseEvent", json!({
                "type": "mouseMoved", "button": "left", "buttons": 1,
                "x": fx + (tx - fx) * t, "y": fy + (ty - fy) * t
            })).await?;
            tokio::time::sleep(jitter(12, 10)).await;
        }
        self.cdp.call("Input.dispatchMouseEvent", json!({
            "type": "mouseReleased", "button": "left", "buttons": 0, "clickCount": 1, "x": tx, "y": ty
        })).await?;
        *self.mouse.lock().map_err(|e| DriverError::Connection(e.to_string()))? = Some((tx, ty));
        Ok(())
    }

    /// Smooth human swipe / drag from `(x1, y1)` to `(x2, y2)` with S-curve physics.
    pub async fn swipe(&self, x1: f64, y1: f64, x2: f64, y2: f64) -> DriverResult<()> {
        self.mouse_move(x1, y1).await?;
        tokio::time::sleep(jitter(60, 40)).await;
        self.cdp.call("Input.dispatchMouseEvent", json!({
            "type": "mousePressed", "button": "left", "buttons": 1, "clickCount": 1, "x": x1, "y": y1
        })).await?;
        tokio::time::sleep(jitter(50, 30)).await;

        for (cx, cy) in swipe_trajectory(x1, y1, x2, y2) {
            self.cdp.call("Input.dispatchMouseEvent", json!({
                "type": "mouseMoved", "button": "left", "buttons": 1, "x": cx, "y": cy
            })).await?;
            tokio::time::sleep(jitter(8, 8)).await;
        }

        tokio::time::sleep(jitter(40, 30)).await;
        self.cdp.call("Input.dispatchMouseEvent", json!({
            "type": "mouseReleased", "button": "left", "buttons": 0, "clickCount": 1, "x": x2, "y": y2
        })).await?;
        *self.mouse.lock().map_err(|e| DriverError::Connection(e.to_string()))? = Some((x2, y2));
        Ok(())
    }

    /// Dispatches a real mobile touch tap (`touchStart` → `touchEnd`) at `(x, y)`.
    pub async fn tap(&self, x: f64, y: f64) -> DriverResult<()> {
        self.cdp
            .call(
                "Input.dispatchTouchEvent",
                json!({
                    "type": "touchStart",
                    "touchPoints": [{ "x": x, "y": y, "radiusX": 4.0, "radiusY": 4.0, "force": 1.0, "id": 1 }]
                }),
            )
            .await?;
        tokio::time::sleep(jitter(35, 30)).await;
        self.cdp
            .call(
                "Input.dispatchTouchEvent",
                json!({
                    "type": "touchEnd",
                    "touchPoints": []
                }),
            )
            .await?;
        Ok(())
    }

    /// Dispatches a real mobile touch swipe (`touchStart` → S-curve `touchMove` → `touchEnd`).
    pub async fn touch_swipe(&self, x1: f64, y1: f64, x2: f64, y2: f64) -> DriverResult<()> {
        self.cdp
            .call(
                "Input.dispatchTouchEvent",
                json!({
                    "type": "touchStart",
                    "touchPoints": [{ "x": x1, "y": y1, "radiusX": 5.0, "radiusY": 5.0, "force": 1.0, "id": 1 }]
                }),
            )
            .await?;
        tokio::time::sleep(jitter(30, 20)).await;
        for (cx, cy) in swipe_trajectory(x1, y1, x2, y2) {
            self.cdp
                .call(
                    "Input.dispatchTouchEvent",
                    json!({
                        "type": "touchMove",
                        "touchPoints": [{ "x": cx, "y": cy, "radiusX": 5.0, "radiusY": 5.0, "force": 1.0, "id": 1 }]
                    }),
                )
                .await?;
            tokio::time::sleep(jitter(8, 8)).await;
        }
        tokio::time::sleep(jitter(25, 20)).await;
        self.cdp
            .call(
                "Input.dispatchTouchEvent",
                json!({
                    "type": "touchEnd",
                    "touchPoints": []
                }),
            )
            .await?;
        Ok(())
    }

    // ───────────────────────────── Keyboard ─────────────────────────────

    pub async fn focus(&self, selector: &str, timeout_ms: u64) -> DriverResult<()> {
        self.wait_for_selector(selector, timeout_ms, false).await?;
        let ok = self
            .evaluate(&format!(
                "(() => {{ const el = {}; if (!el) return false; el.focus(); return true; }})()",
                sel_expr(selector)
            ))
            .await?;
        if ok == Value::Bool(true) {
            return Ok(());
        }
        if let Some(&nid) = self.pierce_find_ids(selector).await.unwrap_or_default().first() {
            return self.focus_node(nid).await;
        }
        Err(DriverError::NotFound(selector.to_string()))
    }

    pub async fn clear(&self, selector: &str, timeout_ms: u64) -> DriverResult<()> {
        self.wait_for_selector(selector, timeout_ms, false).await?;
        let ok = self
            .evaluate(&format!(
                "(() => {{ const el = {}; if (!el) return false; el.focus(); \
                 if (el.select) el.select(); \
                 else {{ const r = document.createRange(); r.selectNodeContents(el); const s = getSelection(); s.removeAllRanges(); s.addRange(r); }} \
                 return true; }})()",
                sel_expr(selector)
            ))
            .await?;
        if ok == Value::Bool(true) {
            return self.press_key("Backspace").await;
        }
        if let Some(&nid) = self.pierce_find_ids(selector).await.unwrap_or_default().first() {
            return self.clear_node(nid).await;
        }
        Err(DriverError::NotFound(selector.to_string()))
    }

    async fn dispatch_typed_char(&self, ch: char, hold_base: u64, hold_spread: u64) -> DriverResult<()> {
        let s = ch.to_string();
        if let Some((code, vk, shifted, unmod)) = char_key_spec(ch) {
            let mods = if shifted { 8 } else { 0 };
            if shifted {
                self.cdp
                    .call(
                        "Input.dispatchKeyEvent",
                        json!({
                            "type": "rawKeyDown",
                            "modifiers": 8,
                            "key": "Shift",
                            "code": "ShiftLeft",
                            "windowsVirtualKeyCode": 16,
                            "nativeVirtualKeyCode": 16,
                        }),
                    )
                    .await?;
                tokio::time::sleep(jitter(12, 18)).await;
            }
            self.cdp
                .call(
                    "Input.dispatchKeyEvent",
                    json!({
                        "type": "keyDown",
                        "modifiers": mods,
                        "key": s,
                        "code": code,
                        "windowsVirtualKeyCode": vk,
                        "nativeVirtualKeyCode": vk,
                        "text": s,
                        "unmodifiedText": unmod.to_string(),
                    }),
                )
                .await?;
            tokio::time::sleep(jitter(hold_base, hold_spread)).await;
            self.cdp
                .call(
                    "Input.dispatchKeyEvent",
                    json!({
                        "type": "keyUp",
                        "modifiers": mods,
                        "key": s,
                        "code": code,
                        "windowsVirtualKeyCode": vk,
                        "nativeVirtualKeyCode": vk,
                    }),
                )
                .await?;
            if shifted {
                tokio::time::sleep(jitter(10, 16)).await;
                self.cdp
                    .call(
                        "Input.dispatchKeyEvent",
                        json!({
                            "type": "keyUp",
                            "modifiers": 0,
                            "key": "Shift",
                            "code": "ShiftLeft",
                            "windowsVirtualKeyCode": 16,
                            "nativeVirtualKeyCode": 16,
                        }),
                    )
                    .await?;
            }
        } else {
            self.cdp
                .call(
                    "Input.dispatchKeyEvent",
                    json!({
                        "type": "keyDown",
                        "text": s,
                        "unmodifiedText": s,
                        "key": s,
                    }),
                )
                .await?;
            tokio::time::sleep(jitter(hold_base, hold_spread)).await;
            self.cdp
                .call("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": s }))
                .await?;
        }
        Ok(())
    }

    pub async fn type_text(&self, text: &str, delay_ms: u64) -> DriverResult<()> {
        self.ensure_input_active().await;
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        for ch in normalized.chars() {
            if ch == '\n' {
                self.press_key("Enter").await?;
                continue;
            }
            if ch == '\t' {
                self.press_key("Tab").await?;
                continue;
            }
            self.dispatch_typed_char(ch, 15, 20).await?;
            tokio::time::sleep(jitter(delay_ms, delay_ms / 2 + 1)).await;
        }
        Ok(())
    }

    pub async fn send_keys(&self, selector: &str, text: &str, clear_first: bool, delay_ms: u64, timeout_ms: u64) -> DriverResult<()> {
        if clear_first {
            self.clear(selector, timeout_ms).await?;
        } else {
            self.focus(selector, timeout_ms).await?;
        }
        self.type_text(text, delay_ms).await
    }

    async fn type_human_focused(&self, text: &str) -> DriverResult<()> {
        self.ensure_input_active().await;
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        for (i, ch) in normalized.chars().enumerate() {
            if ch == '\n' {
                self.press_key("Enter").await?;
                tokio::time::sleep(jitter(120, 100)).await;
                continue;
            }
            if ch == '\t' {
                self.press_key("Tab").await?;
                tokio::time::sleep(jitter(90, 70)).await;
                continue;
            }
            self.dispatch_typed_char(ch, 40, 45).await?;

            let inter_key_delay = match ch {
                ' ' => jitter(90, 80),
                '.' | ',' | '!' | '?' => jitter(150, 120),
                _ if i % 7 == 0 => jitter(80, 60),
                _ => jitter(45, 40),
            };
            tokio::time::sleep(inter_key_delay).await;
        }
        Ok(())
    }

    pub async fn human_type(&self, selector: &str, text: &str, clear_first: bool, timeout_ms: u64) -> DriverResult<()> {
        self.wait_for_selector(selector, timeout_ms, true).await?;
        if clear_first {
            self.clear(selector, timeout_ms).await?;
        } else {
            self.focus(selector, timeout_ms).await?;
        }
        self.type_human_focused(text).await
    }

    pub async fn fill(&self, selector: &str, text: &str, timeout_ms: u64) -> DriverResult<()> {
        self.ensure_input_active().await;
        self.clear(selector, timeout_ms).await?;
        self.cdp.call("Input.insertText", json!({ "text": text })).await.map(|_| ())
    }

    pub async fn press_key(&self, key: &str) -> DriverResult<()> {
        self.ensure_input_active().await;
        let chord = parse_key_chord(key)
            .ok_or_else(|| DriverError::InvalidInput(format!("Phím hoặc tổ hợp phím không hỗ trợ: {}", key)))?;

        // Hold modifier keys down in order (if any)
        let mut active_mods = 0i64;
        for &(mk, mc, mvk) in &chord.modifier_keys {
            let bit = match mk {
                "Alt" => 1,
                "Control" => 2,
                "Meta" => 4,
                "Shift" => 8,
                _ => 0,
            };
            active_mods |= bit;
            self.cdp.call("Input.dispatchKeyEvent", json!({
                "type": "rawKeyDown",
                "modifiers": active_mods,
                "key": mk,
                "code": mc,
                "windowsVirtualKeyCode": mvk
            })).await?;
        }

        // Omit `nativeVirtualKeyCode` so Chromium Blink executes editing `commands` (copy/paste/cut) reliably
        let mut down = json!({
            "type": if chord.text.is_empty() { "rawKeyDown" } else { "keyDown" },
            "modifiers": chord.modifiers,
            "key": chord.key,
            "code": chord.code,
            "windowsVirtualKeyCode": chord.vk
        });
        if let Some(map) = down.as_object_mut() {
            if !chord.text.is_empty() {
                map.insert("text".to_string(), json!(chord.text));
                map.insert("unmodifiedText".to_string(), json!(chord.text));
            }
            if !chord.commands.is_empty() {
                map.insert("commands".to_string(), json!(chord.commands));
            }
        }
        self.cdp.call("Input.dispatchKeyEvent", down).await?;
        tokio::time::sleep(jitter(25, 25)).await;
        self.cdp.call("Input.dispatchKeyEvent", json!({
            "type": "keyUp",
            "modifiers": chord.modifiers,
            "key": chord.key,
            "code": chord.code,
            "windowsVirtualKeyCode": chord.vk
        })).await?;

        // Release held modifier keys in reverse order
        for &(mk, mc, mvk) in chord.modifier_keys.iter().rev() {
            let bit = match mk {
                "Alt" => 1,
                "Control" => 2,
                "Meta" => 4,
                "Shift" => 8,
                _ => 0,
            };
            active_mods &= !bit;
            let _ = self.cdp.call("Input.dispatchKeyEvent", json!({
                "type": "keyUp",
                "modifiers": active_mods,
                "key": mk,
                "code": mc,
                "windowsVirtualKeyCode": mvk
            })).await;
        }
        Ok(())
    }

    // ───────────────────── Native CDP Element Handles (Zero DOM Mutation) ─────────────────────

    async fn release_object(&self, object_id: &str) {
        let _ = self.cdp.call("Runtime.releaseObject", json!({ "objectId": object_id })).await;
    }

    async fn describe_and_release_object(&self, object_id: &str) -> DriverResult<(i64, Value)> {
        let desc = self.cdp.call("DOM.describeNode", json!({ "objectId": object_id })).await;
        let meta = self.cdp.call("Runtime.callFunctionOn", json!({
            "objectId": object_id,
            "functionDeclaration": NODE_META_FN,
            "returnByValue": true
        })).await;
        self.release_object(object_id).await;

        let backend_node_id = desc?
            .pointer("/node/backendNodeId")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| DriverError::NotFound("Không lấy được backendNodeId từ DOM.describeNode".to_string()))?;
        let data = meta?.pointer("/result/value").cloned().unwrap_or(Value::Null);
        Ok((backend_node_id, data))
    }

    async fn extract_array_nodes(&self, arr_object_id: &str) -> DriverResult<Vec<(i64, Value)>> {
        let props = self.cdp.call("Runtime.getProperties", json!({
            "objectId": arr_object_id,
            "ownProperties": true
        })).await;
        self.release_object(arr_object_id).await;
        let props = props?;

        let mut indexed: Vec<(usize, String)> = Vec::new();
        if let Some(arr) = props.get("result").and_then(|v| v.as_array()) {
            for prop in arr {
                if let Some(idx) = prop.get("name").and_then(|v| v.as_str()).and_then(|s| s.parse::<usize>().ok()) {
                    if let Some(oid) = prop.pointer("/value/objectId").and_then(|v| v.as_str()) {
                        indexed.push((idx, oid.to_string()));
                    }
                }
            }
        }
        indexed.sort_by_key(|(idx, _)| *idx);

        let futs: Vec<_> = indexed
            .iter()
            .map(|(_, oid)| self.describe_and_release_object(oid))
            .collect();
        let results = futures_util::future::join_all(futs).await;
        Ok(results.into_iter().flatten().collect())
    }

    async fn resolve_node(&self, backend_node_id: i64) -> DriverResult<String> {
        let res = self.cdp.call("DOM.resolveNode", json!({ "backendNodeId": backend_node_id })).await
            .map_err(|_| DriverError::StaleElement(backend_node_id))?;
        res.pointer("/object/objectId")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or(DriverError::StaleElement(backend_node_id))
    }

    async fn call_on_node(&self, backend_node_id: i64, fn_decl: &str, args: Vec<Value>) -> DriverResult<Value> {
        let object_id = self.resolve_node(backend_node_id).await?;
        let res = self.cdp.call("Runtime.callFunctionOn", json!({
            "objectId": object_id,
            "functionDeclaration": fn_decl,
            "arguments": args,
            "returnByValue": true,
            "awaitPromise": true,
            "userGesture": true
        })).await;
        self.release_object(&object_id).await;
        let res = res?;
        if let Some(ex) = res.get("exceptionDetails") {
            let msg = ex
                .pointer("/exception/description")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| ex.to_string());
            return Err(DriverError::JsException(msg));
        }
        Ok(res.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }

    async fn node_center(&self, backend_node_id: i64) -> DriverResult<(f64, f64)> {
        let (ox, oy) = self.frame_viewport_offset().await;
        let pos = self.call_on_node(
            backend_node_id,
            "function() { \
                this.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); \
                const r = this.getBoundingClientRect(); \
                if (r.width === 0 && r.height === 0) return null; \
                return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height }; \
            }",
            vec![],
        ).await?;
        let (x, y) = Self::jittered_center(&pos)
            .ok_or_else(|| DriverError::NotFound(format!("backendNodeId={} không hiển thị", backend_node_id)))?;
        Ok((x + ox, y + oy))
    }

    pub async fn click_node(&self, backend_node_id: i64, button: &str, click_count: i64, force: bool) -> DriverResult<()> {
        if force {
            let (x, y) = self.node_center(backend_node_id).await?;
            return self.mouse_click(x, y, button, click_count).await;
        }
        let fn_decl = format!(
            "async function(force) {{ {} return await __bdCheckActionable(this, force); }}",
            Self::ACTIONABILITY_HELPER_JS
        );
        let res = self
            .call_on_node(backend_node_id, &fn_decl, vec![json!({ "value": force })])
            .await?;
        if res.get("ok") != Some(&Value::Bool(true)) {
            let reason = res.get("reason").and_then(|v| v.as_str()).unwrap_or("not-actionable");
            return Err(DriverError::NotFound(format!(
                "backendNodeId={} chưa sẵn sàng để click ({})",
                backend_node_id, reason
            )));
        }
        let (ox, oy) = self.frame_viewport_offset().await;
        let (x, y) = Self::jittered_center(&res)
            .ok_or_else(|| DriverError::NotFound(format!("backendNodeId={} không hiển thị", backend_node_id)))?;
        let (mut fx, mut fy) = (x + ox, y + oy);
        self.mouse_move(fx, fy).await?;

        // Post-Bézier re-verify so layout shifts during cursor travel never cause blind clicks
        let res2 = self
            .call_on_node(backend_node_id, &fn_decl, vec![json!({ "value": false })])
            .await?;
        if res2.get("ok") != Some(&Value::Bool(true)) {
            let reason = res2.get("reason").and_then(|v| v.as_str()).unwrap_or("not-actionable");
            return Err(DriverError::NotFound(format!(
                "backendNodeId={} chưa sẵn sàng để click ({})",
                backend_node_id, reason
            )));
        }
        if let Some((nx, ny)) = Self::jittered_center(&res2) {
            let (ox2, oy2) = self.frame_viewport_offset().await;
            if (nx + ox2 - fx).abs() > 3.0 || (ny + oy2 - fy).abs() > 3.0 {
                fx = nx + ox2;
                fy = ny + oy2;
                self.mouse_move(fx, fy).await?;
            }
        }
        self.mouse_click(fx, fy, button, click_count).await
    }

    pub async fn hover_node(&self, backend_node_id: i64) -> DriverResult<()> {
        let (x, y) = self.node_center(backend_node_id).await?;
        self.mouse_move(x, y).await
    }

    pub async fn focus_node(&self, backend_node_id: i64) -> DriverResult<()> {
        self.call_on_node(backend_node_id, "function() { this.focus(); }", vec![]).await.map(|_| ())
    }

    pub async fn clear_node(&self, backend_node_id: i64) -> DriverResult<()> {
        self.focus_node(backend_node_id).await?;
        self.call_on_node(
            backend_node_id,
            "function() { \
                if (this.select) this.select(); \
                else { const doc = this.ownerDocument || document; const win = doc.defaultView || window; \
                       const r = doc.createRange(); r.selectNodeContents(this); \
                       const s = win.getSelection(); if (s) { s.removeAllRanges(); s.addRange(r); } } \
            }",
            vec![],
        ).await?;
        self.press_key("Backspace").await
    }

    pub async fn fill_node(&self, backend_node_id: i64, text: &str) -> DriverResult<()> {
        self.ensure_input_active().await;
        self.clear_node(backend_node_id).await?;
        self.cdp.call("Input.insertText", json!({ "text": text })).await.map(|_| ())
    }

    pub async fn human_type_node(&self, backend_node_id: i64, text: &str, clear_first: bool) -> DriverResult<()> {
        if clear_first {
            self.clear_node(backend_node_id).await?;
        } else {
            self.focus_node(backend_node_id).await?;
        }
        self.type_human_focused(text).await
    }

    pub async fn attr_node(&self, backend_node_id: i64, name: &str) -> DriverResult<Option<String>> {
        let v = self.call_on_node(
            backend_node_id,
            "function(n) { return this.getAttribute ? this.getAttribute(n) : null; }",
            vec![json!({ "value": name })],
        ).await?;
        Ok(v.as_str().map(str::to_string))
    }

    pub async fn inner_html_node(&self, backend_node_id: i64) -> DriverResult<Option<String>> {
        let v = self.call_on_node(backend_node_id, "function() { return this.innerHTML ?? null; }", vec![]).await?;
        Ok(v.as_str().map(str::to_string))
    }

    pub async fn outer_html_node(&self, backend_node_id: i64) -> DriverResult<String> {
        let v = self.call_on_node(backend_node_id, "function() { return this.outerHTML || ''; }", vec![]).await?;
        Ok(v.as_str().unwrap_or_default().to_string())
    }

    pub async fn scroll_into_view_node(&self, backend_node_id: i64) -> DriverResult<()> {
        self.call_on_node(
            backend_node_id,
            "function() { this.scrollIntoView({ block: 'center', behavior: 'instant' }); }",
            vec![],
        ).await.map(|_| ())
    }

    pub async fn is_visible_node(&self, backend_node_id: i64) -> DriverResult<bool> {
        let v = self.call_on_node(
            backend_node_id,
            "function() { \
                const s = getComputedStyle(this); \
                if (s.display === 'none' || s.visibility === 'hidden' || parseFloat(s.opacity) === 0) return false; \
                const r = this.getBoundingClientRect(); \
                return r.width > 0 && r.height > 0; \
            }",
            vec![],
        ).await?;
        Ok(v == Value::Bool(true))
    }

    pub async fn is_enabled_node(&self, backend_node_id: i64) -> DriverResult<bool> {
        let v = self.call_on_node(
            backend_node_id,
            "function() { return !this.disabled && this.getAttribute('aria-disabled') !== 'true'; }",
            vec![],
        ).await?;
        Ok(v == Value::Bool(true))
    }

    pub async fn is_checked_node(&self, backend_node_id: i64) -> DriverResult<bool> {
        let v = self.call_on_node(
            backend_node_id,
            "function() { return Boolean(this.checked || this.getAttribute('aria-checked') === 'true'); }",
            vec![],
        ).await?;
        Ok(v == Value::Bool(true))
    }

    async fn associated_label_center(&self, backend_node_id: i64) -> DriverResult<(f64, f64)> {
        let (ox, oy) = self.frame_viewport_offset().await;
        let pos = self
            .call_on_node(
                backend_node_id,
                "function() { \
                    const root = this.getRootNode ? this.getRootNode() : document; \
                    const isVis = (el) => { \
                        if (!el || !el.isConnected) return false; \
                        const s = getComputedStyle(el); \
                        if (s.display === 'none' || s.visibility === 'hidden' || parseFloat(s.opacity) === 0) return false; \
                        const r = el.getBoundingClientRect(); \
                        return r.width > 0 && r.height > 0; \
                    }; \
                    const candidates = []; \
                    if (this.labels && this.labels.length) candidates.push(...Array.from(this.labels)); \
                    const closest = this.closest ? this.closest('label') : null; \
                    if (closest && !candidates.includes(closest)) candidates.push(closest); \
                    if (this.id && root && typeof root.querySelector === 'function') { \
                        const q = 'label[for=\"' + CSS.escape(this.id) + '\"]'; \
                        const byFor = root.querySelector(q); \
                        if (byFor && !candidates.includes(byFor)) candidates.push(byFor); \
                    } \
                    const lb = candidates.find(isVis); \
                    if (!lb) return null; \
                    lb.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); \
                    const r = lb.getBoundingClientRect(); \
                    if (r.width === 0 || r.height === 0) return null; \
                    return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height }; \
                }",
                vec![],
            )
            .await?;
        let (x, y) = Self::jittered_center(&pos)
            .ok_or_else(|| DriverError::NotFound(format!("Không tìm thấy <label> hiển thị cho node {}", backend_node_id)))?;
        Ok((x + ox, y + oy))
    }

    pub async fn check_node(&self, backend_node_id: i64, checked: bool) -> DriverResult<()> {
        if self.is_checked_node(backend_node_id).await? == checked {
            return Ok(());
        }
        if !self.is_enabled_node(backend_node_id).await? {
            return Err(DriverError::NotFound(format!(
                "backendNodeId={} chưa sẵn sàng để click (disabled)",
                backend_node_id
            )));
        }
        match self.click_node(backend_node_id, "left", 1, false).await {
            Ok(()) => Ok(()),
            Err(click_err) => {
                // Support Tailwind/Bootstrap `sr-only` hidden checkboxes controlled via a visible `<label>`
                if let Ok((lx, ly)) = self.associated_label_center(backend_node_id).await {
                    self.mouse_click(lx, ly, "left", 1).await?;
                    if self.is_checked_node(backend_node_id).await.unwrap_or(!checked) == checked {
                        return Ok(());
                    }
                }
                Err(click_err)
            }
        }
    }

    pub async fn select_option_node(&self, backend_node_id: i64, value: &str) -> DriverResult<()> {
        let ok = self.call_on_node(
            backend_node_id,
            "function(v) { \
                const opts = Array.from(this.options || []); \
                const opt = opts.find(o => o.value === v || o.text.trim() === v); \
                if (!opt) return false; \
                this.value = opt.value; \
                this.dispatchEvent(new Event('input', { bubbles: true })); \
                this.dispatchEvent(new Event('change', { bubbles: true })); \
                return true; \
            }",
            vec![json!({ "value": value })],
        ).await?;
        if ok != Value::Bool(true) {
            return Err(DriverError::NotFound(format!(
                "Không tìm thấy option '{}' trên node {}",
                value, backend_node_id
            )));
        }
        Ok(())
    }

    /// Helper to resolve an iframe owner element's content-box viewport origin `(x, y)` and size `(w, h)` on `session`.
    async fn owner_content_rect(session: &Arc<CdpSession>, frame_id: &str) -> Option<(f64, f64, f64, f64)> {
        let owner = session.call("DOM.getFrameOwner", json!({ "frameId": frame_id })).await.ok()?;
        let nid = owner.get("backendNodeId").and_then(|v| v.as_i64())?;
        let resolved = session.call("DOM.resolveNode", json!({ "backendNodeId": nid })).await.ok()?;
        let oid = resolved.pointer("/object/objectId").and_then(|v| v.as_str())?;
        let res = session
            .call(
                "Runtime.callFunctionOn",
                json!({
                    "objectId": oid,
                    "functionDeclaration": "function() { \
                        this.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); \
                        const r = this.getBoundingClientRect(); \
                        const s = getComputedStyle(this); \
                        const bl = parseFloat(s.borderLeftWidth) || 0; \
                        const bt = parseFloat(s.borderTopWidth) || 0; \
                        const pl = parseFloat(s.paddingLeft) || 0; \
                        const pt = parseFloat(s.paddingTop) || 0; \
                        const br = parseFloat(s.borderRightWidth) || 0; \
                        const bb = parseFloat(s.borderBottomWidth) || 0; \
                        const pr = parseFloat(s.paddingRight) || 0; \
                        const pb = parseFloat(s.paddingBottom) || 0; \
                        return { x: r.left + bl + pl, y: r.top + bt + pt, w: Math.max(0, r.width - bl - br - pl - pr), h: Math.max(0, r.height - bt - bb - pt - pb) }; \
                    }",
                    "returnByValue": true
                }),
            )
            .await;
        let _ = session.call("Runtime.releaseObject", json!({ "objectId": oid })).await;
        let rect = res.ok()?.pointer("/result/value")?.clone();
        Some((
            rect.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
            rect.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0),
            rect.get("w").and_then(|v| v.as_f64()).unwrap_or(0.0),
            rect.get("h").and_then(|v| v.as_f64()).unwrap_or(0.0),
        ))
    }

    fn capture_session(&self) -> &Arc<CdpSession> {
        self.top_cdp.as_ref().unwrap_or(&self.cdp)
    }

    async fn top_scroll_offset(&self) -> (f64, f64) {
        let Ok(res) = self
            .capture_session()
            .call(
                "Runtime.evaluate",
                json!({
                    "expression": "({ x: window.scrollX || 0, y: window.scrollY || 0 })",
                    "returnByValue": true
                }),
            )
            .await
        else {
            return (0.0, 0.0);
        };
        let x = res.pointer("/result/value/x").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let y = res.pointer("/result/value/y").and_then(|v| v.as_f64()).unwrap_or(0.0);
        (x, y)
    }

    /// Accumulates viewport offsets across both cross-origin OOPIF ancestors and in-process `frame_chain`.
    async fn full_frame_offset_and_size(&self) -> (f64, f64, f64, f64) {
        let mut ox = 0.0;
        let mut oy = 0.0;
        let mut last_w = 0.0;
        let mut last_h = 0.0;
        for (sess, fid) in &self.oopif_ancestors {
            if let Some((x, y, w, h)) = Self::owner_content_rect(sess, fid).await {
                ox += x;
                oy += y;
                last_w = w;
                last_h = h;
            }
        }
        for fid in &self.frame_chain {
            if let Some((x, y, w, h)) = Self::owner_content_rect(&self.cdp, fid).await {
                ox += x;
                oy += y;
                last_w = w;
                last_h = h;
            }
        }
        (ox, oy, last_w, last_h)
    }

    pub async fn screenshot_node(&self, backend_node_id: i64, file_path: Option<String>) -> DriverResult<Vec<u8>> {
        let in_frame = !self.frame_chain.is_empty() || self.top_cdp.is_some();
        let (ox, oy, _, _) = if in_frame {
            self.full_frame_offset_and_size().await
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let (tsx, tsy) = if in_frame {
            self.top_scroll_offset().await
        } else {
            (0.0, 0.0)
        };
        let js = if in_frame {
            "function() { \
                this.scrollIntoView({ block: 'center', behavior: 'instant' }); \
                const b = this.getBoundingClientRect(); \
                return { x: b.left, y: b.top, width: b.width, height: b.height }; \
            }"
        } else {
            "function() { \
                this.scrollIntoView({ block: 'center', behavior: 'instant' }); \
                const b = this.getBoundingClientRect(); \
                return { x: b.left + scrollX, y: b.top + scrollY, width: b.width, height: b.height }; \
            }"
        };
        let r = self.call_on_node(backend_node_id, js, vec![]).await?;
        let mut clip = r
            .as_object()
            .cloned()
            .ok_or_else(|| DriverError::NotFound("Không lấy được kích thước phần tử".to_string()))?;
        if in_frame {
            let x = clip.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) + ox + tsx;
            let y = clip.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) + oy + tsy;
            clip.insert("x".into(), json!(x));
            clip.insert("y".into(), json!(y));
        }
        clip.insert("scale".into(), json!(1));
        let res = self.capture_session().call("Page.captureScreenshot", json!({
            "format": "png",
            "clip": Value::Object(clip),
            "captureBeyondViewport": true
        })).await?;
        let b64 = res
            .get("data")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DriverError::Connection("Không nhận được dữ liệu screenshot từ CDP".to_string()))?;
        let bytes = BASE64_STANDARD
            .decode(b64.trim())
            .map_err(|e| DriverError::Io(format!("Lỗi giải mã base64 screenshot: {}", e)))?;
        if let Some(path) = file_path {
            tokio::fs::write(&path, &bytes)
                .await
                .map_err(|e| DriverError::Io(format!("Lỗi ghi file ảnh '{}': {}", path, e)))?;
        }
        Ok(bytes)
    }

    async fn describe_backend_node(&self, backend_node_id: i64) -> DriverResult<(i64, Value)> {
        let data = self.call_on_node(backend_node_id, NODE_META_FN, vec![]).await?;
        Ok((backend_node_id, data))
    }

    /// Walks the CDP pierced DOM tree (including `#shadow-root (closed)`) scoped to the active document or iframe.
    async fn pierce_find_ids(&self, query: &str) -> DriverResult<Vec<i64>> {
        if let Some(fid) = self.frame_id() {
            let owner = self.cdp.call("DOM.getFrameOwner", json!({ "frameId": fid })).await?;
            let Some(owner_nid) = owner.get("backendNodeId").and_then(|v| v.as_i64()) else {
                return Ok(Vec::new());
            };
            let desc = self.cdp.call("DOM.describeNode", json!({
                "backendNodeId": owner_nid,
                "depth": -1,
                "pierce": true
            })).await?;
            let Some(doc) = desc.pointer("/node/contentDocument") else {
                return Ok(Vec::new());
            };
            return Ok(find_pierced_backend_node_ids(doc, query));
        }
        let doc = self.cdp.call("DOM.getDocument", json!({
            "depth": -1,
            "pierce": true
        })).await?;
        let Some(root) = doc.get("root") else {
            return Ok(Vec::new());
        };
        Ok(find_pierced_backend_node_ids(root, query))
    }

    /// Walks the CDP pierced DOM tree for literal text (supporting `#shadow-root (closed)` without comma-splitting).
    async fn pierce_find_text_ids(&self, text: &str, exact: bool) -> DriverResult<Vec<i64>> {
        if let Some(fid) = self.frame_id() {
            let owner = self.cdp.call("DOM.getFrameOwner", json!({ "frameId": fid })).await?;
            let Some(owner_nid) = owner.get("backendNodeId").and_then(|v| v.as_i64()) else {
                return Ok(Vec::new());
            };
            let desc = self.cdp.call("DOM.describeNode", json!({
                "backendNodeId": owner_nid,
                "depth": -1,
                "pierce": true
            })).await?;
            let Some(doc) = desc.pointer("/node/contentDocument") else {
                return Ok(Vec::new());
            };
            return Ok(find_pierced_text_backend_node_ids(doc, text, exact));
        }
        let doc = self.cdp.call("DOM.getDocument", json!({
            "depth": -1,
            "pierce": true
        })).await?;
        let Some(root) = doc.get("root") else {
            return Ok(Vec::new());
        };
        Ok(find_pierced_text_backend_node_ids(root, text, exact))
    }

    pub async fn ele(&self, query: &str, timeout_ms: u64) -> DriverResult<Option<(i64, Value)>> {
        let expr = sel_expr(query);
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            if let Ok(res) = self.eval_raw(&expr, false).await {
                if let Some(object_id) = res.pointer("/result/objectId").and_then(|v| v.as_str()) {
                    return Ok(Some(self.describe_and_release_object(object_id).await?));
                }
            }
            if let Ok(ids) = self.pierce_find_ids(query).await {
                if let Some(&nid) = ids.first() {
                    if let Ok(node) = self.describe_backend_node(nid).await {
                        return Ok(Some(node));
                    }
                }
            }
            if timeout_ms == 0 || Instant::now() >= deadline {
                return Ok(None);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn eles(&self, query: &str, timeout_ms: u64) -> DriverResult<Vec<(i64, Value)>> {
        let expr = sel_all_expr(query);
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            if let Ok(res) = self.eval_raw(&expr, false).await {
                if let Some(arr_id) = res.pointer("/result/objectId").and_then(|v| v.as_str()) {
                    let nodes = self.extract_array_nodes(arr_id).await?;
                    if !nodes.is_empty() {
                        return Ok(nodes);
                    }
                }
            }
            if let Ok(ids) = self.pierce_find_ids(query).await {
                if !ids.is_empty() {
                    let futs: Vec<_> = ids.into_iter().map(|nid| self.describe_backend_node(nid)).collect();
                    let nodes: Vec<_> = futures_util::future::join_all(futs)
                        .await
                        .into_iter()
                        .flatten()
                        .collect();
                    if !nodes.is_empty() {
                        return Ok(nodes);
                    }
                }
            }
            if timeout_ms == 0 || Instant::now() >= deadline {
                return Ok(Vec::new());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn ele_child(&self, parent_backend_node_id: i64, query: &str) -> DriverResult<Option<(i64, Value)>> {
        let parent_oid = self.resolve_node(parent_backend_node_id).await?;
        let (fn_decl, arg_val) = child_sel_fn(query);
        let res = self.cdp.call("Runtime.callFunctionOn", json!({
            "objectId": parent_oid,
            "functionDeclaration": fn_decl,
            "arguments": [{ "value": arg_val }],
            "returnByValue": false
        })).await;
        self.release_object(&parent_oid).await;
        let res = res?;
        if let Some(child_oid) = res.pointer("/result/objectId").and_then(|v| v.as_str()) {
            return Ok(Some(self.describe_and_release_object(child_oid).await?));
        }
        // Fallback: pierce closed shadow roots attached under parent_backend_node_id
        if let Ok(desc) = self.cdp.call("DOM.describeNode", json!({
            "backendNodeId": parent_backend_node_id,
            "depth": -1,
            "pierce": true
        })).await {
            if let Some(node) = desc.get("node") {
                if let Some(nid) = find_pierced_backend_node_ids(node, query)
                    .into_iter()
                    .find(|&id| id != parent_backend_node_id)
                {
                    if let Ok(found) = self.describe_backend_node(nid).await {
                        return Ok(Some(found));
                    }
                }
            }
        }
        Ok(None)
    }

    pub async fn eles_child(&self, parent_backend_node_id: i64, query: &str) -> DriverResult<Vec<(i64, Value)>> {
        let parent_oid = self.resolve_node(parent_backend_node_id).await?;
        let (fn_decl, arg_val) = child_sel_all_fn(query);
        let res = self.cdp.call("Runtime.callFunctionOn", json!({
            "objectId": parent_oid,
            "functionDeclaration": fn_decl,
            "arguments": [{ "value": arg_val }],
            "returnByValue": false
        })).await;
        self.release_object(&parent_oid).await;
        let res = res?;
        if let Some(arr_oid) = res.pointer("/result/objectId").and_then(|v| v.as_str()) {
            let nodes = self.extract_array_nodes(arr_oid).await?;
            if !nodes.is_empty() {
                return Ok(nodes);
            }
        }
        if let Ok(desc) = self.cdp.call("DOM.describeNode", json!({
            "backendNodeId": parent_backend_node_id,
            "depth": -1,
            "pierce": true
        })).await {
            if let Some(node) = desc.get("node") {
                let ids: Vec<i64> = find_pierced_backend_node_ids(node, query)
                    .into_iter()
                    .filter(|&id| id != parent_backend_node_id)
                    .collect();
                if !ids.is_empty() {
                    let futs: Vec<_> = ids.into_iter().map(|nid| self.describe_backend_node(nid)).collect();
                    return Ok(futures_util::future::join_all(futs).await.into_iter().flatten().collect());
                }
            }
        }
        Ok(Vec::new())
    }

    // ───────────────────────── Iframes & Downloads ─────────────────────────

    /// Locates an `<iframe>` using Smart Locators (including inside closed shadow roots) and returns a scoped `Tab` controller
    /// (supports same-origin, `srcdoc`, nested iframes, and cross-origin OOPIF targets).
    pub async fn iframe(&self, selector: &str, timeout_ms: u64) -> DriverResult<Tab> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let expr = sel_expr(selector);
        let desc = loop {
            if let Ok(res) = self.eval_raw(&expr, false).await {
                if let Some(object_id) = res.pointer("/result/objectId").and_then(|v| v.as_str()) {
                    let d = self.cdp.call("DOM.describeNode", json!({ "objectId": object_id })).await;
                    self.release_object(object_id).await;
                    break d?;
                }
            }
            if let Ok(ids) = self.pierce_find_ids(selector).await {
                if let Some(&nid) = ids.first() {
                    break self.cdp.call("DOM.describeNode", json!({ "backendNodeId": nid })).await?;
                }
            }
            if Instant::now() >= deadline {
                return Err(DriverError::Timeout(format!("Chờ iframe '{}' quá {}ms", selector, timeout_ms)));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };

        let fid = desc
            .pointer("/node/frameId")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| DriverError::InvalidInput(format!("Phần tử '{}' không phải là <iframe>", selector)))?;

        // Check if Chromium placed this iframe in an Out-of-Process IFrame (OOPIF) target
        if let Ok(targets) = self.cdp.call_browser("Target.getTargets", json!({})).await {
            let is_oopif = targets
                .get("targetInfos")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter().any(|t| {
                        t.get("targetId").and_then(|v| v.as_str()) == Some(fid.as_str())
                            && t.get("type").and_then(|v| v.as_str()) == Some("iframe")
                    })
                })
                .unwrap_or(false);

            if is_oopif {
                let attached = self
                    .cdp
                    .call_browser("Target.attachToTarget", json!({ "targetId": fid, "flatten": true }))
                    .await?;
                if let Some(sid) = attached.get("sessionId").and_then(|v| v.as_str()) {
                    let child_session = self.cdp.connection().session(sid.to_string());
                    let mut child_tab = Tab::new(
                        fid.clone(),
                        child_session,
                        self.proxy.clone(),
                        self.browser_context_id.clone(),
                    )
                    .await?;
                    let mut anc = self.oopif_ancestors.clone();
                    for parent_fid in &self.frame_chain {
                        anc.push((Arc::clone(&self.cdp), parent_fid.clone()));
                    }
                    anc.push((Arc::clone(&self.cdp), fid));
                    child_tab.top_cdp = Some(
                        self.top_cdp
                            .clone()
                            .unwrap_or_else(|| Arc::clone(&self.cdp)),
                    );
                    child_tab.oopif_ancestors = anc;
                    child_tab.detach_on_drop = true;
                    if let Some(cfg) = self.adblock_config.lock().ok().and_then(|g| g.clone()) {
                        let _ = child_tab.set_adblock(Some(cfg.for_tab())).await;
                    }
                    return Ok(child_tab);
                }
            }
        }

        // In-process iframe (same-origin, srcdoc, data:, or non-isolated cross-origin): scope via isolated world + owner offset
        let mut chain = self.frame_chain.clone();
        chain.push(fid);
        Ok(Tab {
            target_id: self.target_id.clone(),
            cdp: Arc::clone(&self.cdp),
            rt: self.rt.clone(),
            proxy: self.proxy.clone(),
            browser_context_id: self.browser_context_id.clone(),
            frame_chain: chain,
            top_cdp: self.top_cdp.clone(),
            oopif_ancestors: self.oopif_ancestors.clone(),
            detach_on_drop: false,
            mouse: StdMutex::new(None),
            last_remote_ip: StdMutex::new(None),
            dialog_task: StdMutex::new(None),
            auth_task: StdMutex::new(None),
            proxy_auth_creds: StdMutex::new(None),
            adblock_config: StdMutex::new(None),
            cosmetic_script_id: Arc::new(AsyncMutex::new(None)),
            ios_script_id: Arc::new(AsyncMutex::new(None)),
            prepared_cosmetic_host: Arc::new(StdMutex::new(None)),
            last_cosmetic_meta: Arc::new(StdMutex::new((false, HashSet::new()))),
            needs_dom_domain_css: Arc::new(AtomicBool::new(false)),
            last_doc_url: Arc::new(StdMutex::new(String::new())),
            fetch_suspended_for_route: StdMutex::new(false),
            overlay_enabled: Arc::new(AtomicBool::new(false)),
            overlay_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        })
    }

    /// Lists all frames in this tab's frame tree (`id`, `parent_id`, `name`, `url`).
    pub async fn frames(&self) -> DriverResult<Value> {
        fn collect(node: &Value, out: &mut Vec<Value>) {
            if let Some(f) = node.get("frame") {
                out.push(json!({
                    "id": f.get("id").unwrap_or(&Value::Null),
                    "parent_id": f.get("parentId").unwrap_or(&Value::Null),
                    "name": f.get("name").unwrap_or(&Value::Null),
                    "url": f.get("url").unwrap_or(&Value::Null),
                }));
            }
            if let Some(children) = node.get("childFrames").and_then(|v| v.as_array()) {
                for child in children {
                    collect(child, out);
                }
            }
        }
        let tree = self.cdp.call("Page.getFrameTree", json!({})).await?;
        let mut list = Vec::new();
        if let Some(root) = tree.get("frameTree") {
            collect(root, &mut list);
        }
        Ok(Value::Array(list))
    }

    /// Configures Chromium's download directory and enables download progress events.
    pub async fn set_download_dir(&self, download_dir: &str) -> DriverResult<String> {
        let dir_path = Path::new(download_dir);
        std::fs::create_dir_all(dir_path)
            .map_err(|e| DriverError::Io(format!("Không thể tạo thư mục tải về '{}': {}", download_dir, e)))?;
        let abs = std::fs::canonicalize(dir_path)
            .map_err(|e| DriverError::Io(format!("Đường dẫn không hợp lệ '{}': {}", download_dir, e)))?;
        let clean = abs.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        let mut params = Map::new();
        params.insert("behavior".into(), json!("allow"));
        params.insert("downloadPath".into(), json!(clean));
        params.insert("eventsEnabled".into(), json!(true));
        if let Some(ref cid) = self.browser_context_id {
            params.insert("browserContextId".into(), json!(cid));
        }
        self.cdp
            .call_browser("Browser.setDownloadBehavior", Value::Object(params))
            .await?;
        Ok(clean)
    }

    /// Configures download dir, awaits the next file download to finish, and returns `{guid, url, filename, path, total_bytes, state}`.
    pub async fn wait_for_download(&self, download_dir: &str, timeout_ms: u64) -> DriverResult<Value> {
        // Subscribe BEFORE setting download behavior so no fast download event is missed
        let mut rx = self.cdp.subscribe_all();
        let abs_dir = self.set_download_dir(download_dir).await?;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);

        let mut guid = String::new();
        let mut url = String::new();
        let mut filename = String::new();

        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(remaining, rx.recv()).await {
                Ok(Ok(ev)) => {
                    if ev.method == "_internal.wsClosed" {
                        return Err(DriverError::Connection("Kết nối CDP đã đóng trong khi chờ tải file".to_string()));
                    }
                    if ev.method == "Browser.downloadWillBegin" || ev.method == "Page.downloadWillBegin" {
                        guid = ev.params.get("guid").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                        url = ev.params.get("url").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                        filename = ev
                            .params
                            .get("suggestedFilename")
                            .and_then(|v| v.as_str())
                            .unwrap_or("download")
                            .to_string();
                        break;
                    }
                }
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                _ => break,
            }
        }

        if guid.is_empty() {
            return Err(DriverError::Timeout(format!(
                "{}ms chờ trình duyệt bắt đầu tải file",
                timeout_ms
            )));
        }

        let mut total_bytes: f64 = 0.0;
        let mut received_bytes: f64 = 0.0;
        let mut final_state = String::new();
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(remaining, rx.recv()).await {
                Ok(Ok(ev)) => {
                    if ev.method == "_internal.wsClosed" {
                        return Err(DriverError::Connection("Kết nối CDP đã đóng trong khi tải file".to_string()));
                    }
                    if (ev.method == "Browser.downloadProgress" || ev.method == "Page.downloadProgress")
                        && ev.params.get("guid").and_then(|v| v.as_str()) == Some(guid.as_str())
                    {
                        if let Some(tb) = ev.params.get("totalBytes").and_then(|v| v.as_f64()) {
                            if tb > 0.0 {
                                total_bytes = tb;
                            }
                        }
                        if let Some(rb) = ev.params.get("receivedBytes").and_then(|v| v.as_f64()) {
                            received_bytes = rb;
                        }
                        if let Some(st) = ev.params.get("state").and_then(|v| v.as_str()) {
                            if st == "completed" || st == "canceled" {
                                final_state = st.to_string();
                                break;
                            }
                        }
                    }
                }
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                _ => break,
            }
        }

        if final_state == "canceled" {
            return Err(DriverError::Io(format!("Quá trình tải file '{}' đã bị huỷ", filename)));
        }
        if final_state != "completed" {
            return Err(DriverError::Timeout(format!(
                "{}ms chờ tải xong file '{}'",
                timeout_ms, filename
            )));
        }

        let final_bytes = if total_bytes > 0.0 { total_bytes } else { received_bytes };
        let full_path = Path::new(&abs_dir).join(&filename).to_string_lossy().to_string();
        Ok(json!({
            "guid": guid,
            "url": url,
            "filename": filename,
            "path": full_path,
            "total_bytes": final_bytes.max(0.0) as u64,
            "state": final_state
        }))
    }

    // ───────────────────────────── Forms ─────────────────────────────

    pub async fn select_option(&self, selector: &str, value: &str, timeout_ms: u64) -> DriverResult<()> {
        self.wait_for_selector(selector, timeout_ms, false).await?;
        let res = self.evaluate(&format!(
            "(() => {{ const el = {}; if (!el) return null; const v = {}; \
             const opt = Array.from(el.options ? el.options : []).find(o => o.value === v || o.text.trim() === v); \
             if (!opt) return false; el.value = opt.value; \
             el.dispatchEvent(new Event('input', {{ bubbles: true }})); \
             el.dispatchEvent(new Event('change', {{ bubbles: true }})); return true; }})()",
            sel_expr(selector), js_str(value)
        )).await?;
        match res {
            Value::Bool(true) => Ok(()),
            Value::Bool(false) => Err(DriverError::NotFound(format!("Option '{}' trong '{}'", value, selector))),
            _ => {
                if let Some(&nid) = self.pierce_find_ids(selector).await.unwrap_or_default().first() {
                    return self.select_option_node(nid, value).await;
                }
                Err(DriverError::NotFound(format!("Option '{}' trong '{}'", value, selector)))
            }
        }
    }

    pub async fn set_checked(&self, selector: &str, checked: bool, timeout_ms: u64) -> DriverResult<()> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        self.wait_for_selector(selector, timeout_ms, false).await?;
        loop {
            let mut nid_opt: Option<i64> = None;
            if let Ok(res) = self.eval_raw(&sel_expr(selector), false).await {
                if let Some(oid) = res.pointer("/result/objectId").and_then(|v| v.as_str()) {
                    if let Ok(desc) = self.cdp.call("DOM.describeNode", json!({ "objectId": oid })).await {
                        nid_opt = desc.pointer("/node/backendNodeId").and_then(|v| v.as_i64());
                    }
                    self.release_object(oid).await;
                }
            }
            if nid_opt.is_none() {
                nid_opt = self.pierce_find_ids(selector).await.unwrap_or_default().into_iter().next();
            }
            let last_err = if let Some(nid) = nid_opt {
                match self.check_node(nid, checked).await {
                    Ok(()) => return Ok(()),
                    Err(e) => e.to_string(),
                }
            } else {
                format!("Không tìm thấy '{}'", selector)
            };
            if Instant::now() >= deadline {
                return Err(DriverError::Timeout(format!(
                    "Chờ thiết lập trạng thái checkbox '{}' quá {}ms ({})",
                    selector, timeout_ms, last_err
                )));
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }

    pub async fn upload_file(&self, selector: &str, files: &[String], timeout_ms: u64) -> DriverResult<()> {
        self.wait_for_selector(selector, timeout_ms, false).await?;
        let mut abs = Vec::with_capacity(files.len());
        for f in files {
            let p = std::fs::canonicalize(Path::new(f))
                .map_err(|e| DriverError::Io(format!("File không tồn tại '{}': {}", f, e)))?;
            abs.push(p.to_string_lossy().trim_start_matches(r"\\?\").to_string());
        }
        const CLEAR_FILE_INPUT_FN: &str = "function() { \
            const had = Boolean(this.files && this.files.length > 0); \
            this.value = ''; \
            if (this.files && this.files.length > 0) { \
                try { this.files = new DataTransfer().files; } catch (e) {} \
            } \
            if (had) { \
                this.dispatchEvent(new Event('input', { bubbles: true })); \
                this.dispatchEvent(new Event('change', { bubbles: true })); \
            } \
        }";
        if let Ok(res) = self.eval_raw(&sel_expr(selector), false).await {
            if let Some(object_id) = res.pointer("/result/objectId").and_then(|v| v.as_str()) {
                let out = if abs.is_empty() {
                    // Chromium treats `DOM.setFileInputFiles({ files: [] })` as a cancelled picker dialog
                    // and leaves previous files intact; clear via DOM `value = ''` + synthetic events instead.
                    self.cdp
                        .call(
                            "Runtime.callFunctionOn",
                            json!({
                                "objectId": object_id,
                                "functionDeclaration": CLEAR_FILE_INPUT_FN,
                                "returnByValue": true
                            }),
                        )
                        .await
                } else {
                    self.cdp
                        .call("DOM.setFileInputFiles", json!({ "files": abs, "objectId": object_id }))
                        .await
                };
                self.release_object(object_id).await;
                return out.map(|_| ());
            }
        }
        if let Some(&nid) = self.pierce_find_ids(selector).await.unwrap_or_default().first() {
            if abs.is_empty() {
                return self.call_on_node(nid, CLEAR_FILE_INPUT_FN, vec![]).await.map(|_| ());
            }
            return self
                .cdp
                .call("DOM.setFileInputFiles", json!({ "files": abs, "backendNodeId": nid }))
                .await
                .map(|_| ());
        }
        Err(DriverError::NotFound(format!("Không lấy được phần tử file input '{}'", selector)))
    }

    // ───────────────────────────── Scrolling ─────────────────────────────

    pub async fn scroll_by(&self, dx: f64, dy: f64) -> DriverResult<()> {
        if !dx.is_finite() || !dy.is_finite() {
            return Err(DriverError::InvalidInput("Toạ độ cuộn dx/dy phải là số hữu hạn".to_string()));
        }
        self.ensure_input_active().await;
        let vp = self.evaluate("({ w: innerWidth, h: innerHeight })").await?;
        let cx = vp.get("w").and_then(|v| v.as_f64()).unwrap_or(800.0) / 2.0;
        let cy = vp.get("h").and_then(|v| v.as_f64()).unwrap_or(600.0) / 2.0;
        let ticks = ((dx.abs().max(dy.abs()) / 120.0).ceil() as i64).max(1);
        for _ in 0..ticks {
            self.cdp.call("Input.dispatchMouseEvent", json!({
                "type": "mouseWheel", "x": cx, "y": cy,
                "deltaX": dx / ticks as f64, "deltaY": dy / ticks as f64
            })).await?;
            tokio::time::sleep(jitter(25, 25)).await;
        }
        Ok(())
    }

    pub async fn scroll_to_bottom(&self, step: f64, pause_ms: u64, max_rounds: u32) -> DriverResult<()> {
        let mut stalled = 0;
        let mut last_h: Option<f64> = None;
        for _ in 0..max_rounds {
            self.scroll_by(0.0, step).await?;
            tokio::time::sleep(Duration::from_millis(pause_ms)).await;
            let s = self.evaluate("({ y: scrollY + innerHeight, h: document.documentElement.scrollHeight })").await?;
            let y = s.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let h = s.get("h").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if y + 2.0 >= h {
                if last_h == Some(h) {
                    stalled += 1;
                    if stalled >= 2 {
                        break;
                    }
                } else {
                    stalled = 0;
                }
            }
            last_h = Some(h);
        }
        Ok(())
    }

    pub async fn scroll_to_top(&self) -> DriverResult<()> {
        self.evaluate("window.scrollTo({ top: 0, behavior: 'instant' })").await.map(|_| ())
    }

    pub async fn scroll_into_view(&self, selector: &str, timeout_ms: u64) -> DriverResult<()> {
        self.wait_for_selector(selector, timeout_ms, false).await?;
        let ok = self
            .evaluate(&format!(
                "(() => {{ const el = {}; if (!el) return false; el.scrollIntoView({{ block: 'center', behavior: 'instant' }}); return true; }})()",
                sel_expr(selector)
            ))
            .await?;
        if ok == Value::Bool(true) {
            return Ok(());
        }
        if let Some(&nid) = self.pierce_find_ids(selector).await.unwrap_or_default().first() {
            return self.scroll_into_view_node(nid).await;
        }
        Err(DriverError::NotFound(selector.to_string()))
    }

    // ───────────────────────────── Emulation ─────────────────────────────

    pub async fn set_viewport(&self, width: i64, height: i64, scale: f64, mobile: bool) -> DriverResult<()> {
        self.cdp.call("Emulation.setDeviceMetricsOverride", json!({
            "width": width, "height": height, "deviceScaleFactor": scale, "mobile": mobile
        })).await.map(|_| ())
    }

    pub async fn clear_viewport(&self) -> DriverResult<()> {
        self.cdp.call("Emulation.clearDeviceMetricsOverride", json!({})).await.map(|_| ())
    }

    pub async fn set_user_agent(
        &self,
        ua: &str,
        accept_language: Option<&str>,
        platform: Option<&str>,
    ) -> DriverResult<()> {
        self.set_user_agent_with_metadata(ua, accept_language, platform, None)
            .await
    }

    pub async fn set_user_agent_with_metadata(
        &self,
        ua: &str,
        accept_language: Option<&str>,
        platform: Option<&str>,
        user_agent_metadata: Option<&Value>,
    ) -> DriverResult<()> {
        let mut p = Map::new();
        p.insert("userAgent".into(), json!(ua));
        if let Some(l) = accept_language {
            // CDP `acceptLanguage` expects comma-separated language tags without `;q=` weights
            // (Chromium appends `;q=0.9` itself; passing `;q=` produces malformed `fr;q=0.9;q=0.9`).
            let clean_lang: Vec<&str> = l
                .split(',')
                .map(|tok| tok.split(';').next().unwrap_or("").trim())
                .filter(|s| !s.is_empty())
                .collect();
            if !clean_lang.is_empty() {
                p.insert("acceptLanguage".into(), json!(clean_lang.join(",")));
            }
        }
        if let Some(pl) = platform {
            p.insert("platform".into(), json!(pl));
        }
        if let Some(meta) = user_agent_metadata {
            if !meta.is_null() {
                p.insert("userAgentMetadata".into(), meta.clone());
            }
        }
        let method = if user_agent_metadata.is_some() {
            "Emulation.setUserAgentOverride"
        } else {
            "Network.setUserAgentOverride"
        };
        self.cdp.call(method, Value::Object(p)).await.map(|_| ())
    }

    /// Enables or disables CDP touch emulation (`navigator.maxTouchPoints` and optional mouse-to-touch).
    pub async fn set_touch_emulation(
        &self,
        enabled: bool,
        max_touch_points: u32,
        emit_touch_for_mouse: bool,
        configuration: &str,
    ) -> DriverResult<()> {
        let cfg = match configuration.trim().to_ascii_lowercase().as_str() {
            "" | "mobile" => "mobile",
            "desktop" => "desktop",
            other => {
                return Err(DriverError::InvalidInput(format!(
                    "configuration không hợp lệ '{other}' (hỗ trợ 'mobile' hoặc 'desktop')"
                )));
            }
        };
        if enabled {
            self.cdp
                .call(
                    "Emulation.setTouchEmulationEnabled",
                    json!({
                        "enabled": true,
                        "maxTouchPoints": max_touch_points.max(1)
                    }),
                )
                .await?;
            let _ = self
                .cdp
                .call(
                    "Emulation.setEmitTouchEventsForMouse",
                    json!({
                        "enabled": emit_touch_for_mouse,
                        "configuration": cfg
                    }),
                )
                .await;
        } else {
            let _ = self
                .cdp
                .call(
                    "Emulation.setEmitTouchEventsForMouse",
                    json!({ "enabled": false, "configuration": "desktop" }),
                )
                .await;
            self.cdp
                .call(
                    "Emulation.setTouchEmulationEnabled",
                    json!({ "enabled": false }),
                )
                .await?;
        }
        Ok(())
    }

    /// Emulates a complete Android Chrome mobile device on this tab: portrait/landscape screen &
    /// viewport metrics, DPR, touch emulation (`maxTouchPoints`), and version-matched Android UA +
    /// Client Hints (`Sec-CH-UA-Mobile: ?1`, `Sec-CH-UA-Platform: "Android"`, `model`, GREASE).
    #[allow(clippy::too_many_arguments)]
    pub async fn emulate_android(
        &self,
        width: i64,
        height: i64,
        scale: f64,
        model: &str,
        android_version: &str,
        max_touch_points: u32,
        accept_language: Option<&str>,
        emit_touch_for_mouse: bool,
    ) -> DriverResult<()> {
        if width <= 0 || height <= 0 || scale <= 0.0 {
            return Err(DriverError::InvalidInput(
                "width, height và scale phải > 0".to_string(),
            ));
        }
        let orientation = if width <= height {
            json!({ "type": "portraitPrimary", "angle": 0 })
        } else {
            json!({ "type": "landscapePrimary", "angle": 90 })
        };
        self.cdp
            .call(
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": width,
                    "height": height,
                    "deviceScaleFactor": scale,
                    "mobile": true,
                    "screenWidth": width,
                    "screenHeight": height,
                    "screenOrientation": orientation
                }),
            )
            .await?;

        self.set_touch_emulation(true, max_touch_points, emit_touch_for_mouse, "mobile")
            .await?;

        let product = self
            .cdp
            .call_browser("Browser.getVersion", json!({}))
            .await
            .ok()
            .and_then(|v| v.get("product").and_then(|p| p.as_str()).map(str::to_string));

        let ua_params = crate::browser::build_android_ua_override(
            product.as_deref(),
            model,
            android_version,
            accept_language,
        );
        self.cdp
            .connection()
            .set_worker_ua_override(&self.target_id, Some(ua_params.clone()));
        self.cdp
            .call("Emulation.setUserAgentOverride", ua_params)
            .await?;
        Ok(())
    }

    /// Emulates an iPhone iOS Safari mobile device on this tab: portrait/landscape screen &
    /// viewport metrics, DPR, touch emulation (`maxTouchPoints`), and iOS Safari UA +
    /// `navigator.platform = "iPhone"` (propagated to Web Workers too).
    #[allow(clippy::too_many_arguments)]
    pub async fn emulate_ios(
        &self,
        width: i64,
        height: i64,
        scale: f64,
        ios_version: &str,
        max_touch_points: u32,
        accept_language: Option<&str>,
        emit_touch_for_mouse: bool,
    ) -> DriverResult<()> {
        if width <= 0 || height <= 0 || scale <= 0.0 {
            return Err(DriverError::InvalidInput(
                "width, height và scale phải > 0".to_string(),
            ));
        }
        let orientation = if width <= height {
            json!({ "type": "portraitPrimary", "angle": 0 })
        } else {
            json!({ "type": "landscapePrimary", "angle": 90 })
        };
        self.cdp
            .call(
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": width,
                    "height": height,
                    "deviceScaleFactor": scale,
                    "mobile": true,
                    "screenWidth": width,
                    "screenHeight": height,
                    "screenOrientation": orientation
                }),
            )
            .await?;

        self.set_touch_emulation(true, max_touch_points, emit_touch_for_mouse, "mobile")
            .await?;

        let ua_params = crate::browser::build_ios_ua_override(ios_version, accept_language);
        self.cdp
            .connection()
            .set_worker_ua_override(&self.target_id, Some(ua_params.clone()));
        self.cdp
            .call("Emulation.setUserAgentOverride", ua_params)
            .await?;

        // iOS Safari (WebKit) does not expose Blink's `navigator.deviceMemory` or `window.chrome`.
        // Deleting those configurable properties avoids `CHR_MEMORY` and `hasInconsistentChromeObject`
        // mismatches without injecting any getter wrapper (`Function.prototype.toString` stays clean).
        const IOS_SAFARI_PARITY_JS: &str =
            "try { delete Navigator.prototype.deviceMemory; } catch (_) {} try { delete window.chrome; } catch (_) {}";
        {
            let mut slot = self.ios_script_id.lock().await;
            if let Some(prev) = slot.take() {
                let _ = self.remove_init_script(&prev).await;
            }
            if let Ok(id) = self.add_init_script(IOS_SAFARI_PARITY_JS, false, None).await {
                if !id.is_empty() {
                    *slot = Some(id);
                }
            }
        }
        let _ = self.evaluate(IOS_SAFARI_PARITY_JS).await;
        Ok(())
    }

    /// Reversibly clears mobile (Android / iOS) emulation (touch, device metrics, and UA/Client Hints).
    pub async fn clear_android_emulation(&self) -> DriverResult<()> {
        self.cdp.connection().set_worker_ua_override(&self.target_id, None);
        {
            let mut slot = self.ios_script_id.lock().await;
            if let Some(id) = slot.take() {
                let _ = self.remove_init_script(&id).await;
            }
        }
        let _ = self.set_touch_emulation(false, 1, false, "desktop").await;
        let _ = self.clear_viewport().await;
        let _ = self
            .cdp
            .call("Emulation.setUserAgentOverride", json!({ "userAgent": "" }))
            .await;
        Ok(())
    }

    pub async fn set_timezone(&self, timezone_id: &str) -> DriverResult<()> {
        self.cdp.call("Emulation.setTimezoneOverride", json!({ "timezoneId": timezone_id })).await.map(|_| ())
    }

    pub async fn set_locale(&self, locale: &str) -> DriverResult<()> {
        self.cdp.call("Emulation.setLocaleOverride", json!({ "locale": locale })).await.map(|_| ())
    }

    pub async fn set_geolocation(&self, latitude: f64, longitude: f64, accuracy: f64) -> DriverResult<()> {
        let _ = self.grant_permissions(&["geolocation".to_string()], None).await;
        self.cdp.call("Emulation.setGeolocationOverride", json!({
            "latitude": latitude, "longitude": longitude, "accuracy": accuracy
        })).await.map(|_| ())
    }

    /// Grants browser permissions (`"clipboard-read"`, `"clipboard-write"`, `"notifications"`, `"geolocation"`, etc.)
    /// via `Browser.grantPermissions`, scoped to this tab's `BrowserContext` when present.
    pub async fn grant_permissions(&self, permissions: &[String], origin: Option<&str>) -> DriverResult<()> {
        let mapped: Vec<String> = permissions
            .iter()
            .map(|p| match p.as_str() {
                "clipboard-read" => "clipboardReadWrite".to_string(),
                "clipboard-write" => "clipboardSanitizedWrite".to_string(),
                "microphone" => "audioCapture".to_string(),
                "camera" => "videoCapture".to_string(),
                "midi-sysex" => "midiSysex".to_string(),
                "background-sync" => "backgroundSync".to_string(),
                other => other.to_string(),
            })
            .collect();

        let mut params = Map::new();
        params.insert("permissions".into(), json!(mapped));
        if let Some(orig) = origin {
            params.insert("origin".into(), json!(orig));
        } else if let Ok(cur) = self.evaluate_string("location.origin").await {
            if cur.starts_with("http://") || cur.starts_with("https://") {
                params.insert("origin".into(), json!(cur));
            }
        }
        if let Some(ref cid) = self.browser_context_id {
            params.insert("browserContextId".into(), json!(cid));
        }
        self.cdp
            .call_browser("Browser.grantPermissions", Value::Object(params))
            .await
            .map(|_| ())
    }

    /// Returns the OS browser window bounds and state (`normal`/`minimized`/`maximized`/`fullscreen`) for this tab.
    pub async fn get_window_bounds(&self) -> DriverResult<Value> {
        let res = self
            .cdp
            .call_browser("Browser.getWindowForTarget", json!({ "targetId": self.target_id }))
            .await?;
        let wid = res.get("windowId").and_then(|v| v.as_i64()).unwrap_or(0);
        let bounds = res.get("bounds").cloned().unwrap_or_else(|| json!({}));
        Ok(json!({
            "window_id": wid,
            "left": bounds.get("left").cloned().unwrap_or(Value::Null),
            "top": bounds.get("top").cloned().unwrap_or(Value::Null),
            "width": bounds.get("width").cloned().unwrap_or(Value::Null),
            "height": bounds.get("height").cloned().unwrap_or(Value::Null),
            "state": bounds.get("windowState").cloned().unwrap_or_else(|| json!("normal")),
        }))
    }

    /// Resizes, moves, or changes OS window state (`"normal"`, `"minimized"`, `"maximized"`, `"fullscreen"`).
    pub async fn set_window_bounds(
        &self,
        width: Option<i64>,
        height: Option<i64>,
        left: Option<i64>,
        top: Option<i64>,
        state: Option<&str>,
    ) -> DriverResult<()> {
        let cur = self
            .cdp
            .call_browser("Browser.getWindowForTarget", json!({ "targetId": self.target_id }))
            .await?;
        let wid = cur
            .get("windowId")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| DriverError::Connection("Browser.getWindowForTarget không trả windowId".to_string()))?;

        let cur_state = cur
            .pointer("/bounds/windowState")
            .and_then(|v| v.as_str())
            .unwrap_or("normal");
        let has_geom = width.is_some() || height.is_some() || left.is_some() || top.is_some();

        if let Some(st) = state {
            if !matches!(st, "normal" | "minimized" | "maximized" | "fullscreen") {
                return Err(DriverError::InvalidInput(format!(
                    "Window state không hợp lệ '{}'; hỗ trợ normal, minimized, maximized, fullscreen",
                    st
                )));
            }
            if st != "normal" {
                self.cdp
                    .call_browser(
                        "Browser.setWindowBounds",
                        json!({ "windowId": wid, "bounds": { "windowState": st } }),
                    )
                    .await?;
                return Ok(());
            }
        }

        // CDP requires normal state before applying explicit width/height/left/top geometry
        if has_geom && cur_state != "normal" {
            self.cdp
                .call_browser(
                    "Browser.setWindowBounds",
                    json!({ "windowId": wid, "bounds": { "windowState": "normal" } }),
                )
                .await?;
        }

        let mut bounds = Map::new();
        if let Some(w) = width { bounds.insert("width".into(), json!(w)); }
        if let Some(h) = height { bounds.insert("height".into(), json!(h)); }
        if let Some(x) = left { bounds.insert("left".into(), json!(x)); }
        if let Some(y) = top { bounds.insert("top".into(), json!(y)); }
        if state == Some("normal") || bounds.is_empty() {
            bounds.insert("windowState".into(), json!("normal"));
        }

        self.cdp
            .call_browser(
                "Browser.setWindowBounds",
                json!({ "windowId": wid, "bounds": Value::Object(bounds) }),
            )
            .await
            .map(|_| ())
    }

    // ───────────────────────────── Network ─────────────────────────────

    pub async fn set_extra_headers(&self, headers: Value) -> DriverResult<()> {
        self.cdp.call("Network.setExtraHTTPHeaders", json!({ "headers": headers })).await.map(|_| ())
    }

    pub async fn block_urls(&self, patterns: &[String]) -> DriverResult<()> {
        self.cdp.call("Network.setBlockedURLs", json!({ "urls": patterns })).await.map(|_| ())
    }

    pub async fn set_cache_disabled(&self, disabled: bool) -> DriverResult<()> {
        self.cdp.call("Network.setCacheDisabled", json!({ "cacheDisabled": disabled })).await.map(|_| ())
    }

    /// Matches `url` against either a `*`-wildcard glob or a plain substring pattern.
    fn url_matches_pattern(url: &str, pattern: &str) -> bool {
        if pattern.is_empty() || pattern == "*" {
            return true;
        }
        if !pattern.contains('*') {
            return url.contains(pattern);
        }
        let parts: Vec<&str> = pattern.split('*').collect();
        let mut rest = url;
        if let Some(first) = parts.first() {
            if !first.is_empty() {
                let Some(tail) = rest.strip_prefix(first) else {
                    return false;
                };
                rest = tail;
            }
        }
        for mid in &parts[1..parts.len().saturating_sub(1)] {
            if mid.is_empty() {
                continue;
            }
            let Some(pos) = rest.find(mid) else {
                return false;
            };
            rest = &rest[pos + mid.len()..];
        }
        if parts.len() > 1 {
            if let Some(last) = parts.last() {
                if !last.is_empty() {
                    return rest.ends_with(last);
                }
            }
        }
        true
    }

    /// Awaits a network response matching a URL substring or `*`-glob, waits for body transfer completion, and retrieves status/headers/body.
    pub async fn wait_for_response(&self, url_pattern: &str, timeout_ms: u64) -> DriverResult<Value> {
        let mut rx = self.cdp.subscribe();
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut matched_req_id = None;
        let mut matched_resp = None;

        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(remaining, rx.recv()).await {
                Ok(Ok((method, params))) => {
                    if method == "Network.responseReceived" {
                        if let Some(resp) = params.get("response") {
                            if let Some(u) = resp.get("url").and_then(|v| v.as_str()) {
                                if Self::url_matches_pattern(u, url_pattern) {
                                    let req_id = params.get("requestId").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                    matched_req_id = Some(req_id);
                                    matched_resp = Some(resp.clone());
                                    break;
                                }
                            }
                        }
                    }
                }
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                _ => break,
            }
        }

        let (req_id, resp) = match (matched_req_id, matched_resp) {
            (Some(id), Some(r)) => (id, r),
            _ => {
                return Err(DriverError::Timeout(format!(
                    "{}ms chờ response matching '{}'",
                    timeout_ms, url_pattern
                )));
            }
        };

        let finish_deadline = deadline.min(Instant::now() + Duration::from_secs(5));
        while Instant::now() < finish_deadline {
            let remaining = finish_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(remaining, rx.recv()).await {
                Ok(Ok((method, params))) => {
                    if (method == "Network.loadingFinished" || method == "Network.loadingFailed")
                        && params.get("requestId").and_then(|v| v.as_str()) == Some(req_id.as_str())
                    {
                        break;
                    }
                }
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                _ => break,
            }
        }

        let (body_val, base64_encoded) = match self.cdp.call("Network.getResponseBody", json!({ "requestId": req_id })).await {
            Ok(res) => {
                let is_b64 = res.get("base64Encoded").and_then(|v| v.as_bool()).unwrap_or(false);
                match res.get("body").and_then(|v| v.as_str()) {
                    Some(raw) if is_b64 => match BASE64_STANDARD.decode(raw) {
                        Ok(bytes) => match String::from_utf8(bytes) {
                            Ok(utf8) => (Value::String(utf8), false),
                            Err(_) => (Value::String(raw.to_string()), true),
                        },
                        Err(_) => (Value::String(raw.to_string()), true),
                    },
                    Some(raw) => (Value::String(raw.to_string()), false),
                    None => (Value::Null, false),
                }
            }
            Err(_) => (Value::Null, false),
        };

        Ok(json!({
            "url": resp.get("url").unwrap_or(&Value::Null),
            "status": resp.get("status").unwrap_or(&Value::Null),
            "headers": resp.get("headers").unwrap_or(&Value::Null),
            "mime_type": resp.get("mimeType").unwrap_or(&Value::Null),
            "body": body_val,
            "base64_encoded": base64_encoded
        }))
    }

    fn extract_header_ci<'a>(headers: &'a Value, name: &str) -> Option<&'a str> {
        let map = headers.as_object()?;
        for (k, v) in map {
            if k.eq_ignore_ascii_case(name) {
                return v.as_str();
            }
        }
        None
    }

    async fn clear_cosmetic_init_script(&self) {
        let mut slot = self.cosmetic_script_id.lock().await;
        if let Some(id) = slot.take() {
            let _ = self
                .cdp
                .call(
                    "Page.removeScriptToEvaluateOnNewDocument",
                    json!({ "identifier": id }),
                )
                .await;
        }
        if let Ok(mut g) = self.prepared_cosmetic_host.lock() {
            *g = None;
        }
    }

    async fn prepare_cosmetic_for_navigation(&self, url: &str) {
        let Some(cfg) = self.adblock_config.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        if !cfg.cosmetic || !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        if let Ok(mut g) = self.last_doc_url.lock() {
            *g = url.to_string();
        }
        if cfg.is_domain_allowed(url) {
            self.clear_cosmetic_init_script().await;
            return;
        }
        let plan = cfg.engine.cosmetic_for_url(url);
        if let Ok(mut m) = self.last_cosmetic_meta.lock() {
            *m = (plan.generichide, plan.exceptions.clone());
        }
        self.needs_dom_domain_css.store(false, Ordering::SeqCst);
        Self::install_pre_doc_cosmetic(
            &self.cdp,
            &self.cosmetic_script_id,
            &self.prepared_cosmetic_host,
            &cfg,
            url,
            &plan,
        )
        .await;
    }

    async fn apply_cosmetic_to_live_page(&self, cfg: &AdblockConfig) {
        if !cfg.cosmetic {
            return;
        }
        let Ok(url) = self.current_url().await else {
            return;
        };
        if !(url.starts_with("http://") || url.starts_with("https://")) || cfg.is_domain_allowed(&url) {
            return;
        }
        if let Ok(mut g) = self.last_doc_url.lock() {
            *g = url.clone();
        }
        let plan = cfg.engine.cosmetic_for_url(&url);
        let mut combined_css = plan.css;
        if !plan.generichide {
            if let Ok(res) = self
                .cdp
                .call(
                    "Runtime.evaluate",
                    json!({ "expression": COLLECT_CLASSES_IDS_JS, "returnByValue": true }),
                )
                .await
            {
                let classes: Vec<String> = res
                    .pointer("/result/value/classes")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let ids: Vec<String> = res
                    .pointer("/result/value/ids")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                if let Some(gen_css) = cfg.engine.generic_hide_css(&classes, &ids, &plan.exceptions) {
                    if !combined_css.is_empty() {
                        combined_css.push('\n');
                    }
                    combined_css.push_str(&gen_css);
                }
            }
        }
        if !combined_css.is_empty() {
            let js = build_css_injector_js(&combined_css);
            let _ = self
                .cdp
                .call("Runtime.evaluate", json!({ "expression": js, "returnByValue": false }))
                .await;
            cfg.record_cosmetic();
        }
    }

    /// Spawns a lightweight `Page.domContentEventFired`-only cosmetic listener (never touches `Fetch`).
    /// Used when Python `tab.route()` owns `Fetch.enable` so cosmetic hiding keeps working seamlessly.
    fn spawn_cosmetic_only_task(&self, cfg: AdblockConfig) {
        let mut rx = self.cdp.subscribe();
        let cdp = Arc::clone(&self.cdp);
        let last_doc_url = Arc::clone(&self.last_doc_url);
        let last_cosmetic_meta = Arc::clone(&self.last_cosmetic_meta);
        let needs_dom_domain_css = Arc::clone(&self.needs_dom_domain_css);
        let handle = self.rt.spawn(async move {
            loop {
                let (method, _params) = match rx.recv().await {
                    Ok(ev) => ev,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                };
                if method == "Page.domContentEventFired" {
                    let doc_url = last_doc_url.lock().ok().map(|g| g.clone()).unwrap_or_default();
                    let (generichide, exceptions) = last_cosmetic_meta
                        .lock()
                        .ok()
                        .map(|g| (g.0, g.1.clone()))
                        .unwrap_or((false, HashSet::new()));
                    let need_domain = needs_dom_domain_css.swap(false, Ordering::SeqCst);
                    if (doc_url.starts_with("http://") || doc_url.starts_with("https://"))
                        && !cfg.is_domain_allowed(&doc_url)
                    {
                        let cdp_c = Arc::clone(&cdp);
                        let cfg_c = cfg.clone();
                        tokio::spawn(async move {
                            Self::inject_dom_cosmetics(
                                &cdp_c,
                                &cfg_c,
                                &doc_url,
                                generichide,
                                &exceptions,
                                need_domain,
                            )
                            .await;
                        });
                    }
                }
            }
        });
        if let Ok(mut g) = self.auth_task.lock() {
            if let Some(old) = g.replace(handle) {
                old.abort();
            }
        }
    }

    async fn inject_dom_cosmetics(
        cdp: &Arc<CdpSession>,
        cfg: &AdblockConfig,
        doc_url: &str,
        generichide: bool,
        exceptions: &HashSet<String>,
        include_domain_css: bool,
    ) {
        let mut combined_css = String::new();
        if include_domain_css {
            let plan = cfg.engine.cosmetic_for_url(doc_url);
            if !plan.css.is_empty() {
                combined_css.push_str(&plan.css);
            }
        }
        if !generichide {
            if let Ok(res) = cdp
                .call(
                    "Runtime.evaluate",
                    json!({
                        "expression": COLLECT_CLASSES_IDS_JS,
                        "returnByValue": true
                    }),
                )
                .await
            {
                let classes: Vec<String> = res
                    .pointer("/result/value/classes")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let ids: Vec<String> = res
                    .pointer("/result/value/ids")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                if let Some(gen_css) = cfg.engine.generic_hide_css(&classes, &ids, exceptions) {
                    if !combined_css.is_empty() {
                        combined_css.push('\n');
                    }
                    combined_css.push_str(&gen_css);
                }
            }
        }
        if !combined_css.is_empty() {
            let js = build_css_injector_js(&combined_css);
            let _ = cdp
                .call(
                    "Runtime.evaluate",
                    json!({
                        "expression": js,
                        "returnByValue": false
                    }),
                )
                .await;
            cfg.record_cosmetic();
        }
    }

    /// Synchronizes the pure-Rust Tokio `Fetch` + cosmetic loop for proxy auth and/or adblock.
    /// Automatically yields `Fetch` to Python `tab.route()` when `fetch_suspended_for_route` is set,
    /// while keeping cosmetic filtering active.
    async fn sync_fetch_handler(&self) -> DriverResult<()> {
        let suspended = self
            .fetch_suspended_for_route
            .lock()
            .map(|g| *g)
            .unwrap_or(false);
        let creds = self.proxy_auth_creds.lock().ok().and_then(|g| g.clone());
        let adblock = self.adblock_config.lock().ok().and_then(|g| g.clone());

        if suspended {
            if let Some(cfg) = adblock.filter(|c| c.cosmetic) {
                self.spawn_cosmetic_only_task(cfg);
            } else if let Ok(mut g) = self.auth_task.lock() {
                if let Some(h) = g.take() {
                    h.abort();
                }
            }
            return Ok(());
        }

        if creds.is_none() && adblock.is_none() {
            if let Ok(mut g) = self.auth_task.lock() {
                if let Some(h) = g.take() {
                    h.abort();
                }
            }
            self.clear_cosmetic_init_script().await;
            let _ = self.cdp.call("Fetch.disable", json!({})).await;
            return Ok(());
        }

        // Subscribe BEFORE aborting old task / calling Fetch.enable so zero events are missed
        // and no two tasks ever race on the same Fetch.requestPaused event.
        let mut rx = self.cdp.subscribe();
        if let Ok(mut g) = self.auth_task.lock() {
            if let Some(old) = g.take() {
                old.abort();
            }
        }
        let intercept_all = creds.is_some()
            || adblock.as_ref().map(|c| c.intercept_xhr).unwrap_or(false);
        let patterns = if intercept_all {
            json!([{ "urlPattern": "*", "requestStage": "Request" }])
        } else {
            // Exclude XHR & Fetch by default to prevent Chromium's DevToolsURLLoaderInterceptor
            // from stalling streaming POST APIs (e.g. YouTube Shorts reel_item_watch / reel_watch_sequence).
            json!([
                { "urlPattern": "*", "resourceType": "Document", "requestStage": "Request" },
                { "urlPattern": "*", "resourceType": "Script", "requestStage": "Request" },
                { "urlPattern": "*", "resourceType": "Image", "requestStage": "Request" },
                { "urlPattern": "*", "resourceType": "Stylesheet", "requestStage": "Request" },
                { "urlPattern": "*", "resourceType": "Media", "requestStage": "Request" },
                { "urlPattern": "*", "resourceType": "Font", "requestStage": "Request" },
                { "urlPattern": "*", "resourceType": "Ping", "requestStage": "Request" },
                { "urlPattern": "*", "resourceType": "Other", "requestStage": "Request" }
            ])
        };
        self.cdp
            .call(
                "Fetch.enable",
                json!({
                    "patterns": patterns,
                    "handleAuthRequests": creds.is_some()
                }),
            )
            .await?;

        let cdp = Arc::clone(&self.cdp);
        let main_target_id = self.target_id.clone();
        let last_doc_url = Arc::clone(&self.last_doc_url);
        let cosmetic_script_id = Arc::clone(&self.cosmetic_script_id);
        let prepared_cosmetic_host = Arc::clone(&self.prepared_cosmetic_host);
        let last_cosmetic_meta = Arc::clone(&self.last_cosmetic_meta);
        let needs_dom_domain_css = Arc::clone(&self.needs_dom_domain_css);

        let handle = tokio::spawn(async move {
            loop {
                let (method, params) = match rx.recv().await {
                    Ok(ev) => ev,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                };
                match method.as_str() {
                    "Fetch.requestPaused" => {
                        let Some(rid) = params
                            .get("requestId")
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                        else {
                            continue;
                        };
                        let cdp_c = Arc::clone(&cdp);
                        if let Some(ref cfg) = adblock {
                            let req = params.get("request").unwrap_or(&Value::Null);
                            let url = req
                                .get("url")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string();
                            let req_method = req
                                .get("method")
                                .and_then(|v| v.as_str())
                                .unwrap_or("GET")
                                .to_string();
                            let raw_res_type = params
                                .get("resourceType")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Other");
                            let req_frame_id = params
                                .get("frameId")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let headers = req.get("headers").unwrap_or(&Value::Null);
                            let sec_fetch_dest = Self::extract_header_ci(headers, "Sec-Fetch-Dest");
                            let referer = Self::extract_header_ci(headers, "Referer").unwrap_or("");

                            // In Chromium CDP Fetch.requestPaused, Sec-Fetch-Dest is added after interception;
                            // child iframes are reliably identified by `frameId != main_target_id`.
                            let is_subdoc = raw_res_type == "Document"
                                && ((!req_frame_id.is_empty() && req_frame_id != main_target_id)
                                    || sec_fetch_dest
                                        .map(|s| {
                                            s.eq_ignore_ascii_case("iframe")
                                                || s.eq_ignore_ascii_case("frame")
                                        })
                                        .unwrap_or(false));
                            let effective_res_type = if is_subdoc {
                                "SubDocument"
                            } else {
                                raw_res_type
                            };
                            let is_top_doc = raw_res_type == "Document" && !is_subdoc;

                            if is_top_doc && (url.starts_with("http://") || url.starts_with("https://")) {
                                if let Ok(mut g) = last_doc_url.lock() {
                                    *g = url.clone();
                                }
                            }

                            let source_url = if is_top_doc {
                                url.clone()
                            } else {
                                let stored = last_doc_url
                                    .lock()
                                    .ok()
                                    .map(|g| g.clone())
                                    .unwrap_or_default();
                                if !stored.is_empty() {
                                    stored
                                } else if !referer.is_empty() {
                                    referer.to_string()
                                } else {
                                    url.clone()
                                }
                            };

                            let action = cfg.check_cdp_request(
                                &url,
                                &source_url,
                                effective_res_type,
                                &req_method,
                            );

                            match action {
                                AdblockAction::Block => {
                                    tokio::spawn(async move {
                                        let _ = cdp_c
                                            .call(
                                                "Fetch.failRequest",
                                                json!({
                                                    "requestId": rid,
                                                    "errorReason": "BlockedByClient"
                                                }),
                                            )
                                            .await;
                                    });
                                }
                                AdblockAction::Redirect { mime, body_b64 } => {
                                    tokio::spawn(async move {
                                        let _ = cdp_c
                                            .call(
                                                "Fetch.fulfillRequest",
                                                json!({
                                                    "requestId": rid,
                                                    "responseCode": 200,
                                                    "responseHeaders": [
                                                        { "name": "Content-Type", "value": mime },
                                                        { "name": "Access-Control-Allow-Origin", "value": "*" }
                                                    ],
                                                    "body": body_b64
                                                }),
                                            )
                                            .await;
                                    });
                                }
                                AdblockAction::RewriteUrl { new_url } => {
                                    if is_top_doc {
                                        if let Ok(mut g) = last_doc_url.lock() {
                                            *g = new_url.clone();
                                        }
                                    }
                                    let cfg_c = cfg.clone();
                                    let script_slot = Arc::clone(&cosmetic_script_id);
                                    let host_slot = Arc::clone(&prepared_cosmetic_host);
                                    let meta_slot = Arc::clone(&last_cosmetic_meta);
                                    if is_top_doc && cfg.cosmetic && !cfg.is_domain_allowed(&new_url) {
                                        let new_host = extract_host(&new_url).unwrap_or("").to_ascii_lowercase();
                                        let already_armed = host_slot
                                            .lock()
                                            .ok()
                                            .and_then(|g| g.clone())
                                            .map(|h| h == new_host)
                                            .unwrap_or(false);
                                        if !already_armed {
                                            // Set synchronously BEFORE Fetch.continueRequest so fast DOMContentLoaded never misses domain CSS
                                            needs_dom_domain_css.store(true, Ordering::SeqCst);
                                        }
                                    }
                                    tokio::spawn(async move {
                                        let cont_fut = cdp_c.call(
                                            "Fetch.continueRequest",
                                            json!({ "requestId": rid, "url": new_url }),
                                        );
                                        if is_top_doc && cfg_c.cosmetic && !cfg_c.is_domain_allowed(&new_url) {
                                            let plan = cfg_c.engine.cosmetic_for_url(&new_url);
                                            if let Ok(mut m) = meta_slot.lock() {
                                                *m = (plan.generichide, plan.exceptions.clone());
                                            }
                                            let cos_fut = Self::install_pre_doc_cosmetic(
                                                &cdp_c,
                                                &script_slot,
                                                &host_slot,
                                                &cfg_c,
                                                &new_url,
                                                &plan,
                                            );
                                            let (_, _) = tokio::join!(cont_fut, cos_fut);
                                        } else {
                                            let _ = cont_fut.await;
                                        }
                                    });
                                }
                                AdblockAction::Allow => {
                                    if is_top_doc && cfg.cosmetic && !cfg.is_domain_allowed(&url) {
                                        let plan = cfg.engine.cosmetic_for_url(&url);
                                        if let Ok(mut m) = last_cosmetic_meta.lock() {
                                            *m = (plan.generichide, plan.exceptions.clone());
                                        }
                                        let cur_host = extract_host(&url).unwrap_or("").to_ascii_lowercase();
                                        let already_armed = prepared_cosmetic_host
                                            .lock()
                                            .ok()
                                            .and_then(|g| g.clone())
                                            .map(|h| h == cur_host)
                                            .unwrap_or(false);
                                        if !already_armed {
                                            // Set synchronously BEFORE Fetch.continueRequest so fast DOMContentLoaded never misses domain CSS
                                            needs_dom_domain_css.store(true, Ordering::SeqCst);
                                        }
                                        let cfg_c = cfg.clone();
                                        let script_slot = Arc::clone(&cosmetic_script_id);
                                        let host_slot = Arc::clone(&prepared_cosmetic_host);
                                        tokio::spawn(async move {
                                            // Always release Fetch.continueRequest concurrently so Page domain
                                            // commands can never deadlock behind a paused navigation request.
                                            let cont_fut = cdp_c.call(
                                                "Fetch.continueRequest",
                                                json!({ "requestId": rid }),
                                            );
                                            let cos_fut = Self::install_pre_doc_cosmetic(
                                                &cdp_c,
                                                &script_slot,
                                                &host_slot,
                                                &cfg_c,
                                                &url,
                                                &plan,
                                            );
                                            let (_, _) = tokio::join!(cont_fut, cos_fut);
                                        });
                                    } else {
                                        tokio::spawn(async move {
                                            let _ = cdp_c
                                                .call("Fetch.continueRequest", json!({ "requestId": rid }))
                                                .await;
                                        });
                                    }
                                }
                            }
                        } else {
                            tokio::spawn(async move {
                                let _ = cdp_c
                                    .call("Fetch.continueRequest", json!({ "requestId": rid }))
                                    .await;
                            });
                        }
                    }
                    "Page.domContentEventFired" => {
                        if let Some(ref cfg) = adblock {
                            if cfg.cosmetic {
                                let doc_url = last_doc_url
                                    .lock()
                                    .ok()
                                    .map(|g| g.clone())
                                    .unwrap_or_default();
                                let (generichide, exceptions) = last_cosmetic_meta
                                    .lock()
                                    .ok()
                                    .map(|g| (g.0, g.1.clone()))
                                    .unwrap_or((false, HashSet::new()));
                                let need_domain = needs_dom_domain_css.swap(false, Ordering::SeqCst);
                                if (doc_url.starts_with("http://") || doc_url.starts_with("https://"))
                                    && !cfg.is_domain_allowed(&doc_url)
                                {
                                    let cdp_c = Arc::clone(&cdp);
                                    let cfg_c = cfg.clone();
                                    tokio::spawn(async move {
                                        Self::inject_dom_cosmetics(
                                            &cdp_c,
                                            &cfg_c,
                                            &doc_url,
                                            generichide,
                                            &exceptions,
                                            need_domain,
                                        )
                                        .await;
                                    });
                                }
                            }
                        }
                    }
                    "Fetch.authRequired" => {
                        let Some(rid) = params
                            .get("requestId")
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                        else {
                            continue;
                        };
                        let cdp_c = Arc::clone(&cdp);
                        let is_proxy = params
                            .pointer("/authChallenge/source")
                            .and_then(|v| v.as_str())
                            == Some("Proxy");
                        let resp = match (&creds, is_proxy) {
                            (Some((u, p)), true) => {
                                json!({ "response": "ProvideCredentials", "username": u, "password": p })
                            }
                            _ => json!({ "response": "Default" }),
                        };
                        tokio::spawn(async move {
                            let _ = cdp_c
                                .call(
                                    "Fetch.continueWithAuth",
                                    json!({ "requestId": rid, "authChallengeResponse": resp }),
                                )
                                .await;
                        });
                    }
                    _ => {}
                }
            }
        });

        if let Some(old) = self
            .auth_task
            .lock()
            .map_err(|e| DriverError::Connection(e.to_string()))?
            .replace(handle)
        {
            old.abort();
        }
        Ok(())
    }

    async fn install_pre_doc_cosmetic(
        cdp: &Arc<CdpSession>,
        script_slot: &Arc<AsyncMutex<Option<String>>>,
        host_slot: &Arc<StdMutex<Option<String>>>,
        cfg: &AdblockConfig,
        url: &str,
        plan: &CosmeticPlan,
    ) {
        let host = extract_host(url).unwrap_or("").to_ascii_lowercase();
        let mut guard = script_slot.lock().await;
        if host_slot.lock().ok().and_then(|g| g.clone()).as_deref() == Some(host.as_str()) {
            // Already armed for this host (e.g. prepared before Page.navigate); skip redundant RPCs
            return;
        }
        if let Some(old_id) = guard.take() {
            let _ = cdp
                .call(
                    "Page.removeScriptToEvaluateOnNewDocument",
                    json!({ "identifier": old_id }),
                )
                .await;
        }
        if plan.has_pre_dom_payload() {
            let js = build_pre_doc_cosmetic_js(url, plan);
            if let Ok(res) = cdp
                .call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": js }))
                .await
            {
                if let Some(id) = res.get("identifier").and_then(|v| v.as_str()) {
                    *guard = Some(id.to_string());
                }
                cfg.record_cosmetic();
            }
        }
        if let Ok(mut hg) = host_slot.lock() {
            *hg = Some(host);
        }
    }

    pub async fn init_fetch_pipeline(
        &self,
        proxy_auth: Option<(String, String)>,
        adblock: Option<AdblockConfig>,
    ) -> DriverResult<()> {
        if let Some(creds) = proxy_auth {
            if let Ok(mut g) = self.proxy_auth_creds.lock() {
                *g = Some(creds);
            }
        }
        if let Some(cfg) = adblock {
            if let Ok(mut g) = self.adblock_config.lock() {
                *g = Some(cfg);
            }
        }
        if self.proxy_auth_creds.lock().map(|g| g.is_some()).unwrap_or(false)
            || self.adblock_config.lock().map(|g| g.is_some()).unwrap_or(false)
        {
            self.sync_fetch_handler().await?;
        }
        Ok(())
    }

    pub async fn set_adblock(&self, config: Option<AdblockConfig>) -> DriverResult<()> {
        let live_cfg = config.clone();
        if let Ok(mut g) = self.adblock_config.lock() {
            *g = config;
        }
        self.clear_cosmetic_init_script().await;
        self.sync_fetch_handler().await?;
        if let Some(cfg) = live_cfg {
            self.apply_cosmetic_to_live_page(&cfg).await;
        }
        Ok(())
    }

    pub fn adblock_enabled(&self) -> bool {
        self.adblock_config
            .lock()
            .map(|g| g.is_some())
            .unwrap_or(false)
    }

    pub fn adblock_stats(&self) -> Value {
        if let Ok(g) = self.adblock_config.lock() {
            if let Some(ref cfg) = *g {
                return cfg.stats.snapshot();
            }
        }
        json!({
            "checked": 0,
            "blocked": 0,
            "redirected": 0,
            "rewritten": 0,
            "cosmetic_injected": 0,
        })
    }

    /// Evaluates a request paused by Python `tab.route()` against this tab's active adblock engine.
    /// Returns `None` when allowed or adblock is disabled.
    pub fn check_adblock_for_route(
        &self,
        url: &str,
        referer: &str,
        resource_type: &str,
        method: &str,
        sec_fetch_dest: &str,
        frame_id: &str,
    ) -> Option<Value> {
        let cfg = self.adblock_config.lock().ok()?.clone()?;
        let is_subdoc = resource_type == "Document"
            && ((!frame_id.is_empty() && frame_id != self.target_id)
                || sec_fetch_dest.eq_ignore_ascii_case("iframe")
                || sec_fetch_dest.eq_ignore_ascii_case("frame"));
        let eff_type = if is_subdoc { "SubDocument" } else { resource_type };
        let is_top_doc = resource_type == "Document" && !is_subdoc;
        if is_top_doc && (url.starts_with("http://") || url.starts_with("https://")) {
            if let Ok(mut g) = self.last_doc_url.lock() {
                *g = url.to_string();
            }
            if cfg.cosmetic && !cfg.is_domain_allowed(url) {
                let plan = cfg.engine.cosmetic_for_url(url);
                if let Ok(mut m) = self.last_cosmetic_meta.lock() {
                    *m = (plan.generichide, plan.exceptions.clone());
                }
                let host = extract_host(url).unwrap_or("").to_ascii_lowercase();
                let already_armed = self
                    .prepared_cosmetic_host
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .map(|h| h == host)
                    .unwrap_or(false);
                if !already_armed {
                    self.needs_dom_domain_css.store(true, Ordering::SeqCst);
                }
            }
        }
        let source_url = if is_top_doc {
            url.to_string()
        } else {
            let stored = self
                .last_doc_url
                .lock()
                .ok()
                .map(|g| g.clone())
                .unwrap_or_default();
            if !stored.is_empty() {
                stored
            } else if !referer.is_empty() {
                referer.to_string()
            } else {
                url.to_string()
            }
        };
        match cfg.check_cdp_request(url, &source_url, eff_type, method) {
            AdblockAction::Allow => None,
            AdblockAction::Block => Some(json!({ "action": "block" })),
            AdblockAction::Redirect { mime, body_b64 } => Some(json!({
                "action": "redirect",
                "mime": mime,
                "body_b64": body_b64,
            })),
            AdblockAction::RewriteUrl { new_url } => Some(json!({
                "action": "rewrite",
                "url": new_url,
            })),
        }
    }

    pub fn abort_auth_task(&self) {
        if let Ok(mut s) = self.fetch_suspended_for_route.lock() {
            *s = true;
        }
        let adblock_cosmetic = self
            .adblock_config
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .filter(|c| c.cosmetic);
        if let Some(cfg) = adblock_cosmetic {
            // Keep cosmetic DOM hiding active while Python tab.route() owns Fetch.enable
            self.spawn_cosmetic_only_task(cfg);
        } else if let Ok(mut g) = self.auth_task.lock() {
            if let Some(h) = g.take() {
                h.abort();
            }
        }
    }

    pub async fn restore_proxy_auth(&self) -> DriverResult<()> {
        if let Ok(mut s) = self.fetch_suspended_for_route.lock() {
            *s = false;
        }
        self.sync_fetch_handler().await
    }

    pub async fn add_init_script(
        &self,
        source: &str,
        isolated: bool,
        world_name: Option<&str>,
    ) -> DriverResult<String> {
        let mut params = Map::new();
        params.insert("source".into(), json!(source));
        if isolated || world_name.is_some() {
            // Non-empty `worldName` makes Chromium execute the script inside a dedicated V8 isolated world
            // on every document navigation (invisible to Main World globals/prototypes).
            let wname = world_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("__bd_iso");
            params.insert("worldName".into(), json!(wname));
        }
        let res = self
            .cdp
            .call("Page.addScriptToEvaluateOnNewDocument", Value::Object(params))
            .await?;
        Ok(res
            .get("identifier")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string())
    }

    /// Removes a script previously registered via [`Tab::add_init_script`].
    pub async fn remove_init_script(&self, identifier: &str) -> DriverResult<()> {
        let id = identifier.trim();
        if id.is_empty() {
            return Ok(());
        }
        self.cdp
            .call(
                "Page.removeScriptToEvaluateOnNewDocument",
                json!({ "identifier": id }),
            )
            .await?;
        Ok(())
    }

    /// Parses CSS color (`#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(...)`, `rgba(...)`) into `(r, g, b, a)`.
    fn parse_rgba_color(raw: Option<&str>, default: (u8, u8, u8, f64)) -> (u8, u8, u8, f64) {
        let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return default;
        };
        if let Some(hex) = s.strip_prefix('#') {
            let bytes = hex.as_bytes();
            let hex_val = |b: u8| -> Option<u8> {
                match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                }
            };
            let pair = |hi: u8, lo: u8| -> Option<u8> { Some((hex_val(hi)? << 4) | hex_val(lo)?) };
            if bytes.len() == 3 {
                if let (Some(r), Some(g), Some(b)) = (hex_val(bytes[0]), hex_val(bytes[1]), hex_val(bytes[2])) {
                    return (r * 17, g * 17, b * 17, default.3);
                }
            } else if bytes.len() == 6 {
                if let (Some(r), Some(g), Some(b)) = (pair(bytes[0], bytes[1]), pair(bytes[2], bytes[3]), pair(bytes[4], bytes[5])) {
                    return (r, g, b, default.3);
                }
            } else if bytes.len() == 8 {
                if let (Some(r), Some(g), Some(b), Some(a)) = (
                    pair(bytes[0], bytes[1]),
                    pair(bytes[2], bytes[3]),
                    pair(bytes[4], bytes[5]),
                    pair(bytes[6], bytes[7]),
                ) {
                    return (r, g, b, (a as f64) / 255.0);
                }
            }
        }
        let lower = s.to_ascii_lowercase();
        let inner = lower
            .strip_prefix("rgba(")
            .or_else(|| lower.strip_prefix("rgb("))
            .and_then(|rest| rest.strip_suffix(')'));
        if let Some(body) = inner {
            let parts: Vec<&str> = body.split(',').map(str::trim).collect();
            if parts.len() >= 3 {
                if let (Ok(r), Ok(g), Ok(b)) = (
                    parts[0].parse::<u8>(),
                    parts[1].parse::<u8>(),
                    parts[2].parse::<u8>(),
                ) {
                    let a = parts
                        .get(3)
                        .and_then(|v| v.parse::<f64>().ok())
                        .map(|v| v.clamp(0.0, 1.0))
                        .unwrap_or(default.3);
                    return (r, g, b, a);
                }
            }
        }
        default
    }

    async fn resolve_selector_isolated(&self, query: &str) -> DriverResult<(i64, Value)> {
        let expr = sel_expr(query);
        if let Ok(res) = self.eval_raw_in_world(&expr, false, true, None).await {
            if let Some(object_id) = res.pointer("/result/objectId").and_then(|v| v.as_str()) {
                return self.describe_and_release_object(object_id).await;
            }
        }
        if let Ok(ids) = self.pierce_find_ids(query).await {
            if let Some(&nid) = ids.first() {
                if let Ok(node) = self.describe_backend_node(nid).await {
                    return Ok(node);
                }
            }
        }
        Err(DriverError::NotFound(format!(
            "Không tìm thấy phần tử để highlight: '{}'",
            query
        )))
    }

    /// Shared theme presets for `draw_hud` and `toast` (`dark`, `light`, `glass`, `minimal`, `neon`).
    fn overlay_theme_css(theme: &str, accent: &str) -> DriverResult<(String, &'static str)> {
        match theme.trim().to_ascii_lowercase().as_str() {
            "dark" => Ok((
                format!(
                    "background:rgba(15,23,42,0.92);color:#f1f5f9;\
                     border:1px solid {a};border-left:4px solid {a};border-radius:8px;\
                     box-shadow:0 6px 20px rgba(0,0,0,0.38);",
                    a = accent
                ),
                "#0b1120",
            )),
            "light" => Ok((
                format!(
                    "background:rgba(255,255,255,0.97);color:#0f172a;\
                     border:1px solid rgba(15,23,42,0.12);border-left:4px solid {a};border-radius:8px;\
                     box-shadow:0 8px 24px rgba(15,23,42,0.14);",
                    a = accent
                ),
                "#ffffff",
            )),
            "glass" => Ok((
                format!(
                    "background:rgba(15,23,42,0.58);color:#f8fafc;\
                     backdrop-filter:blur(12px);-webkit-backdrop-filter:blur(12px);\
                     border:1px solid rgba(255,255,255,0.22);border-left:4px solid {a};border-radius:10px;\
                     box-shadow:0 8px 28px rgba(0,0,0,0.32);",
                    a = accent
                ),
                "#0b1120",
            )),
            "minimal" => Ok((
                format!(
                    "background:#111827;color:#e5e7eb;padding:6px 10px;\
                     border:1px solid rgba(255,255,255,0.12);border-left:3px solid {a};border-radius:5px;\
                     box-shadow:none;",
                    a = accent
                ),
                "#0b1120",
            )),
            "neon" => Ok((
                format!(
                    "background:rgba(5,8,22,0.94);color:{a};\
                     border:1px solid {a};border-left:4px solid {a};border-radius:8px;\
                     box-shadow:0 0 18px {a}, inset 0 0 8px rgba(255,255,255,0.06);",
                    a = accent
                ),
                "#050816",
            )),
            other => Err(DriverError::InvalidInput(format!(
                "theme không hợp lệ '{}'; hỗ trợ 'dark', 'light', 'glass', 'minimal', 'neon'",
                other
            ))),
        }
    }

    /// Strict-CSP-safe (`shadow.adoptedStyleSheets`, zero inline `style` attributes) Closed Shadow DOM
    /// overlay bootstrap shared across `highlight(mode="shadow")`, `draw_hud()`, and `toast()`.
    fn overlay_boot_js() -> &'static str {
        r#"
        const ensureOverlay = () => {
            let s = globalThis.__bdOverlay;
            if (s && s.host && s.host.isConnected) return s;
            const host = document.createElement('div');
            const shadow = host.attachShadow({ mode: 'closed' });
            const base = new CSSStyleSheet();
            base.replaceSync(
                ':host{position:fixed!important;inset:0!important;pointer-events:none!important;z-index:2147483647!important;display:block!important;}' +
                '.bd-layer{position:fixed;inset:0;pointer-events:none;}' +
                '.bd-box{position:fixed;box-sizing:border-box;pointer-events:none;border-radius:4px;}' +
                '.bd-lbl{position:absolute;left:-2px;top:-22px;padding:1px 6px;white-space:nowrap;color:#0b1120;font:600 11px/18px monospace;border-radius:3px;pointer-events:none;}' +
                '.bd-hud{position:fixed;padding:7px 11px;max-width:420px;font:600 12px/1.45 monospace;pointer-events:none;white-space:pre-wrap;}' +
                '.bd-stk{position:fixed;display:flex;flex-direction:column;gap:8px;pointer-events:none;}' +
                '.bd-stk-tl{top:12px;left:12px;align-items:flex-start;}' +
                '.bd-stk-tr{top:12px;right:12px;align-items:flex-end;}' +
                '.bd-stk-bl{bottom:12px;left:12px;align-items:flex-start;flex-direction:column-reverse;}' +
                '.bd-stk-br{bottom:12px;right:12px;align-items:flex-end;flex-direction:column-reverse;}' +
                '.bd-toast{display:flex;align-items:center;gap:8px;max-width:420px;padding:8px 12px;font:600 12px/1.4 monospace;pointer-events:none;white-space:pre-wrap;transition:opacity 180ms ease;}' +
                '.bd-badge{display:inline-flex;align-items:center;justify-content:center;min-width:16px;height:16px;padding:0 3px;border-radius:999px;font:700 11px/1 monospace;flex-shrink:0;}' +
                '.bd-fade{opacity:0!important;}'
            );
            const dyn = new CSSStyleSheet();
            shadow.adoptedStyleSheets = [base, dyn];
            const layer = document.createElement('div');
            layer.className = 'bd-layer';
            shadow.appendChild(layer);
            (document.documentElement || document.body).appendChild(host);
            const rules = new Map();
            const trackers = new Set();
            const flush = () => {
                let css = '';
                for (const v of rules.values()) css += v;
                dyn.replaceSync(css);
            };
            let rafPending = false;
            let ro = null;
            const unbindTrackers = () => {
                if (s && s.bound) {
                    window.removeEventListener('scroll', onMove, true);
                    window.removeEventListener('resize', onMove, true);
                    s.bound = false;
                }
                if (ro) {
                    try { ro.disconnect(); } catch (_) {}
                    ro = null;
                }
            };
            const syncTrackers = () => {
                rafPending = false;
                let changed = false;
                for (const tr of Array.from(trackers)) {
                    if (!tr.el || !tr.el.isConnected || !tr.box.isConnected) {
                        trackers.delete(tr);
                        if (ro && tr.el) {
                            try { ro.unobserve(tr.el); } catch (_) {}
                        }
                        continue;
                    }
                    const r = tr.el.getBoundingClientRect();
                    const rule = '.' + tr.cls + '{left:' + r.left + 'px;top:' + r.top + 'px;width:' + Math.max(1, r.width) + 'px;height:' + Math.max(1, r.height) + 'px;' + tr.extra + '}';
                    if (rules.get(tr.cls) !== rule) {
                        rules.set(tr.cls, rule);
                        changed = true;
                    }
                }
                if (changed) flush();
                if (trackers.size === 0) unbindTrackers();
            };
            const onMove = () => {
                if (!rafPending) {
                    rafPending = true;
                    requestAnimationFrame(syncTrackers);
                }
            };
            s = {
                host, shadow, base, dyn, layer, hud: null, toasts: {},
                rules, trackers, hudStyleKeys: [], seq: 0, bound: false,
                setRule(k, css) { rules.set(k, css); flush(); },
                delRule(k) { if (rules.delete(k)) flush(); },
                clearHudHtmlStyles() {
                    if (this.hudStyleKeys.length === 0) return;
                    for (const k of this.hudStyleKeys) rules.delete(k);
                    this.hudStyleKeys.length = 0;
                    flush();
                },
                setHudHtml(rawHtml) {
                    for (const k of this.hudStyleKeys) rules.delete(k);
                    this.hudStyleKeys.length = 0;
                    const tpl = document.createElement('template');
                    tpl.innerHTML = rawHtml;
                    for (const el of tpl.content.querySelectorAll('[style]')) {
                        const raw = (el.getAttribute('style') || '').trim();
                        el.removeAttribute('style');
                        if (raw) {
                            const k = 'bd-hs-' + (++this.seq);
                            el.classList.add(k);
                            rules.set(k, '.' + k + '{' + raw + '}');
                            this.hudStyleKeys.push(k);
                        }
                    }
                    flush();
                    this.hud.replaceChildren(tpl.content);
                },
                addTracker(tr) {
                    trackers.add(tr);
                    if (!this.bound) {
                        window.addEventListener('scroll', onMove, { passive: true, capture: true });
                        window.addEventListener('resize', onMove, { passive: true, capture: true });
                        this.bound = true;
                    }
                    if (typeof ResizeObserver === 'function') {
                        if (!ro) {
                            ro = new ResizeObserver(onMove);
                            if (document.documentElement) ro.observe(document.documentElement);
                            if (document.body) ro.observe(document.body);
                        }
                        if (tr.el) {
                            try { ro.observe(tr.el); } catch (_) {}
                        }
                    }
                },
                removeTracker(tr) {
                    trackers.delete(tr);
                    if (trackers.size === 0) {
                        unbindTrackers();
                    } else if (ro && tr.el) {
                        let stillUsed = false;
                        for (const other of trackers) {
                            if (other.el === tr.el) { stillUsed = true; break; }
                        }
                        if (!stillUsed) {
                            try { ro.unobserve(tr.el); } catch (_) {}
                        }
                    }
                },
                destroy() {
                    unbindTrackers();
                    trackers.clear();
                    this.hudStyleKeys.length = 0;
                    rules.clear();
                    try { host.remove(); } catch (_) {}
                },
            };
            globalThis.__bdOverlay = s;
            return s;
        };
        "#
    }

    /// Highlights a selector (including Closed `#shadow-root`) or viewport rectangle `(x, y, width, height)`.
    /// - `mode == "cdp"` (Level 2): uses Chromium's native CDP `Overlay` domain — **zero DOM nodes, zero JS**.
    /// - `mode == "shadow"` (Level 1): draws smoothly at 60fps inside an isolated V8 world + Closed `#shadow-root`
    ///   using `shadow.adoptedStyleSheets` (strict-CSP `style-src 'none'` safe, zero inline `style` attributes,
    ///   live scroll/resize tracking for DOM selectors, `pointer-events: none`, supports `label` and stacking boxes).
    #[allow(clippy::too_many_arguments)]
    pub async fn highlight(
        &self,
        selector: Option<&str>,
        rect: Option<(f64, f64, f64, f64)>,
        mode: &str,
        color: Option<&str>,
        outline_color: Option<&str>,
        label: Option<&str>,
        duration_ms: u64,
    ) -> DriverResult<()> {
        let mode_norm = mode.trim().to_ascii_lowercase();
        if mode_norm != "cdp" && mode_norm != "shadow" {
            return Err(DriverError::InvalidInput(format!(
                "mode không hợp lệ '{}'; chỉ hỗ trợ 'cdp' hoặc 'shadow'",
                mode
            )));
        }

        let fill = Self::parse_rgba_color(color, (56, 189, 248, 0.22));
        let outline = Self::parse_rgba_color(outline_color, (56, 189, 248, 0.95));

        if mode_norm == "cdp" {
            if !self.overlay_enabled.swap(true, Ordering::SeqCst) {
                self.cdp.call("Overlay.enable", json!({})).await?;
            }
            let cdp_fill = json!({ "r": fill.0, "g": fill.1, "b": fill.2, "a": fill.3 });
            let cdp_outline = json!({ "r": outline.0, "g": outline.1, "b": outline.2, "a": outline.3 });

            if let Some(q) = selector {
                let (backend_node_id, _meta) = self.resolve_selector_isolated(q).await?;
                self.cdp
                    .call(
                        "Overlay.highlightNode",
                        json!({
                            "backendNodeId": backend_node_id,
                            "highlightConfig": {
                                "showInfo": true,
                                "showStyles": false,
                                "contentColor": cdp_fill,
                                "borderColor": cdp_outline,
                                "paddingColor": { "r": fill.0, "g": fill.1, "b": fill.2, "a": (fill.3 * 0.5) },
                            }
                        }),
                    )
                    .await?;
            } else if let Some((x, y, w, h)) = rect {
                self.cdp
                    .call(
                        "Overlay.highlightRect",
                        json!({
                            "x": x.round() as i64,
                            "y": y.round() as i64,
                            "width": w.max(1.0).round() as i64,
                            "height": h.max(1.0).round() as i64,
                            "color": cdp_fill,
                            "outlineColor": cdp_outline,
                        }),
                    )
                    .await?;
            } else {
                return Err(DriverError::InvalidInput(
                    "target phải là selector (str) hoặc rect (x, y, width, height)".to_string(),
                ));
            }

            let gen = self.overlay_gen.fetch_add(1, Ordering::SeqCst) + 1;
            if duration_ms > 0 {
                let cdp_c = Arc::clone(&self.cdp);
                let gen_ref = Arc::clone(&self.overlay_gen);
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(duration_ms)).await;
                    if gen_ref.load(Ordering::SeqCst) == gen {
                        let _ = cdp_c.call("Overlay.hideHighlight", json!({})).await;
                    }
                });
            }
            return Ok(());
        }

        // Level 1: Isolated World (`__bd_overlay`) + Closed `#shadow-root` + `adoptedStyleSheets`
        let (x, y, w, h) = if let Some(q) = selector {
            let (_nid, meta) = self.resolve_selector_isolated(q).await?;
            let rx = meta.pointer("/rect/x").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let ry = meta.pointer("/rect/y").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let rw = meta.pointer("/rect/width").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let rh = meta.pointer("/rect/height").and_then(|v| v.as_f64()).unwrap_or(0.0);
            (rx, ry, rw.max(1.0), rh.max(1.0))
        } else if let Some(r) = rect {
            (r.0, r.1, r.2.max(1.0), r.3.max(1.0))
        } else {
            return Err(DriverError::InvalidInput(
                "target phải là selector (str) hoặc rect (x, y, width, height)".to_string(),
            ));
        };

        let fill_css = format!("rgba({},{},{},{:.3})", fill.0, fill.1, fill.2, fill.3);
        let outline_css = format!("rgba({},{},{},{:.3})", outline.0, outline.1, outline.2, outline.3);
        let label_js = match label {
            Some(l) if !l.is_empty() => js_str(l),
            _ => "null".to_string(),
        };
        let track_expr = match selector {
            Some(q) => format!("(() => {{ try {{ return {}; }} catch (_) {{ return null; }} }})()", sel_expr(q)),
            None => "null".to_string(),
        };
        let extra_box_css = format!("background:{};border:2px solid {};", fill_css, outline_css);

        let js = format!(
            r#"(() => {{
                {boot}
                const state = ensureOverlay();
                const id = ++state.seq;
                const cls = 'bd-b-' + id;
                const lblCls = 'bd-bl-' + id;
                const extra = {extra_css};
                const trackedEl = {track_expr};
                let bx = {x}, by = {y}, bw = {w}, bh = {h};
                if (trackedEl && trackedEl.getBoundingClientRect) {{
                    const r = trackedEl.getBoundingClientRect();
                    if (r.width > 0 || r.height > 0) {{
                        bx = r.left; by = r.top; bw = Math.max(1, r.width); bh = Math.max(1, r.height);
                    }}
                }}
                state.setRule(cls, '.' + cls + '{{left:' + bx + 'px;top:' + by + 'px;width:' + bw + 'px;height:' + bh + 'px;' + extra + '}}');
                const box = document.createElement('div');
                box.className = 'bd-box ' + cls;
                const lbl = {label_js};
                if (lbl !== null) {{
                    state.setRule(lblCls, '.' + lblCls + '{{background:' + {outline_css} + ';}}');
                    const tag = document.createElement('div');
                    tag.className = 'bd-lbl ' + lblCls;
                    tag.textContent = lbl;
                    box.appendChild(tag);
                }}
                state.layer.appendChild(box);
                let trackerObj = null;
                if (trackedEl && trackedEl.getBoundingClientRect) {{
                    trackerObj = {{ el: trackedEl, box, cls, extra }};
                    state.addTracker(trackerObj);
                }}
                const dur = {duration_ms};
                if (dur > 0) {{
                    setTimeout(() => {{
                        try {{
                            box.remove();
                            if (trackerObj) state.removeTracker(trackerObj);
                            state.delRule(cls);
                            state.delRule(lblCls);
                        }} catch (_) {{}}
                    }}, dur);
                }}
                return true;
            }})()"#,
            boot = Self::overlay_boot_js(),
            extra_css = js_str(&extra_box_css),
            track_expr = track_expr,
            x = x,
            y = y,
            w = w,
            h = h,
            label_js = label_js,
            outline_css = js_str(&outline_css),
            duration_ms = duration_ms,
        );
        let _ = self.evaluate_in_world(&js, true, Some("__bd_overlay")).await?;
        Ok(())
    }

    /// Draws or updates a floating HUD badge/panel inside an Isolated World + Closed `#shadow-root`
    /// using `shadow.adoptedStyleSheets` (strict-CSP `style-src 'none'` safe, zero inline `style` attributes,
    /// `pointer-events: none`, zero Main World touch). Supports the same 5 themes (`dark`, `light`, `glass`,
    /// `minimal`, `neon`) plus custom `accent` and `style` overrides as `toast()`.
    #[allow(clippy::too_many_arguments)]
    pub async fn draw_hud(
        &self,
        content: &str,
        html: bool,
        position: &str,
        theme: &str,
        accent: Option<&str>,
        style: Option<&str>,
    ) -> DriverResult<()> {
        let pos_css = match position.trim().to_ascii_lowercase().as_str() {
            "top-left" => "top:12px;left:12px;",
            "bottom-left" => "bottom:12px;left:12px;",
            "bottom-right" => "bottom:12px;right:12px;",
            "top-right" => "top:12px;right:12px;",
            other => {
                return Err(DriverError::InvalidInput(format!(
                    "position không hợp lệ '{}'; hỗ trợ 'top-right', 'top-left', 'bottom-right', 'bottom-left'",
                    other
                )));
            }
        };
        let eff_accent = accent
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("#38bdf8");
        let (theme_css, _) = Self::overlay_theme_css(theme, eff_accent)?;
        let extra_style = style.unwrap_or("");
        let hud_rule = format!(".bd-hud-active{{{}{}{}}}", pos_css, theme_css, extra_style);

        let js = format!(
            r#"(() => {{
                {boot}
                const state = ensureOverlay();
                if (!state.hud || !state.hud.isConnected) {{
                    const hud = document.createElement('div');
                    hud.className = 'bd-hud bd-hud-active';
                    state.shadow.appendChild(hud);
                    state.hud = hud;
                }}
                state.setRule('hud', {hud_rule});
                if ({is_html}) {{
                    state.setHudHtml({content});
                }} else {{
                    state.clearHudHtmlStyles();
                    state.hud.textContent = {content};
                }}
                return true;
            }})()"#,
            boot = Self::overlay_boot_js(),
            hud_rule = js_str(&hud_rule),
            is_html = if html { "true" } else { "false" },
            content = js_str(content),
        );
        let _ = self.evaluate_in_world(&js, true, Some("__bd_overlay")).await?;
        Ok(())
    }

    /// Displays a non-intrusive auto-dismissing toast notification inside an Isolated World +
    /// Closed `#shadow-root` using `shadow.adoptedStyleSheets` (strict-CSP `style-src 'none'` safe,
    /// zero inline `style` attributes, `pointer-events: none`, zero Main World touch, stacks cleanly).
    /// Supports built-in themes (`"dark"`, `"light"`, `"glass"`, `"minimal"`, `"neon"`) plus custom
    /// `accent`, `icon`, and CSS `style` overrides.
    #[allow(clippy::too_many_arguments)]
    pub async fn toast(
        &self,
        message: &str,
        level: &str,
        duration_ms: u64,
        position: &str,
        theme: &str,
        accent: Option<&str>,
        icon: Option<&str>,
        style: Option<&str>,
    ) -> DriverResult<()> {
        let (default_accent, default_icon) = match level.trim().to_ascii_lowercase().as_str() {
            "info" => ("#38bdf8", "i"),
            "success" | "ok" => ("#34d399", "✓"),
            "warn" | "warning" => ("#fbbf24", "!"),
            "error" | "err" => ("#f87171", "✕"),
            other => {
                return Err(DriverError::InvalidInput(format!(
                    "level không hợp lệ '{}'; hỗ trợ 'info', 'success', 'warn', 'error'",
                    other
                )));
            }
        };
        let eff_accent = accent
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_accent);
        let eff_icon = icon.unwrap_or(default_icon);

        let pos_key = match position.trim().to_ascii_lowercase().as_str() {
            "top-left" => "tl",
            "bottom-left" => "bl",
            "bottom-right" => "br",
            "top-right" => "tr",
            other => {
                return Err(DriverError::InvalidInput(format!(
                    "position không hợp lệ '{}'; hỗ trợ 'top-right', 'top-left', 'bottom-right', 'bottom-left'",
                    other
                )));
            }
        };

        let (theme_css, badge_text_color) = Self::overlay_theme_css(theme, eff_accent)?;
        let extra_style = style.unwrap_or("");
        let item_body_css = format!("{}{}", theme_css, extra_style);
        let badge_body_css = format!("background:{};color:{};", eff_accent, badge_text_color);

        let js = format!(
            r#"(() => {{
                {boot}
                const state = ensureOverlay();
                const pk = {pos_key};
                let stack = state.toasts[pk];
                if (!stack || !stack.isConnected) {{
                    stack = document.createElement('div');
                    stack.className = 'bd-stk bd-stk-' + pk;
                    state.shadow.appendChild(stack);
                    state.toasts[pk] = stack;
                }}
                const id = ++state.seq;
                const tCls = 'bd-t-' + id;
                const bCls = 'bd-tb-' + id;
                state.setRule(tCls, '.' + tCls + '{{' + {item_css} + '}}');
                const item = document.createElement('div');
                item.className = 'bd-toast ' + tCls;
                const iconTxt = {icon};
                if (iconTxt !== '') {{
                    state.setRule(bCls, '.' + bCls + '{{' + {badge_css} + '}}');
                    const badge = document.createElement('span');
                    badge.className = 'bd-badge ' + bCls;
                    badge.textContent = iconTxt;
                    item.appendChild(badge);
                }}
                const text = document.createElement('span');
                text.textContent = {msg};
                item.appendChild(text);
                stack.appendChild(item);
                const dur = {duration_ms};
                if (dur > 0) {{
                    setTimeout(() => {{
                        try {{
                            item.classList.add('bd-fade');
                            setTimeout(() => {{
                                try {{
                                    item.remove();
                                    state.delRule(tCls);
                                    state.delRule(bCls);
                                }} catch (_) {{}}
                            }}, 200);
                        }} catch (_) {{}}
                    }}, dur);
                }}
                return true;
            }})()"#,
            boot = Self::overlay_boot_js(),
            pos_key = js_str(pos_key),
            item_css = js_str(&item_body_css),
            badge_css = js_str(&badge_body_css),
            icon = js_str(eff_icon),
            msg = js_str(message),
            duration_ms = duration_ms,
        );
        let _ = self.evaluate_in_world(&js, true, Some("__bd_overlay")).await?;
        Ok(())
    }

    /// Clears active visual overlays (`mode`: `"all"`, `"cdp"`, or `"shadow"`).
    /// Cleanly disables CDP `Overlay` domain, removes scroll/resize listeners, and removes the Closed `#shadow-root` host node.
    pub async fn clear_overlay(&self, mode: &str) -> DriverResult<()> {
        let m = mode.trim().to_ascii_lowercase();
        if m != "all" && m != "cdp" && m != "shadow" {
            return Err(DriverError::InvalidInput(format!(
                "mode không hợp lệ '{}'; chỉ hỗ trợ 'all', 'cdp', hoặc 'shadow'",
                mode
            )));
        }
        if m == "all" || m == "cdp" {
            self.overlay_gen.fetch_add(1, Ordering::SeqCst);
            if self.overlay_enabled.swap(false, Ordering::SeqCst) {
                let _ = self.cdp.call("Overlay.hideHighlight", json!({})).await;
                let _ = self.cdp.call("Overlay.disable", json!({})).await;
            }
        }
        if m == "all" || m == "shadow" {
            let js = r#"(() => {
                const state = globalThis.__bdOverlay;
                if (state && typeof state.destroy === 'function') {
                    state.destroy();
                } else if (state && state.host) {
                    try { state.host.remove(); } catch (_) {}
                }
                globalThis.__bdOverlay = null;
                return true;
            })()"#;
            let _ = self.evaluate_in_world(js, true, Some("__bd_overlay")).await;
        }
        Ok(())
    }

    /// Executes a real in-browser `fetch()` using Chromium's native TLS stack, HTTP/2, and cookie jar.
    pub async fn fetch(
        &self,
        url: &str,
        method: &str,
        headers: Option<Value>,
        body: Option<String>,
        credentials: &str,
    ) -> DriverResult<Value> {
        let hdrs_json = headers.unwrap_or_else(|| json!({}));
        let body_json = match body {
            Some(b) => json!(b),
            None => Value::Null,
        };
        let expr = format!(
            "(async () => {{ \
                const opts = {{ method: {}, headers: {}, credentials: {} }}; \
                const rawBody = {}; \
                if (rawBody !== null) opts.body = rawBody; \
                const resp = await fetch({}, opts); \
                const hdrs = {{}}; \
                resp.headers.forEach((v, k) => {{ hdrs[k] = v; }}); \
                const text = await resp.text(); \
                return {{ \
                    url: resp.url, \
                    status: resp.status, \
                    status_text: resp.statusText, \
                    ok: resp.ok, \
                    headers: hdrs, \
                    body: text \
                }}; \
            }})()",
            js_str(method),
            hdrs_json,
            js_str(credentials),
            body_json,
            js_str(url)
        );
        self.evaluate(&expr).await
    }

    // ───────────────────────────── Fingerprint & TLS Session Handoff ─────────────────────────────

    /// Captures the live browser's HTTP/TLS identity (`impersonate`, `user_agent`, `sec_ch_ua*`,
    /// `accept_language`, `headers`, Chrome wire `header_order`, and `proxy`) for `http_tls` handoff.
    pub async fn fingerprint(&self) -> DriverResult<Value> {
        let info = self.evaluate(
            "(() => { \
                const d = navigator.userAgentData; \
                const brands = d && Array.isArray(d.brands) \
                    ? d.brands.map(b => `\"${b.brand}\";v=\"${b.version}\"`).join(', ') \
                    : null; \
                const langs = Array.isArray(navigator.languages) && navigator.languages.length \
                    ? navigator.languages \
                    : [navigator.language || 'en-US']; \
                const acceptLang = langs.map((l, i) => i === 0 ? l : `${l};q=${Math.max(0.1, (1 - i * 0.1)).toFixed(1)}`).join(','); \
                return { \
                    user_agent: navigator.userAgent || '', \
                    sec_ch_ua: brands, \
                    sec_ch_ua_mobile: d ? (d.mobile ? '?1' : '?0') : '?0', \
                    platform: d && d.platform ? d.platform : (navigator.platform || 'Windows'), \
                    accept_language: acceptLang \
                }; \
            })()"
        ).await?;

        let ua = info.get("user_agent").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let platform_raw = info.get("platform").and_then(|v| v.as_str()).unwrap_or("Windows");
        let platform_norm = if platform_raw.to_lowercase().contains("win") {
            "Windows"
        } else if platform_raw.to_lowercase().contains("mac") {
            "macOS"
        } else if platform_raw.to_lowercase().contains("android") {
            "Android"
        } else if platform_raw.to_lowercase().contains("linux") {
            "Linux"
        } else {
            platform_raw
        };
        let sec_ch_ua_platform = format!("\"{}\"", platform_norm);
        let sec_ch_ua_mobile = info.get("sec_ch_ua_mobile").and_then(|v| v.as_str()).unwrap_or("?0").to_string();
        let accept_language = info.get("accept_language").and_then(|v| v.as_str()).unwrap_or("en-US,en;q=0.9").to_string();
        let impersonate = derive_tls_preset(&ua, platform_norm);

        let mut headers = Map::new();
        headers.insert("User-Agent".into(), json!(ua));
        if let Some(ch) = info.get("sec_ch_ua").and_then(|v| v.as_str()) {
            headers.insert("Sec-CH-UA".into(), json!(ch));
            headers.insert("Sec-CH-UA-Mobile".into(), json!(sec_ch_ua_mobile));
            headers.insert("Sec-CH-UA-Platform".into(), json!(sec_ch_ua_platform));
        }
        headers.insert("Accept-Language".into(), json!(accept_language));

        // Exact Chrome HTTP/2 wire header order (`accept-encoding` before `accept-language`)
        let header_order = json!([
            "sec-ch-ua",
            "sec-ch-ua-mobile",
            "sec-ch-ua-platform",
            "upgrade-insecure-requests",
            "user-agent",
            "accept",
            "sec-fetch-site",
            "sec-fetch-mode",
            "sec-fetch-user",
            "sec-fetch-dest",
            "accept-encoding",
            "accept-language",
            "cookie"
        ]);

        let remote_ip = self.last_remote_ip.lock().ok().and_then(|g| g.clone());
        let local_address: Option<&str> = if self.proxy.is_none() {
            match remote_ip.as_deref() {
                Some(ip) if ip.contains(':') => Some("::"),
                Some(ip) if ip.contains('.') => Some("0.0.0.0"),
                _ => None,
            }
        } else {
            None
        };

        Ok(json!({
            "impersonate": impersonate,
            "user_agent": ua,
            "sec_ch_ua": info.get("sec_ch_ua").cloned().unwrap_or(Value::Null),
            "sec_ch_ua_mobile": sec_ch_ua_mobile,
            "sec_ch_ua_platform": sec_ch_ua_platform,
            "accept_language": accept_language,
            "headers": Value::Object(headers),
            "header_order": header_order,
            "proxy": self.proxy,
            "remote_ip": remote_ip,
            "local_address": local_address,
        }))
    }

    /// Exports Playwright / `http_tls`-compatible `storage_state` containing all CDP cookies (including `HttpOnly`),
    /// active origin `localStorage`, exact browser headers, TLS `impersonate` preset, wire `header_order`, and `proxy`.
    pub async fn storage_state(&self, path: Option<&str>) -> DriverResult<Value> {
        let cookies = self.get_cookies(None).await?;
        let fp = self.fingerprint().await?;

        let origins = match self.evaluate(
            "(() => { \
                try { \
                    const o = location.origin; \
                    if (!o || (!o.startsWith('http://') && !o.startsWith('https://'))) return []; \
                    const ls = Object.entries(localStorage).map(([name, value]) => ({ name, value: String(value) })); \
                    return ls.length ? [{ origin: o, localStorage: ls }] : []; \
                } catch (_) { return []; } \
            })()"
        ).await {
            Ok(v) if v.is_array() => v,
            _ => json!([]),
        };

        let state = json!({
            "cookies": cookies,
            "origins": origins,
            "user_agent": fp.get("user_agent").cloned().unwrap_or(Value::Null),
            "headers": fp.get("headers").cloned().unwrap_or_else(|| json!({})),
            "impersonate": fp.get("impersonate").cloned().unwrap_or(Value::Null),
            "header_order": fp.get("header_order").cloned().unwrap_or_else(|| json!([])),
            "proxy": fp.get("proxy").cloned().unwrap_or(Value::Null),
            "remote_ip": fp.get("remote_ip").cloned().unwrap_or(Value::Null),
            "local_address": fp.get("local_address").cloned().unwrap_or(Value::Null),
        });

        if let Some(p) = path {
            let text = serde_json::to_string_pretty(&state)
                .map_err(|e| DriverError::Io(format!("Lỗi serialize storage_state: {}", e)))?;
            tokio::fs::write(p, text)
                .await
                .map_err(|e| DriverError::Io(format!("Lỗi ghi file storage_state '{}': {}", p, e)))?;
        }
        Ok(state)
    }

    /// Restores cookies (context-scoped) and matching-origin `localStorage` from a `storage_state` dict or JSON file.
    pub async fn load_storage_state(&self, state: Value) -> DriverResult<Value> {
        let obj = state
            .as_object()
            .ok_or_else(|| DriverError::InvalidInput("storage_state phải là dict hoặc đường dẫn JSON".to_string()))?;

        let mut loaded_cookies = 0usize;
        if let Some(cookies) = obj.get("cookies") {
            if let Some(arr) = cookies.as_array() {
                if !arr.is_empty() {
                    self.set_cookies(cookies.clone()).await?;
                    loaded_cookies = arr.len();
                }
            }
        }

        let mut loaded_ls = 0usize;
        if let Some(origins) = obj.get("origins").and_then(|v| v.as_array()) {
            let cur_origin = self.evaluate_string("location.origin").await.unwrap_or_default();
            for entry in origins {
                let Some(orig) = entry.get("origin").and_then(|v| v.as_str()) else { continue };
                if !cur_origin.is_empty() && orig == cur_origin {
                    if let Some(items) = entry.get("localStorage").and_then(|v| v.as_array()) {
                        for item in items {
                            if let (Some(k), Some(v)) = (
                                item.get("name").and_then(|x| x.as_str()),
                                item.get("value").and_then(|x| x.as_str()),
                            ) {
                                if self.storage_set(k, v, false).await.is_ok() {
                                    loaded_ls += 1;
                                }
                            }
                        }
                    }
                }
            }
        }

        Ok(json!({
            "cookies": loaded_cookies,
            "local_storage": loaded_ls
        }))
    }

    // ───────────────────────────── Cookies & Storage ─────────────────────────────

    pub async fn get_cookies(&self, urls: Option<Vec<String>>) -> DriverResult<Value> {
        let res = if let Some(u) = urls {
            self.cdp.call("Network.getCookies", json!({ "urls": u })).await?
        } else if let Some(ref cid) = self.browser_context_id {
            // In an isolated BrowserContext, Storage.getCookies MUST pass `browserContextId`;
            // omitting it causes Chromium to return the default context's cookies instead.
            match self
                .cdp
                .call_browser("Storage.getCookies", json!({ "browserContextId": cid }))
                .await
            {
                Ok(v) => v,
                Err(_) => self.cdp.call("Network.getCookies", json!({})).await?,
            }
        } else {
            match self.cdp.call("Storage.getCookies", json!({})).await {
                Ok(v) => v,
                Err(_) => self.cdp.call("Network.getAllCookies", json!({})).await?,
            }
        };
        Ok(res.get("cookies").cloned().unwrap_or_else(|| json!([])))
    }

    pub async fn set_cookies(&self, cookies: Value) -> DriverResult<()> {
        const KEEP: [&str; 9] = ["name", "value", "url", "domain", "path", "secure", "httpOnly", "sameSite", "expires"];
        let list = cookies
            .as_array()
            .ok_or_else(|| DriverError::InvalidInput("cookies phải là list các dict".to_string()))?;
        let mut fallback_url: Option<String> = None;
        let mut clean = Vec::with_capacity(list.len());
        for c in list {
            let obj = c
                .as_object()
                .ok_or_else(|| DriverError::InvalidInput("mỗi cookie phải là dict".to_string()))?;
            let mut m = Map::new();
            for k in KEEP {
                if let Some(v) = obj.get(k) {
                    if v.is_null() {
                        continue;
                    }
                    if matches!(k, "url" | "domain" | "path" | "sameSite") {
                        if let Some(s) = v.as_str() {
                            let trimmed = s.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            if k == "sameSite" {
                                let norm = match trimmed.to_ascii_lowercase().as_str() {
                                    "strict" => "Strict",
                                    "lax" => "Lax",
                                    "none" => "None",
                                    _ => continue,
                                };
                                m.insert(k.to_string(), json!(norm));
                                continue;
                            }
                        }
                    }
                    m.insert(k.to_string(), v.clone());
                }
            }
            let session = obj.get("session").and_then(|v| v.as_bool()).unwrap_or(false);
            let neg_exp = m.get("expires").and_then(|v| v.as_f64()).map(|e| e <= 0.0).unwrap_or(false);
            if session || neg_exp {
                m.remove("expires");
            }
            // Chromium requires `secure: true` for `sameSite: "None"`; normalize so CDP never rejects with -32602
            if m.get("sameSite").and_then(|v| v.as_str()) == Some("None") {
                let is_http = m
                    .get("url")
                    .and_then(|v| v.as_str())
                    .map(|u| u.starts_with("http://"))
                    .unwrap_or(false);
                if is_http && m.get("secure").and_then(|v| v.as_bool()) == Some(false) {
                    m.remove("sameSite");
                } else {
                    m.insert("secure".to_string(), json!(true));
                }
            }
            if !m.contains_key("url") && !m.contains_key("domain") {
                if fallback_url.is_none() {
                    let cur = self.current_url().await.unwrap_or_default();
                    fallback_url = Some(
                        if cur.starts_with("http://") || cur.starts_with("https://") {
                            cur
                        } else {
                            String::new()
                        },
                    );
                }
                if let Some(ref u) = fallback_url {
                    if !u.is_empty() {
                        m.insert("url".to_string(), json!(u));
                    }
                }
                if !m.contains_key("url") && !m.contains_key("domain") {
                    return Err(DriverError::InvalidInput(format!(
                        "Cookie '{}' thiếu 'domain' hoặc 'url'",
                        obj.get("name").and_then(|v| v.as_str()).unwrap_or("?")
                    )));
                }
            }
            clean.push(Value::Object(m));
        }
        if let Some(ref cid) = self.browser_context_id {
            if self
                .cdp
                .call_browser(
                    "Storage.setCookies",
                    json!({ "cookies": clean, "browserContextId": cid }),
                )
                .await
                .is_ok()
            {
                return Ok(());
            }
        }
        self.cdp.call("Network.setCookies", json!({ "cookies": clean })).await.map(|_| ())
    }

    pub async fn set_cookie(&self, name: &str, value: &str, domain: Option<&str>, path: Option<&str>) -> DriverResult<()> {
        let mut cookie = Map::new();
        cookie.insert("name".to_string(), json!(name));
        cookie.insert("value".to_string(), json!(value));
        if let Some(d) = domain {
            cookie.insert("domain".to_string(), json!(d));
        } else {
            let u = self.current_url().await?;
            if u.starts_with("http://") || u.starts_with("https://") {
                cookie.insert("url".to_string(), json!(u));
            } else {
                cookie.insert("domain".to_string(), json!("localhost"));
                cookie.insert("url".to_string(), json!("http://localhost/"));
            }
        }
        cookie.insert("path".to_string(), json!(path.unwrap_or("/")));
        self.set_cookies(Value::Array(vec![Value::Object(cookie)])).await
    }

    pub async fn delete_cookies(&self, name: &str, domain: Option<&str>, url: Option<&str>) -> DriverResult<()> {
        let mut p = Map::new();
        p.insert("name".into(), json!(name));
        if let Some(d) = domain { p.insert("domain".into(), json!(d)); }
        if let Some(u) = url { p.insert("url".into(), json!(u)); }
        if domain.is_none() && url.is_none() {
            let u = self.current_url().await?;
            p.insert("url".into(), json!(u));
        }
        self.cdp.call("Network.deleteCookies", Value::Object(p)).await.map(|_| ())
    }

    pub async fn clear_cookies(&self) -> DriverResult<()> {
        if let Some(ref cid) = self.browser_context_id {
            if self
                .cdp
                .call_browser("Storage.clearCookies", json!({ "browserContextId": cid }))
                .await
                .is_ok()
            {
                return Ok(());
            }
        }
        self.cdp.call("Network.clearBrowserCookies", json!({})).await.map(|_| ())
    }

    pub async fn save_cookies(&self, path: &str) -> DriverResult<usize> {
        let cookies = self.get_cookies(None).await?;
        let n = cookies.as_array().map(|a| a.len()).unwrap_or(0);
        let data = serde_json::to_vec_pretty(&cookies).map_err(|e| DriverError::Io(e.to_string()))?;
        tokio::fs::write(path, data)
            .await
            .map_err(|e| DriverError::Io(format!("Lỗi ghi '{}': {}", path, e)))?;
        Ok(n)
    }

    pub async fn load_cookies(&self, path: &str) -> DriverResult<usize> {
        let raw = tokio::fs::read(path)
            .await
            .map_err(|e| DriverError::Io(format!("Lỗi đọc '{}': {}", path, e)))?;
        let cookies: Value = serde_json::from_slice(&raw)
            .map_err(|e| DriverError::InvalidInput(format!("JSON cookie hỏng: {}", e)))?;
        let n = cookies.as_array().map(|a| a.len()).unwrap_or(0);
        self.set_cookies(cookies).await?;
        Ok(n)
    }

    fn storage_obj(session: bool) -> &'static str {
        if session { "sessionStorage" } else { "localStorage" }
    }

    pub async fn storage_get(&self, key: Option<&str>, session: bool) -> DriverResult<Value> {
        let s = Self::storage_obj(session);
        if let Some(k) = key {
            self.evaluate(&format!("{}.getItem({})", s, js_str(k))).await
        } else {
            self.evaluate(&format!("Object.fromEntries(Object.entries({}))", s)).await
        }
    }

    pub async fn storage_set(&self, key: &str, value: &str, session: bool) -> DriverResult<()> {
        let s = Self::storage_obj(session);
        self.evaluate(&format!("{}.setItem({}, {})", s, js_str(key), js_str(value))).await.map(|_| ())
    }

    pub async fn storage_clear(&self, session: bool) -> DriverResult<()> {
        self.evaluate(&format!("{}.clear()", Self::storage_obj(session))).await.map(|_| ())
    }

    // ───────────────────────────── Dialogs ─────────────────────────────

    pub fn set_dialog_handler(&self, mode: Option<(bool, Option<String>)>) -> DriverResult<()> {
        let mut slot = self.dialog_task.lock().map_err(|e| DriverError::Connection(e.to_string()))?;
        if let Some(old) = slot.take() {
            old.abort();
        }
        let Some((accept, prompt_text)) = mode else {
            return Ok(());
        };
        let mut rx = self.cdp.subscribe();
        let cdp = Arc::clone(&self.cdp);
        // Spawn on the captured Tokio runtime handle so sync Python calls (`tab.auto_dialog(...)`) never panic
        *slot = Some(self.rt.spawn(async move {
            loop {
                match rx.recv().await {
                    Ok((m, _)) if m == "Page.javascriptDialogOpening" => {
                        let mut p = Map::new();
                        p.insert("accept".into(), json!(accept));
                        if let Some(t) = &prompt_text { p.insert("promptText".into(), json!(t)); }
                        let _ = cdp.call("Page.handleJavaScriptDialog", Value::Object(p)).await;
                    }
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        }));
        Ok(())
    }

    pub async fn handle_dialog(&self, accept: bool, prompt_text: Option<&str>) -> DriverResult<()> {
        let mut p = Map::new();
        p.insert("accept".into(), json!(accept));
        if let Some(t) = prompt_text { p.insert("promptText".into(), json!(t)); }
        self.cdp.call("Page.handleJavaScriptDialog", Value::Object(p)).await.map(|_| ())
    }

    // ───────────────────────────── Capture ─────────────────────────────

    pub async fn screenshot(
        &self,
        file_path: Option<String>,
        full_page: bool,
        format: &str,
        quality: Option<i64>,
        selector: Option<&str>,
    ) -> DriverResult<Vec<u8>> {
        let fmt = match format { "jpeg" | "jpg" => "jpeg", "webp" => "webp", _ => "png" };
        let mut p = Map::new();
        p.insert("format".into(), json!(fmt));
        if fmt != "png" {
            p.insert("quality".into(), json!(quality.unwrap_or(85)));
        }

        if let Some(sel) = selector {
            self.wait_for_selector(sel, 10000, true).await?;
            let in_frame = !self.frame_chain.is_empty() || self.top_cdp.is_some();
            let (ox, oy, _, _) = if in_frame {
                self.full_frame_offset_and_size().await
            } else {
                (0.0, 0.0, 0.0, 0.0)
            };
            let (tsx, tsy) = if in_frame {
                self.top_scroll_offset().await
            } else {
                (0.0, 0.0)
            };
            let rect_expr = if in_frame {
                format!(
                    "(() => {{ const el = {}; if (!el) return null; \
                     el.scrollIntoView({{ block: 'center', behavior: 'instant' }}); \
                     const r = el.getBoundingClientRect(); \
                     return {{ x: r.left, y: r.top, width: r.width, height: r.height }}; }})()",
                    sel_expr(sel)
                )
            } else {
                format!(
                    "(() => {{ const el = {}; if (!el) return null; \
                     el.scrollIntoView({{ block: 'center', behavior: 'instant' }}); \
                     const r = el.getBoundingClientRect(); \
                     return {{ x: r.left + scrollX, y: r.top + scrollY, width: r.width, height: r.height }}; }})()",
                    sel_expr(sel)
                )
            };
            let mut r = self.evaluate(&rect_expr).await?;
            if r.is_null() {
                if let Some(&nid) = self.pierce_find_ids(sel).await.unwrap_or_default().first() {
                    let node_js = if in_frame {
                        "function() { \
                            this.scrollIntoView({ block: 'center', behavior: 'instant' }); \
                            const b = this.getBoundingClientRect(); \
                            return { x: b.left, y: b.top, width: b.width, height: b.height }; \
                        }"
                    } else {
                        "function() { \
                            this.scrollIntoView({ block: 'center', behavior: 'instant' }); \
                            const b = this.getBoundingClientRect(); \
                            return { x: b.left + scrollX, y: b.top + scrollY, width: b.width, height: b.height }; \
                        }"
                    };
                    r = self.call_on_node(nid, node_js, vec![]).await?;
                }
            }
            let mut clip = r
                .as_object()
                .cloned()
                .ok_or_else(|| DriverError::NotFound("Không lấy được kích thước phần tử".to_string()))?;
            if in_frame {
                let x = clip.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) + ox + tsx;
                let y = clip.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) + oy + tsy;
                clip.insert("x".into(), json!(x));
                clip.insert("y".into(), json!(y));
            }
            clip.insert("scale".into(), json!(1));
            p.insert("clip".into(), Value::Object(clip));
            p.insert("captureBeyondViewport".into(), json!(true));
        } else if self.top_cdp.is_some() {
            // Capture the OOPIF's bounding box on the top-level target (Chromium forbids Page.captureScreenshot on iframe targets)
            let (ox, oy, w, h) = self.full_frame_offset_and_size().await;
            let (tsx, tsy) = self.top_scroll_offset().await;
            if w > 0.0 && h > 0.0 {
                p.insert(
                    "clip".into(),
                    json!({ "x": ox + tsx, "y": oy + tsy, "width": w, "height": h, "scale": 1 }),
                );
                p.insert("captureBeyondViewport".into(), json!(true));
            }
        } else if full_page {
            let m = self.capture_session().call("Page.getLayoutMetrics", json!({})).await?;
            let size = m.get("cssContentSize").or_else(|| m.get("contentSize")).cloned().unwrap_or(Value::Null);
            let w = size.get("width").and_then(|v| v.as_f64()).unwrap_or(1280.0).ceil();
            let h = size.get("height").and_then(|v| v.as_f64()).unwrap_or(800.0).ceil();
            p.insert("clip".into(), json!({ "x": 0, "y": 0, "width": w, "height": h, "scale": 1 }));
            p.insert("captureBeyondViewport".into(), json!(true));
        }

        let res = self.capture_session().call("Page.captureScreenshot", Value::Object(p)).await?;
        let b64 = res
            .get("data")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DriverError::Connection("Không nhận được dữ liệu screenshot từ CDP".to_string()))?;
        let bytes = BASE64_STANDARD
            .decode(b64.trim())
            .map_err(|e| DriverError::Io(format!("Lỗi giải mã base64 screenshot: {}", e)))?;

        if let Some(path) = file_path {
            tokio::fs::write(&path, &bytes)
                .await
                .map_err(|e| DriverError::Io(format!("Lỗi ghi file ảnh '{}': {}", path, e)))?;
        }
        Ok(bytes)
    }

    pub async fn pdf(&self, file_path: Option<String>, landscape: bool) -> DriverResult<Vec<u8>> {
        let res = self.cdp.call("Page.printToPDF", json!({ "printBackground": true, "landscape": landscape })).await?;
        let b64 = res
            .get("data")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DriverError::Connection("Không nhận được dữ liệu PDF".to_string()))?;
        let bytes = BASE64_STANDARD
            .decode(b64.trim())
            .map_err(|e| DriverError::Io(format!("Lỗi giải mã base64 PDF: {}", e)))?;
        if let Some(path) = file_path {
            tokio::fs::write(&path, &bytes)
                .await
                .map_err(|e| DriverError::Io(format!("Lỗi ghi file PDF '{}': {}", path, e)))?;
        }
        Ok(bytes)
    }

    pub async fn sleep(&self, seconds: f64) {
        tokio::time::sleep(Duration::from_secs_f64(seconds.max(0.0))).await;
    }
}
