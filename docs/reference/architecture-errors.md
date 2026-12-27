# Architecture & Error Handling

This page documents how `best-driver` is structured internally across Rust (`PyO3` + `Tokio`) and Python, and how Rust errors map cleanly to standard Python exception classes.

---

## System Architecture

```mermaid
flowchart TD
    PY["Python Application (PEP 561 Typed .pyi)"]
    FFI["PyO3 0.30 Direct serde_json Value FFI (Zero GIL on I/O)"]
    TOKIO["Tokio Async Runtime (best_driver.cdylib)"]
    WS["Single Browser-Level CDP WebSocket (flatten: true)"]
    MUX["SessionId Multiplexer + Per-Target OnceCell Auto-Attach"]
    AD["Native Rust AdblockEngine (adblock-rust, ~3.75 us/req)"]
    IN["Biological Input Physics (Cubic Bezier + QWERTY + Touch)"]
    WIN["Native Win32 FFI (hide_window Cloak + App Chrome)"]
    CHROME["Stock Chromium Engine (Chrome / Brave / Edge / Chromium)"]

    PY --> FFI --> TOKIO
    TOKIO --> WS
    TOKIO --> AD
    TOKIO --> IN
    TOKIO --> WIN
    WS --> MUX --> CHROME
    AD --> MUX
    IN --> MUX
    WIN --> CHROME
```

### Why One Flattened WebSocket Matters

Traditional Python CDP wrappers open a separate HTTP `/json` discovery request (requiring `reqwest` or `aiohttp`) plus one WebSocket connection per tab. That breaks down under concurrency, leaks sockets, and misses popups/OOPIFs before their first JavaScript statement runs.

`best-driver` uses **zero HTTP client crates** (`reqwest` is not in `Cargo.toml`):

1. Launches Chromium with `--remote-debugging-port=0` and reads `DevToolsActivePort` (atomic kernel port assignment, zero race conditions across parallel launches) or connects via raw `tokio::net::TcpStream` `/json/version` discovery.
2. Opens **one persistent browser-level WebSocket** and enables `Target.setAutoAttach(autoAttach=True, waitForDebuggerOnStart=True, flatten=True)`.
3. Every tab, popup, OOPIF, and Web Worker is routed in Rust over that single socket by its CDP `sessionId`.

---

## Source Tree Layout

### Rust Core (`src/`)

| File | Responsibility |
| :--- | :--- |
| `src/lib.rs` | PyO3 module entry, `BrowserCore` auto-attach supervisor (`OnceCell`), paused-target stealth & worker UA override patching, Python bindings for `Browser`, `BrowserContext`, `Tab`, `Element`, `EventStream`, `AdblockEngine`, `start`, `connect`. |
| `src/cdp.rs` | Single browser-level `CdpConnection` WebSocket multiplexer, lightweight `CdpSession` per `sessionId`, session-filtered `SessionEventRx`, per-tab `worker_ua_overrides` registry. |
| `src/browser.rs` | Chromium binary auto-discovery, process launcher (`STARTF_FORCEOFFFEEDBACK`), Win32 `hide_window` cloaking (`WS_EX_LAYERED` + `ITaskbarList`), native Win32 window chrome (`apply_window_chrome` / `restore_window_chrome`), OS `LockFileEx`/`flock` shared profile lease manager (`reuse_existing=True`), graceful shutdown & RAII temp profile cleanup. |
| `src/tab.rs` | Per-tab & per-iframe controller (without `Runtime.enable`): navigation, waiting, actionability checks, native `backendNodeId` element ops, closed Shadow DOM fallback, Android/iOS mobile emulation (`IOS_SAFARI_PARITY_JS`), isolated-world execution, stealth overlays (`cdp` & `shadow`), downloads, cookies, storage, screenshots, PDF. |
| `src/locator.rs` | Smart Locator JS codegen (`sel_expr`, `sel_all_expr`, `child_sel_fn`, `child_sel_all_fn`) plus pure-Rust `find_pierced_backend_node_ids` tree walker for `#shadow-root (closed)`. |
| `src/input.rs` | Cubic Bézier mouse trajectory math, natural mouse origin & jitter, S-curve swipe/touch gesture generator, authentic QWERTY `char_key_spec()` (`code`, `windowsVirtualKeyCode`, `ShiftLeft`), and special-key/chord dispatcher. |
| `src/adblock.rs` | Native Brave `adblock-rust` engine (`Send + Sync`), curated default rules, built-in `$redirect` surrogates, uBlock scriptlets, `adoptedStyleSheets` cosmetic injector, and atomic `.dat` snapshot serialization. |
| `src/evasion.js` | Prototype-only anti-detection script injected via `Page.addScriptToEvaluateOnNewDocument` (`Object.getOwnPropertyNames(navigator) == []`). |
| `src/error.rs` | Typed `DriverError` enum mapped directly to standard Python exceptions. |

### Python Layer (`python/best_driver/`)

| File | Responsibility |
| :--- | :--- |
| `__init__.py` | Public exports and Python-side method attachments on `Tab`, `Browser`, and `BrowserContext`. |
| `__init__.pyi` & `best_driver.pyi` | Complete PEP 561 type stubs (`py.typed`) with `@overload`s, `Literal`s, and `TypedDict`s. |
| `locator.py` | Lazy auto-retrying `Locator`, `FrameLocator`, `.filter()`, `.nth()`, and Playwright-style ARIA `get_by_*` builders. |
| `network.py` | `tab.route()`, `Route`, `HarRecorder`, `RequestStream`, `ResponseStream`, `StreamedRequest`, `StreamedResponse`. |
| `events.py` | `PopupExpectation`, `PopupStream`, opt-in refcounted `ConsoleStream` & `PageErrorStream`, stealth-safe `CrashStream`. |
| `pool.py` | `BrowserPool`, `PoolStream`, `run_parallel()`, proxy rotation, retries, timeouts, and crash auto-recovery. |
| `desktop.py` | `start_app()`, `start_mobile_app()`, `apply_desktop_mode()`, `DesktopOptions`, `DesktopHandle`, `MobileDevice`, `ANDROID_DEVICES`, `IOS_DEVICES`, `MOBILE_DEVICES`. |
| `tls.py` | `tab.fingerprint()`, `tab.storage_state()`, `tab.load_storage_state()`, `tab.tls_session()`, `tab.sync_from_tls()`. |
| `tracing.py` | `TraceRecorder`, `start_tracing()`, `trace_snapshot()`, `stop_tracing()`, standalone HTML Trace Viewer generator. |
| `cleanup.py` | Conflict-safe `best_driver.cleanup()` temp profile and orphan process cleaner. |

---

## Error Handling & Exception Mapping

Every Rust `DriverError` variant translates to a standard Python built-in exception class so you do not need to import custom error hierarchies:

| Rust `DriverError` Variant | Python Exception | Typical Causes |
| :--- | :--- | :--- |
| `DriverError::Timeout` | `TimeoutError` | `wait_for()`, `wait_for_response()`, `wait_for_download()`, `expect_popup()`, `Locator.wait_for()`, CDP 60s RPC timeout, or browser launch timeout |
| `DriverError::InvalidInput` | `ValueError` | Unsupported `press_key()` key name, malformed cookie dict, invalid `MobileDevice` dimensions, non-`<iframe>` passed to `tab.iframe()`, missing `.ico` path |
| `DriverError::BrowserClosed` | `RuntimeError` | Command sent after browser closed or WebSocket disconnected |
| `DriverError::Launch` | `RuntimeError` | Chromium binary not found or exited immediately on launch |
| `DriverError::Connection` | `RuntimeError` | Failed to reach `/json/version` or WebSocket endpoint |
| `DriverError::Cdp` | `RuntimeError` | Chromium rejected a CDP method or target no longer exists |
| `DriverError::JsException` | `RuntimeError` | Uncaught JavaScript exception inside `tab.evaluate()` |
| `DriverError::NotFound` / `StaleElement` | `RuntimeError` | Element missing or `backendNodeId` invalidated after DOM re-render (use lazy `tab.locator()` to auto-retry!) |
| `DriverError::Io` | `RuntimeError` | File read/write error (screenshots, PDF, cookies, `.dat` snapshots, HAR/trace export) |

### Resilient Error-Handling Pattern

```python
import best_driver

try:
    await tab.locator("#checkout-btn").click(timeout_ms=8000)
except TimeoutError:
    await tab.screenshot("timeout_debug.png", full_page=True)
    raise
except RuntimeError as exc:
    if not await tab.is_alive():
        tab = await browser.new_tab("https://example.com")
    else:
        raise exc
```
