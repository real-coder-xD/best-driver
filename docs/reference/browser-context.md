# `Browser` & `BrowserContext` Reference

Complete property-by-property and method-by-method documentation for `Browser` and `BrowserContext`.

---

## `Browser`

Represents a Chromium instance (launched via `start()` or attached via `connect()`) managed over a **single flattened browser-level CDP WebSocket**. Supports `async with` for automatic graceful shutdown.

### Properties

| Property | Type | Description |
| :--- | :--- | :--- |
| `browser.port` | `int` | Ephemeral loopback DevTools TCP port assigned by the OS (`127.0.0.1:<port>`). |
| `browser.user_data_dir` | `str` | Filesystem path of the active Chromium profile directory. |
| `browser.ws_url` | `str` | Browser-level CDP WebSocket URL (`ws://127.0.0.1:<port>/devtools/browser/...`). |
| `browser.proxy` | `Optional[str]` | Proxy URL passed to `start(proxy=...)` or `connect(proxy=...)`, or `None`. |
| `browser.adblock_enabled` | `bool` | `True` if the native Rust adblock engine is currently active at the browser level. |

---

### Lifecycle & Process Management

#### `await browser.is_alive() -> bool`

Checks whether the Chromium process is still running and the browser-level CDP WebSocket is responsive.

#### `browser.detach() -> None`

Synchronous method that detaches Chromium from lifecycle cleanup (`stop()`, `async with`, and Rust `Drop`). Once called, Chromium stays open independently after Python exits — equivalent to setting `keep_open=True` after launch.

#### `await browser.wait_until_closed(poll_ms: int = 250) -> None`

Blocks asynchronously (polling every `poll_ms` milliseconds) until the user closes the Chromium window or the CDP WebSocket disconnects. Ideal for interactive Desktop/Mobile App scripts.

#### `await browser.stop() -> None`

Gracefully closes Chromium via CDP `Browser.close` (allowing up to 1.5s to flush SQLite cookies/history cleanly), then reaps the child process and deletes auto-created temp profile dirs. If `keep_open=True`, `detach()` was called, the browser was attached via `connect()`, or another `reuse_existing=True` client still holds an OS lease, `stop()` disconnects cleanly **without** terminating Chromium.

---

### Tab & Window Management

#### `await browser.main_tab() -> Tab`

Returns the primary active page [`Tab`](tab.md) in the default context, creating one automatically if no page targets exist.

#### `await browser.new_tab(url="about:blank", new_window=False, width=None, height=None) -> Tab`

Opens a new tab — or a separate OS browser window sharing the exact same live profile when `new_window=True` — via `Target.createTarget` with anti-detection evasion and adblock armed **before** navigation starts.

| Parameter | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `url` | `str` | `"about:blank"` | Initial URL to open. |
| `new_window` | `bool` | `False` | When `True`, opens a brand-new OS browser window sharing cookies/storage with the active profile. |
| `width` | `Optional[int]` | `None` | Optional initial window width in pixels (effective with `new_window=True`). |
| `height` | `Optional[int]` | `None` | Optional initial window height in pixels (effective with `new_window=True`). |

#### `await browser.tabs() -> list[Tab]`

Queries `Target.getTargets` and returns all currently open `page` targets as [`Tab`](tab.md) controllers.

#### `await browser.get(url, new_tab=False, wait_until="load", new_window=False) -> Tab`

Convenience method that navigates the main tab (or opens a new tab/window when `new_tab=True` or `new_window=True`) to `url` and awaits `wait_until` (`"load"`, `"domcontentloaded"`, `"networkidle"`, `"commit"`, `"none"`). Returns the navigated [`Tab`](tab.md).

---

### Isolated Incognito Contexts

#### `await browser.new_context(...) -> BrowserContext`

Creates a lightweight, fully isolated incognito [`BrowserContext`](#browsercontext) inside the running Chromium process via `Target.createBrowserContext`.

```python
async def new_context(
    proxy: Optional[str] = None,
    proxy_bypass_list: Optional[str] = None,
    user_agent: Optional[str] = None,
    accept_language: Optional[str] = None,
    platform: Optional[str] = None,
    viewport: Optional[ViewportSize] = None,
    locale: Optional[str] = None,
    timezone: Optional[str] = None,
    extra_headers: Optional[dict[str, str]] = None,
    adblock: Optional[AdblockOption] = None,
) -> BrowserContext
```

| Parameter | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `proxy` | `Optional[str]` | `None` | Dedicated proxy URL scoped strictly to this context (supports HTTP auth credentials). |
| `proxy_bypass_list` | `Optional[str]` | `None` | Semicolon-separated host bypass rules (e.g. `"localhost;127.0.0.1;*.internal"`). |
| `user_agent` | `Optional[str]` | `None` | Override `User-Agent` for every tab created in this context. |
| `accept_language` | `Optional[str]` | `None` | Override `Accept-Language` header & `navigator.languages`. |
| `platform` | `Optional[str]` | `None` | Override `navigator.platform` (e.g. `"Win32"`, `"MacIntel"`, `"Linux x86_64"`). |
| `viewport` | `Optional[ViewportSize]` | `None` | Dict `{"width": int, "height": int, "scale": float, "mobile": bool}` applied to every tab in this context. |
| `locale` | `Optional[str]` | `None` | Override ICU locale (e.g. `"en-US"`, `"vi-VN"`). |
| `timezone` | `Optional[str]` | `None` | Override IANA timezone (e.g. `"Asia/Ho_Chi_Minh"`, `"America/New_York"`). |
| `extra_headers` | `Optional[dict[str, str]]` | `None` | Extra HTTP headers attached to every request in this context. |
| `adblock` | `Optional[AdblockOption]` | `None` | Per-context adblock override (`True`, `False`, `AdblockEngine`, `dict`, `Path`, or rules list). |

---

### Browser-Level Adblock

#### `browser.adblock_stats() -> AdblockStats`

Returns aggregated adblock telemetry (`checked`, `blocked`, `redirected`, `rewritten`, `cosmetic_injected`) across all tabs using the browser's shared Rust engine.

#### `await browser.set_adblock(...) -> None`

Dynamically enables, reconfigures, or disables the native Rust adblock engine for **all current and future tabs** in the browser.

```python
async def set_adblock(
    enabled: bool = True,
    *,
    cosmetic: bool = True,
    surrogates: bool = True,
    intercept_xhr: bool = False,
    rules: Optional[Union[str, Sequence[str]]] = None,
    lists: Optional[Union[PathLike, Sequence[PathLike]]] = None,
    allow_domains: Optional[Sequence[str]] = None,
    engine: Optional[AdblockEngine] = None,
    include_defaults: bool = True,
) -> None
```

---

### Native Win32 Window Chrome (Windows)

#### `await browser.apply_window_chrome(*, frameless=False, icon=None, app_id=None, title=None, wait_ms=0) -> int`

Customizes Chromium's native OS window chrome on Windows via raw Win32/COM FFI, saving the original window state so `restore_window_chrome()` can undo every change cleanly. Safe no-op returning `0` on macOS and Linux.

| Parameter | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `frameless` | `bool` | `False` | Strips `WS_CAPTION` and `WS_THICKFRAME` for a borderless app window. |
| `icon` | `Optional[PathLike]` | `None` | Path to a `.ico` file validated atomically via `LoadImageW`, applied to both small & large `WM_SETICON`, and freed automatically on restore/`stop()`/`Drop`. |
| `app_id` | `Optional[str]` | `None` | Sets Windows `PKEY_AppUserModel_ID` so Explorer groups your app separately from Chrome on the taskbar. |
| `title` | `Optional[str]` | `None` | Sets the native OS window caption via `SetWindowTextW`. |
| `wait_ms` | `int` | `0` | Optional milliseconds to wait for Chromium's top-level HWND to appear before applying. |

Returns the number of top-level HWNDs modified (`int`).

#### `await browser.restore_window_chrome() -> int`

Restores the original Win32 styles, icon, `AppUserModelID`, and title saved by `apply_window_chrome()`. Returns the count of restored HWNDs.

---

## `BrowserContext`

Represents an isolated incognito browser context created by `await browser.new_context(...)`. Supports `async with` (automatically calls `await context.close()` on exit).

### Properties

| Property | Type | Description |
| :--- | :--- | :--- |
| `context.context_id` | `str` | Chromium CDP `browserContextId`. |
| `context.proxy` | `Optional[str]` | Proxy URL bound specifically to this context, or `None`. |

### Methods

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `add_init_script()` | `async (script: str, isolated: bool = False, world_name: Optional[str] = None) -> None` | Injects JavaScript before any page script runs for all current and future tabs in this context. Set `isolated=True` (and optional `world_name`) to run inside a stealth V8 isolated world invisible to Main World traps. |
| `main_tab()` | `async () -> Tab` | Returns the primary active tab scoped strictly to this context (creating one if none exist). |
| `new_tab()` | `async (url: str = "about:blank", new_window: bool = False, width: Optional[int] = None, height: Optional[int] = None) -> Tab` | Opens a new isolated tab (or separate window) inside this context with all context overrides pre-applied. |
| `tabs()` | `async () -> list[Tab]` | Lists all currently open page tabs belonging exclusively to this context. |
| `get()` | `async (url: str, new_tab: bool = False, wait_until: WaitUntil = "load", new_window: bool = False) -> Tab` | Navigates a tab (or new tab/window) inside this context to `url` and awaits `wait_until`. |
| `close()` | `async () -> None` | Calls `Target.disposeBrowserContext`, immediately closing all tabs in this context and wiping its cookies, cache, and storage. |

### Example

```python
async with await browser.new_context(
    proxy="http://user:pass@proxy.example.com:8080",
    timezone="UTC",
    adblock=True,
) as ctx:
    await ctx.add_init_script("globalThis.__ctxTag = 'worker-1';", isolated=True, world_name="w1")
    tab = await ctx.get("https://example.com", wait_until="domcontentloaded")
    print(await tab.evaluate("globalThis.__ctxTag", isolated=True, world_name="w1"))
```
