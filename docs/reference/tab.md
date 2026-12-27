# `Tab` Complete Reference

`Tab` controls a browser tab or a scoped `<iframe>` (same-origin, nested, or cross-origin OOPIF) multiplexed over a single flattened CDP WebSocket (`sessionId`).

---

## 1. Properties & Identifiers

| Property | Type | Description |
| :--- | :--- | :--- |
| `tab.target_id` | `str` | Chromium DevTools target identifier (`TargetID`). |
| `tab.session_id` | `str` | Flattened CDP `sessionId` multiplexed over the browser WebSocket. |
| `tab.frame_id` | `Optional[str]` | Frame ID if this `Tab` is scoped to an in-process `<iframe>`, otherwise `None`. |
| `tab.proxy` | `Optional[str]` | Proxy URL inherited from the parent `Browser` or `BrowserContext`, or `None`. |
| `tab.context_id` | `Optional[str]` | Owning `BrowserContext` ID, or `None` for the default browser context. |
| `tab.adblock_enabled` | `bool` | Whether the native Rust adblock engine is currently enabled on this tab. |

---

## 2. Navigation & Tab Lifecycle

### `await tab.get(url, timeout_ms=None, wait_until="load") -> None`
Navigates to `url` and waits until the page reaches `wait_until` (`"load"`, `"domcontentloaded"`, `"networkidle"`, `"commit"`, or `"none"`). Defaults to `30000 ms` timeout when `timeout_ms=None`.

### `await tab.wait_for_load(state="load", timeout_ms=30000) -> None`
Waits for the document or network to reach `state` (`WaitUntil`). Raises `TimeoutError` on expiry.

### `await tab.reload(ignore_cache=False, timeout_ms=30000) -> None`
Reloads the current page. Pass `ignore_cache=True` to bypass browser HTTP cache (equivalent to `Ctrl+Shift+R`).

### `await tab.back(timeout_ms=30000) -> bool` / `await tab.forward(timeout_ms=30000) -> bool`
Navigates backward or forward in session history. Returns `False` if already at the start/end of history, `True` if navigation occurred.

### `await tab.bring_to_front() -> None`
Activates and brings this tab to the foreground.

### `await tab.close() -> None`
Closes this tab via `Target.closeTarget`.

### `await tab.is_alive() -> bool`
Returns `True` if this tab's target still exists and its renderer process has not crashed.

---

## 3. JavaScript Evaluation, Init Scripts & Page Reading

### `await tab.evaluate(expression, isolated=False, world_name=None) -> Any`
Evaluates a JavaScript expression (automatically awaits returned `Promise`s) and returns its JSON-deserialized Python value.
- When `isolated=True` or `world_name` is provided, executes inside a stealth CDP isolated world (`Page.createIsolatedWorld`, zero `Runtime.enable`) sharing the live DOM while completely insulated from Main World monkey-patch traps (`mainWorldExecution`).
- Passing the same `world_name` (default `"__bd_iso"`) shares global state with `add_init_script(..., isolated=True, world_name=...)`.

### `await tab.add_init_script(script, isolated=False, world_name=None) -> str`
Registers JavaScript via `Page.addScriptToEvaluateOnNewDocument` to execute before any page script on every subsequent navigation. Returns the script `identifier` string for later removal. When `isolated=True` or `world_name` is set, runs inside a dedicated V8 isolated world (`worldName`).

### `await tab.remove_init_script(identifier) -> None`
Unregisters a persistent init script previously installed by `add_init_script()` via `Page.removeScriptToEvaluateOnNewDocument`.

### Document & Element Extraction Methods

| Method | Signature | Returns | Description |
| :--- | :--- | :--- | :--- |
| `content()` | `async ()` | `str` | Full `document.documentElement.outerHTML`. |
| `title()` | `async ()` | `str` | Current `document.title`. |
| `url()` / `current_url()` | `async ()` | `str` | Current `window.location.href`. |
| `exists(selector)` | `async (selector: str)` | `bool` | `True` if at least one element matches Smart Locator `selector`. |
| `count(selector)` | `async (selector: str)` | `int` | Count of all elements matching `selector` (piercing Shadow DOM). |
| `text(selector)` | `async (selector: str)` | `Optional[str]` | Trimmed visible text of the first matched element, or `None`. |
| `text_all(selector)` | `async (selector: str)` | `list[str]` | Trimmed text for all matched elements. |
| `attr(selector, name)` | `async (selector: str, name: str)` | `Optional[str]` | Attribute `name` of the first matched element (pierces Closed Shadow DOM). |
| `attr_all(selector, name)` | `async (selector: str, name: str)` | `list[Optional[str]]` | Attribute `name` for all matched elements. |
| `value(selector)` | `async (selector: str)` | `Optional[str]` | `.value` of a matched form input, textarea, or select. |
| `html(selector)` | `async (selector: str)` | `Optional[str]` | `innerHTML` of the first matched element. |

---

## 4. Smart Element Handles & Lazy Locators

| Method | Signature | Returns | Description |
| :--- | :--- | :--- | :--- |
| `ele(query, timeout_ms=10000)` | `async (query: str, timeout_ms: int = 10000)` | `Optional[Element]` | Resolves first match via Smart Locator (CSS, XPath, `text:`, `@attr`, open & closed `#shadow-root`) as a `backendNodeId`-backed [`Element`](element-locator.md#element). |
| `eles(query, timeout_ms=10000)` | `async (query: str, timeout_ms: int = 10000)` | `list[Element]` | Resolves all matching elements across DOM and Shadow Roots. |
| `locator(query, strict=False)` | `(query: str, strict: bool = False)` | [`Locator`](element-locator.md#locator) | Creates a lazy, auto-retrying locator chain. |
| `frame_locator(selector)` | `(selector: str)` | [`FrameLocator`](element-locator.md#framelocator) | Creates a lazy, reload-resilient iframe locator chain. |
| `get_by_role(role, *, name=None, exact=False, strict=False)` | `-> Locator` | `Locator` | Playwright-style ARIA role locator (explicit `role=` and implicit HTML semantics). |
| `get_by_text(text, *, exact=False, strict=False)` | `-> Locator` | `Locator` | Visible-text locator (substring or exact). |
| `get_by_label(label, *, exact=False, strict=False)` | `-> Locator` | `Locator` | Form control matched by `<label>` or `aria-label`. |
| `get_by_placeholder(placeholder, *, exact=False, strict=False)` | `-> Locator` | `Locator` | Input/textarea matched by `placeholder`. |
| `get_by_test_id(test_id, *, attribute="data-testid", strict=False)` | `-> Locator` | `Locator` | Element matched by `data-testid` or custom attribute. |

---

## 5. Waiting Helpers

| Method | Signature | Description |
| :--- | :--- | :--- |
| `wait_for()` / `wait_for_selector()` | `async (selector: str, timeout_ms: int = 10000, visible: bool = False) -> None` | Waits for Smart Locator match (and visible layout box when `visible=True`). Raises `TimeoutError`. |
| `wait_for_hidden()` | `async (selector: str, timeout_ms: int = 10000) -> None` | Waits until `selector` is detached or hidden. Raises `TimeoutError`. |
| `wait_for_text()` | `async (text: str, timeout_ms: int = 10000) -> None` | Waits until `text` appears in `document.body.innerText`. |
| `wait_for_url()` | `async (contains: str, timeout_ms: int = 10000) -> str` | Waits until `location.href` contains substring and returns the full matched URL. |
| `wait_for_function()` | `async (expression: str, timeout_ms: int = 10000, poll_ms: int = 100) -> Any` | Polls JS `expression` every `poll_ms` until truthy and returns the evaluated result. |
| `sleep()` | `async (seconds: float) -> None` | Non-blocking Tokio sleep. |

---

## 6. Mouse, Touch, Keyboard, Forms & Scrolling

### Mouse & Touch Gestures

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `click()` | `async (selector: str, button: MouseButton = "left", click_count: int = 1, timeout_ms: int = 10000, force: bool = False) -> None` | Verifies actionability (visible, enabled, stable, unobscured unless `force=True`), moves along a Cubic Bézier trajectory from a natural origin, and clicks. |
| `double_click()` / `right_click()` | `async (selector: str, timeout_ms: int = 10000, force: bool = False) -> None` | Actionability-checked left double-click or single right-click. |
| `click_text()` | `async (text: str, exact: bool = False, timeout_ms: int = 10000) -> None` | Finds deepest visible element (including Shadow DOM) matching `text` and clicks it. |
| `mouse_move()` | `async (x: float, y: float) -> None` | Moves cursor to viewport `(x, y)` along a Cubic Bézier curve with micro-tremors. |
| `mouse_click()` | `async (x: float, y: float, button: MouseButton = "left", click_count: int = 1) -> None` | Moves along Bézier curve to `(x, y)` and clicks. |
| `hover()` | `async (selector: str, timeout_ms: int = 10000) -> None` | Moves cursor onto matched element via Bézier curve. |
| `drag()` | `async (from_selector: str, to_selector: str, timeout_ms: int = 10000) -> None` | Drags from `from_selector` to `to_selector`. |
| `swipe()` | `async (x1: float, y1: float, x2: float, y2: float) -> None` | Desktop mouse S-curve drag from `(x1, y1)` to `(x2, y2)` (for slider CAPTCHAs). |
| `tap()` | `async (x: float, y: float) -> None` | Real mobile CDP touch tap (`touchStart` → `touchEnd`) at `(x, y)`. |
| `touch_swipe()` | `async (x1: float, y1: float, x2: float, y2: float) -> None` | Real mobile CDP S-curve touch swipe (`touchStart` → `touchMove` → `touchEnd`). |

### Keyboard & Text Entry

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `human_type()` | `async (selector: str, text: str, clear: bool = False, timeout_ms: int = 10000) -> None` | Focuses `selector`, optionally clears, and types with authentic QWERTY `code`/`keyCode`/`ShiftLeft` events and biological punctuation pauses. |
| `send_keys()` | `async (selector: str, text: str, clear: bool = False, delay_ms: int = 60, timeout_ms: int = 10000) -> None` | Focuses `selector` and types with authentic QWERTY events and configurable per-key jitter around `delay_ms`. |
| `type_text()` | `async (text: str, delay_ms: int = 60) -> None` | Types into whichever element currently holds focus. |
| `fill()` | `async (selector: str, text: str, timeout_ms: int = 10000) -> None` | Clears `selector` and inserts `text` instantaneously via `Input.insertText`. |
| `focus()` / `clear()` | `async (selector: str, timeout_ms: int = 10000) -> None` | Focuses element, or clears via native select-all + Backspace (React/Vue safe). |
| `press_key()` | `async (key: Union[SpecialKey, str]) -> None` | Dispatches a single special key or `+`-separated modifier chord (`"Enter"`, `"F5"`, `"Control+a"`, `"Ctrl+Shift+z"`, `"Shift+Enter"`). |

### Forms & Scrolling

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `select_option()` | `async (selector: str, value: str, timeout_ms: int = 10000) -> None` | Selects `<select>` option by `value` or visible label. |
| `check()` / `uncheck()` | `async (selector: str, timeout_ms: int = 10000) -> None` | Idempotently toggles checkbox/radio (falls back to `<label>` if hidden). |
| `upload_file()` | `async (selector: str, files: Union[PathLike, Sequence[PathLike]], timeout_ms: int = 10000) -> None` | Attaches local file(s) to `<input type="file">` without OS file dialogs. |
| `scroll_down()` / `scroll_up()` | `async (pixels: float = 600.0) -> None` | Dispatches incremental mouse wheel ticks. |
| `scroll_to_bottom()` | `async (step: float = 800.0, pause_ms: int = 600, max_rounds: int = 50) -> None` | Scrolls infinite feeds until page height stabilizes or `max_rounds` is hit. |
| `scroll_to_top()` | `async () -> None` | Scrolls immediately to top of document. |
| `scroll_into_view()` | `async (selector: str, timeout_ms: int = 10000) -> None` | Centers matched element in viewport. |

---

## 7. Emulation, Mobile & OS Window Bounds

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `set_viewport()` | `async (width: int, height: int, scale: float = 1.0, mobile: bool = False) -> None` | Overrides viewport size, DPR, and mobile layout mode. |
| `clear_viewport()` | `async () -> None` | Resets viewport metrics back to native window defaults. |
| `set_user_agent()` | `async (user_agent: str, accept_language: Optional[str] = None, platform: Optional[str] = None, user_agent_metadata: Optional[dict[str, Any]] = None) -> None` | Overrides `User-Agent`, `Accept-Language`, `navigator.platform`, and Client Hints `userAgentMetadata`. |
| `set_touch_emulation()` | `async (enabled=True, *, max_touch_points=5, emit_touch_for_mouse=True, configuration="mobile") -> None` | Enables or disables CDP touch emulation (`navigator.maxTouchPoints` + mouse-to-touch). |
| `emulate_android()` | `async (*, width=412, height=915, scale=2.625, model="Pixel 8", android_version="14", max_touch_points=5, accept_language=None, emit_touch_for_mouse=True) -> None` | Emulates version-matched Android Chrome (metrics, DPR, touch, reduced UA, GREASE Client Hints, and Web Worker `platform = "Linux armv81"`). |
| `emulate_ios()` | `async (*, width=393, height=852, scale=3.0, ios_version="18.3", max_touch_points=5, accept_language=None, emit_touch_for_mouse=True) -> None` | Emulates iPhone iOS Safari (metrics, DPR, touch, iOS UA, `platform = "iPhone"` incl. Workers, deletes `deviceMemory` & `window.chrome`). |
| `clear_mobile_emulation()` / `clear_android_emulation()` | `async () -> None` | Reversibly clears Android or iOS mobile emulation back to desktop. |
| `set_timezone()` | `async (timezone_id: str) -> None` | Spoofs IANA timezone (e.g. `"Asia/Ho_Chi_Minh"`). |
| `set_locale()` | `async (locale: str) -> None` | Overrides ICU locale (e.g. `"en-US"`, `"vi-VN"`). |
| `set_geolocation()` | `async (latitude: float, longitude: float, accuracy: float = 50.0) -> None` | Grants geolocation permission and spoofs GPS coordinates. |
| `grant_permissions()` | `async (permissions: Sequence[Union[PermissionName, str]], origin: Optional[str] = None) -> None` | Grants context-scoped browser permissions. |
| `get_window_bounds()` | `async () -> WindowBounds` | Returns `{"window_id", "left", "top", "width", "height", "state"}`. |
| `set_window_bounds()` | `async (width=None, height=None, left=None, top=None, state=None) -> None` | Moves, resizes, or changes OS window state (`"normal"`, `"minimized"`, `"maximized"`, `"fullscreen"`). |

---

## 8. Network, Adblock, Routing, Streams, HAR & Downloads

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `set_extra_headers()` | `async (headers: dict[str, str]) -> None` | Attaches custom HTTP headers to every outgoing request in this tab. |
| `block_urls()` | `async (patterns: Sequence[str]) -> None` | Blocks matching CDP URL wildcard patterns (e.g. `["*.png", "*analytics*"]`). |
| `set_cache_disabled()` | `async (disabled: bool = True) -> None` | Disables or re-enables HTTP cache for this tab. |
| `adblock_stats()` | `() -> AdblockStats` | Returns per-tab adblock telemetry (`checked`, `blocked`, `redirected`, `rewritten`, `cosmetic_injected`). |
| `set_adblock()` | `async (enabled=True, *, cosmetic=True, surrogates=True, intercept_xhr=False, rules=None, lists=None, allow_domains=None, engine=None, include_defaults=True) -> None` | Enables, reconfigures, or disables native Rust adblocking on this tab. |
| `fetch()` | `async (url, method="GET", headers=None, body=None, json=None, credentials="include") -> FetchResponse` | Runs a real in-browser `fetch()` over Chromium's TLS stack and cookie jar. |
| `route()` | `async (url_pattern: str, handler: RouteHandler, stage: RouteStage = "request") -> None` | Intercepts requests or responses matching `url_pattern` via CDP `Fetch`. |
| `unroute()` | `async (url_pattern: Optional[str] = None) -> None` | Unregisters one route pattern, or all routes when `None`. |
| `wait_for_response()` | `async (url_pattern: str, timeout_ms: int = 30000) -> NetworkResponse` | Awaits an HTTP response whose URL contains `url_pattern` and returns headers + decoded body. |
| `listen_requests()` / `listen_responses()` | `(url_pattern: Optional[str] = None) -> RequestStream \| ResponseStream` | Opens a continuous live async stream of matching requests or responses. |
| `record_har()` / `export_har()` / `stop_har()` | `async (include_bodies=True)` / `async (path=None)` / `async ()` | Records, exports to disk/dict, and stops HAR 1.2 network capture. |
| `set_download_dir()` | `async (download_dir: PathLike) -> str` | Sets Chromium's download folder and returns its resolved absolute path. |
| `wait_for_download()` | `async (download_dir: PathLike, timeout_ms: int = 30000) -> DownloadInfo` | Sets `download_dir` and awaits completion of the next file download. |

---

## 9. Cookies & Storage

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `set_cookie()` | `async (name: str, value: str, domain: Optional[str] = None, path: Optional[str] = None) -> None` | Quickly sets one cookie. |
| `cookies()` / `get_cookies()` | `async (urls: Optional[Sequence[str]] = None) -> list[Cookie]` | Retrieves all cookies (or filtered by `urls`). |
| `set_cookies()` | `async (cookies: Sequence[Union[Cookie, dict[str, Any]]]) -> None` | Bulk-injects CDP cookie dictionaries. |
| `delete_cookies()` | `async (name: str, domain: Optional[str] = None, url: Optional[str] = None) -> None` | Deletes matching cookie(s). |
| `clear_cookies()` | `async () -> None` | Clears all cookies in the active context/profile. |
| `save_cookies()` / `load_cookies()` | `async (path: PathLike) -> int` | Saves or loads cookies as JSON; returns count. |
| `storage_get()` | `async (key: Optional[str] = None, session: bool = False) -> Union[dict[str, str], Optional[str]]` | Reads one key (or all keys as `dict`) from `localStorage` (`session=False`) or `sessionStorage` (`session=True`). |
| `storage_set()` / `storage_clear()` | `async (key, value, session=False)` / `async (session=False)` | Writes or clears `localStorage` / `sessionStorage`. |
| `storage_state()` | `async (path: Optional[PathLike] = None) -> StorageState` | Exports CDP cookies (`HttpOnly`), active-origin `localStorage`, and live fingerprint headers in Playwright/`http_tls` format. |
| `load_storage_state()` | `async (state_or_path: Union[PathLike, StorageState, dict[str, Any]]) -> LoadedStorageState` | Restores cookies and matching-origin `localStorage`; returns `{"cookies": int, "local_storage": int}`. |

---

## 10. Stealth Visual Overlays & HUD

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `highlight()` | `async (target, *, mode="cdp", color=None, outline_color=None, label=None, duration_ms=0) -> None` | Highlights a Smart Locator `str` (piercing Closed Shadow DOM) or rect `(x, y, w, h)` using Level 2 zero-DOM CDP (`mode="cdp"`) or Level 1 60fps Closed `#shadow-root` + `adoptedStyleSheets` (`mode="shadow"`). |
| `draw_hud()` | `async (content: str, *, html=False, position="top-right", theme="dark", accent=None, style=None) -> None` | Draws/updates a click-through floating HUD badge/panel inside Isolated World + Closed `#shadow-root` (`adoptedStyleSheets`, strict-CSP safe, 5 themes + custom `accent` & `style`). |
| `toast()` | `async (message: str, *, level="info", duration_ms=3000, position="top-right", theme="dark", accent=None, icon=None, style=None) -> None` | Displays a stacked auto-dismissing toast inside Isolated World + Closed `#shadow-root` (`level`: `"info"`, `"success"`, `"warn"`, `"error"`). |
| `clear_overlay()` | `async (mode: ClearOverlayMode = "all") -> None` | Clears active overlays (`"all"`, `"cdp"`, or `"shadow"`). |

---

## 11. Iframes, Popups, Events, Dialogs, Capture, Tracing & Raw CDP

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `iframe()` | `async (selector: str, timeout_ms: int = 10000) -> Tab` | Locates an `<iframe>` via Smart Locator (same-origin, nested, closed-shadow-hosted, or OOPIF) and returns a scoped `Tab`. |
| `frames()` | `async () -> list[FrameInfo]` | Lists all frames in `Page.getFrameTree`. |
| `expect_popup()` | `(timeout_ms: int = 30000) -> PopupExpectation` | Race-free popup waiter supporting `async with tab.expect_popup() as p:` and `await tab.expect_popup()`. |
| `listen_popups()` | `() -> PopupStream` | Continuous stealth-safe async stream of popup `Tab`s. |
| `listen_console()` | `(types: Optional[Union[str, Sequence[str]]] = None) -> ConsoleStream` | Opt-in refcounted `Runtime.enable` stream of `console.*` messages (auto-disables `Runtime` on exit). |
| `listen_page_errors()` | `() -> PageErrorStream` | Opt-in refcounted `Runtime.enable` stream of uncaught JS exceptions & unhandled rejections. |
| `listen_crashes()` | `() -> CrashStream` | Stealth-safe `Inspector.targetCrashed` stream. |
| `auto_dialog()` | `(accept: Optional[bool] = True, prompt_text: Optional[str] = None) -> None` | Synchronous toggle to auto-accept/dismiss JS `alert`/`confirm`/`prompt` dialogs; pass `None` to disable. |
| `handle_dialog()` | `async (accept: bool = True, prompt_text: Optional[str] = None) -> None` | Responds to a currently open JS dialog. |
| `screenshot()` | `async (file_path=None, full_page=False, format="png", quality=None, selector=None) -> bytes` | Captures PNG/JPEG/WEBP screenshot of viewport, full page, or element clip. |
| `pdf()` | `async (file_path=None, landscape=False) -> bytes` | Renders vector PDF bytes (with background graphics). |
| `start_tracing()` | `async (*, screenshots=True, network=True, console=False, page_errors=False, screenshot_interval_ms=1000) -> TraceRecorder` | Starts timeline trace recording. |
| `trace_snapshot()` | `async (label: str = "snapshot") -> Optional[dict[str, Any]]` | Captures an immediate labeled screenshot + URL snapshot into the active trace. |
| `stop_tracing()` | `async (path: Optional[PathLike] = None) -> dict[str, Any]` | Stops tracing and exports standalone interactive HTML Trace Viewer (`.html`) or `.json` if `path` is provided. |
| `send()` | `async (method: str, params: Optional[dict[str, Any]] = None) -> Any` | Sends an arbitrary raw CDP command scoped to this tab's flattened `sessionId`. |

---

## 12. `http_tls` Session Handoff

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `fingerprint()` | `async () -> BrowserFingerprint` | Captures live `impersonate`, `user_agent`, `sec_ch_ua*`, `accept_language`, `headers`, `header_order`, `proxy`, `remote_ip`, `local_address`. |
| `tls_session()` | `async (async_mode: bool = True, **kwargs: Any) -> HttpTlsAsyncSession \| HttpTlsSession` | Creates an `http_tls.AsyncSession` (`async_mode=True`) or `http_tls.Session` (`async_mode=False`) synced across all 6 browser layers. |
| `sync_from_tls()` | `async (session, default_url: Optional[str] = None) -> int` | Pushes updated cookies from an `http_tls` session back into this Chromium tab; returns count synced. |
