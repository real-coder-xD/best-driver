// src/cdp.rs — Rust 2021, tokio + tokio-tungstenite: single browser-level CDP WebSocket with flattened session multiplexing
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc, oneshot, watch, Mutex};
use tokio_tungstenite::connect_async_with_config;
use tokio_tungstenite::tungstenite::protocol::{Message, WebSocketConfig};

use crate::error::{DriverError, DriverResult};

type PendingEntry = (Option<String>, oneshot::Sender<Result<Value, String>>);
type Pending = Arc<Mutex<HashMap<u64, PendingEntry>>>;

const CALL_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct CdpEvent {
    pub session_id: Option<String>,
    pub method: String,
    pub params: Value,
}

/// Single browser-level CDP WebSocket multiplexer supporting flattened sessions (`sessionId` routing).
pub struct CdpConnection {
    next_id: AtomicU64,
    outgoing_tx: mpsc::UnboundedSender<String>,
    pending: Pending,
    event_tx: broadcast::Sender<CdpEvent>,
    closed: Arc<AtomicBool>,
    close_tx: watch::Sender<bool>,
    worker_ua_overrides: std::sync::Mutex<HashMap<String, Value>>,
}

async fn mark_closed(
    closed: &AtomicBool,
    close_tx: &watch::Sender<bool>,
    event_tx: &broadcast::Sender<CdpEvent>,
    pending: &Pending,
) {
    let was_open = !closed.swap(true, Ordering::SeqCst);
    let _ = close_tx.send(true);
    if was_open {
        let _ = event_tx.send(CdpEvent {
            session_id: None,
            method: "_internal.wsClosed".to_string(),
            params: Value::Null,
        });
    }
    pending.lock().await.clear();
}

impl CdpConnection {
    pub async fn connect(ws_url: &str) -> DriverResult<Arc<Self>> {
        // Full-page screenshots and large response bodies can exceed tungstenite's default 16MB cap
        let mut cfg = WebSocketConfig::default();
        cfg.max_message_size = None;
        cfg.max_frame_size = None;

        let (ws_stream, _) = tokio::time::timeout(
            Duration::from_secs(15),
            connect_async_with_config(ws_url, Some(cfg), false),
        )
        .await
        .map_err(|_| DriverError::Timeout("Timeout 15s khi kết nối WebSocket CDP".to_string()))?
        .map_err(|e| DriverError::Connection(format!("Không kết nối được WebSocket CDP: {}", e)))?;

        let (mut write, mut read) = ws_stream.split();
        let (outgoing_tx, mut outgoing_rx) = mpsc::unbounded_channel::<String>();
        let (event_tx, _) = broadcast::channel(8192);

        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let pending_recv = Arc::clone(&pending);
        let pending_write = Arc::clone(&pending);
        let event_tx_read = event_tx.clone();
        let event_tx_write = event_tx.clone();
        let closed = Arc::new(AtomicBool::new(false));
        let closed_recv = Arc::clone(&closed);
        let closed_write = Arc::clone(&closed);
        let (close_tx, mut close_write_rx) = watch::channel(false);
        let mut close_read_rx = close_tx.subscribe();
        let close_tx_read = close_tx.clone();
        let close_tx_write = close_tx.clone();

        tokio::spawn(async move {
            loop {
                if *close_write_rx.borrow() {
                    break;
                }
                tokio::select! {
                    res = close_write_rx.changed() => {
                        if res.is_err() || *close_write_rx.borrow() {
                            break;
                        }
                    }
                    msg = outgoing_rx.recv() => {
                        match msg {
                            Some(m) => {
                                if write.send(Message::Text(m.into())).await.is_err() {
                                    mark_closed(&closed_write, &close_tx_write, &event_tx_write, &pending_write).await;
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                }
            }
            // Bound sink close so a dead/half-open peer can never pin the TCP handle in CLOSE_WAIT
            let _ = tokio::time::timeout(Duration::from_millis(500), write.close()).await;
        });

        tokio::spawn(async move {
            loop {
                if *close_read_rx.borrow() {
                    break;
                }
                let item = tokio::select! {
                    res = close_read_rx.changed() => {
                        if res.is_err() || *close_read_rx.borrow() {
                            break;
                        }
                        continue;
                    }
                    next = read.next() => next,
                };
                let Some(Ok(msg)) = item else { break };
                match msg {
                    Message::Text(text) => {
                        let Ok(json) = serde_json::from_str::<Value>(&text) else { continue };
                        if let Some(id) = json.get("id").and_then(|v| v.as_u64()) {
                            let entry = pending_recv.lock().await.remove(&id);
                            if let Some((_, chan)) = entry {
                                let res = match json.get("error") {
                                    Some(err) => Err(err.to_string()),
                                    None => Ok(json.get("result").cloned().unwrap_or(Value::Null)),
                                };
                                let _ = chan.send(res);
                            }
                        } else if let Some(method) = json.get("method").and_then(|m| m.as_str()) {
                            let session_id = json
                                .get("sessionId")
                                .and_then(|s| s.as_str())
                                .map(str::to_string);
                            let params = json.get("params").cloned().unwrap_or(Value::Null);
                            // Immediately fail any in-flight RPCs targeting a detached session so
                            // callers (e.g. `window.close()` or crashed tabs) never hang for 60s.
                            if method == "Target.detachedFromTarget" {
                                if let Some(detached_sid) = params.get("sessionId").and_then(|v| v.as_str()) {
                                    let mut map = pending_recv.lock().await;
                                    map.retain(|_, (sid, _)| sid.as_deref() != Some(detached_sid));
                                }
                            }
                            let _ = event_tx_read.send(CdpEvent {
                                session_id,
                                method: method.to_string(),
                                params,
                            });
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            // Socket closed: mark closed, wake writer task so TCP handle drops immediately (no CLOSE_WAIT),
            // broadcast `_internal.wsClosed`, and fail all in-flight RPC callers.
            mark_closed(&closed_recv, &close_tx_read, &event_tx_read, &pending_recv).await;
        });

        Ok(Arc::new(Self {
            next_id: AtomicU64::new(1),
            outgoing_tx,
            pending,
            event_tx,
            closed,
            close_tx,
            worker_ua_overrides: std::sync::Mutex::new(HashMap::new()),
        }))
    }

    /// Sets or clears a dynamic UA override scoped to `target_id`'s worker targets.
    pub fn set_worker_ua_override(&self, target_id: &str, params: Option<Value>) {
        if let Ok(mut g) = self.worker_ua_overrides.lock() {
            match params {
                Some(v) => {
                    g.insert(target_id.to_string(), v);
                }
                None => {
                    g.remove(target_id);
                }
            }
        }
    }

    /// Resolves the worker UA override for `parent_id` (or the sole active override when a
    /// service/shared worker reports no `parentId`).
    pub fn worker_ua_override_for(&self, parent_id: Option<&str>) -> Option<Value> {
        let g = self.worker_ua_overrides.lock().ok()?;
        if let Some(pid) = parent_id.filter(|s| !s.is_empty()) {
            return g.get(pid).cloned();
        }
        if g.len() == 1 {
            return g.values().next().cloned();
        }
        None
    }

    /// Returns `true` while the underlying browser CDP WebSocket is open.
    pub fn is_open(&self) -> bool {
        !self.closed.load(Ordering::SeqCst)
    }

    /// Immediately closes the underlying CDP WebSocket so Chromium cleans up sessions/Fetch on this connection.
    pub fn close(&self) {
        let was_open = !self.closed.swap(true, Ordering::SeqCst);
        let _ = self.close_tx.send(true);
        if was_open {
            let _ = self.event_tx.send(CdpEvent {
                session_id: None,
                method: "_internal.wsClosed".to_string(),
                params: Value::Null,
            });
        }
    }

    pub async fn call_raw(
        &self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> DriverResult<Value> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(DriverError::Connection(format!(
                "CDP Call [{}] thất bại: kết nối đã đóng",
                method
            )));
        }

        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let payload = match session_id {
            Some(sid) => json!({ "id": id, "sessionId": sid, "method": method, "params": params }),
            None => json!({ "id": id, "method": method, "params": params }),
        };

        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().await;
            if self.closed.load(Ordering::SeqCst) {
                return Err(DriverError::Connection(format!(
                    "CDP Call [{}] thất bại: kết nối đã đóng",
                    method
                )));
            }
            pending.insert(id, (session_id.map(str::to_string), tx));
        }

        if let Err(e) = self.outgoing_tx.send(payload.to_string()) {
            self.pending.lock().await.remove(&id);
            return Err(DriverError::Connection(format!("Không thể gửi lệnh CDP [{}]: {}", method, e)));
        }

        // Re-check closed after enqueue so a concurrent read-loop shutdown can never orphan `id` for 60s
        if self.closed.load(Ordering::SeqCst) {
            self.pending.lock().await.remove(&id);
            return Err(DriverError::Connection(format!(
                "CDP Call [{}] thất bại: kết nối đã đóng",
                method
            )));
        }

        match tokio::time::timeout(CALL_TIMEOUT, rx).await {
            Ok(Ok(Ok(val))) => Ok(val),
            Ok(Ok(Err(detail))) => Err(DriverError::Cdp {
                method: method.to_string(),
                detail,
            }),
            Ok(Err(_)) => Err(DriverError::Connection(format!(
                "CDP Call [{}] bị huỷ hoặc kết nối đã đóng",
                method
            ))),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(DriverError::Timeout(format!(
                    "CDP Call [{}] timeout sau {}s",
                    method,
                    CALL_TIMEOUT.as_secs()
                )))
            }
        }
    }

    /// Sends a browser-level CDP command (no `sessionId`).
    pub async fn call(&self, method: &str, params: Value) -> DriverResult<Value> {
        self.call_raw(None, method, params).await
    }

    /// Creates a lightweight flattened session handle over this shared WebSocket.
    pub fn session(self: &Arc<Self>, session_id: String) -> Arc<CdpSession> {
        Arc::new(CdpSession {
            conn: Arc::clone(self),
            session_id,
        })
    }

    /// Subscribes to ALL events across the browser WebSocket (all sessions).
    pub fn subscribe(&self) -> broadcast::Receiver<CdpEvent> {
        self.event_tx.subscribe()
    }

    /// Emits an internal lifecycle event on the shared broadcast bus (e.g. after auto-attach resume).
    pub fn emit_internal(&self, method: &str, params: Value) {
        let _ = self.event_tx.send(CdpEvent {
            session_id: None,
            method: method.to_string(),
            params,
        });
    }
}

impl Drop for CdpConnection {
    fn drop(&mut self) {
        self.close();
    }
}

/// Lightweight per-target flattened session handle multiplexed over the single browser `CdpConnection`.
pub struct CdpSession {
    conn: Arc<CdpConnection>,
    pub session_id: String,
}

enum SessionFilter {
    Session(String),
    Popups {
        opener_target_id: String,
        parent_context_id: Option<String>,
        parent_session_id: String,
    },
}

/// Event stream filtered strictly to one flattened `sessionId` or popups opened by a parent target.
pub struct SessionEventRx {
    rx: broadcast::Receiver<CdpEvent>,
    closed: Arc<AtomicBool>,
    close_rx: watch::Receiver<bool>,
    filter: SessionFilter,
}

impl SessionEventRx {
    pub async fn recv(&mut self) -> Result<(String, Value), broadcast::error::RecvError> {
        loop {
            if self.closed.load(Ordering::SeqCst) || *self.close_rx.borrow() {
                return Err(broadcast::error::RecvError::Closed);
            }
            let ev_res = tokio::select! {
                res = self.close_rx.changed() => {
                    if res.is_err() || *self.close_rx.borrow() {
                        return Err(broadcast::error::RecvError::Closed);
                    }
                    continue;
                }
                msg = self.rx.recv() => msg,
            };
            match ev_res {
                Ok(ev) => {
                    if ev.method == "_internal.wsClosed" {
                        return Err(broadcast::error::RecvError::Closed);
                    }
                    match &self.filter {
                    SessionFilter::Session(sid) => {
                        if ev.session_id.as_deref() == Some(sid.as_str()) {
                            return Ok((ev.method, ev.params));
                        }
                        // Terminate session streams immediately when their CDP target detaches
                        // (tab.close(), ctx.close(), or JS window.close()).
                        if ev.method == "Target.detachedFromTarget"
                            && ev.params.get("sessionId").and_then(|v| v.as_str())
                                == Some(sid.as_str())
                        {
                            return Err(broadcast::error::RecvError::Closed);
                        }
                    }
                    SessionFilter::Popups {
                        opener_target_id,
                        parent_context_id,
                        parent_session_id,
                    } => {
                        if ev.method == "Target.detachedFromTarget"
                            && ev.params.get("sessionId").and_then(|v| v.as_str())
                                == Some(parent_session_id.as_str())
                        {
                            return Err(broadcast::error::RecvError::Closed);
                        }
                        if ev.method == "_internal.popupReady" {
                            let opener = ev
                                .params
                                .pointer("/targetInfo/openerId")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty());
                            let ev_ctx = ev
                                .params
                                .pointer("/targetInfo/browserContextId")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty());
                            // Match explicit openerId OR implicit rel="noopener" (<a target="_blank">) in same context
                            let matched = match opener {
                                Some(op) => op == opener_target_id.as_str(),
                                None => match parent_context_id.as_deref() {
                                    Some(pc) => ev_ctx == Some(pc),
                                    None => true,
                                },
                            };
                            if matched {
                                return Ok((ev.method, ev.params));
                            }
                        }
                    }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

impl CdpSession {
    /// Sends a CDP command scoped to this target's flattened `sessionId`.
    pub async fn call(&self, method: &str, params: Value) -> DriverResult<Value> {
        self.conn.call_raw(Some(&self.session_id), method, params).await
    }

    /// Sends a browser-level CDP command (e.g. `Target.closeTarget`, `Browser.grantPermissions`).
    pub async fn call_browser(&self, method: &str, params: Value) -> DriverResult<Value> {
        self.conn.call(method, params).await
    }

    /// Subscribes to CDP events belonging ONLY to this session.
    pub fn subscribe(&self) -> SessionEventRx {
        SessionEventRx {
            rx: self.conn.subscribe(),
            closed: Arc::clone(&self.conn.closed),
            close_rx: self.conn.close_tx.subscribe(),
            filter: SessionFilter::Session(self.session_id.clone()),
        }
    }

    /// Subscribes to popup events opened by `opener_target_id` (including implicit `rel="noopener"` `<a target="_blank">`).
    pub fn subscribe_popups(
        &self,
        opener_target_id: String,
        parent_context_id: Option<String>,
    ) -> SessionEventRx {
        SessionEventRx {
            rx: self.conn.subscribe(),
            closed: Arc::clone(&self.conn.closed),
            close_rx: self.conn.close_tx.subscribe(),
            filter: SessionFilter::Popups {
                opener_target_id,
                parent_context_id,
                parent_session_id: self.session_id.clone(),
            },
        }
    }

    /// Subscribes to ALL events on the underlying browser WebSocket (used for browser-scoped events like downloads).
    pub fn subscribe_all(&self) -> broadcast::Receiver<CdpEvent> {
        self.conn.subscribe()
    }

    /// Returns the shared browser-level CDP connection (for attaching child OOPIF sessions).
    pub fn connection(&self) -> &Arc<CdpConnection> {
        &self.conn
    }

    pub async fn wait_until<F>(
        rx: &mut SessionEventRx,
        timeout_ms: u64,
        mut pred: F,
    ) -> DriverResult<(String, Value)>
    where
        F: FnMut(&str, &Value) -> bool,
    {
        let fut = async {
            loop {
                match rx.recv().await {
                    Ok((method, params)) => {
                        if pred(&method, &params) {
                            return Ok((method, params));
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => {
                        return Err(DriverError::Connection("Kênh sự kiện CDP đã đóng".to_string()));
                    }
                }
            }
        };
        tokio::time::timeout(Duration::from_millis(timeout_ms), fut)
            .await
            .unwrap_or_else(|_| {
                Err(DriverError::Timeout(format!(
                    "Chờ sự kiện CDP quá {}ms",
                    timeout_ms
                )))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    #[tokio::test]
    async fn peer_close_wakes_writer_drops_tcp_and_fails_late_subscribe() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let (server_done_tx, server_done_rx) = oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            // Receive one CDP request, then abruptly close WebSocket + TCP (simulating Chrome crash)
            let _ = ws.next().await;
            let _ = ws.close(None).await;
            drop(ws);
            let _ = server_done_tx.send(());
        });

        let conn = CdpConnection::connect(&format!("ws://{}", addr)).await.unwrap();
        let session = conn.session("S1".to_string());

        // In-flight RPC must fail promptly (well under 60s CALL_TIMEOUT) when peer dies
        let err = tokio::time::timeout(
            Duration::from_secs(2),
            conn.call("Browser.getVersion", json!({})),
        )
        .await
        .expect("in-flight RPC must not hang for CALL_TIMEOUT")
        .unwrap_err();
        assert!(matches!(err, DriverError::Connection(_)));

        server_done_rx.await.unwrap();
        server.await.unwrap();

        // Writer task must have been woken via `close_tx.send(true)` (no CLOSE_WAIT)
        assert!(!conn.is_open());
        assert!(*conn.close_tx.borrow(), "close_tx must signal true after reader EOF");

        // Subscribing AFTER socket closed must fail immediately instead of waiting full timeout_ms
        let mut late_rx = session.subscribe();
        let res = tokio::time::timeout(
            Duration::from_millis(250),
            CdpSession::wait_until(&mut late_rx, 10_000, |_, _| true),
        )
        .await
        .expect("wait_until on closed connection must return immediately");
        assert!(matches!(res, Err(DriverError::Connection(_))));
    }

    #[tokio::test]
    async fn drop_without_close_closes_ws_cleanly_without_spin() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            // Wait for client's Close frame / EOF triggered by CdpConnection::drop
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        });

        let conn = CdpConnection::connect(&format!("ws://{}", addr)).await.unwrap();
        drop(conn); // Intentionally omit `.close()`

        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .expect("Drop must close WebSocket and wake tasks promptly")
            .unwrap();
    }
}
