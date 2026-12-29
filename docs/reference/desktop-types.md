# Desktop, Mobile & Type Definitions Reference

Complete reference for `DesktopOptions`, `DesktopHandle`, `MobileDevice`, built-in device dictionaries, and every `TypedDict` / `Literal` alias exported by `best_driver`.

---

## `DesktopOptions`

Configuration dataclass controlling standalone desktop/mobile app UX, isolated-world guards, dialog routing, and native Win32 window chrome.

```python
class DesktopOptions:
    def __init__(
        self,
        title: Optional[str] = None,
        icon: Optional[PathLike] = None,
        app_id: Optional[str] = None,
        size: tuple[int, int] = (1100, 720),
        position: Optional[tuple[int, int]] = None,
        frameless: bool = False,
        context_menu: Literal["native", "block"] = "block",
        allow_edit_menu: bool = True,
        block_shortcuts: bool = True,
        dialogs: Literal["native", "dismiss", "accept", "toast"] = "toast",
        notifications: Literal["keep", "grant"] = "keep",
        world_name: str = "__bd_app",
        on_notification: Optional[Callable[[str, str], Any]] = None,
        mobile: Union[bool, str, MobileDevice, None] = None,
        new_window_mode: NewWindowMode = "inherit",
    ) -> None: ...
```

### Fields & Helper Methods

| Field / Method | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `title` | `Optional[str]` | `None` | Sticky OS window title applied via Win32 + `document.title` guard. |
| `icon` | `Optional[PathLike]` | `None` | User-provided Windows `.ico` file path applied via `LoadImageW` + `WM_SETICON` (no-op on macOS/Linux). |
| `app_id` | `Optional[str]` | `None` | Windows `PKEY_AppUserModel_ID` (e.g. `"com.yourorg.myapp"`) for independent taskbar icon & grouping. |
| `size` | `tuple[int, int]` | `(1100, 720)` | Initial `(width, height)` in pixels. Auto-adjusted to mobile preset portrait dimensions when `mobile` is set. |
| `position` | `Optional[tuple[int, int]]` | `None` | Optional initial `(left, top)` screen coordinates. |
| `frameless` | `bool` | `False` | Strips `WS_CAPTION | WS_THICKFRAME` on Windows (sets `outerHeight - innerHeight == 0`; keep `False` on strict anti-bot sites). |
| `context_menu` | `"native" \| "block"` | `"block"` | Blocks Chromium's default right-click menu inside an isolated V8 world. |
| `allow_edit_menu` | `bool` | `True` | When `context_menu="block"`, still allows right-click Cut/Copy/Paste inside inputs, textareas, `contentEditable`, and selected text. |
| `block_shortcuts` | `bool` | `True` | Blocks browser shortcuts (`F5`, `F12`, `Ctrl+R/P/S/U`, `Ctrl+Shift+I/J/C`) inside the isolated world. |
| `dialogs` | `"native" \| "dismiss" \| "accept" \| "toast"` | `"toast"` | Controls how `alert()` / `confirm()` / `prompt()` are handled (`"toast"` displays Closed Shadow notifications). |
| `notifications` | `"keep" \| "grant"` | `"keep"` | `"grant"` automatically calls `tab.grant_permissions(["notifications"])`. |
| `world_name` | `str` | `"__bd_app"` | Dedicated V8 isolated world name for reversible UX guards. |
| `on_notification` | `Optional[Callable[[str, str], Any]]` | `None` | Optional callback `(title, message)` invoked when `handle.notify()` runs. |
| `mobile` | `bool \| str \| MobileDevice \| None` | `None` | Enables Android/iOS mobile emulation (`True` → `"pixel_8"`, or any preset name / `MobileDevice`). |
| `new_window_mode` | `NewWindowMode` | `"inherit"` | Controls `Ctrl+N` & popups: `"inherit"` (`app → app` chromeless window or `browser → browser` inheriting guards/mobile), `"block"` (closes new windows for single-window mode), or `"native"` (untouched Chromium behavior). |
| `resolved_mobile()` | `() -> Optional[MobileDevice]` | — | Resolves `mobile` into a concrete `MobileDevice` instance or `None`. |
| `has_window_chrome()` | `() -> bool` | — | Returns `True` if any Win32 chrome override (`frameless`, `icon`, `app_id`, `title`) is configured. |
| `has_dom_guards()` | `() -> bool` | — | Returns `True` if any isolated-world DOM guard is enabled. |

---

## `DesktopHandle`

Lifecycle handle returned by `start_app()`, `start_mobile_app()`, and `apply_desktop_mode()`. Supports `async with`.

### Attributes

- `tab: Tab` — active [`Tab`](tab.md) controller (full `best-driver` API works directly).
- `browser: Optional[Browser]` — owning [`Browser`](browser-context.md#browser) instance.
- `opts: DesktopOptions` — active options snapshot.
- `mode: Literal["app", "browser"]` — current window mode.
- `script_ids: list[str]` — registered isolated init script IDs removed cleanly by `restore()`.
- `active: bool` — `True` while desktop mode guards/chrome are active.
- `child_handles: list[DesktopHandle]` — child window handles created via `new_window()` or `new_window_mode="inherit"`.

### Methods

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `notify()` | `async (title: str, message: str = "", *, level: ToastLevel = "info", duration_ms: int = 3500) -> None` | Displays an in-app Closed Shadow toast notification and triggers `opts.on_notification` if configured. |
| `new_window()` | `async (url: Optional[str] = None) -> DesktopHandle` | Opens a second window matching this handle's current mode (`app → app` chromeless window or `browser → browser` regular window) sharing the live session and options. |
| `restore()` | `async () -> None` | Completely reverses desktop/mobile mode: calls `tab.remove_init_script()` on every script ID, detaches live isolated-world listeners, restores Win32 chrome via `browser.restore_window_chrome()`, and clears mobile emulation. |
| `switch_mode()` | `async (mode: Literal["app", "browser"], *, url=None, open_browser_window=False, close_previous=False, keep_open=False, **start_kwargs) -> DesktopHandle` | Transitions live between `"app"` and `"browser"` modes while preserving cookies and login state. |
| `close()` | `async () -> None` | Restores chrome/guards and closes the owning browser (unless `keep_open=True`). |

---

## `MobileDevice` & Presets

```python
class MobileDevice:
    name: str
    width: int
    height: int
    scale: float
    model: str
    android_version: str = "14"
    max_touch_points: int = 5
    accept_language: Optional[str] = None
    emit_touch_for_mouse: bool = True
    os: Literal["android", "ios"] = "android"
    ios_version: str = "18.3"
```

### `MobileDevice` Presets

- **`ANDROID_DEVICES`**: `"pixel_8"` (`412×915 @ 2.625`), `"pixel_9_pro"` (`412×924 @ 3.0`), `"galaxy_s24"` (`384×832 @ 2.8125`), `"galaxy_s24_ultra"` (`412×915 @ 3.5`), `"android_compact"` (`360×800 @ 3.0`).
- **`IOS_DEVICES`**: `"iphone_16"` (`393×852 @ 3.0`), `"iphone_16_pro_max"` (`440×956 @ 3.0`), `"iphone_15_pro"` (`393×852 @ 3.0`), `"iphone_14"` (`390×844 @ 3.0`), `"iphone_se"` (`375×667 @ 2.0`).
- **`MOBILE_DEVICES`**: Union dict `{**ANDROID_DEVICES, **IOS_DEVICES}`.

---

## `TypedDict`s & Type Aliases (`__all__`)

### Literal & Union Aliases

| Alias | Definition |
| :--- | :--- |
| `PathLike` | `Union[str, os.PathLike[str]]` |
| `WaitUntil` | `Literal["load", "domcontentloaded", "networkidle", "none", "commit"]` |
| `MouseButton` | `Literal["left", "right", "middle"]` |
| `ImageFormat` | `Literal["png", "jpeg", "jpg", "webp"]` |
| `RouteStage` | `Literal["request", "response"]` |
| `LocatorState` | `Literal["attached", "visible", "hidden", "detached"]` |
| `WindowState` | `Literal["normal", "minimized", "maximized", "fullscreen"]` |
| `StealthMode` | `Literal["standard", "minimal", "aggressive", "off"]` |
| `PoolMode` | `Literal["context", "browser"]` |
| `OverlayMode` | `Literal["cdp", "shadow"]` |
| `ClearOverlayMode` | `Literal["all", "cdp", "shadow"]` |
| `HudPosition` | `Literal["top-right", "top-left", "bottom-right", "bottom-left"]` |
| `ToastLevel` | `Literal["info", "success", "warn", "error"]` |
| `ToastTheme` | `Literal["dark", "light", "glass", "minimal", "neon"]` |
| `NewWindowMode` | `Literal["inherit", "block", "native"]` |
| `AdblockOption` | `Union[bool, AdblockEngine, AdblockConfigDict, PathLike, Sequence[str]]` |
| `RouteHandler` | `Callable[[Route], Union[None, Awaitable[None]]]` |
| `AriaRole` | `"button"`, `"link"`, `"textbox"`, `"checkbox"`, `"radio"`, `"combobox"`, `"listbox"`, `"option"`, `"heading"`, `"listitem"`, `"list"`, `"navigation"`, `"main"`, `"form"`, `"dialog"`, `"table"`, `"row"`, `"cell"`, `"columnheader"`, `"img"`, `"tab"`, `"menuitem"`, `"searchbox"`, `"spinbutton"`, `"slider"`, `"progressbar"` |
| `PermissionName` | `"geolocation"`, `"notifications"`, `"clipboard-read"`, `"clipboard-write"`, `"camera"`, `"microphone"`, `"midi"`, `"midi-sysex"`, `"background-sync"` |
| `SpecialKey` | `"Enter"`, `"Return"`, `"Tab"`, `"Escape"`, `"Esc"`, `"Backspace"`, `"Delete"`, `"Del"`, `"Insert"`, `"Ins"`, `"Space"`, `"ArrowUp"`/`"Up"`, `"ArrowDown"`/`"Down"`, `"ArrowLeft"`/`"Left"`, `"ArrowRight"`/`"Right"`, `"Home"`, `"End"`, `"PageUp"`, `"PageDown"`, `"F1"`–`"F12"`, `"Control+a"`, `"Control+c"`, `"Control+v"`, `"Control+x"`, `"Control+z"`, `"Control+y"`, `"Control+Shift+z"`, `"Shift+Enter"` |

### `TypedDict` Structures

#### `AdblockStats`
`checked: int`, `blocked: int`, `redirected: int`, `rewritten: int`, `cosmetic_injected: int`

#### `AdblockCheckResult`
`action: Literal["allow", "block", "redirect", "rewrite"]`, `blocked: bool`, `mime: str`, `body_b64: str`, `url: str`

#### `AdblockCosmeticPlan`
`css: str`, `scriptlet_js: str`, `generichide: bool`, `exceptions: list[str]`

#### `AdblockConfigDict`
`enabled: bool`, `cosmetic: bool`, `surrogates: bool`, `intercept_xhr: bool`, `include_defaults: bool`, `rules: Union[str, Sequence[str]]`, `lists: Union[PathLike, Sequence[PathLike]]`, `allow_domains: Union[str, Sequence[str]]`, `engine: AdblockEngine`

#### `WindowBounds`
`window_id: int`, `left: Optional[int]`, `top: Optional[int]`, `width: Optional[int]`, `height: Optional[int]`, `state: WindowState`

#### `ViewportSize`
`width: int`, `height: int`, `scale: float`, `mobile: bool`

#### `ElementRect` & `ElementDict`
- `ElementRect`: `x: float`, `y: float`, `width: float`, `height: float`
- `ElementDict`: `tag: str`, `text: str`, `value: Optional[str]`, `id: Optional[str]`, `class: Optional[str]`, `rect: ElementRect`

#### `Cookie`
`name: str`, `value: str`, `domain: str`, `path: str`, `url: str`, `expires: float`, `size: int`, `httpOnly: bool`, `secure: bool`, `session: bool`, `sameSite: Literal["Strict", "Lax", "None"]`

#### `FetchResponse` & `NetworkResponse`
- `FetchResponse`: `url: str`, `status: int`, `status_text: str`, `ok: bool`, `headers: dict[str, str]`, `body: str`
- `NetworkResponse`: `url: Optional[str]`, `status: Optional[int]`, `headers: Optional[dict[str, Any]]`, `mime_type: Optional[str]`, `body: Optional[str]`, `base64_encoded: bool`

#### `FrameInfo` & `DownloadInfo`
- `FrameInfo`: `id: Optional[str]`, `parent_id: Optional[str]`, `name: Optional[str]`, `url: Optional[str]`
- `DownloadInfo`: `guid: str`, `url: str`, `filename: str`, `path: str`, `total_bytes: int`, `state: str`

#### `BrowserFingerprint`, `StorageState` & `LoadedStorageState`
- `BrowserFingerprint`: `impersonate: str`, `user_agent: str`, `sec_ch_ua: Optional[str]`, `sec_ch_ua_mobile: str`, `sec_ch_ua_platform: str`, `accept_language: str`, `headers: dict[str, str]`, `header_order: list[str]`, `proxy: Optional[str]`, `remote_ip: Optional[str]`, `local_address: Optional[str]`
- `StorageState`: `cookies: list[Cookie]`, `origins: list[Any]`, `user_agent: Optional[str]`, `headers: dict[str, str]`, `impersonate: Optional[str]`, `header_order: list[str]`, `proxy: Optional[str]`, `remote_ip: Optional[str]`, `local_address: Optional[str]`
- `LoadedStorageState`: `cookies: int`, `local_storage: int`

#### `CleanupReport`
`removed_dirs: list[str]`, `freed_bytes: int`, `killed_pids: list[int]`, `skipped_in_use: list[str]`, `skipped_recent: list[str]`, `errors: list[str]`, `dry_run: bool`

#### `PoolStats`
`submitted: int`, `completed: int`, `failed: int`, `retried: int`, `restarts: int`, `active: int`, `browsers: int`
