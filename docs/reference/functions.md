# Top-Level Functions Reference

Every top-level function exported by `import best_driver` with complete signatures, parameter specifications, return types, exceptions, and runnable examples.

---

## `best_driver.start()`

Launches a Chromium-based browser over a single flattened browser-level CDP WebSocket (`flatten: true`), allocates an atomic ephemeral port via `--remote-debugging-port=0`, strips `HeadlessChrome` UA/Client Hints when `headless=True`, and arms pre-execution `Target.setAutoAttach` stealth across all tabs, popups, and OOPIFs.

```python
async def start(
    headless: bool = False,
    user_data_dir: Optional[PathLike] = None,
    browser_path: Optional[PathLike] = None,
    extra_args: Optional[Sequence[str]] = None,
    proxy: Optional[str] = None,
    keep_open: bool = False,
    start_url: Optional[str] = None,
    stealth: StealthMode = "standard",
    adblock: Optional[AdblockOption] = None,
    hide_window: bool = False,
    reuse_existing: bool = False,
) -> Browser
```

### Parameters

| Parameter | Type | Default | Detailed Behavior |
| :--- | :--- | :--- | :--- |
| `headless` | `bool` | `False` | Launches Chromium with `--headless=new`. `BrowserCore` automatically queries `Browser.getVersion` and overrides `User-Agent` and `Sec-CH-UA*` across every session to remove `HeadlessChrome/`. |
| `user_data_dir` | `Optional[PathLike]` | `None` | Persistent profile directory (`str` or `pathlib.Path`). When `None`, allocates an isolated `best_driver_profile_*` directory in the OS temp folder and deletes it automatically on `stop()` / `Drop`. |
| `browser_path` | `Optional[PathLike]` | `None` | Explicit path to Chrome, Chromium, Brave, Edge, or Chrome for Testing executable. Auto-discovered when `None`. |
| `extra_args` | `Optional[Sequence[str]]` | `None` | Extra Chromium command-line flags appended to the launch command (e.g. `["--no-sandbox", "--window-size=1280,800"]`). |
| `proxy` | `Optional[str]` | `None` | Proxy URL: `"http://host:port"`, `"http://user:pass@host:port"`, or `"socks5://host:port"`. HTTP proxy credentials are handled natively in Rust via CDP `Fetch.authRequired`. |
| `keep_open` | `bool` | `False` | When `True`, detaches Chromium from lifecycle shutdown so it remains open after `await browser.stop()`, `async with` exit, or Python interpreter exit. |
| `start_url` | `Optional[str]` | `None` | Optional URL argument passed on the Chromium CLI. Leaving it `None` avoids appending `about:blank` so Chromium opens its native New Tab page or restores a persistent session cleanly. |
| `stealth` | `StealthMode` | `"standard"` | `"standard"` (prototype-only `evasion.js` + OS-consistent WebGL fallback), `"minimal"` (zero injected JS, pure C++ flags + CDP), `"aggressive"` (+ offscreen Canvas & WeakSet Audio micro-noise), `"off"` (unmodified Chromium). |
| `adblock` | `Optional[AdblockOption]` | `None` | Native Rust adblock configuration: `True`, `False`, `AdblockEngine`, `AdblockConfigDict`, `.txt`/`.dat` `PathLike`, or `Sequence[str]` of ABP/uBO rules. |
| `hide_window` | `bool` | `False` | **Windows-only** stealth cloak for headful Chromium (`headless=False`): hides the OS window (`WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`, `alpha=0`, `HWND_BOTTOM`, `ITaskbarList::DeleteTab`, `STARTF_FORCEOFFFEEDBACK`, `--disable-features=CalculateNativeWinOcclusion`) while preserving real GPU rendering, `document.visibilityState == "visible"`, full rAF, extensions, DRM, and screenshots. Safe no-op when `headless=True` or on non-Windows OSes. |
| `reuse_existing` | `bool` | `False` | When `user_data_dir` is set, serializes launch/attach using OS kernel file locks (`LockFileEx` on Windows, `flock` on POSIX). If Chromium is already running on that profile, attaches over CDP instead of colliding with `SingletonLock`. Each attached client holds an OS shared lease; only the last remaining client closes Chromium (unless `keep_open=True`). |

### Returns & Exceptions

- **Returns**: [`Browser`](browser-context.md#browser) (supports `async with`).
- **Raises**: `RuntimeError` if Chromium cannot be found or fails to start; `TimeoutError` if DevTools endpoint does not come up in time.

### Example

```python
async with await best_driver.start(
    headless=False,
    hide_window=True,
    user_data_dir="./profiles/main",
    reuse_existing=True,
    proxy="http://user:pass@proxy.example.com:8080",
    stealth="standard",
    adblock=True,
) as browser:
    tab = await browser.get("https://example.com", wait_until="networkidle")
```

---

## `best_driver.connect()`

Attaches over flattened CDP to an already-running Chromium instance **without taking process ownership**. Calling `await browser.stop()` or exiting `async with` disconnects cleanly without closing the external browser.

```python
async def connect(
    endpoint: Union[int, str],
    proxy: Optional[str] = None,
    adblock: Optional[AdblockOption] = None,
) -> Browser
```

### Parameters

| Parameter | Type | Default | Detailed Behavior |
| :--- | :--- | :--- | :--- |
| `endpoint` | `Union[int, str]` | *(required)* | Accepts a DevTools TCP port (`9222`), HTTP URL (`"http://127.0.0.1:9222"`), `host:port` string (`"127.0.0.1:9222"`), or direct browser WebSocket URL (`"ws://127.0.0.1:9222/devtools/browser/..."`). |
| `proxy` | `Optional[str]` | `None` | Optional proxy URL metadata preserved on the handle so `tab.tls_session()` inherits the exact proxy used by the external Chromium process. |
| `adblock` | `Optional[AdblockOption]` | `None` | Optional native Rust adblock configuration applied to attached tabs. |

### Returns & Exceptions

- **Returns**: [`Browser`](browser-context.md#browser) (non-owning handle).
- **Raises**: `RuntimeError` if `/json/version` or WebSocket handshake fails.

### Example

```python
async with await best_driver.connect(9222) as browser:
    tab = await browser.main_tab()
    print("Connected to:", await tab.title())
```

---

## `best_driver.cleanup()`

Synchronous, conflict-safe cleanup of stale temporary `best_driver_profile_*` Chromium directories and optional orphaned browser processes. Never touches personal Chrome/Edge/Brave profiles or browsers owned by live running scripts.

```python
def cleanup(
    *,
    kill_orphans: bool = False,
    min_age_seconds: float = 0.0,
    exclude_dirs: Optional[Sequence[PathLike]] = None,
    dry_run: bool = False,
    temp_dir: Optional[PathLike] = None,
) -> CleanupReport
```

### Parameters

| Parameter | Type | Default | Detailed Behavior |
| :--- | :--- | :--- | :--- |
| `kill_orphans` | `bool` | `False` | When `True`, terminates true orphan Chromium processes pointing at stale `best_driver_profile_*` dirs whose parent launcher PID is dead. |
| `min_age_seconds` | `float` | `0.0` | Skip directories modified more recently than `min_age_seconds` (recommended `1800`–`3600` for scheduled 24/7 cron jobs). |
| `exclude_dirs` | `Optional[Sequence[PathLike]]` | `None` | Explicit profile directories to protect from deletion. |
| `dry_run` | `bool` | `False` | Inspect and calculate `freed_bytes` / `removed_dirs` without deleting files or killing processes. |
| `temp_dir` | `Optional[PathLike]` | `None` | Override the temp directory to scan (defaults to system `tempfile.gettempdir()`). |

### Returns

[`CleanupReport`](desktop-types.md#cleanupreport) dictionary containing `removed_dirs`, `freed_bytes`, `killed_pids`, `skipped_in_use`, `skipped_recent`, `errors`, and `dry_run`.

### Example

```python
report = best_driver.cleanup(kill_orphans=True, min_age_seconds=1800)
print(f"Freed {report['freed_bytes'] / 1024 / 1024:.1f} MB across {len(report['removed_dirs'])} profiles")
```

---

## `best_driver.run_parallel()`

One-shot convenience wrapper around [`BrowserPool`](network-adblock-pool.md#browserpool-poolstream): launches the pool, executes `fn(tab, item)` concurrently over `items` in `O(concurrency)` memory while preserving input order, and shuts down all browsers automatically.

```python
async def run_parallel(
    items: Iterable[_T],
    fn: Callable[[Tab, _T], Awaitable[_R]],
    *,
    concurrency: int = 4,
    mode: PoolMode = "context",
    browsers: Optional[int] = None,
    headless: Optional[bool] = None,
    hide_window: bool = False,
    browser_path: Optional[PathLike] = None,
    extra_args: Optional[Sequence[str]] = None,
    stealth: StealthMode = "standard",
    adblock: Optional[AdblockOption] = None,
    proxy: Optional[str] = None,
    proxies: Optional[Sequence[str]] = None,
    user_data_dirs: Optional[Sequence[PathLike]] = None,
    context_kwargs: Optional[dict[str, Any]] = None,
    retries: int = 0,
    retry_delay: float = 0.5,
    timeout: Optional[float] = None,
    return_exceptions: bool = False,
    restart_on_crash: bool = True,
) -> list[_R]  # or list[Union[_R, BaseException]] when return_exceptions=True
```

### Parameters

| Parameter | Type | Default | Detailed Behavior |
| :--- | :--- | :--- | :--- |
| `items` | `Iterable[_T]` | *(required)* | Input iterable of work items (lists, generators, ranges). |
| `fn` | `Callable[[Tab, _T], Awaitable[_R]]` | *(required)* | Async worker coroutine receiving an isolated `Tab` and one `item`. |
| `concurrency` | `int` | `4` | Maximum number of simultaneously executing jobs. |
| `mode` | `PoolMode` | `"context"` | `"context"` (lightweight isolated `BrowserContext`s inside shared Chromium) or `"browser"` (dedicated OS Chromium process per slot). |
| `browsers` | `Optional[int]` | `None` | Number of underlying Chromium processes (defaults to `1` in `"context"` mode, or `concurrency` in `"browser"` mode). |
| `headless` | `Optional[bool]` | `None` | Defaults to `False` when `hide_window=True`, otherwise `True`. |
| `hide_window` | `bool` | `False` | Enable Windows invisible headful cloaking for pool browsers. |
| `browser_path` | `Optional[PathLike]` | `None` | Custom Chromium binary path. |
| `extra_args` | `Optional[Sequence[str]]` | `None` | Extra Chromium launch flags. |
| `stealth` | `StealthMode` | `"standard"` | Stealth mode passed to every pool browser. |
| `adblock` | `Optional[AdblockOption]` | `None` | Pre-compiled once and shared across every browser/context in the pool. |
| `proxy` / `proxies` | `Optional[str]` / `Optional[Sequence[str]]` | `None` | Single proxy for all workers, or a list rotated round-robin across workers/contexts. |
| `user_data_dirs` | `Optional[Sequence[PathLike]]` | `None` | Persistent profile directories bound 1:1 to slots in `mode="browser"`. |
| `context_kwargs` | `Optional[dict[str, Any]]` | `None` | Extra kwargs forwarded to `browser.new_context(...)` in `mode="context"` (e.g. `viewport`, `timezone`, `locale`). |
| `retries` | `int` | `0` | Number of automatic retries per failed item. |
| `retry_delay` | `float` | `0.5` | Base delay in seconds between retry attempts. |
| `timeout` | `Optional[float]` | `None` | Per-item execution timeout in seconds. |
| `return_exceptions` | `bool` | `False` | When `True`, returns caught `BaseException` objects inline at their result index instead of raising. |
| `restart_on_crash` | `bool` | `True` | Automatically respawns crashed Chromium processes mid-batch. |

---

## `best_driver.start_app()`

Launches Chromium in standalone chromeless desktop-app mode (`--app=<url>`, zero tab bar or address bar) and applies [`DesktopOptions`](desktop-types.md#desktopoptions) (isolated-world context menu & shortcut guards, toast dialog routing, and native Rust Win32 chrome).

```python
async def start_app(
    url: str,
    *,
    opts: Optional[DesktopOptions] = None,
    user_data_dir: Optional[PathLike] = None,
    browser_path: Optional[PathLike] = None,
    extra_args: Optional[Sequence[str]] = None,
    proxy: Optional[str] = None,
    keep_open: bool = False,
    stealth: StealthMode = "standard",
    adblock: Optional[AdblockOption] = None,
    hide_window: bool = False,
    reuse_existing: bool = False,
    **overrides: Any,
) -> DesktopHandle
```

### Parameters

- `url`: Target application URL to open inside the `--app=` window.
- `opts`: Optional pre-built [`DesktopOptions`](desktop-types.md#desktopoptions) object.
- `**overrides`: Any field from `DesktopOptions` (`title`, `icon`, `app_id`, `size`, `position`, `frameless`, `context_menu`, `allow_edit_menu`, `block_shortcuts`, `dialogs`, `notifications`, `world_name`, `on_notification`, `mobile`, `new_window_mode`) can be passed directly as keyword arguments.
- All standard `start()` parameters (`user_data_dir`, `browser_path`, `extra_args`, `proxy`, `keep_open`, `stealth`, `adblock`, `hide_window`, `reuse_existing`) are forwarded cleanly.

### Returns

[`DesktopHandle`](desktop-types.md#desktophandle) (supports `async with`, exposes `.tab`, `.browser`, `.child_handles`, `.notify()`, `.new_window()`, `.restore()`, `.switch_mode()`, `.close()`).

---

## `best_driver.start_mobile_app()`

Launches Chromium in standalone portrait **Android Chrome** or **iOS Safari** mobile app mode (`--app=` window). Boots a blank `data:text/html` document first so desktop UA/Client Hints never leak on the initial network request, arms full mobile metrics, touch emulation, GREASE Client Hints, and Web Worker `platform` overrides, then navigates to `url`.

```python
async def start_mobile_app(
    url: str,
    *,
    device: Union[str, MobileDevice] = "pixel_8",
    opts: Optional[DesktopOptions] = None,
    user_data_dir: Optional[PathLike] = None,
    browser_path: Optional[PathLike] = None,
    extra_args: Optional[Sequence[str]] = None,
    proxy: Optional[str] = None,
    keep_open: bool = False,
    stealth: StealthMode = "standard",
    adblock: Optional[AdblockOption] = None,
    hide_window: bool = False,
    reuse_existing: bool = False,
    **overrides: Any,
) -> DesktopHandle
```

### Parameters

- `url`: Target URL navigated **after** mobile emulation is armed.
- `device`: Preset key from [`ANDROID_DEVICES` / `IOS_DEVICES`](desktop-types.md#mobiledevice-presets) (`"pixel_8"`, `"pixel_9_pro"`, `"galaxy_s24"`, `"galaxy_s24_ultra"`, `"android_compact"`, `"iphone_16"`, `"iphone_16_pro_max"`, `"iphone_15_pro"`, `"iphone_14"`, `"iphone_se"`, `"android"`, `"ios"`) or a custom [`MobileDevice`](desktop-types.md#mobiledevice-presets) instance.
- `opts` & `**overrides`: Same as `start_app()`.

---

## `best_driver.apply_desktop_mode()`

Attaches reversible desktop-app UX guards, dialog routing, optional mobile emulation, and native Win32 chrome to an already-open `Tab` without touching Main World JS globals (`isolated=True`, `world_name="__bd_app"`).

```python
async def apply_desktop_mode(
    tab: Tab,
    opts: Optional[DesktopOptions] = None,
    *,
    browser: Optional[Browser] = None,
    mode: Literal["app", "browser"] = "browser",
    **overrides: Any,
) -> DesktopHandle
```

### Parameters

- `tab`: Active [`Tab`](tab.md) to enhance.
- `opts` & `**overrides`: [`DesktopOptions`](desktop-types.md#desktopoptions) fields.
- `browser`: Owning [`Browser`](browser-context.md#browser) (required if applying Win32 window chrome or calling `handle.switch_mode()`).
- `mode`: Initial mode label (`"browser"` or `"app"`).

---

## `best_driver.tls_session()` & `best_driver.sync_from_tls()`

Top-level functional aliases for [`tab.tls_session()`](tab.md#12-http_tls-session-handoff) and [`tab.sync_from_tls()`](tab.md#12-http_tls-session-handoff).

```python
async def tls_session(
    tab: Tab,
    async_mode: bool = True,
    **kwargs: Any,
) -> Union[HttpTlsAsyncSession, HttpTlsSession]

async def sync_from_tls(
    tab: Tab,
    session: Union[HttpTlsAsyncSession, HttpTlsSession, Any],
    default_url: Optional[str] = None,
) -> int
```

- `tls_session(tab, async_mode=True, **kwargs)`: Creates an `http_tls.AsyncSession` (`async_mode=True`) or `http_tls.Session` (`async_mode=False`) synchronized with `tab`'s proxy/IP family, TLS/H2 preset, 13-header wire order, UA/Client Hints, and all `HttpOnly` cookies.
- `sync_from_tls(tab, session, default_url=None)`: Pushes newly set or refreshed cookies from `session` back into `tab` and returns the integer count of cookies synced.
