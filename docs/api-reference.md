# API Reference

All public APIs are fully typed (PEP 561 `py.typed` + `__init__.pyi`).

---

## Top-Level Entrypoints

| Function | Signature | Description |
| :--- | :--- | :--- |
| `best_driver.start()` | `async (headless=False, user_data_dir=None, browser_path=None, extra_args=None, proxy=None, keep_open=False, start_url=None, stealth="standard", adblock=None, hide_window=False, reuse_existing=False) -> Browser` | Launch Chromium over a flattened browser-level CDP WebSocket. |
| `best_driver.connect()` | `async (endpoint, *, stealth="standard", adblock=None, hide_window=False) -> Browser` | Attach to a running Chromium instance (`9222`, `"http://127.0.0.1:9222"`, or `"ws://..."`). |
| `best_driver.start_app()` | `async (url, *, opts=None, user_data_dir=None, browser_path=None, extra_args=None, proxy=None, keep_open=False, stealth="standard", adblock=None, hide_window=False, reuse_existing=False, **overrides) -> DesktopHandle` | Launch standalone chromeless Desktop App (`--app=`) with `DesktopOptions` & Win32 chrome. |
| `best_driver.start_mobile_app()` | `async (url, *, device="pixel_8", opts=None, ..., **overrides) -> DesktopHandle` | Launch portrait Android/iOS Mobile App (`device`: any key in `MOBILE_DEVICES`, `"android"`, `"ios"`, or `MobileDevice`). |
| `best_driver.apply_desktop_mode()` | `async (tab, opts=None, *, browser=None, mode="browser", **overrides) -> DesktopHandle` | Attach reversible desktop/mobile app guards, dialog routing, and Win32 chrome to an open `Tab`. |
| `best_driver.run_parallel()` | `async (items, fn, *, concurrency=4, mode="context", ..., return_exceptions=False) -> list[R]` | One-shot bounded concurrent execution over a managed `BrowserPool`. |
| `best_driver.tls_session()` | `async (tab, async_mode=True, **kwargs) -> HttpTlsAsyncSession \| HttpTlsSession` | Create an `http_tls` session synchronized with `tab`'s fingerprint, cookies, headers, and proxy. |
| `best_driver.sync_from_tls()` | `async (tab, session, default_url=None) -> int` | Push cookies from an `http_tls` session back into `tab`. |
| `best_driver.cleanup()` | `(max_age_seconds=0, *, kill_orphans=False, dry_run=False) -> CleanupReport` | Safely purge stale temporary `best_driver_profile_*` directories (and optionally orphaned Chromium processes). |

---

## `Browser`

| Member | Signature / Type | Description |
| :--- | :--- | :--- |
| `port`, `user_data_dir`, `ws_url`, `proxy` | Properties | Debugging port, profile path, browser WebSocket URL, and proxy URL. |
| `adblock_enabled` / `adblock_stats()` / `set_adblock()` | `bool` / `AdblockStats` / `async (...)` | Inspect or reconfigure browser-wide native Rust adblocking. |
| `main_tab()` / `new_tab()` / `tabs()` / `get()` | `async (...)` | Manage page tabs (`new_tab`/`get` support `new_window=True`, `width`, `height`). |
| `new_context()` | `async (proxy=None, ..., viewport=None, locale=None, timezone=None, extra_headers=None, adblock=None) -> BrowserContext` | Create an isolated incognito `BrowserContext`. |
| `apply_window_chrome()` / `restore_window_chrome()` | `async (*, frameless=False, icon=None, app_id=None, title=None, wait_ms=0) -> int` / `async () -> int` | *(Windows)* Native Rust Win32 chrome customization and restore (returns `0` on macOS/Linux). |
| `is_alive()` / `detach()` / `wait_until_closed()` / `stop()` | `async () -> bool` / `() -> None` / `async (poll_ms=250)` / `async () -> None` | Lifecycle inspection, detach (`keep_open`), and graceful shutdown. |

---

## `BrowserContext`

| Member | Signature / Type | Description |
| :--- | :--- | :--- |
| `context_id`, `proxy` | `str` / `Optional[str]` | CDP `browserContextId` and context-scoped proxy URL. |
| `add_init_script()` | `async (script, isolated=False, world_name=None) -> None` | Inject pre-load JS for all current and future tabs in this context. |
| `main_tab()` / `new_tab()` / `tabs()` / `get()` | Same signatures as `Browser` | Create and manage tabs strictly inside this context. |
| `close()` / `async with` | `async () -> None` | Dispose context (`Target.disposeBrowserContext`), wiping tabs, cookies, and storage. |

---

## `Tab`

### Navigation & Lifecycle
| Method | Signature | Description |
| :--- | :--- | :--- |
| `get()` / `reload()` | `async (url, timeout_ms=None, wait_until="load")` / `async (ignore_cache=False, timeout_ms=30000)` | Navigate (`"load"`, `"domcontentloaded"`, `"networkidle"`, `"none"`, `"commit"`) or reload. |
| `back()` / `forward()` | `async (timeout_ms=30000) -> bool` | History navigation. |
| `wait_for_load()` / `bring_to_front()` / `close()` / `is_alive()` | `async (...)` | Load waits, focus, close target, health check. |

### Evaluation, Init Scripts & Visual Overlays
| Method | Signature | Description |
| :--- | :--- | :--- |
| `evaluate()` | `async (expression, isolated=False, world_name=None) -> Any` | Evaluate JS (awaits Promises); `isolated=True` runs in a stealth isolated world. |
| `add_init_script()` / `remove_init_script()` | `async (script, isolated=False, world_name=None) -> str` / `async (identifier) -> None` | Add or remove persistent pre-document scripts. |
| `highlight()` | `async (target, *, mode="cdp", color=None, outline_color=None, label=None, duration_ms=0)` | Level 2 zero-DOM CDP highlight (`"cdp"`) or Level 1 60fps Closed Shadow highlight (`"shadow"`). |
| `draw_hud()` / `toast()` / `clear_overlay()` | `async (...) -> None` | Strict-CSP-safe Closed Shadow HUD panel, stacked toasts, and overlay teardown. |

### Querying, Locators & Iframes
| Method | Signature | Description |
| :--- | :--- | :--- |
| `ele()` / `eles()` / `exists()` / `count()` | `async (query, ...)` | Smart Locator queries piercing open & closed Shadow DOM. |
| `locator()` / `frame_locator()` | `(query) -> Locator` / `(selector) -> FrameLocator` | Lazy auto-retrying chained locators and cross-origin iframe locators. |
| `get_by_role()` / `get_by_label()` / `get_by_placeholder()` / `get_by_text()` / `get_by_test_id()` | `(...) -> Locator` | Semantic ARIA/accessible locators. |
| `text()` / `text_all()` / `attr()` / `attr_all()` / `value()` / `html()` / `content()` / `title()` / `url()` | `async (...)` | DOM text, attribute, value, HTML, title, and URL readers. |
| `wait_for()` / `wait_for_hidden()` / `wait_for_text()` / `wait_for_url()` / `wait_for_function()` | `async (...)` | Explicit condition waits. |
| `iframe()` / `frames()` | `async (selector, timeout_ms=10000) -> Tab` / `async () -> list[FrameInfo]` | Direct iframe `Tab` handle and frame tree listing. |

### Mouse, Keyboard, Touch & Forms
| Method | Signature | Description |
| :--- | :--- | :--- |
| `click()` / `double_click()` / `right_click()` / `click_text()` | `async (..., force=False)` | Actionable Cubic Bézier clicks (with `force=True` bypass). |
| `mouse_move()` / `mouse_click()` / `hover()` / `drag()` / `swipe()` | `async (...)` | Coordinate and element mouse physics. |
| `tap()` / `touch_swipe()` | `async (x, y)` / `async (x1, y1, x2, y2)` | Native `Input.dispatchTouchEvent` mobile tap and S-curve swipe. |
| `human_type()` / `type_text()` / `send_keys()` / `fill()` / `press_key()` | `async (...)` | Authentic QWERTY `code`/`keyCode`/`Shift` typing, fast fill, and shortcut chords. |
| `focus()` / `clear()` / `select_option()` / `check()` / `uncheck()` / `upload_file()` | `async (...)` | Form controls and file uploads. |
| `scroll_down()` / `scroll_up()` / `scroll_to_bottom()` / `scroll_to_top()` / `scroll_into_view()` | `async (...)` | Wheel scrolling and scroll alignment. |

### Emulation, Network, Storage, Events & Capture
| Method | Signature | Description |
| :--- | :--- | :--- |
| `set_viewport()` / `clear_viewport()` / `get_window_bounds()` / `set_window_bounds()` | `async (...)` | Viewport metrics and OS window geometry. |
| `set_user_agent()` | `async (user_agent, accept_language=None, platform=None, user_agent_metadata=None)` | Override UA, Accept-Language, `navigator.platform`, and Client Hints metadata. |
| `set_touch_emulation()` / `emulate_android()` / `emulate_ios()` / `clear_mobile_emulation()` | `async (...)` | Mobile touch, Android Chrome, and iOS Safari emulation + reversible reset. |
| `set_timezone()` / `set_locale()` / `set_geolocation()` / `grant_permissions()` | `async (...)` | Locale, timezone, geolocation, and permission overrides. |
| `route()` / `unroute()` / `wait_for_response()` / `set_extra_headers()` / `block_urls()` / `set_cache_disabled()` | `async (...)` | Network interception and HTTP controls. |
| `record_har()` / `export_har()` / `stop_har()` / `start_tracing()` | `async (...)` | HAR 1.2 recording and interactive HTML Trace Viewer. |
| `listen_requests()` / `listen_responses()` / `expect_popup()` / `listen_popups()` / `listen_console()` / `listen_page_errors()` / `listen_crashes()` | Event stream factories | Stealth-safe async event streams (`listen_console`/`listen_page_errors` use refcounted opt-in `Runtime.enable`). |
| `cookies()` / `set_cookie()` / `set_cookies()` / `delete_cookies()` / `clear_cookies()` / `save_cookies()` / `load_cookies()` | `async (...)` | Cookie jar management. |
| `storage_get()` / `storage_set()` / `storage_clear()` / `storage_state()` / `load_storage_state()` | `async (...)` | `localStorage`/`sessionStorage` and Playwright/`http_tls` state snapshots. |
| `fetch()` / `fingerprint()` / `tls_session()` / `sync_from_tls()` | `async (...)` | In-browser `fetch()`, live fingerprint extraction, and `http_tls` bridge. |
| `set_download_dir()` / `wait_for_download()` / `auto_dialog()` / `handle_dialog()` | `async (...)` / sync | Downloads and JS `alert`/`confirm`/`prompt` handling. |
| `screenshot()` / `pdf()` / `sleep()` / `send()` | `async (...)` | Capture PNG/JPEG/WEBP, PDF export, Tokio sleep, and raw flattened CDP commands. |

---

## `DesktopOptions`, `DesktopHandle` & `MobileDevice`

- **`DesktopOptions`**: `title`, `icon`, `app_id`, `size=(1100, 720)`, `position=None`, `frameless=False`, `context_menu="block"|"native"`, `allow_edit_menu=True`, `block_shortcuts=True`, `dialogs="toast"|"dismiss"|"accept"|"native"`, `notifications="keep"|"grant"`, `world_name="__bd_app"`, `on_notification=None`, `mobile=None|bool|str|MobileDevice`.
- **`DesktopHandle`**: attributes `tab`, `browser`, `opts`, `mode`, `script_ids`, `active`; methods `notify()`, `restore()`, `switch_mode(mode, *, url=None, open_browser_window=False, close_previous=False, keep_open=False, **start_kwargs)`, `close()`, `async with`.
- **`MobileDevice`**: `name`, `width`, `height`, `scale`, `model`, `android_version="14"`, `max_touch_points=5`, `accept_language=None`, `emit_touch_for_mouse=True`, `os="android"|"ios"`, `ios_version="18.3"`. Built-in maps: `ANDROID_DEVICES`, `IOS_DEVICES`, `MOBILE_DEVICES`.

---

## `AdblockEngine` & `BrowserPool`

- **`AdblockEngine`**: `AdblockEngine(rules=None, *, lists=None, include_defaults=True)`, `AdblockEngine.default()`, `AdblockEngine.from_snapshot(source)`, `to_snapshot()`, `save_snapshot(path)`, `check(...)`, `cosmetic_for_url(url)`, `rule_count`, `stats()`, `reset_stats()`.
- **`BrowserPool`**: `BrowserPool(concurrency=4, *, mode="context", browsers=None, headless=None, hide_window=False, stealth="standard", adblock=None, proxy=None, proxies=None, user_data_dirs=None, context_kwargs=None, retries=0, retry_delay=0.5, timeout=None, restart_on_crash=True)`, `start()`, `stop()`, `run()`, `map()`, `iter_completed()`, `stats()`, `adblock_stats()`, `async with`.
