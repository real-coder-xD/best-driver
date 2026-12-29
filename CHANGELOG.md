# Changelog

All notable changes to `best-driver` are documented in this file.

## [0.5.9] - 2026-12-29

### Added
- **Consistent New-Window Mode Inheritance (`python/best_driver/desktop.py`, `DesktopOptions.new_window_mode`, `DesktopHandle.new_window()`, `DesktopHandle.child_handles`)**:
  - Added `new_window_mode: Literal["inherit", "block", "native"] = "inherit"` on `DesktopOptions` so `Ctrl+N`, `Ctrl+Shift+N`, and `target="_blank"` / `window.open()` popups automatically match Window 1's exact mode:
    - **`app → app`**: detects stray `TYPE_NORMAL` browser windows (`chrome://newtab/`, `edge://newtab/`, `brave://newtab/`, or `outerHeight - innerHeight > 60`) via CDP `Target.getTargetInfo` / `Page.getNavigationHistory`, closes them, and spawns a genuine chromeless `TYPE_APP_POPUP` window (`delta = 39px`) from `about:blank` before navigating so Android/iOS mobile emulation never leaks Desktop UA, clears `window.opener = null`, and inherits isolated guards, dialog toasts, Win32 chrome, and Web Worker `platform` parity.
    - **`browser → browser`**: keeps regular tabbed browser windows intact while inheriting active `DesktopOptions` when `mode="browser"`.
    - **`"block"`**: automatically closes newly opened windows/popups for single-window / kiosk apps.
  - Added `await handle.new_window(url=None)` and live `handle.child_handles` (with automatic dead-child pruning when windows close).
- **Full Documentation Handbook & GitHub Pages CI (`docs/`, `mkdocs.yml`, `.github/workflows/docs.yml`)**:
  - Added complete 24-chapter MkDocs Material documentation site (including exhaustive per-class API Reference covering 100% of `__all__`, Mermaid architecture diagrams, migration guides, and auto-deployed GitHub Pages at `https://real-coder-xD.github.io/best-driver/`).
  - Live verified `Pixelscan` (`fingerprint-check` consistent + `bot-check` all Clear) and `CreepJS` (`0% headless`, `0% stealth`, `0` Lies/Trash) across both headful and headless (`stealth="standard"`).

### Fixed
- **`switch_mode("app")` `headless` kwarg leak (`python/best_driver/desktop.py`)**: stripped `"headless"` from `start_kwargs` before forwarding to `start_app()` so `app → browser → app` round-trips work cleanly without raising `TypeError` in `dataclasses.replace()`.
- **Dead-root & child window resilience (`python/best_driver/desktop.py`)**: added `_pick_live_tab()` fallback so closing Window 1 while Window 2 is alive still allows `app.new_window()` to spawn chromeless app windows (`delta <= 55`) and allows `app.switch_mode("browser")` / `storage_state()` to succeed cleanly; added Win32 chrome settle for newly materialized child HWNDs and portrait bounds sync on adopted mobile app popups.
- **Static typing & tests (`python/best_driver/desktop.py`, `python/best_driver/__init__.pyi`, `tests/test_desktop.py`, `examples/desktop_app_demo.py`)**: resolved all `pyrefly` and `mypy` checks (`0` errors), added 6 unit/E2E tests covering `app → app`, `browser → browser`, `app → browser → app`, Android/iOS mobile child inheritance, pruning, and `window.opener === null`, and updated `examples/desktop_app_demo.py` (`n` / `b` / `p` / `--new-window-mode`) and `docs/assets/banner.jpg` to `v0.5.9`.

## [0.5.8] - 2026-12-27

### Improved
- **Behavioral Input Realism (`src/input.rs`, `src/tab.rs`)**:
  - Added full US-QWERTY `char_key_spec()` mapping so `human_type()` and `type_text()` dispatch authentic `code` (`KeyA`, `Digit1`, `Period`, `Space`, ...), `windowsVirtualKeyCode` / `nativeVirtualKeyCode`, `unmodifiedText`, and paired `ShiftLeft` down/up events for uppercase letters and shifted symbols (eliminating synthetic `e.code === ""` / `e.keyCode === 0` signatures while preserving Unicode fallback).
  - Added `natural_mouse_origin()` and refined Cubic Bézier micro-tremor/cadence so the first `mouse_move()` on a fresh tab never originates robotically from `(0, 0)` — achieving `26/26` `isBot: false` (`suspiciousClientSideBehavior: false`, `hasCDPMouseLeak: false`, `superHumanSpeed: false`) across Desktop, Android, and iOS behavioral tests.
- **Per-Tab Web Worker UA Isolation (`src/cdp.rs`, `src/tab.rs`, `src/lib.rs`)**:
  - Scoped dynamic mobile `worker_ua_overrides` by `parent_target_id` (with automatic cleanup on `Target.targetDestroyed`) so Desktop and Android/iOS tabs sharing a single `Browser` keep independent Web Worker `navigator.platform` and `userAgent` values with zero cross-tab bleed.
- **Tests & Banner (`tests/test_desktop.py`, `docs/assets/banner.jpg`)**:
  - Added Rust unit tests (`char_key_spec`, `natural_mouse_origin`) and Python E2E tests verifying authentic `code`/`keyCode`/`Shift`, non-`(0,0)` initial cursor origin, and mixed Desktop + Android single-browser worker isolation, and updated banner to `v0.5.8`.

## [0.5.7] - 2026-12-27

### Added
- **Desktop & Mobile App Mode (`python/best_driver/desktop.py`, `start_app`, `start_mobile_app`, `apply_desktop_mode`)**:
  - Added `DesktopOptions`, `DesktopHandle`, `MobileDevice`, `ANDROID_DEVICES` (`pixel_8`, `pixel_9_pro`, `galaxy_s24`, `galaxy_s24_ultra`, `android_compact`), `IOS_DEVICES` (`iphone_16`, `iphone_16_pro_max`, `iphone_15_pro`, `iphone_14`, `iphone_se`), and `MOBILE_DEVICES`.
  - `start_app(url, ...)` launches standalone chromeless `--app=` windows (no tab bar or address bar) with isolated-world context-menu & browser-shortcut guards (`__bd_app`, preserving copy/paste inside editable inputs and selections, zero Main World pollution), dialog-to-toast forwarding (`dialogs="toast"`), sticky Win32 title re-application on `Page.loadEventFired`, `notify()` toast/callback helper, reversible `handle.restore()`, and live `handle.switch_mode("browser" | "app", open_browser_window=..., close_previous=...)`.
  - `start_mobile_app(url, device=...)` boots a blank `data:` `--app=` window before arming mobile emulation so the initial HTTP request never leaks desktop UA/Client Hints, then navigates with portrait window sizing, DPR, touch events, and Android/iOS parity.
- **Native Rust Win32 Window Chrome (`src/browser.rs`, `src/lib.rs`)**:
  - Added `Browser.apply_window_chrome(*, frameless=False, icon=None, app_id=None, title=None, wait_ms=0)` and `Browser.restore_window_chrome()` using raw Win32/COM FFI (`user32`, `shell32`, `ole32`) with atomic `.ico` pre-validation, `PKEY_AppUserModel_ID` taskbar identity, saved original style/title/icons for full restore, and automatic `HICON` cleanup on `stop()`/`Drop` (safe no-op on macOS/Linux).
- **Android & iOS Mobile Emulation, Touch Input & Worker Parity (`src/browser.rs`, `src/cdp.rs`, `src/tab.rs`, `src/lib.rs`)**:
  - Added `Tab.emulate_android(...)`, `Tab.emulate_ios(...)`, `Tab.clear_mobile_emulation()` / `Tab.clear_android_emulation()`, `Tab.set_touch_emulation(...)`, `Tab.tap(x, y)`, `Tab.touch_swipe(x1, y1, x2, y2)`, `Tab.remove_init_script(identifier)`, and optional `user_agent_metadata` parameter on `Tab.set_user_agent(...)`.
  - Propagated dynamic mobile `User-Agent`, `userAgentMetadata`, and `WorkerNavigator.platform` (plus iOS `deviceMemory` / `window.chrome` parity) into dedicated, shared, and service workers before `Runtime.runIfWaitingForDebugger` (zero `Runtime.enable`).
- **Demo, Docs & Test Coverage (`examples/desktop_app_demo.py`, `tests/test_desktop.py`, `README.md`, `docs/GUIDE.md`, `docs/assets/banner.jpg`)**:
  - Added interactive demo `examples/desktop_app_demo.py` (`--site`, `--mobile`, `--frameless`), 32 Rust unit tests, 11 Python unit/E2E tests (including offline 4-mode `web`/`app`/`android`/`ios` anti-detection matrix), updated `README.md`, `docs/GUIDE.md`, PEP 561 stubs, and `v0.5.7` banner.

## [0.5.6] - 2026-12-23

### Added
- **Isolated World `add_init_script()` & Named World Sharing (`src/tab.rs`, `src/lib.rs`, `python/best_driver/__init__.pyi`)**:
  - Added `isolated: bool = False` and `world_name: Optional[str] = None` to `Tab.add_init_script()`, `BrowserContext.add_init_script()`, and `Tab.evaluate()`, enabling persistent isolated V8 world scripts across navigations (`worldName`, defaulting to `"__bd_iso"`) with shared isolated-world state and zero Main World exposure.
- **Stealth Visual Overlays: `highlight()`, `draw_hud()`, `toast()`, `clear_overlay()` (`src/tab.rs`, `src/lib.rs`, `python/best_driver/__init__.pyi`)**:
  - Added `Tab.highlight(target, *, mode="cdp"|"shadow", color=None, outline_color=None, label=None, duration_ms=0)` supporting Smart Locator selectors (piercing Closed Shadow DOM) or `(x, y, width, height)` rects across two modes: Level 2 zero-DOM/zero-JS native CDP `Overlay` (`mode="cdp"`) and Level 1 60fps Closed `#shadow-root` overlays inside an isolated V8 world with live scroll/resize tracking (`mode="shadow"`).
  - Added `Tab.draw_hud()` and stacked auto-dismissing `Tab.toast()` (`level`: `"info"`/`"success"`/`"warn"`/`"error"`, `position`: `"top-right"`/`"top-left"`/`"bottom-right"`/`"bottom-left"`, `theme`: `"dark"`/`"light"`/`"glass"`/`"minimal"`/`"neon"`, plus custom `accent`, `icon`, and CSS `str | dict[str, str]` `style`), rendered via `shadow.adoptedStyleSheets` (strict-CSP `style-src 'none'` safe, zero inline `style` attributes, `pointer-events: none`, opaque `shadowRoot === null`).
  - Added `Tab.clear_overlay(mode="all"|"cdp"|"shadow")` to disable CDP `Overlay` and/or remove the Closed Shadow host.
- **Docs, Banner & E2E Coverage (`README.md`, `docs/GUIDE.md`, `docs/assets/banner.jpg`, `tests/conftest.py`, `tests/test_stealth.py`)**:
  - Updated `README.md`, `docs/GUIDE.md` (Section 4.3–4.4), and `docs/assets/banner.jpg` to `v0.5.6`.
  - Added strict-CSP (`default-src 'self'; style-src 'none';`) test fixture and `test_stealth_isolated_init_script_and_visual_overlays_level1_and_level2` E2E test.

## [0.5.5] - 2026-12-22

### Fixed
- **CDP WebSocket `CLOSE_WAIT` Leak, Watch Spin Loop & Late-Subscribe Hang (`src/cdp.rs`, `src/lib.rs`)**:
  - Unified bidirectional socket teardown (`mark_closed`) so both the reader task (on Chrome crash / EOF / `Message::Close`) and the writer task (on `write.send()` IO error) atomically set `closed = true`, signal `close_tx.send(true)`, broadcast `_internal.wsClosed` once, and clear all in-flight `pending` RPCs immediately — waking the sibling task to close (with a 500ms sink timeout) and drop the TCP handle with zero `CLOSE_WAIT` sockets and zero 60s RPC hangs.
  - Guarded every `tokio::sync::watch::Receiver::changed()` branch in `src/cdp.rs` and `PyEventStream::next()` (`src/lib.rs`) with `res.is_err() || *rx.borrow()`, and implemented `Drop for CdpConnection` calling `self.close()` — eliminating potential 100% CPU spin loops if a connection or event stream is dropped without calling `.close()`.
  - Added `closed` and `close_rx` checks + `tokio::select!` wakeup to `SessionEventRx::recv()` so subscribing after WebSocket closure (or during broadcast lag) fails immediately instead of waiting for `timeout_ms`.
  - Added Tokio unit tests verifying peer-crash writer wakeup / late-subscribe fast-fail and `Drop` without `.close()`, and stabilized timing jitter in `tests/test_pool.py`.

## [0.5.4] - 2026-12-22

### Added
- **Shared Persistent Profiles Across Threads & Processes (`start(..., reuse_existing=True)`)** (`src/browser.rs`, `src/lib.rs`, `python/best_driver/__init__.pyi`):
  - Coordinates launch, attach, and shutdown across concurrent Python threads and independent OS processes sharing one `user_data_dir` using pure-Rust OS advisory file locks (`LockFileEx` on Windows, `flock` on Linux/macOS — zero external crates).
  - First caller launches Chromium while holding `<user_data_dir>/.best_driver.lock`; subsequent callers probe live `DevToolsActivePort` and attach cleanly without `SingletonLock` collisions.
  - Tracks active clients via OS shared locks (`<user_data_dir>/.best_driver.users`): exiting one thread/process (or even hard-killing it via `SIGKILL`/`TerminateProcess` or dropping via GC) never kills Chromium while another client remains attached; only the last remaining client (unless `keep_open=True`) sends graceful `Browser.close` and waits for both the CDP port and Chromium PID (`<user_data_dir>/.best_driver.pid`) to exit before releasing the lock.
  - On Windows, attached clients passing `hide_window=True` also attach a `CloakWatcher` to the shared Chromium PID so newly opened windows remain cloaked even after the original launcher exits.
- **Independent OS Windows on One Live Profile (`new_tab(..., new_window=True, width=..., height=...)` & `get(..., new_window=True)`)**:
  - Exposed CDP `Target.createTarget` `newWindow`, `width`, and `height` across both `Browser` and `BrowserContext` so multiple concurrent tasks on the same logged-in account can run in separate OS windows (`visibilityState === "visible"`, shared live cookies/`localStorage`, tileable via `set_window_bounds()`).
- **Production Deep-Dive Guide (`docs/GUIDE.md`) & Updated `v0.5.4` Banner (`docs/assets/banner.jpg`)**:
  - Renamed and expanded `docs/GUIDE_ADBLOCK_AND_POOL.md` → `docs/GUIDE.md` covering Native Rust Adblock, `BrowserPool`/`run_parallel`, Shared Live Profiles + Multi-Window tasks, `hide_window=True` + `isolated=True`, `http_tls` hybrid handoff, Closed Shadow DOM / OOPIF `FrameLocator` / Actionability, and Production Ops (`start_tracing()`, HAR, `cleanup()`).
- **Adversarial Shared-Profile E2E Test Suite (`tests/test_concurrency.py`)**:
  - Added 5 new suites verifying 3-thread and 2-process (`spawn`) races on one `user_data_dir`, hard-kill crash survival (`proc.kill()`), stale `DevToolsActivePort` recovery, GC drop without `stop()`, dual `adblock=True`, `keep_open=True` handoff, and 6-thread churn across shutdown boundaries.

## [0.5.3] - 2026-12-21

### Added
- **Native Rust Win32 Headful Window Cloaking (`hide_window=True`)** (`src/browser.rs`, `src/lib.rs`, `python/best_driver/pool.py`, `python/best_driver/__init__.pyi`):
  - Added `hide_window: bool = False` to `best_driver.start(...)`, `BrowserPool(...)`, and `run_parallel(...)` (Windows-only, safe no-op on macOS/Linux; `BrowserPool`/`run_parallel` automatically default `headless=False` when `hide_window=True`).
  - Launches **real headful Chromium** with zero screen flash (`--window-position=-32000,-32000` + `--disable-features=...,CalculateNativeWinOcclusion`), cloaked natively via raw Win32 FFI (`user32.dll`, `ole32.dll`, `kernel32.dll`, zero external crates) on a dedicated lightweight watcher thread:
    - Applies `WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE` with `SetLayeredWindowAttributes(alpha=0)` and COM `ITaskbarList::DeleteTab` (without `ShowWindow(SW_HIDE)`) so the browser is invisible on screen, absent from Taskbar and Alt-Tab, and click-through while preserving full desktop GPU rendering, `requestAnimationFrame`, `document.visibilityState === "visible"`, valid `screenX/Y` (`(10, 10)`), full-page/element screenshots, downloads, and Chromium extensions.
    - Also cloaks spawned popup OS windows (`window.open(...)`), preserves cloaking across `bring_to_front()`, `set_window_bounds()`, `BrowserPool` crash revivals, and `keep_open=True` + `connect()`, and preserves explicit user `--window-position=`.
    - Spawns background Windows Chromium (`headless || hide_window`) via `CreateProcessW` with `STARTF_FORCEOFFFEEDBACK` (`0x0000_0080`), completely eliminating the Windows spinning app-starting busy mouse cursor (`IDC_APPSTARTING`) and preventing foreground focus stealing across single and multi-browser pools without `AttachThreadInput`.
- **English Deep-Dive Guide (`docs/GUIDE_ADBLOCK_AND_POOL.md`)**: Converted `docs/GUIDE_ADBLOCK_AND_POOL.md` to English covering Native Rust Adblock, `.dat` snapshots, `BrowserPool`, `run_parallel`, `hide_window=True`, and multithreading/multiprocessing safety.

## [0.5.2] - 2026-12-21

### Added
- **Isolated World JS Evaluation (`tab.evaluate(expression, isolated=True)`)**: Executes JavaScript inside a stealth CDP isolated world (`Page.createIsolatedWorld`, zero `Runtime.enable`) sharing the live DOM while completely insulated from page-level monkey-patch traps (e.g. Rebrowser `mainWorldExecution`).

### Fixed
- **Headless Stealth & Fingerprint Parity (`src/browser.rs`, `src/lib.rs`, `src/evasion.js`)**:
  - Added native `--screen-info={1920x1080 workAreaBottom=40}` in `--headless=new` (auto-scaled to `--window-size` when larger) so `screen.width/height/availHeight` and `outerWidth/outerHeight` match a real desktop display instead of `800×600` (`outer < inner`).
  - Auto-injected clean OS-matched `--user-agent=` at launch for headless mode + restored full high-entropy `Emulation.setUserAgentOverride` (`uaFullVersion` / `fullVersionList` from real `Browser.getVersion().product`, authentic Chromium GREASE brand & permutation order) and applied worker UA overrides on `service_worker`/`shared_worker`/`worker` targets — eliminating `HeadlessChrome` inside `ServiceWorkerGlobalScope` (`0% headless`, `0% stealth` on CreepJS).
  - Removed unconditional JS prototype wrappers in `evasion.js` (`Permissions.prototype.query`, `getVoices`, `enumerateDevices`, `getBattery`, `outerWidth/Height`, and fake `window.chrome.runtime`) and gated WebGL spoofing on an actual software-GPU probe (`SwiftShader`/`llvmpipe`) — achieving 11/11 native cross-realm `Function.prototype.toString`.
  - Removed legacy `--disable-ipc-flooding-protection` and `--disable-popup-blocking` flags (16/16 green on Rebrowser Bot Detector).

## [0.5.1] - 2026-12-16

### Fixed
- **CI & Test Harness Hardening (`tests/`, `.github/workflows/CI.yml`)**:
  - Guarded local proxy test fixtures (`_AuthProxyHandler`) against Chromium background `CONNECT`/non-loopback/404 requests, enabled `daemon_threads = True` across local test HTTP servers, bounded multiprocessing pool wait timeout, and added `timeout-minutes: 20` + `faulthandler_timeout=120` to the CI `check` job.

## [0.5.0] - 2026-12-16

### Added
- **Native Rust Adblock Engine (`src/adblock.rs`, `AdblockEngine`, `start(..., adblock=...)`)**:
  - Embedded Brave's multi-threaded `adblock-rust` (`0.13`, `Send + Sync`, outside the Python GIL) directly into the Tokio CDP multiplexer — blocking ads, trackers, and popunders with zero MITM certificates (100% TLS/JA4 parity) and zero `--load-extension`.
  - Supports EasyList / EasyPrivacy / uBlock Origin network filtering (`$third-party`, `@@` exceptions, `$removeparam`, `$subdocument` via `frameId != target_id`), built-in `$redirect` surrogates (`adsbygoogle.js`, `analytics.js`, `ga.js`, `gtm.js`, `gpt.js`, `noop*`, `1x1.gif`, `2x2.png`), CSP-safe `document.adoptedStyleSheets` cosmetic hiding (`##`, `#@#`, `:style()`, `$generichide`, zero `Runtime.enable`), and uBlock scriptlets (`set-constant`, `json-prune`, `json-prune-objects`, `no-window-open-if`, `no-setTimeout-if`, `abort-on-property-read/write`, etc.) including YouTube & Facebook rules.
  - Binary `.dat` snapshot serialization (`save_snapshot` / `from_snapshot`, ~4–5 ms reload, atomic cross-process writes), per-`Browser` and per-`Tab` `adblock_stats()`, runtime `set_adblock()`, `allow_domains`, `intercept_xhr=False` safe default (preventing Chromium streaming `POST` stalls on YouTube Shorts), and seamless coexistence with `tab.route()` and authenticated proxies.
- **High-Level Concurrent Pool (`python/best_driver/pool.py`, `BrowserPool`, `PoolStream`, `run_parallel`)**:
  - Bounded concurrent execution over isolated `BrowserContext`s (`mode="context"`, 1..K browsers, ~5–10× lower RAM) or dedicated Chromium processes (`mode="browser"`, distinct `user_data_dirs`, anchor-tab retention, stray popup sweep).
  - Pre-compiles and shares a single native Rust `AdblockEngine` across all pool workers, supports `map()`, `run()`, streaming `iter_completed()` (`PoolStream` with `async with` early-break cleanup), per-job/per-slot proxy rotation, `retries`, `timeout`, `return_exceptions`, and automatic crash recovery (`restart_on_crash=True`).
- **Documentation & E2E Suites**: Added `docs/GUIDE_ADBLOCK_AND_POOL.md` (later renamed to [`docs/GUIDE.md`](https://github.com/real-coder-xD/best-driver/blob/main/docs/GUIDE.md)), updated `README.md` and PEP 561 stubs (`__init__.pyi`), and added `tests/test_adblock.py`, `tests/test_concurrency.py`, and `tests/test_pool.py`.

### Fixed
- **Multithreading & Multiprocessing Concurrency (`src/browser.rs`, `src/tab.rs`, `src/lib.rs`, `src/adblock.rs`)**:
  - Eliminated Chrome remote debugging port TOCTOU races under parallel `multiprocessing` spawns by switching to `--remote-debugging-port=0` + reading `<user_data_dir>/DevToolsActivePort`.
  - Replaced blocking `std::thread::sleep` in browser shutdown with non-blocking `tokio::time::sleep` (`wait_graceful_or_kill_async`), isolated `adblock_stats` per `BrowserCore`, gated `Tab::get` load events on `loaderId` to ignore stale `chrome://new-tab-page/` load events, and narrowed `__aexit__` type annotations to `Literal[False]`.

## [0.4.1] - 2026-12-06

### Fixed
- **CDP Transport, Concurrency & Target Lifecycle (`src/cdp.rs`, `src/lib.rs`)**:
  - Fixed per-session `waitingForDebugger` deadlock in `arm_target_once()` when concurrent `asyncio.gather(browser.new_tab(...), ...)` calls raced ahead of `Target.attachedToTarget(waitingForDebugger=true)`.
  - Replaced `Notify::notify_waiters()` with `tokio::sync::watch` in `CdpConnection` and `PyEventStream`, guarded `call_raw()` against closed sockets, and failed in-flight per-session RPCs immediately on `Target.detachedFromTarget` (preventing 60s hangs on `window.close()`, tab crash, or stream `.close()`).
  - Eliminated false-positive popups from `browser.new_tab()` and duplicate popup emissions on `<a target="_blank">` (`in_flight_creates` + `emitted_popups`), stopped `auto_attach_task` on WebSocket close, auto-evicted Python route/HAR/tracer controllers on JS `window.close()`, preserved `BrowserContext` scoping in `browser.tabs()`, and extracted `u64` before `f64` in `py_to_value()`.
- **Chromium Input, Actionability, Navigation & Forms (`src/tab.rs`, `src/input.rs`)**:
  - Added `ensure_input_active()` (`Page.bringToFront` only when `document.hidden === true`) to prevent 60s Chromium background-tab input stalls without stealing OS focus in active headful windows.
  - Fixed `tab.back()` / `tab.forward()` hanging for `timeout_ms` on SPA `history.pushState`/`#hash` (`Page.navigatedWithinDocument`) and BFCache restores (`BackForwardCacheRestore`).
  - Supported Tailwind/Bootstrap `sr-only` hidden checkboxes via visible `<label>` fallback (both Light DOM and Shadow DOM) in `tab.check()`/`uncheck()`, `Element.check()`, and `Locator.check()`, plus `aria-checked="true"` parity.
  - Normalized Windows CRLF (`\r\n`/`\r` → single `Enter`) and `\t` → `Tab` in `type_text()`, `send_keys()`, and `human_type()`; added `"buttons"` bitmask to `mouse_click()`, `drag()`, and `swipe()`; removed final-point jitter in `swipe_trajectory()`; added `AtomicU64` entropy mixing in `jitter()`; supported `" "` / `"Shift+ "` in `parse_key_chord()`.
  - Fixed `tab.upload_file(selector, [])` clearing previously selected files (working around Chromium treating empty `DOM.setFileInputFiles` as a canceled picker), upgraded `tab.click_text()` and `tab.wait_for_text()` to pierce Open and Closed Shadow DOM, added post-Bézier re-aim to `click_node()`, fixed `Tab::click()` retry deadline, `set_user_agent()` `;q=` stripping, `wait_for_response()` `base64_encoded` flag, `set_cookies()` `None` optional fields, `wait_for_download()` close wakeup + `receivedBytes`, `opacity === 0` visibility checks, and non-finite `scroll_by()` validation.
- **Cross-Origin OOPIF Iframes & Semantic Locators (`src/tab.rs`, `src/locator.rs`, `python/best_driver/locator.py`)**:
  - Fixed `screenshot()` and element `screenshot()` on cross-origin OOPIF iframes by delegating `Page.captureScreenshot` to the top-level target with accumulated frame + scroll offsets, guarded `iframe.close()` with `ValueError`, and detached OOPIF sessions on drop.
  - Added `role:`, `label:`, and `text=:` to mixed comma child locators, closed Shadow DOM `label:`/`label=:` and explicit `role=` support, `getRootNode()` Shadow DOM ID lookups, `div>button` direct-child combinator and quoted `]` parsing, chained `Locator` node deduplication, and iframe-targeted `Locator.press_key()`.
- **Network, Proxy Auth, HAR, Events, Tracing, Cleanup, TLS & Stealth (`python/best_driver/*.py`, `src/evasion.js`, `src/evasion_noise.js`)**:
  - Fixed proxy passwords containing `@` (`_split_proxy_creds`), restored proxy auth on last `unroute()`, held strong refs to in-flight route tasks, flushed `HarRecorder` synchronously in `stop_har()`/`export_har()`, serialized `Runtime.enable`/`disable` refcounting with per-session locks, handled `ConsoleStream(types="warn")` and sync `close()` cleanup, and eliminated stored XSS in `render_trace_html()`.
  - Fixed Linux `/proc/<pid>/cmdline` space preservation and Windows staging idempotency in `cleanup.py`, RFC 6265 host-only/IP/IPv6 cookies in `tls.py`, real `instanceof PermissionStatus`, `PluginArray`/`MimeTypeArray` iterators, OS-matched `speechSynthesis` voices, `outerWidth` clamping, and `getImageData` argument forwarding in stealth scripts.

## [0.4.0] - 2026-11-26

### Added
- **Stealth Engine v2 (`start(..., stealth="standard"|"minimal"|"aggressive"|"off")`)**:
  - Upgraded default `"standard"` stealth to lazy, non-destructive patching: leaves V8's genuine C++ `Navigator.prototype.webdriver` getter untouched when `--disable-blink-features=AutomationControlled` already reports `false` (passing cross-realm `iframe.contentWindow.Function.prototype.toString` CreepJS lie-detectors with zero lies), preserves real hardware WebGL GPUs (replacing only SwiftShader/llvmpipe software renderers with OS-matched GPU profiles), and moves Canvas/Audio micro-noise into opt-in `stealth="aggressive"`.
  - Added `stealth="minimal"` (Patchright-grade zero-injected-JS stealth: pure C++ flags, zero `Runtime.enable`, headless UA/Client Hints override, and CDP `pierce: true`).
- **Playwright-Grade Actionability Engine (`click(..., force=False)`)**: `tab.click()`, `el.click()`, and `loc.click()` now verify visibility, enabled state (`!disabled`, `aria-disabled !== "true"`), 2-frame bounding-box stability (preventing layout-shift missed clicks), and Shadow-DOM-aware `elementFromPoint` hit-testing (waiting for temporary modals/overlays to clear) before firing Bézier clicks; pass `force=True` to bypass when needed.
- **Playwright Semantic ARIA Locators & Strict Mode**: Added native Rust/JS `role:`, `label:`, and exact `text=:` support plus `get_by_role()`, `get_by_text()`, `get_by_label()`, `get_by_placeholder()`, `get_by_test_id()` across `Tab`, `Locator`, and `FrameLocator`, along with `strict=True` single-match enforcement (`with_strict()`).
- **Lazy Auto-Retrying `FrameLocator` (`tab.frame_locator(selector)`)**: Re-resolves `<iframe>` chains (including nested iframes) on every action so interactions survive full iframe reloads and SPA re-mounts without stale handle errors.
- **Self-Contained Interactive Trace Viewer (`tab.start_tracing()`, `tab.trace_snapshot()`, `tab.stop_tracing("trace.html")`)**: Records timestamped network waterfall, filmstrip screenshots, navigations, and optional console/page errors, exporting a standalone dark-mode single-file interactive HTML Trace Viewer (or JSON) with zero-leak session/context eviction.
- **Automated E2E Chromium `pytest` Suite & CI Verification (`tests/`, `.github/workflows/CI.yml`)**: Added structured local-server `pytest` suites covering Stealth v2, Actionability/ARIA/FrameLocator, Routing/HAR/Tracing, and Lifecycle/Cleanup, wired directly into GitHub Actions CI.

## [0.3.4] - 2026-11-26

### Changed
- **Configurable `start_url` (Skip `about:blank` by Default)**: Added `start_url: Optional[str] = None` to `best_driver.start(...)`. By default (`start_url=None`), Chromium launches without appending `about:blank` — opening its native New Tab page (`chrome://new-tab-page/`), honoring persistent `user_data_dir` session restore, and working cleanly with `extra_args=["--no-startup-window"]` or custom startup URLs. Pass `start_url="about:blank"` or `start_url="https://..."` whenever an explicit launch page is desired.

## [0.3.3] - 2026-11-26

### Added
- **Keep-Open & Detach Lifecycle (`start(..., keep_open=True)`, `browser.detach()`, `browser.wait_until_closed()`)**:
  - `start(..., keep_open=True)` and `browser.detach()` release Chromium from `stop()` / `async with` / `Drop` termination and preserve temporary profiles via `TempDir::keep()`, letting the browser stay open after Python exits.
  - `await browser.wait_until_closed(poll_ms=250)` awaits browser shutdown cleanly (waking immediately on WebSocket close) for interactive headful workflows and manual login/debugging.
- **Attach to Running Chromium (`await best_driver.connect(endpoint, proxy=None)`)**: Connects over flattened CDP to any already-running Chrome/Brave/Edge instance via port (`9222`), `http://127.0.0.1:9222`, `host:port`, or full `ws://...` URL without taking process ownership (never kills the external browser on disconnect).
- **Conflict-Safe Temp Profile & Orphan Cleanup (`best_driver.cleanup(kill_orphans=False, min_age_seconds=0, exclude_dirs=None, dry_run=False)`)**: Safely removes stale `best_driver_profile_*` temp directories (returning `CleanupReport`), uses Windows atomic directory staging (`os.rename` before `rmtree`) and POSIX `SingletonLock` + live process/PPID tree inspection so active browsers owned by running scripts and personal Chrome profiles are never touched or partially corrupted.
- **Modifier Keyboard Chords (`tab.press_key("Control+a")`, `"Ctrl+Shift+Z"`, `"Shift+Enter"`, `"F1"`–`"F12"`)**: Extended `press_key()` (and `Locator.press_key()`) with full CDP modifier bitmasks (`Alt`/`Control`/`Meta`/`Shift`) and cross-platform Blink editing commands (`selectAll`, `copy`, `cut`, `paste`, `undo`, `redo`).
- **Symmetric Session State Restore (`tab.load_storage_state(state_or_path)`)**: Upgrades `tab.storage_state()` to capture active-origin `localStorage` under `origins` (Playwright format) and adds `tab.load_storage_state()` to restore both context-scoped cookies and matching-origin `localStorage` from a dict or JSON file.
- **Permissions & OS Window Control (`tab.grant_permissions()`, `tab.get_window_bounds()`, `tab.set_window_bounds()`)**: Context-scoped `Browser.grantPermissions` (with Playwright aliases like `"clipboard-read"`, `"camera"`, `"microphone"`) and real OS window resize/maximize/minimize control for headful automation.

### Changed
- **Upgraded `best-driver[tls]` Minimum Floor to `http-tls>=1.3.0`**: Pulls in `http-tls 1.3.0`'s duplicate `User-Agent`/`Content-Type` wire-header fix, Real ECH (`sni=encrypted`), UDP QUIC HTTP/3, SOCKS5 UDP, DoH, RFC 6265 cookie/redirect hardening, and Pure Rust HTML5 CSS3/XPath/JSON extraction.

### Fixed
- **Pipelined Auto-Attach Arming (`<a target="_blank">` Deadlock Fix)**: `arm_target_once()` now pipelines `Emulation.setUserAgentOverride`, `Page.addScriptToEvaluateOnNewDocument`, `Page.enable`, `Target.setAutoAttach`, and `Runtime.runIfWaitingForDebugger` concurrently in strict wire order, eliminating the `waitForDebuggerOnStart` deadlock on `<a target="_blank">` (`canAccessOpener: false`) tabs and making `expect_popup()` capture real anchor clicks instantaneously.
- **Sync `tab.auto_dialog()` Runtime Panic Fix**: `Tab` now captures its `tokio::runtime::Handle` at construction so synchronous `tab.auto_dialog(accept=True, prompt_text=...)` calls from Python spawn the dialog listener cleanly instead of panicking outside a Tokio runtime context.
- **Isolated `BrowserContext` Download Scoping**: `set_download_dir()` and `wait_for_download()` now forward `browserContextId` to `Browser.setDownloadBehavior`, preventing Chromium from canceling downloads initiated inside an isolated `BrowserContext`.
- **Full Closed `#shadow-root` Parity**: Extended automatic CDP pierced-DOM fallback (`pierce_find_ids`) across `wait_for`, `wait_for_hidden`, `attr`, `attr_all`, `value`, `html`, `text_all`, `focus`, `clear`, `fill`, `send_keys`, `human_type`, `hover`, `drag`, `select_option`, `check`/`uncheck`, `scroll_into_view`, `upload_file`, and `screenshot(selector=...)`, plus quote/bracket-aware CSS descendant splitting (`@placeholder=Enter full name`).
- **Universal `os.PathLike` (`pathlib.Path`) Support**: Every file-path API (`start`, `screenshot`, `pdf`, `upload_file`, `save_cookies`, `load_cookies`, `storage_state`, `load_storage_state`, `set_download_dir`, `wait_for_download`, `export_har`, `Element.screenshot`, `Locator.screenshot`) now accepts `pathlib.Path` / `os.PathLike` seamlessly.
- **Clean WebSocket Shutdown on Detached / `connect()` Handles**: `CdpConnection::close()` immediately terminates the CDP WebSocket on `browser.stop()` so `connect()`ed sessions tear down any active `Fetch.enable` interceptors cleanly without blocking the target browser.
- **Cookie, Iframe, Locator & HAR Edge Cases**: Normalized case-insensitive `sameSite` and `SameSite=None` + `Secure` invariants in `set_cookies()`; added `*` glob matching to `wait_for_response()`; guarded `frame.close()` on in-process iframes against closing the parent tab; added iframe viewport offset to element screenshots; accumulated chained `Locator.filter()` predicates; evicted failed requests from `HarRecorder._pending` on `Network.loadingFailed`.

## [0.3.2] - 2026-11-21

### Added
- **Race-Free Popup Capture (`tab.expect_popup()`, `tab.listen_popups()`)**: Captures `window.open()` and `<a target="_blank">` popups via browser-level `Target.targetCreated` filtering on `openerId` with zero `Runtime.enable` overhead. Supports both Playwright-style `async with tab.expect_popup() as p: ...; popup = await p.value` and direct `await tab.expect_popup()`, automatically inheriting owning `BrowserContext` proxy/emulation/init-scripts and pre-armed stealth evasion.
- **Opt-In Stealth-Preserving `tab.listen_console()` & `tab.listen_page_errors()`**: Reference-counted `Runtime.enable` / `Runtime.disable` streams yielding structured `ConsoleMessage` (`type`, `text`, `args`, `url`, `line`, `column`, `timestamp`) and `PageError` (`name`, `message`, `stack`, `url`, `line`, `column`, `timestamp`). Default tabs never enable `Runtime`, and closing the stream automatically calls `Runtime.disable` to restore stealth.
- **Renderer Crash Detection & Tab Health (`tab.listen_crashes()`, `tab.is_alive()`)**: Stealth-safe `Inspector.targetCrashed` stream and fast target/crash health probe so production 24/7 bots detect and replace a crashed renderer tab cleanly without affecting sibling tabs or contexts.

## [0.3.1] - 2026-11-21

### Fixed
- **Zero-Leak Tab & Context Lifecycle Cleanup (`_CONTROLLERS`, `_HAR_RECORDERS`, `EventStream`, `BrowserCore`)**:
  - `SessionEventRx::recv()` now detects CDP `Target.detachedFromTarget` for its `sessionId` and closes the stream immediately, automatically terminating `_RouteController`, `HarRecorder`, `RequestStream`, and `ResponseStream` tasks even when tabs are closed via `tab.close()`, `ctx.close()`, or JS `window.close()` without calling `unroute()` / `stop_har()`.
  - Added `try ... finally` self-cleanup in `_RouteController._loop()` and `HarRecorder._loop()`, plus thread-safe synchronous eviction on `tab.close()`, `ctx.close()` / `__aexit__`, and `browser.stop()` / `__aexit__` so `_CONTROLLERS` and `_HAR_RECORDERS` are cleared immediately with zero event-loop tick lag.
  - `BrowserCore` now removes closed targets from `tabs` on `Target.detachedFromTarget` / `Target.targetDestroyed`, and `Tab::close()` immediately aborts background `dialog_task` / `auth_task` handles.
- **Mixed Comma Smart Locators (`"input[type='email'], @placeholder=Email"`)**:
  - Added top-level quote/bracket/paren-aware `split_locator_branches()` in `src/locator.rs` so comma-separated mixed Smart Locators (combining CSS, `@attr=val`, `text:`/`t:`, and XPath) work seamlessly across `tab.ele()`, `tab.eles()`, `tab.locator()`, `el.ele()`, `el.eles()`, and closed `#shadow-root` traversal while preserving commas inside quotes, `:is(...)`, XPath predicates, and plain `text:Hello, world` queries.

## [0.3.0] - 2026-11-21

### Fixed
- **`BrowserContext` Cookie Scoping (`Storage.getCookies` / `setCookies` / `clearCookies`)**: `Tab` now retains its owning `browser_context_id` and passes `browserContextId` to CDP `Storage.*` cookie commands, fixing the `0`-cookie bug when calling `tab.cookies()`, `tab.storage_state()`, `tab.tls_session()`, or `tab.clear_cookies()` inside an isolated `BrowserContext`.

### Added
- **Response-Stage Interception (`tab.route(..., stage="response")`) & `route.fetch()`**: Intercept and modify live server responses (`route.response_body()`, `response_text()`, `response_json()`, `continue_response()`, `fulfill()`) before page JavaScript receives them.
- **Native In-Browser `tab.fetch()`**: Executes `fetch()` directly through Chromium's real TLS stack, HTTP/2, and cookie jar (supporting `method`, `headers`, `body`, `json`, `credentials`) for ultra-strict JA4-pinned endpoints.
- **HAR 1.2 Recording (`tab.record_har()`, `tab.export_har()`, `tab.stop_har()`)**: Captures full HAR 1.2 network traces with optional response bodies directly from `Tab`.
- **Per-Context Emulation & Init Scripts**: Extended `browser.new_context()` with `user_agent`, `accept_language`, `platform`, `viewport`, `locale`, `timezone`, and `extra_headers`, plus `tab.add_init_script()` and `ctx.add_init_script()` (`Page.addScriptToEvaluateOnNewDocument`) and `tab.context_id`.
- **Playwright-Grade `Locator` & `Element` Forms**: Added `loc.filter(has_text=..., has_not_text=...)`, `loc.wait_for(state="visible"|"attached"|"hidden"|"detached")`, and Shadow-DOM-safe `is_visible()`, `is_enabled()`, `is_checked()`, `check()`, `uncheck()`, `select_option()`, and `press_key()`.
- **Stealth & Dev Polish**: Auto-applies `--force-webrtc-ip-handling-policy=disable_non_proxied_udp` when a proxy is configured to prevent WebRTC UDP IP leaks; cleared `worldName` (`""`) in `Page.createIsolatedWorld`; added `[profile.dev] debug = 0` to keep local build caches compact.

## [0.2.0] - 2026-11-21

### Network Control, Isolated Concurrency & Auto-Retrying Locators
- **Isolated `BrowserContext` (`browser.new_context(proxy=None, proxy_bypass_list=None)`)**: Creates fully isolated incognito browser contexts via CDP `Target.createBrowserContext` inside a single Chromium process and single WebSocket — with independent cookies, `localStorage`, and optional per-context authenticated proxies (`ctx_tab.tls_session()` automatically inherits the context's proxy). Supports `async with` automatic disposal via `Target.disposeBrowserContext`.
- **Full Request Routing (`tab.route()`, `tab.unroute()`)**: Intercepts requests matching glob or substring patterns via CDP `Fetch`, supporting both sync and `async def` handlers with `route.fulfill(status, body, json, headers)`, `route.continue_(url, method, headers, post_data)`, and `route.abort(error_reason)` while preserving proxy auth (`Fetch.authRequired`) and auto-continuing unhandled pauses.
- **Continuous Async Network Streams (`tab.listen_requests()`, `tab.listen_responses()`)**: Backed by a Rust Tokio-filtered `EventStream`, yields `StreamedRequest` and `StreamedResponse` (with lazy `await resp.body()` / `text()` / `json()`) via `async with` / `async for` / `await stream.next(timeout_ms)`.
- **Lazy Auto-Retrying `Locator` (`tab.locator(query)`)**: Playwright-style chained Smart Locators (`locator()`, `.first`, `.last`, `.nth(i)`) that re-resolve fresh on every interaction (including across open and closed `#shadow-root` trees) and automatically retry transient `StaleElement` errors on re-rendering React/Vue/Next.js SPAs.
- **Full PEP 561 Stub Parity & Verification**: Added complete `.pyi` stubs across `Browser`, `BrowserContext`, `Tab`, `Element`, `EventStream`, `Locator`, `Route`, `RequestStream`, `ResponseStream`, `StreamedRequest`, and `StreamedResponse`, plus end-to-end verification in `examples/test_v020.py`.

## [0.1.8] - 2026-11-21

### Static Typing & IDE Autocomplete (PEP 561)
- **Typed `tls_session()` Overloads**: Added `@overload` annotations in `python/best_driver/__init__.pyi` and `python/best_driver/tls.py` binding `async_mode=True` to `http_tls.AsyncSession` and `async_mode=False` to `http_tls.Session`, enabling full IDE autocomplete on both `tls.*` and `resp.*` (`status_code`, `text`, `json`, `headers`, `cookies`, `http_version`, `challenge`, etc.).
- **Strict `TypedDict` & `Literal` Return Types**: Added `Cookie`, `ElementDict`, and `SpecialKey` types; upgraded `Tab.cookies()`, `Tab.get_cookies()`, `StorageState.cookies`, `Element.to_dict()`, `Tab.press_key()`, and `@overload` typing on `Tab.storage_get()` (`key=None -> dict[str, str]`, `key: str -> Optional[str]`).

## [0.1.7] - 2026-11-21

### Documentation
- Restructured `README.md` for 30-second developer onboarding: moved `Quickstart` (core browser + 1-line `http_tls` handoff) to the top, promoted `Synchronized http_tls Session Handoff` to a dedicated top-level section & TOC entry with a 6-layer parity table, `asyncio.gather` concurrent burst example, `storage_state.json` save/reload guide, 4-method cheat sheet, and Chrome 131–149 `JA4` pinning note.

## [0.1.6] - 2026-11-21

### Synchronized `http_tls` Fingerprint & Session Handoff (`best-driver[tls]`)
- **One-Line Session Bridge (`tab.tls_session()`, `tab.sync_from_tls()`)**: Added optional extra `pip install "best-driver[tls]"` (`http-tls>=0.6.2`) and `python/best_driver/tls.py` to hand off active Chromium sessions to `http_tls.AsyncSession` / `Session` while keeping outbound proxy/IP family, TLS/HTTP2 preset, `User-Agent`, `Sec-CH-UA*`, 13-header HTTP/2 wire order, and domain-scoped `HttpOnly` cookies aligned.
- **Automatic Dual-Stack IPv6/IPv4 Parity**: `Tab` now records the active document's `remoteIPAddress` from CDP `Network.responseReceived` and derives `local_address` (`"::"` for IPv6, `"0.0.0.0"` for IPv4 when no proxy is configured) so `http_tls` exits from the exact same IP as Chromium on dual-stack networks.
- **Default TLS/HTTP2 Alignment (`--disable-quic` + `TLSTrustAnchorIDs`)**: Enabled `--disable-quic` and `TLSTrustAnchorIDs` in Chromium launch flags (with safe `--disable-features=` merging for `extra_args`) and aligned `Sec-CH-UA` GREASE brand order so Chromium and `http_tls` match on `HTTP/2`, all 15 TLS cipher suites (`8daaf6152771`), all 16 standard TLS extensions, Akamai HTTP/2 (`1:65536;2:0;4:6291456;6:262144|15663105|0|m,a,s,p`), and 13/13 HTTP/2 wire header order out of the box.
- **New Public APIs & PEP 561 Stubs**: Exposed `browser.proxy`, `tab.proxy`, `await tab.fingerprint()`, `await tab.storage_state(path=None)`, `await tab.tls_session(async_mode=True, **kwargs)`, `await tab.sync_from_tls(session, default_url=None)`, `BrowserFingerprint`, and `StorageState` with 100% `.pyi` parity.
- **Verification Scripts**: Added `examples/test_tls_sync.py` and `examples/test_real_handoff.py` (including `--multi-cf` 6-origin Cloudflare edge suite and `--url`/`--proxy`/`--headful` custom CLI testing).

## [0.1.5] - 2026-11-21

### Stealth & Closed Shadow DOM
- **Eliminated `Runtime.enable` CDP Leak**: Removed `Runtime.enable` from `Tab::new()` while keeping `Runtime.evaluate`, `Runtime.callFunctionOn`, `Runtime.getProperties`, `Runtime.releaseObject`, and `Page.createIsolatedWorld` fully operational. Verified against Cloudflare/DataDome `console.debug(new Error())` `Error.stack` getter and object-property getter traps (both `False`).
- **Native CDP Closed Shadow DOM Piercing (`mode: 'closed'`)**: Added pure-Rust `find_pierced_backend_node_ids()` tree walker in `src/locator.rs` (supporting `#id`, `.class`, `tag`, `[attr]`, `[attr=val]`, `[attr*=val]`, `[attr^=val]`, `[attr$=val]`, `@attr=val`, descendant chains, and `text:`/`t:`) backed by automatic `DOM.getDocument(pierce=True)` / `DOM.describeNode(pierce=True)` fallback across `ele`, `eles`, `ele_child`, `eles_child`, `click`, `exists`, `count`, `text`, and `iframe` (including iframes nested inside closed shadow roots).
- **Expanded Verification Suite**: Added unit test `pierced_matcher_finds_nodes_inside_closed_shadow_root` (10/10 Rust unit tests) and TEST SUITE 6 in `examples/test_v013.py` covering `Runtime.enable` traps, closed shadow checkbox clicking, and closed-shadow-hosted iframe traversal.

### Documentation
- Refined `README.md` comparison table to focus on anti-bot / Cloudflare-bypass tools (`best-driver`, `Patchright`, `nodriver`, `DrissionPage`) in a compact 5-column PyPI-safe layout with minimal typographic icons (`◈`, `▸`, `✓`, `◐`, `✗`), centered hero header, and Unicode box-drawing architecture diagram.

## [0.1.4] - 2026-11-21

### Documentation
- Rewrote `README.md` in clean, detailed technical English with zero emoji spam, full API Reference matching all 117 PEP 561 `.pyi` symbols, Smart Locator syntax table, native `backendNodeId` / iframe / download guides, migration snippets (Selenium, Playwright, DrissionPage), measured concurrency throughput, and SEO/GEO FAQ.

## [0.1.3] - 2026-11-20

### Architecture & Performance
- **Flattened Target Session Multiplexing (`Target.attachToTarget`, `flatten: true`)**: All tabs, popups, and OOPIF iframes now share a single browser-level CDP WebSocket (`CdpConnection`) routed by `sessionId` with isolated per-session event streams.
- **Removed `reqwest` / HTTP Client Dependencies**: Eliminated >35 transitive crates by switching target discovery/creation to `Target.getTargets` / `Target.createTarget` and loopback `/json/version` discovery to a pure-Tokio `TcpStream` reader with `Content-Length` framing.
- **Modular Codebase & Typed Errors**: Split monolithic controller into `error.rs`, `cdp.rs`, `browser.rs`, `locator.rs`, `input.rs`, `tab.rs`, and `lib.rs`. Mapped `DriverError` natively to Python `TimeoutError`, `ValueError`, and `RuntimeError`.
- **Direct FFI Serialization**: Refactored `py_to_value` to convert Python primitives (`dict`, `list`, `int`, `float`, `bool`, `str`, `None`) directly to `serde_json::Value` without `json.dumps` roundtrips.
- **Graceful Shutdown**: `Browser.stop()` now sends `Browser.close` and waits briefly so persistent `user_data_dir` profiles flush SQLite/Cookies cleanly before termination; added `Browser.is_alive()`.

### Stealth & Anti-Detection (57/57 Sannysoft Headless — 0 Fail, 0 Warn)
- **Headless UA & Client Hints Alignment**: Automatically strips `HeadlessChrome/` from HTTP `User-Agent`, `navigator.userAgent`, and `Sec-CH-UA` / `navigator.userAgentData` metadata via `Emulation.setUserAgentOverride`.
- **Auto-Attach Pre-Execution Stealth**: `Target.setAutoAttach` + race-free `OnceCell` injects evasion scripts and UA overrides into popups (`window.open` / `target=_blank`) and cross-origin OOPIF iframes before their first JS instruction runs.
- **Zero-DOM-Mutation Element Handles**: `tab.ele()` and `tab.eles()` bind directly to Chromium's native `backendNodeId` (`DOM.describeNode` / `DOM.resolveNode`) with guaranteed `Runtime.releaseObject` cleanup — leaving zero attributes for `MutationObserver` probes.
- **Prototype-Only Patching**: Zero own properties leaked on `navigator` (`Object.getOwnPropertyNames(navigator) == []`); all patched methods/getters are non-constructable concise methods returning `[native code]`.
- **Safe Canvas & Audio Micro-Noise**: Offscreen-cloned canvas perturbation that preserves transparent probe pixels (`TRANSPARENT_PIXEL` passes cleanly) plus once-per-buffer AudioContext noise and WebGL RTX 4070 spoofing.
- **Biological Input Physics**: Cubic Bézier mouse trajectories with ease-in-out acceleration and micro-tremors, `tab.human_type()` biological cadence, and `tab.swipe()` S-curve drag gestures.

### Developer Experience & Features
- **DrissionPage-Style Smart Locators & Shadow DOM**: Unified resolution for CSS, XPath (`//`), visible text (`text:` / `t:`), and attributes (`@attr=val`) with automatic open `#shadow-root` traversal across `ele`, `eles`, `click`, `count`, `text_all`, `attr_all`, `click_text`, and `wait_for`.
- **Object-Oriented `Element` Chaining**: `el.click()`, `el.hover()`, `el.human_type()`, `el.attr()`, `el.inner_html()`, `el.outer_html()`, `el.screenshot()`, `el.ele()`, `el.eles()`, plus backward-compatible dict subscripting (`el["tag"]`, `el.get()`).
- **Iframe Controller (`tab.iframe()`, `tab.frames()`)**: Returns a full `Tab`-compatible controller scoped to same-origin, `srcdoc`, nested, or cross-origin OOPIF iframes with automatic viewport coordinate translation.
- **Download Manager (`tab.set_download_dir()`, `tab.wait_for_download()`)**: Configures Chromium download behavior and awaits completion with `{guid, url, filename, path, total_bytes, state}`.
- **Network Response Sniffer (`tab.wait_for_response()`)**: Waits for `Network.responseReceived` + `Network.loadingFinished` and extracts headers + UTF-8 decoded body.
- **PEP 561 Type Stubs**: Shipped complete `best_driver/__init__.pyi` (100% parity with runtime) + `py.typed` marker for full IDE autocomplete and Mypy/Pyright support.
- **CI Quality Gate**: Added `cargo clippy --all-targets -- -D warnings` and `cargo test --lib` (9 unit tests) before wheel releases.

## [0.1.1] - 2026-11-19
- Added full `README.md` project description and repository URLs to PyPI package metadata.
- Switched GitHub Actions release pipeline to PyPI Trusted Publishing (OIDC).

## [0.1.0] - 2026-11-19
- Initial pure-Rust PyO3 + Tokio Chromium CDP driver release with 14-platform wheels.
