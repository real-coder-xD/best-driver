"""Type stubs for best-driver — Rust/Tokio undetected Chromium CDP driver.

Smart Locator syntax accepted across `Tab` and `Element` queries:
- CSS selector: `#login-btn`, `.card > a` (automatically pierces open `#shadow-root`)
- XPath: `//button[@type='submit']`, `(//li)[1]`, `.//span`
- Visible text: `text:Sign in`, `t:Submit`
- Attribute shorthand: `@name=username`, `@placeholder=Search`, `@disabled`
"""

import os
from typing import TYPE_CHECKING, Any, AsyncIterator, Awaitable, Callable, Generic, Iterable, Literal, Optional, Sequence, TypedDict, TypeVar, Union, overload

if TYPE_CHECKING:
    from http_tls import AsyncSession as HttpTlsAsyncSession  # type: ignore[import-not-found]
    from http_tls import Session as HttpTlsSession  # type: ignore[import-not-found]
else:
    HttpTlsAsyncSession = Any
    HttpTlsSession = Any

PathLike = Union[str, os.PathLike[str]]
WaitUntil = Literal["load", "domcontentloaded", "networkidle", "none", "commit"]
MouseButton = Literal["left", "right", "middle"]
ImageFormat = Literal["png", "jpeg", "jpg", "webp"]
RouteStage = Literal["request", "response"]
LocatorState = Literal["attached", "visible", "hidden", "detached"]
WindowState = Literal["normal", "minimized", "maximized", "fullscreen"]
StealthMode = Literal["standard", "minimal", "aggressive", "off"]
PoolMode = Literal["context", "browser"]
OverlayMode = Literal["cdp", "shadow"]
ClearOverlayMode = Literal["all", "cdp", "shadow"]
HudPosition = Literal["top-right", "top-left", "bottom-right", "bottom-left"]
ToastLevel = Literal["info", "success", "warn", "error"]
ToastTheme = Literal["dark", "light", "glass", "minimal", "neon"]
NewWindowMode = Literal["inherit", "block", "native"]

_T = TypeVar("_T")
_R = TypeVar("_R")
AriaRole = Literal[
    "button",
    "link",
    "textbox",
    "checkbox",
    "radio",
    "combobox",
    "listbox",
    "option",
    "heading",
    "listitem",
    "list",
    "navigation",
    "main",
    "form",
    "dialog",
    "table",
    "row",
    "cell",
    "columnheader",
    "img",
    "tab",
    "menuitem",
    "searchbox",
    "spinbutton",
    "slider",
    "progressbar",
]
PermissionName = Literal[
    "geolocation",
    "notifications",
    "clipboard-read",
    "clipboard-write",
    "camera",
    "microphone",
    "midi",
    "midi-sysex",
    "background-sync",
]


class AdblockStats(TypedDict):
    """Per-tab or engine-wide adblock counters returned by `adblock_stats()`."""

    checked: int
    blocked: int
    redirected: int
    rewritten: int
    cosmetic_injected: int


class AdblockCheckResult(TypedDict, total=False):
    """Result returned by `AdblockEngine.check()`."""

    action: Literal["allow", "block", "redirect", "rewrite"]
    blocked: bool
    mime: str
    body_b64: str
    url: str


class AdblockCosmeticPlan(TypedDict):
    """Cosmetic CSS rules and scriptlet payload returned by `AdblockEngine.cosmetic_for_url()`."""

    css: str
    scriptlet_js: str
    generichide: bool
    exceptions: list[str]


class AdblockConfigDict(TypedDict, total=False):
    """Dictionary configuration accepted by `start(adblock=...)` and `new_context(adblock=...)`."""

    enabled: bool
    cosmetic: bool
    surrogates: bool
    intercept_xhr: bool
    include_defaults: bool
    rules: Union[str, Sequence[str]]
    lists: Union[PathLike, Sequence[PathLike]]
    allow_domains: Union[str, Sequence[str]]
    engine: AdblockEngine


AdblockOption = Union[bool, AdblockEngine, AdblockConfigDict, PathLike, Sequence[str]]


class AdblockEngine:
    """Compiled native Rust adblock engine powered by Brave's `adblock-rust` crate.

    Supports EasyList / EasyPrivacy / uBlock Origin network filters (`$third-party`, `@@` exceptions,
    `$redirect` surrogates, `$removeparam`), cosmetic CSS hiding (`##`, `#@#`, `:style()`),
    uBlock scriptlets (`##+js(...)`), and fast binary `.dat` snapshot serialization.
    """

    def __init__(
        self,
        rules: Optional[Union[str, Sequence[str]]] = None,
        *,
        lists: Optional[Union[PathLike, Sequence[PathLike]]] = None,
        include_defaults: bool = True,
    ) -> None: ...
    @staticmethod
    def default() -> AdblockEngine:
        """Return the cached built-in default adblock engine."""
        ...
    @staticmethod
    def from_snapshot(source: Union[bytes, PathLike]) -> AdblockEngine:
        """Deserialize a pre-compiled binary `.dat` snapshot from bytes or a file path."""
        ...
    def to_snapshot(self) -> bytes:
        """Serialize the compiled filter engine into a compact binary `.dat` buffer."""
        ...
    def save_snapshot(self, path: PathLike) -> int:
        """Save the compiled binary `.dat` snapshot to `path` and return the number of bytes written."""
        ...
    @property
    def rule_count(self) -> int: ...
    def stats(self) -> AdblockStats: ...
    def reset_stats(self) -> None: ...
    def check(
        self,
        url: str,
        source_url: str = "",
        resource_type: str = "Other",
        method: str = "GET",
        surrogates: bool = True,
    ) -> AdblockCheckResult:
        """Evaluate a network request URL against the compiled filter engine."""
        ...
    def cosmetic_for_url(self, url: str) -> AdblockCosmeticPlan:
        """Return cosmetic CSS rules and scriptlet JS matching `url`."""
        ...


class WindowBounds(TypedDict):
    """OS browser window geometry and state returned by `Tab.get_window_bounds()`."""

    window_id: int
    left: Optional[int]
    top: Optional[int]
    width: Optional[int]
    height: Optional[int]
    state: WindowState


class LoadedStorageState(TypedDict):
    """Summary counts returned by `Tab.load_storage_state()`."""

    cookies: int
    local_storage: int


class ViewportSize(TypedDict, total=False):
    """Viewport configuration passed to `browser.new_context(viewport=...)`."""

    width: int
    height: int
    scale: float
    mobile: bool


class FetchResponse(TypedDict):
    """Response dictionary returned by `Tab.fetch()` (executed inside Chromium's native TLS stack)."""

    url: str
    status: int
    status_text: str
    ok: bool
    headers: dict[str, str]
    body: str
SpecialKey = Literal[
    "Enter",
    "Return",
    "Tab",
    "Escape",
    "Esc",
    "Backspace",
    "Delete",
    "Del",
    "Insert",
    "Ins",
    "Space",
    "ArrowUp",
    "Up",
    "ArrowDown",
    "Down",
    "ArrowLeft",
    "Left",
    "ArrowRight",
    "Right",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
    "Control+a",
    "Control+c",
    "Control+v",
    "Control+x",
    "Control+z",
    "Control+y",
    "Control+Shift+z",
    "Shift+Enter",
]


class ElementRect(TypedDict):
    """Viewport bounding box returned by `Element.rect`."""

    x: float
    y: float
    width: float
    height: float


ElementDict = TypedDict(
    "ElementDict",
    {
        "tag": str,
        "text": str,
        "value": Optional[str],
        "id": Optional[str],
        "class": Optional[str],
        "rect": ElementRect,
    },
)


class Cookie(TypedDict, total=False):
    """CDP cookie dictionary returned by `Tab.cookies()` / `Tab.get_cookies()`."""

    name: str
    value: str
    domain: str
    path: str
    url: str
    expires: float
    size: int
    httpOnly: bool
    secure: bool
    session: bool
    sameSite: Literal["Strict", "Lax", "None"]


class NetworkResponse(TypedDict):
    """Captured HTTP response returned by `Tab.wait_for_response`."""

    url: Optional[str]
    status: Optional[int]
    headers: Optional[dict[str, Any]]
    mime_type: Optional[str]
    body: Optional[str]
    base64_encoded: bool


class FrameInfo(TypedDict):
    """Metadata for a single frame returned by `Tab.frames`."""

    id: Optional[str]
    parent_id: Optional[str]
    name: Optional[str]
    url: Optional[str]


class DownloadInfo(TypedDict):
    """Completed file download metadata returned by `Tab.wait_for_download`."""

    guid: str
    url: str
    filename: str
    path: str
    total_bytes: int
    state: str


class BrowserFingerprint(TypedDict):
    """Live Chromium HTTP/TLS identity captured by `Tab.fingerprint`."""

    impersonate: str
    user_agent: str
    sec_ch_ua: Optional[str]
    sec_ch_ua_mobile: str
    sec_ch_ua_platform: str
    accept_language: str
    headers: dict[str, str]
    header_order: list[str]
    proxy: Optional[str]
    remote_ip: Optional[str]
    local_address: Optional[str]


class StorageState(TypedDict):
    """Playwright / `http_tls`-compatible state exported by `Tab.storage_state`."""

    cookies: list[Cookie]
    origins: list[Any]
    user_agent: Optional[str]
    headers: dict[str, str]
    impersonate: Optional[str]
    header_order: list[str]
    proxy: Optional[str]
    remote_ip: Optional[str]
    local_address: Optional[str]


class Element:
    """Native CDP element handle backed by `backendNodeId` (zero DOM mutation, Shadow DOM safe)."""

    def __getitem__(self, key: str) -> Any:
        """Dict-style metadata lookup (`tag`, `text`, `value`, `id`, `class`, `rect`)."""
        ...

    def get(self, key: str, default: Any = None) -> Any:
        """Safe dict-style metadata lookup returning `default` if absent."""
        ...

    @property
    def backend_node_id(self) -> int:
        """Chromium's internal `backendNodeId` for this DOM node."""
        ...

    @property
    def tag(self) -> str:
        """Lowercase HTML tag name (e.g. `'button'`, `'input'`)."""
        ...

    @property
    def text(self) -> str:
        """Trimmed text captured when the element was resolved."""
        ...

    @property
    def value(self) -> Optional[str]:
        """Current form control `.value`, if applicable."""
        ...

    @property
    def id(self) -> Optional[str]:
        """Element `id` attribute, or `None`."""
        ...

    @property
    def class_name(self) -> Optional[str]:
        """Element CSS class string, or `None`."""
        ...

    @property
    def rect(self) -> ElementRect:
        """Viewport bounding box (`x`, `y`, `width`, `height`)."""
        ...

    def to_dict(self) -> ElementDict:
        """Return captured metadata as a plain Python dictionary."""
        ...

    async def click(
        self,
        button: MouseButton = "left",
        click_count: int = 1,
        force: bool = False,
    ) -> None:
        """Check actionability (visible, enabled, stable, unobscured unless `force=True`), move along a Cubic Bézier trajectory, and click."""
        ...

    async def hover(self) -> None:
        """Move cursor over this element using biological Bézier physics."""
        ...

    async def human_type(self, text: str, clear: bool = False) -> None:
        """Type into this element with biological key cadence and punctuation pauses."""
        ...

    async def clear(self) -> None:
        """Focus, select all, and press Backspace so React/Vue input listeners fire."""
        ...

    async def fill(self, text: str) -> None:
        """Clear and insert text instantaneously via CDP `Input.insertText`."""
        ...

    async def attr(self, name: str) -> Optional[str]:
        """Read a live attribute value from this DOM node."""
        ...

    async def inner_html(self) -> Optional[str]:
        """Read live `innerHTML` of this element."""
        ...

    async def outer_html(self) -> str:
        """Read live `outerHTML` of this element (works inside Shadow DOM)."""
        ...

    async def scroll_into_view(self) -> None:
        """Center this element in the viewport."""
        ...

    async def is_visible(self) -> bool:
        """Return `True` if this element has visible computed style and non-zero layout box."""
        ...

    async def is_enabled(self) -> bool:
        """Return `True` if this element is not disabled."""
        ...

    async def is_checked(self) -> bool:
        """Return `True` if this checkbox/radio is checked."""
        ...

    async def check(self) -> None:
        """Ensure this checkbox/radio is checked."""
        ...

    async def uncheck(self) -> None:
        """Ensure this checkbox is unchecked."""
        ...

    async def select_option(self, value: str) -> None:
        """Select a `<select>` option by `value` or visible label."""
        ...

    async def screenshot(self, file_path: Optional[PathLike] = None) -> bytes:
        """Capture PNG screenshot clipped to this element; optionally save to `file_path`."""
        ...

    async def ele(self, query: str) -> Optional[Element]:
        """Find the first matching descendant (supports CSS, XPath, `text:`, `@attr`, and Shadow DOM)."""
        ...

    async def eles(self, query: str) -> list[Element]:
        """Find all matching descendants (supports CSS, XPath, `text:`, `@attr`, and Shadow DOM)."""
        ...


class Tab:
    """Controller for a browser tab or scoped `<iframe>` over a flattened CDP session."""

    @property
    def target_id(self) -> str:
        """Chromium DevTools target identifier."""
        ...

    @property
    def session_id(self) -> str:
        """Flattened CDP session identifier multiplexed over the browser WebSocket."""
        ...

    @property
    def frame_id(self) -> Optional[str]:
        """Frame ID if this controller is scoped to an in-process `<iframe>`, else `None`."""
        ...

    # Iframes & downloads
    async def iframe(self, selector: str, timeout_ms: int = 10000) -> Tab:
        """Locate an `<iframe>` via Smart Locator and return a scoped `Tab` controller (supports same-origin, nested, and OOPIF)."""
        ...

    async def frames(self) -> list[FrameInfo]:
        """Return all frames in the current page's frame tree."""
        ...

    async def set_download_dir(self, download_dir: PathLike) -> str:
        """Configure Chromium's download directory and return the resolved absolute path."""
        ...

    async def wait_for_download(
        self,
        download_dir: PathLike,
        timeout_ms: int = 30000,
    ) -> DownloadInfo:
        """Configure `download_dir` and await completion of the next file download."""
        ...

    # Navigation
    async def get(
        self,
        url: str,
        timeout_ms: Optional[int] = None,
        wait_until: WaitUntil = "load",
    ) -> None:
        """Navigate to `url` and wait for `"load"`, `"domcontentloaded"`, `"networkidle"`, or `"none"`."""
        ...

    async def wait_for_load(
        self,
        state: WaitUntil = "load",
        timeout_ms: int = 30000,
    ) -> None:
        """Wait until the page reaches the requested load state."""
        ...

    async def reload(self, ignore_cache: bool = False, timeout_ms: int = 30000) -> None:
        """Reload the current page."""
        ...

    async def back(self, timeout_ms: int = 30000) -> bool:
        """Navigate back in session history; returns `False` if already at start."""
        ...

    async def forward(self, timeout_ms: int = 30000) -> bool:
        """Navigate forward in session history; returns `False` if already at end."""
        ...

    async def bring_to_front(self) -> None:
        """Activate and focus this tab."""
        ...

    async def close(self) -> None:
        """Close this tab via `Target.closeTarget`."""
        ...

    async def is_alive(self) -> bool:
        """Return `True` if this tab's target exists and its renderer process has not crashed."""
        ...

    # Reading & evaluation
    async def evaluate(
        self,
        expression: str,
        isolated: bool = False,
        world_name: Optional[str] = None,
    ) -> Any:
        """Evaluate a JS expression (awaits Promises) and return its JSON-deserialized value.

        When `isolated=True` (or `world_name` is set), executes inside a stealth CDP isolated world
        (`Page.createIsolatedWorld`) sharing the live DOM while completely isolated from page-level
        monkey-patch traps (e.g. `mainWorldExecution`). Pass a shared `world_name` (e.g. `"__bd_iso"`)
        to share isolated-world state with `add_init_script(..., isolated=True, world_name=...)`.
        """
        ...

    async def content(self) -> str:
        """Return full `document.documentElement.outerHTML`."""
        ...

    async def title(self) -> str:
        """Return `document.title`."""
        ...

    async def url(self) -> str:
        """Return `window.location.href`."""
        ...

    async def current_url(self) -> str:
        """Alias for `url()` returning `window.location.href`."""
        ...

    async def exists(self, selector: str) -> bool:
        """Return `True` if any element matches the Smart Locator `selector`."""
        ...

    async def count(self, selector: str) -> int:
        """Count all elements matching the Smart Locator (including inside Shadow DOM)."""
        ...

    async def text(self, selector: str) -> Optional[str]:
        """Return trimmed text of the first element matching `selector`, or `None`."""
        ...

    async def text_all(self, selector: str) -> list[str]:
        """Return trimmed text strings for all elements matching `selector`."""
        ...

    async def attr(self, selector: str, name: str) -> Optional[str]:
        """Read attribute `name` from the first matched element."""
        ...

    async def attr_all(self, selector: str, name: str) -> list[Optional[str]]:
        """Read attribute `name` from all matched elements."""
        ...

    async def value(self, selector: str) -> Optional[str]:
        """Read `.value` of a matched form input/textarea/select."""
        ...

    async def html(self, selector: str) -> Optional[str]:
        """Return `innerHTML` of the first matched element."""
        ...

    # Waiting
    async def wait_for(
        self,
        selector: str,
        timeout_ms: int = 10000,
        visible: bool = False,
    ) -> None:
        """Wait for an element matching `selector` to appear (raises `TimeoutError` on expiry)."""
        ...

    async def wait_for_selector(
        self,
        selector: str,
        timeout_ms: int = 10000,
        visible: bool = False,
    ) -> None:
        """Alias for `wait_for()`."""
        ...

    async def wait_for_hidden(self, selector: str, timeout_ms: int = 10000) -> None:
        """Wait until `selector` is detached or hidden."""
        ...

    async def wait_for_text(self, text: str, timeout_ms: int = 10000) -> None:
        """Wait until `text` appears anywhere in `document.body.innerText`."""
        ...

    async def wait_for_url(self, contains: str, timeout_ms: int = 10000) -> str:
        """Wait until `location.href` contains `contains` and return the matching URL."""
        ...

    async def wait_for_function(
        self,
        expression: str,
        timeout_ms: int = 10000,
        poll_ms: int = 100,
    ) -> Any:
        """Poll `expression` until truthy and return its value."""
        ...

    # Mouse & Smart Element API
    async def click(
        self,
        selector: str,
        button: MouseButton = "left",
        click_count: int = 1,
        timeout_ms: int = 10000,
        force: bool = False,
    ) -> None:
        """Wait until `selector` is visible, enabled, layout-stable, and unobscured (unless `force=True`), then move along a Cubic Bézier arc and click."""
        ...

    async def double_click(
        self,
        selector: str,
        timeout_ms: int = 10000,
        force: bool = False,
    ) -> None:
        """Double-click the matched element with full actionability checks."""
        ...

    async def right_click(
        self,
        selector: str,
        timeout_ms: int = 10000,
        force: bool = False,
    ) -> None:
        """Right-click the matched element with full actionability checks."""
        ...

    async def click_text(
        self,
        text: str,
        exact: bool = False,
        timeout_ms: int = 10000,
    ) -> None:
        """Find the deepest visible element (including Shadow DOM) containing `text` and click it."""
        ...

    async def mouse_click(
        self,
        x: float,
        y: float,
        button: MouseButton = "left",
        click_count: int = 1,
    ) -> None:
        """Move to viewport coordinates `(x, y)` and click."""
        ...

    async def mouse_move(self, x: float, y: float) -> None:
        """Move cursor to `(x, y)` along a biological Cubic Bézier trajectory."""
        ...

    async def hover(self, selector: str, timeout_ms: int = 10000) -> None:
        """Hover over the matched element."""
        ...

    async def drag(
        self,
        from_selector: str,
        to_selector: str,
        timeout_ms: int = 10000,
    ) -> None:
        """Drag from `from_selector` to `to_selector`."""
        ...

    async def swipe(self, x1: float, y1: float, x2: float, y2: float) -> None:
        """Perform an S-curve swipe gesture from `(x1, y1)` to `(x2, y2)` (for slider captchas)."""
        ...

    async def tap(self, x: float, y: float) -> None:
        """Dispatch a real mobile touch tap (`touchStart` -> `touchEnd`) at viewport coordinates `(x, y)`."""
        ...

    async def touch_swipe(self, x1: float, y1: float, x2: float, y2: float) -> None:
        """Dispatch a real mobile touch swipe (`touchStart` -> S-curve `touchMove` -> `touchEnd`)."""
        ...

    async def human_type(
        self,
        selector: str,
        text: str,
        clear: bool = False,
        timeout_ms: int = 10000,
    ) -> None:
        """Type `text` into `selector` with biological keystroke cadence and pauses."""
        ...

    async def ele(self, query: str, timeout_ms: int = 10000) -> Optional[Element]:
        """Locate one element using Smart Locators and return a native `Element` handle (or `None`)."""
        ...

    async def eles(self, query: str, timeout_ms: int = 10000) -> list[Element]:
        """Locate all elements matching `query` across DOM and Shadow Roots."""
        ...

    # Keyboard
    async def focus(self, selector: str, timeout_ms: int = 10000) -> None:
        """Focus the matched element."""
        ...

    async def clear(self, selector: str, timeout_ms: int = 10000) -> None:
        """Clear an input/editable element through the native selection + Backspace pipeline."""
        ...

    async def send_keys(
        self,
        selector: str,
        text: str,
        clear: bool = False,
        delay_ms: int = 60,
        timeout_ms: int = 10000,
    ) -> None:
        """Focus `selector` and type `text` with per-key delay jitter."""
        ...

    async def type_text(self, text: str, delay_ms: int = 60) -> None:
        """Type into whichever element currently has focus."""
        ...

    async def fill(self, selector: str, text: str, timeout_ms: int = 10000) -> None:
        """Clear `selector` and insert `text` immediately via `Input.insertText`."""
        ...

    async def press_key(self, key: Union[SpecialKey, str]) -> None:
        """Dispatch a single key or modifier chord (`"Enter"`, `"Escape"`, `"F5"`, `"Control+a"`, `"Ctrl+Shift+Z"`, `"Shift+Enter"`)."""
        ...

    # Forms
    async def select_option(
        self,
        selector: str,
        value: str,
        timeout_ms: int = 10000,
    ) -> None:
        """Select a `<select>` option by `value` or visible label."""
        ...

    async def check(self, selector: str, timeout_ms: int = 10000) -> None:
        """Ensure a checkbox/radio is checked (falls back to clicking its `<label>` if hidden)."""
        ...

    async def uncheck(self, selector: str, timeout_ms: int = 10000) -> None:
        """Ensure a checkbox is unchecked."""
        ...

    async def upload_file(
        self,
        selector: str,
        files: Union[PathLike, Sequence[PathLike]],
        timeout_ms: int = 10000,
    ) -> None:
        """Attach one or more local files to an `<input type="file">` without OS dialogs."""
        ...

    # Scrolling
    async def scroll_down(self, pixels: float = 600.0) -> None:
        """Wheel-scroll down by `pixels`."""
        ...

    async def scroll_up(self, pixels: float = 600.0) -> None:
        """Wheel-scroll up by `pixels`."""
        ...

    async def scroll_to_bottom(
        self,
        step: float = 800.0,
        pause_ms: int = 600,
        max_rounds: int = 50,
    ) -> None:
        """Wheel-scroll until page height stabilizes or `max_rounds` is reached."""
        ...

    async def scroll_to_top(self) -> None:
        """Scroll immediately to the top of the document."""
        ...

    async def scroll_into_view(self, selector: str, timeout_ms: int = 10000) -> None:
        """Scroll the matched element into the center of the viewport."""
        ...

    # Emulation
    async def set_viewport(
        self,
        width: int,
        height: int,
        scale: float = 1.0,
        mobile: bool = False,
    ) -> None:
        """Override viewport dimensions and device scale factor."""
        ...

    async def clear_viewport(self) -> None:
        """Reset viewport overrides to window defaults."""
        ...

    async def set_user_agent(
        self,
        user_agent: str,
        accept_language: Optional[str] = None,
        platform: Optional[str] = None,
        user_agent_metadata: Optional[dict[str, Any]] = None,
    ) -> None:
        """Override `User-Agent`, `Accept-Language`, `navigator.platform`, and optional Client Hints `userAgentMetadata`."""
        ...

    async def set_touch_emulation(
        self,
        enabled: bool = True,
        *,
        max_touch_points: int = 5,
        emit_touch_for_mouse: bool = True,
        configuration: Literal["mobile", "desktop"] = "mobile",
    ) -> None:
        """Enable or disable CDP touch emulation (`navigator.maxTouchPoints` and mouse-to-touch)."""
        ...

    async def emulate_android(
        self,
        *,
        width: int = 412,
        height: int = 915,
        scale: float = 2.625,
        model: str = "Pixel 8",
        android_version: str = "14",
        max_touch_points: int = 5,
        accept_language: Optional[str] = None,
        emit_touch_for_mouse: bool = True,
    ) -> None:
        """Emulate a version-matched Android Chrome device (screen/viewport, DPR, touch, UA + Client Hints)."""
        ...

    async def clear_android_emulation(self) -> None:
        """Reversibly clear mobile emulation (touch, device metrics, and UA/Client Hints)."""
        ...

    async def emulate_ios(
        self,
        *,
        width: int = 393,
        height: int = 852,
        scale: float = 3.0,
        ios_version: str = "18.3",
        max_touch_points: int = 5,
        accept_language: Optional[str] = None,
        emit_touch_for_mouse: bool = True,
    ) -> None:
        """Emulate an iPhone iOS Safari mobile device (screen/viewport, DPR, touch, iOS UA & platform)."""
        ...

    async def clear_mobile_emulation(self) -> None:
        """Reversibly clear Android or iOS mobile emulation (touch, device metrics, and UA/Client Hints)."""
        ...

    async def set_timezone(self, timezone_id: str) -> None:
        """Spoof IANA timezone (e.g. `"Asia/Ho_Chi_Minh"`, `"America/New_York"`)."""
        ...

    async def set_locale(self, locale: str) -> None:
        """Override browser locale (e.g. `"en-US"`, `"vi-VN"`)."""
        ...

    async def set_geolocation(
        self,
        latitude: float,
        longitude: float,
        accuracy: float = 50.0,
    ) -> None:
        """Grant geolocation permission and spoof coordinates."""
        ...

    async def grant_permissions(
        self,
        permissions: Sequence[Union[PermissionName, str]],
        origin: Optional[str] = None,
    ) -> None:
        """Grant browser permissions (`"notifications"`, `"clipboard-read"`, `"clipboard-write"`, `"geolocation"`, `"camera"`, `"microphone"`)."""
        ...

    async def get_window_bounds(self) -> WindowBounds:
        """Return OS browser window bounds and state (`window_id`, `left`, `top`, `width`, `height`, `state`)."""
        ...

    async def set_window_bounds(
        self,
        width: Optional[int] = None,
        height: Optional[int] = None,
        left: Optional[int] = None,
        top: Optional[int] = None,
        state: Optional[WindowState] = None,
    ) -> None:
        """Resize, reposition, or change the OS window state (`normal`, `minimized`, `maximized`, `fullscreen`)."""
        ...

    # Network
    async def set_extra_headers(self, headers: dict[str, str]) -> None:
        """Attach extra HTTP headers to every outgoing request in this tab."""
        ...

    async def block_urls(self, patterns: Sequence[str]) -> None:
        """Block matching URL wildcard patterns (e.g. `["*.png", "*analytics*"]`)."""
        ...

    @property
    def adblock_enabled(self) -> bool:
        """Whether the native Rust adblock engine is currently enabled on this tab."""
        ...

    def adblock_stats(self) -> AdblockStats:
        """Return per-tab adblock telemetry counters (`checked`, `blocked`, `redirected`, `rewritten`, `cosmetic_injected`)."""
        ...

    async def set_adblock(
        self,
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
    ) -> None:
        """Enable, reconfigure, or disable the native Rust adblock engine on this tab."""
        ...

    async def wait_for_response(
        self,
        url_pattern: str,
        timeout_ms: int = 30000,
    ) -> NetworkResponse:
        """Await an HTTP response whose URL contains `url_pattern` and return headers + decoded body."""
        ...

    async def set_cache_disabled(self, disabled: bool = True) -> None:
        """Disable or re-enable browser HTTP cache for this tab."""
        ...

    # Cookies & storage
    async def set_cookie(
        self,
        name: str,
        value: str,
        domain: Optional[str] = None,
        path: Optional[str] = None,
    ) -> None:
        """Set a single cookie quickly by `name` and `value`."""
        ...

    async def cookies(self, urls: Optional[Sequence[str]] = None) -> list[Cookie]:
        """Alias for `get_cookies()`."""
        ...

    async def get_cookies(self, urls: Optional[Sequence[str]] = None) -> list[Cookie]:
        """Retrieve browser cookies (optionally filtered by `urls`)."""
        ...

    async def set_cookies(self, cookies: Sequence[Union[Cookie, dict[str, Any]]]) -> None:
        """Inject a list of CDP cookie dictionaries."""
        ...

    async def delete_cookies(
        self,
        name: str,
        domain: Optional[str] = None,
        url: Optional[str] = None,
    ) -> None:
        """Delete cookies matching `name` (and optional `domain`/`url`)."""
        ...

    async def clear_cookies(self) -> None:
        """Clear all cookies in the browser profile."""
        ...

    async def save_cookies(self, path: PathLike) -> int:
        """Serialize all browser cookies to a JSON file and return cookie count."""
        ...

    async def load_cookies(self, path: PathLike) -> int:
        """Load and inject cookies from a JSON file and return cookie count."""
        ...

    @overload
    async def storage_get(self, key: None = None, session: bool = False) -> dict[str, str]:
        """Read all entries from `localStorage` (`session=False`) or `sessionStorage`."""
        ...

    @overload
    async def storage_get(self, key: str, session: bool = False) -> Optional[str]:
        """Read one key from `localStorage` (`session=False`) or `sessionStorage`."""
        ...

    @overload
    async def storage_get(
        self,
        key: Optional[str] = None,
        session: bool = False,
    ) -> Union[dict[str, str], Optional[str]]:
        """Read one key or all entries from `localStorage` (`session=False`) or `sessionStorage`."""
        ...

    async def storage_set(self, key: str, value: str, session: bool = False) -> None:
        """Write a key/value pair into `localStorage` or `sessionStorage`."""
        ...

    async def storage_clear(self, session: bool = False) -> None:
        """Clear `localStorage` or `sessionStorage`."""
        ...

    # Dialogs
    def auto_dialog(
        self,
        accept: Optional[bool] = True,
        prompt_text: Optional[str] = None,
    ) -> None:
        """Automatically handle `alert`/`confirm`/`prompt` dialogs; pass `None` to disable."""
        ...

    async def handle_dialog(
        self,
        accept: bool = True,
        prompt_text: Optional[str] = None,
    ) -> None:
        """Respond to a currently open JavaScript dialog."""
        ...

    # Capture & raw CDP
    async def screenshot(
        self,
        file_path: Optional[PathLike] = None,
        full_page: bool = False,
        format: ImageFormat = "png",
        quality: Optional[int] = None,
        selector: Optional[str] = None,
    ) -> bytes:
        """Capture PNG/JPEG/WEBP screenshot of viewport, full page, or target element."""
        ...

    async def pdf(
        self,
        file_path: Optional[PathLike] = None,
        landscape: bool = False,
    ) -> bytes:
        """Render the current page to PDF bytes (optionally saving to `file_path`)."""
        ...

    async def sleep(self, seconds: float) -> None:
        """Non-blocking Tokio sleep."""
        ...

    async def send(
        self,
        method: str,
        params: Optional[dict[str, Any]] = None,
    ) -> Any:
        """Send an arbitrary raw CDP command scoped to this tab's flattened `sessionId`."""
        ...

    @property
    def proxy(self) -> Optional[str]:
        """Proxy URL inherited from the parent `Browser` or `BrowserContext`, or `None`."""
        ...

    @property
    def context_id(self) -> Optional[str]:
        """Owning `BrowserContext` identifier, or `None` for the default context."""
        ...

    async def add_init_script(
        self,
        script: str,
        isolated: bool = False,
        world_name: Optional[str] = None,
    ) -> str:
        """Inject JavaScript via `Page.addScriptToEvaluateOnNewDocument` before any page script runs.

        When `isolated=True` (or `world_name` is set), executes inside a dedicated V8 isolated world
        (`worldName`, defaulting to `"__bd_iso"`) on every navigation — invisible to Main World globals/prototypes.
        """
        ...

    async def remove_init_script(self, identifier: str) -> None:
        """Remove a script previously registered via `add_init_script()`."""
        ...

    async def highlight(
        self,
        target: Union[str, tuple[float, float, float, float], Sequence[float], ElementRect],
        *,
        mode: OverlayMode = "cdp",
        color: Optional[str] = None,
        outline_color: Optional[str] = None,
        label: Optional[str] = None,
        duration_ms: int = 0,
    ) -> None:
        """Visually highlight an element (Smart Locator `str`, piercing Closed Shadow DOM) or viewport rect `(x, y, width, height)`.

        - `mode="cdp"` (Level 2): Chromium native CDP `Overlay.highlightNode`/`highlightRect` — **zero DOM nodes, zero JS**.
        - `mode="shadow"` (Level 1): 60fps Closed `#shadow-root` overlay inside an isolated V8 world using `adoptedStyleSheets`
          (strict-CSP `style-src 'none'` safe, zero inline `style` attributes, live scroll/resize tracking for DOM selectors,
          `pointer-events: none`, supports `label` and stacking multiple boxes).
        """
        ...

    async def draw_hud(
        self,
        content: str,
        *,
        html: bool = False,
        position: HudPosition = "top-right",
        theme: ToastTheme = "dark",
        accent: Optional[str] = None,
        style: Optional[Union[str, dict[str, str]]] = None,
    ) -> None:
        """Draw or update a floating HUD badge/panel inside an Isolated World + Closed `#shadow-root` using `adoptedStyleSheets`
        (strict-CSP `style-src 'none'` safe, zero inline `style` attributes, `pointer-events: none`, zero Main World touch).

        Built-in themes: `"dark"` (default), `"light"`, `"glass"`, `"minimal"`, `"neon"`.
        Pass `accent` (CSS color) and/or `style` (CSS string or `dict[str, str]`) to customize.
        """
        ...

    async def toast(
        self,
        message: str,
        *,
        level: ToastLevel = "info",
        duration_ms: int = 3000,
        position: HudPosition = "top-right",
        theme: ToastTheme = "dark",
        accent: Optional[str] = None,
        icon: Optional[str] = None,
        style: Optional[Union[str, dict[str, str]]] = None,
    ) -> None:
        """Show a stacked, auto-dismissing toast notification inside an Isolated World + Closed `#shadow-root` using `adoptedStyleSheets`
        (strict-CSP `style-src 'none'` safe, zero inline `style` attributes, `pointer-events: none`, zero Main World touch).

        Built-in themes: `"dark"` (default), `"light"`, `"glass"`, `"minimal"`, `"neon"`.
        Pass `accent` (CSS color), `icon` (string, or `""` to hide), and/or `style` (CSS string or `dict[str, str]`) to customize.
        """
        ...

    async def clear_overlay(self, mode: ClearOverlayMode = "all") -> None:
        """Clear visual highlights/HUD (`mode`: `"all"`, `"cdp"`, or `"shadow"`), disabling CDP `Overlay` and/or removing the Closed Shadow host."""
        ...

    async def fetch(
        self,
        url: str,
        method: str = "GET",
        headers: Optional[dict[str, str]] = None,
        body: Optional[str] = None,
        json: Any = None,
        credentials: str = "include",
    ) -> FetchResponse:
        """Execute a real in-browser `fetch()` over Chromium's native TLS stack and cookie jar."""
        ...

    async def fingerprint(self) -> BrowserFingerprint:
        """Capture the live Chromium HTTP/TLS identity (`impersonate`, UA, `Sec-CH-UA*`, `header_order`, `proxy`)."""
        ...

    async def storage_state(self, path: Optional[PathLike] = None) -> StorageState:
        """Export all CDP cookies (including `HttpOnly`), active origin `localStorage`, and live browser headers in `http_tls`/Playwright format."""
        ...

    async def load_storage_state(
        self,
        state_or_path: Union[PathLike, StorageState, dict[str, Any]],
    ) -> LoadedStorageState:
        """Restore cookies (context-scoped) and matching-origin `localStorage` from a `storage_state` dict, `str`, or `PathLike` JSON path."""
        ...

    @overload
    async def tls_session(self, async_mode: Literal[True] = True, **kwargs: Any) -> HttpTlsAsyncSession:
        """Create an `http_tls.AsyncSession` synced with this tab's TLS preset, headers, proxy, and cookies."""
        ...

    @overload
    async def tls_session(self, async_mode: Literal[False], **kwargs: Any) -> HttpTlsSession:
        """Create a synchronous `http_tls.Session` synced with this tab's TLS preset, headers, proxy, and cookies."""
        ...

    @overload
    async def tls_session(self, async_mode: bool = True, **kwargs: Any) -> Union[HttpTlsAsyncSession, HttpTlsSession]:
        """Create an `http_tls.AsyncSession` (or `Session`) synced with this tab's TLS preset, headers, proxy, and cookies."""
        ...

    async def sync_from_tls(
        self,
        session: Union[HttpTlsAsyncSession, HttpTlsSession, Any],
        default_url: Optional[str] = None,
    ) -> int:
        """Push updated cookies from an `http_tls` session back into this Chromium tab; returns count synced."""
        ...

    async def route(
        self,
        url_pattern: str,
        handler: RouteHandler,
        stage: RouteStage = "request",
    ) -> None:
        """Intercept requests or responses (`stage='request'|'response'`) matching `url_pattern` via CDP Fetch."""
        ...

    async def unroute(self, url_pattern: Optional[str] = None) -> None:
        """Remove registered route(s) for `url_pattern` (or all routes when `None`)."""
        ...

    async def record_har(self, include_bodies: bool = True) -> HarRecorder:
        """Start recording HAR 1.2 network transactions on this tab."""
        ...

    async def export_har(self, path: Optional[PathLike] = None) -> dict[str, Any]:
        """Return recorded HAR 1.2 data (optionally writing pretty JSON to `path`)."""
        ...

    async def stop_har(self) -> dict[str, Any]:
        """Stop HAR 1.2 recording on this tab and return the captured HAR dictionary."""
        ...

    def listen_responses(self, url_pattern: Optional[str] = None) -> ResponseStream:
        """Open a live async stream of incoming HTTP responses matching `url_pattern`."""
        ...

    def listen_requests(self, url_pattern: Optional[str] = None) -> RequestStream:
        """Open a live async stream of outgoing HTTP requests matching `url_pattern`."""
        ...

    def expect_popup(self, timeout_ms: int = 30000) -> PopupExpectation:
        """Await the next popup `Tab` opened by this tab (`window.open` / `target=_blank`).

        Supports both Playwright-style `async with tab.expect_popup() as p: ...; tab2 = await p.value`
        and direct `tab2 = await tab.expect_popup()`.
        """
        ...

    def listen_popups(self) -> PopupStream:
        """Open a live async stream of popup `Tab`s opened by this tab (stealth-safe, no `Runtime.enable`)."""
        ...

    def listen_console(self, types: Optional[Union[str, Sequence[str]]] = None) -> ConsoleStream:
        """Open an opt-in async stream of JS `console.*` messages (`Runtime.enable` while active, `Runtime.disable` on exit)."""
        ...

    def listen_page_errors(self) -> PageErrorStream:
        """Open an opt-in async stream of uncaught JS exceptions & unhandled rejections (`Runtime.disable` on exit)."""
        ...

    def listen_crashes(self) -> CrashStream:
        """Open a stealth-safe async stream of renderer crash events (`Inspector.targetCrashed`)."""
        ...

    def locator(self, query: str, strict: bool = False) -> Locator:
        """Create a lazy, auto-retrying Smart Locator chain resilient to SPA DOM re-renders."""
        ...

    def frame_locator(self, selector: str) -> FrameLocator:
        """Create a lazy, auto-retrying `FrameLocator` that re-resolves `<iframe>` handles across reloads."""
        ...

    def get_by_role(
        self,
        role: Union[AriaRole, str],
        *,
        name: Optional[str] = None,
        exact: bool = False,
        strict: bool = False,
    ) -> Locator:
        """Create a Playwright-style ARIA role locator (explicit `role=` and implicit HTML semantics)."""
        ...

    def get_by_text(
        self,
        text: str,
        *,
        exact: bool = False,
        strict: bool = False,
    ) -> Locator:
        """Create a visible-text locator (substring by default, or exact match with `exact=True`)."""
        ...

    def get_by_label(
        self,
        label: str,
        *,
        exact: bool = False,
        strict: bool = False,
    ) -> Locator:
        """Create a form-control locator matched by associated `<label>` or `aria-label`."""
        ...

    def get_by_placeholder(
        self,
        placeholder: str,
        *,
        exact: bool = False,
        strict: bool = False,
    ) -> Locator:
        """Create an input/textarea locator matched by `placeholder` (pierces open & closed Shadow DOM)."""
        ...

    def get_by_test_id(
        self,
        test_id: str,
        *,
        attribute: str = "data-testid",
        strict: bool = False,
    ) -> Locator:
        """Create a locator matched by `data-testid` (or custom attribute; pierces open & closed Shadow DOM)."""
        ...

    async def start_tracing(
        self,
        *,
        screenshots: bool = True,
        network: bool = True,
        console: bool = False,
        page_errors: bool = False,
        screenshot_interval_ms: int = 1000,
    ) -> TraceRecorder:
        """Start recording a live timeline trace (network waterfall, screenshots, optional console/errors)."""
        ...

    async def trace_snapshot(self, label: str = "snapshot") -> Optional[dict[str, Any]]:
        """Capture an immediate labeled screenshot + URL snapshot into the active trace."""
        ...

    async def stop_tracing(self, path: Optional[PathLike] = None) -> dict[str, Any]:
        """Stop tracing and optionally export a standalone interactive HTML Trace Viewer (`.html`) or `.json`."""
        ...


class EventStream:
    """Low-level Tokio-backed filtered CDP event stream."""

    async def next(self, timeout_ms: Optional[int] = None) -> Optional[dict[str, Any]]:
        """Await the next matching raw CDP event (`{"method", "params"}`), or `None` on timeout/close."""
        ...

    def close(self) -> None:
        """Close this stream immediately so pending `next()` waiters return `None`."""
        ...


class Route:
    """Intercepted CDP Fetch request or response passed to a `tab.route()` handler."""

    request_id: str
    url: str
    method: str
    headers: dict[str, str]
    post_data: Optional[str]
    resource_type: str
    response_status: Optional[int]
    response_headers: dict[str, str]
    stage: RouteStage
    handled: bool

    async def response_body(self) -> bytes:
        """Read the real server response body bytes (`stage == 'response'`)."""
        ...

    async def response_text(self, encoding: str = "utf-8") -> str:
        """Decode the intercepted server response body as text."""
        ...

    async def response_json(self) -> Any:
        """Parse the intercepted server response body as JSON."""
        ...

    async def fetch(
        self,
        *,
        url: Optional[str] = None,
        method: Optional[str] = None,
        headers: Optional[dict[str, str]] = None,
        body: Optional[str] = None,
    ) -> FetchResponse:
        """Perform the real upstream HTTP request via `http_tls` (if installed) or `tab.fetch()`."""
        ...

    async def continue_(
        self,
        *,
        url: Optional[str] = None,
        method: Optional[str] = None,
        headers: Optional[dict[str, str]] = None,
        post_data: Optional[Union[str, bytes]] = None,
    ) -> None:
        """Continue the intercepted request (or response) with optional overrides."""
        ...

    async def continue_response(
        self,
        *,
        status: Optional[int] = None,
        headers: Optional[dict[str, str]] = None,
    ) -> None:
        """Continue an intercepted response (`stage == 'response'`) with optional status/header edits."""
        ...

    async def fulfill(
        self,
        *,
        status: int = 200,
        body: Union[str, bytes] = "",
        headers: Optional[dict[str, str]] = None,
        content_type: Optional[str] = None,
        json: Any = None,
    ) -> None:
        """Fulfill the intercepted request or replace the intercepted server response."""
        ...

    async def abort(self, error_reason: str = "Failed") -> None:
        """Abort the intercepted request with a Chromium network error reason."""
        ...


class HarRecorder:
    """Background HAR 1.2 network recorder attached to a `Tab`."""

    entries: list[dict[str, Any]]

    def start(self) -> None:
        """Start the background HAR capture task if not already running."""
        ...

    async def stop(self) -> None:
        """Stop background HAR capture and close the underlying CDP event stream."""
        ...

    def to_har(self) -> dict[str, Any]:
        """Return a snapshot dictionary conforming to HAR 1.2 (`{"log": ...}`)."""
        ...


RouteHandler = Callable[[Route], Union[None, Awaitable[None]]]


class StreamedRequest:
    """Outgoing HTTP request yielded by `tab.listen_requests()`."""

    request_id: str
    url: str
    method: str
    headers: dict[str, str]
    post_data: Optional[str]
    resource_type: str
    timestamp: float


class StreamedResponse:
    """Incoming HTTP response yielded by `tab.listen_responses()` with lazy body decoding."""

    request_id: str
    url: str
    status: int
    status_text: str
    headers: dict[str, str]
    mime_type: str
    remote_ip: str
    protocol: str
    from_cache: bool

    async def body(self) -> bytes:
        """Fetch raw response body bytes via `Network.getResponseBody`."""
        ...

    async def text(self, encoding: str = "utf-8") -> str:
        """Decode response body as text."""
        ...

    async def json(self) -> Any:
        """Parse response body as JSON."""
        ...


class RequestStream(AsyncIterator[StreamedRequest]):
    """Async stream of outgoing HTTP requests (`async with` + `async for`)."""

    async def next(self, timeout_ms: Optional[int] = None) -> Optional[StreamedRequest]:
        """Await the next matching outgoing HTTP request, or `None` on timeout/close."""
        ...

    def close(self) -> None:
        """Close this request stream."""
        ...

    def __aiter__(self) -> RequestStream: ...
    async def __anext__(self) -> StreamedRequest: ...
    async def __aenter__(self) -> RequestStream: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...


class ResponseStream(AsyncIterator[StreamedResponse]):
    """Async stream of incoming HTTP responses (`async with` + `async for`)."""

    async def next(self, timeout_ms: Optional[int] = None) -> Optional[StreamedResponse]:
        """Await the next matching HTTP response, or `None` on timeout/close."""
        ...

    def close(self) -> None:
        """Close this response stream."""
        ...

    def __aiter__(self) -> ResponseStream: ...
    async def __anext__(self) -> StreamedResponse: ...
    async def __aenter__(self) -> ResponseStream: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...


class ConsoleMessage:
    """JavaScript `console.*` event yielded by `tab.listen_console()`."""

    type: str
    args: list[dict[str, Any]]
    text: str
    timestamp: float
    url: str
    line: int
    column: int


class PageError:
    """Uncaught JavaScript exception or unhandled Promise rejection yielded by `tab.listen_page_errors()`."""

    name: str
    message: str
    stack: str
    url: str
    line: int
    column: int
    timestamp: float


class CrashEvent:
    """Renderer crash event (`Inspector.targetCrashed`) yielded by `tab.listen_crashes()`."""

    target_id: str
    session_id: str
    timestamp: float


class ConsoleStream(AsyncIterator[ConsoleMessage]):
    """Opt-in async stream of JS console messages (`Runtime.enable` while active, `Runtime.disable` on exit)."""

    async def next(self, timeout_ms: Optional[int] = None) -> Optional[ConsoleMessage]:
        """Await the next matching `console.*` message, or `None` on timeout/close."""
        ...

    def close(self) -> None:
        """Close the local event stream synchronously (prefer `await aclose()` or `async with` to disable `Runtime`)."""
        ...

    async def aclose(self) -> None:
        """Close the stream and release the tab's refcounted `Runtime.enable` state."""
        ...

    def __aiter__(self) -> ConsoleStream: ...
    async def __anext__(self) -> ConsoleMessage: ...
    async def __aenter__(self) -> ConsoleStream: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...


class PageErrorStream(AsyncIterator[PageError]):
    """Opt-in async stream of uncaught JS page errors (`Runtime.enable` while active, `Runtime.disable` on exit)."""

    async def next(self, timeout_ms: Optional[int] = None) -> Optional[PageError]:
        """Await the next uncaught JavaScript exception or unhandled rejection, or `None` on timeout/close."""
        ...

    def close(self) -> None:
        """Close the local event stream synchronously (prefer `await aclose()` or `async with` to disable `Runtime`)."""
        ...

    async def aclose(self) -> None:
        """Close the stream and release the tab's refcounted `Runtime.enable` state."""
        ...

    def __aiter__(self) -> PageErrorStream: ...
    async def __anext__(self) -> PageError: ...
    async def __aenter__(self) -> PageErrorStream: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...


class CrashStream(AsyncIterator[CrashEvent]):
    """Stealth-safe async stream of renderer crash events (`Inspector.targetCrashed`)."""

    async def next(self, timeout_ms: Optional[int] = None) -> Optional[CrashEvent]:
        """Await the next renderer crash event for this tab, or `None` on timeout/close."""
        ...

    def close(self) -> None:
        """Close this crash stream."""
        ...

    def __aiter__(self) -> CrashStream: ...
    async def __anext__(self) -> CrashEvent: ...
    async def __aenter__(self) -> CrashStream: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...


class PopupStream(AsyncIterator[Tab]):
    """Stealth-safe async stream of popup `Tab`s opened by a parent `Tab`."""

    async def next(self, timeout_ms: Optional[int] = None) -> Optional[Tab]:
        """Await the next popup `Tab` opened by this tab, or `None` on timeout/close."""
        ...

    def close(self) -> None:
        """Close this popup stream."""
        ...

    def __aiter__(self) -> PopupStream: ...
    async def __anext__(self) -> Tab: ...
    async def __aenter__(self) -> PopupStream: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...


class PopupExpectation:
    """Playwright-style popup waiter supporting `async with tab.expect_popup() as p:` and `await tab.expect_popup()`."""

    popup: Optional[Tab]

    @property
    def value(self) -> Awaitable[Tab]:
        """Awaitable resolving to the captured popup `Tab`."""
        ...

    async def __aenter__(self) -> PopupExpectation: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...
    def __await__(self) -> Any: ...


class Locator:
    """Playwright-style lazy, auto-retrying Smart Locator chain."""

    def locator(self, query: str) -> Locator:
        """Chain a descendant Smart Locator query (CSS, XPath, `text:`, `@attr`, `role:`, `label:`, open/closed Shadow DOM)."""
        ...

    def get_by_role(
        self,
        role: Union[AriaRole, str],
        *,
        name: Optional[str] = None,
        exact: bool = False,
    ) -> Locator:
        """Chain an ARIA role locator (`button`, `link`, `textbox`, `checkbox`, etc.)."""
        ...

    def get_by_text(self, text: str, *, exact: bool = False) -> Locator:
        """Chain a visible-text locator (substring or `exact=True`)."""
        ...

    def get_by_label(self, label: str, *, exact: bool = False) -> Locator:
        """Chain a form-control locator matched by associated `<label>` or `aria-label`."""
        ...

    def get_by_placeholder(self, placeholder: str, *, exact: bool = False) -> Locator:
        """Chain an input/textarea locator matched by `placeholder`."""
        ...

    def get_by_test_id(self, test_id: str, *, attribute: str = "data-testid") -> Locator:
        """Chain a locator matched by `data-testid` (or custom attribute)."""
        ...

    def filter(
        self,
        *,
        has_text: Optional[str] = None,
        has_not_text: Optional[str] = None,
    ) -> Locator:
        """Filter matched elements at the current step by substring inclusion/exclusion (chainable)."""
        ...

    @property
    def first(self) -> Locator:
        """Select the first match (`nth(0)`)."""
        ...

    @property
    def last(self) -> Locator:
        """Select the last match (`nth(-1)`)."""
        ...

    def nth(self, index: int) -> Locator:
        """Select the `index`-th match (supports negative indexing) at the current step."""
        ...

    def with_strict(self, strict: bool = True) -> Locator:
        """Return a copy of this locator with strict single-match enforcement enabled/disabled."""
        ...

    async def element(self, timeout_ms: int = 10000) -> Optional[Element]:
        """Resolve and return the first matching `Element` handle, or `None` on timeout."""
        ...

    async def all(self, timeout_ms: int = 10000) -> list[Element]:
        """Wait up to `timeout_ms` for matches and return all resolved `Element` handles."""
        ...

    async def count(self) -> int:
        """Return the current number of matching elements without waiting."""
        ...

    async def exists(self) -> bool:
        """Return `True` if at least one element currently matches."""
        ...

    async def is_visible(self) -> bool:
        """Return `True` if the first matched element has visible computed style and non-zero box."""
        ...

    async def is_enabled(self) -> bool:
        """Return `True` if the first matched element is not disabled."""
        ...

    async def is_checked(self) -> bool:
        """Return `True` if the first matched checkbox/radio is checked."""
        ...

    async def wait_for(self, timeout_ms: int = 10000, state: LocatorState = "visible") -> None:
        """Wait until the locator reaches `state` (`"visible"`, `"attached"`, `"hidden"`, or `"detached"`)."""
        ...

    async def wait_for_hidden(self, timeout_ms: int = 10000) -> None:
        """Wait until the matched element is hidden or detached from the DOM."""
        ...

    async def click(
        self,
        button: MouseButton = "left",
        click_count: int = 1,
        timeout_ms: int = 10000,
        force: bool = False,
    ) -> None:
        """Re-resolve, verify actionability (unless `force=True`), and click along a Cubic Bézier trajectory."""
        ...

    async def double_click(self, timeout_ms: int = 10000, force: bool = False) -> None:
        """Re-resolve and double-click the matched element."""
        ...

    async def right_click(self, timeout_ms: int = 10000, force: bool = False) -> None:
        """Re-resolve and right-click the matched element."""
        ...

    async def hover(self, timeout_ms: int = 10000) -> None:
        """Re-resolve and hover over the matched element."""
        ...

    async def human_type(self, text: str, clear: bool = False, timeout_ms: int = 10000) -> None:
        """Re-resolve and type `text` with biological keystroke cadence."""
        ...

    async def fill(self, text: str, timeout_ms: int = 10000) -> None:
        """Re-resolve, clear, and insert `text` immediately via CDP `Input.insertText`."""
        ...

    async def clear(self, timeout_ms: int = 10000) -> None:
        """Re-resolve and clear input text through native selection + Backspace."""
        ...

    async def check(self, timeout_ms: int = 10000) -> None:
        """Re-resolve and ensure the matched checkbox/radio is checked."""
        ...

    async def uncheck(self, timeout_ms: int = 10000) -> None:
        """Re-resolve and ensure the matched checkbox is unchecked."""
        ...

    async def select_option(self, value: str, timeout_ms: int = 10000) -> None:
        """Re-resolve and select a `<select>` option by `value` or visible label."""
        ...

    async def press_key(self, key: Union[SpecialKey, str], timeout_ms: int = 10000) -> None:
        """Re-resolve, focus via click, and dispatch a key or modifier chord (`"Enter"`, `"Control+a"`, etc.)."""
        ...

    async def text(self, timeout_ms: int = 10000) -> str:
        """Resolve the matched element and return its trimmed visible text."""
        ...

    async def attr(self, name: str, timeout_ms: int = 10000) -> Optional[str]:
        """Re-resolve and read attribute `name` from the matched element."""
        ...

    async def value(self, timeout_ms: int = 10000) -> Optional[str]:
        """Resolve the matched form control and return its current `.value`."""
        ...

    async def inner_html(self, timeout_ms: int = 10000) -> Optional[str]:
        """Re-resolve and read `innerHTML` of the matched element."""
        ...

    async def outer_html(self, timeout_ms: int = 10000) -> str:
        """Re-resolve and read `outerHTML` of the matched element."""
        ...

    async def scroll_into_view(self, timeout_ms: int = 10000) -> None:
        """Re-resolve and center the matched element in the viewport."""
        ...

    async def screenshot(self, file_path: Optional[PathLike] = None, timeout_ms: int = 10000) -> bytes:
        """Re-resolve and capture a PNG screenshot clipped to this element (optionally saving to `file_path`)."""
        ...


class FrameLocator:
    """Lazy, auto-retrying iframe locator chain resilient to iframe reloads and SPA re-mounts."""

    def frame_locator(self, selector: str) -> FrameLocator:
        """Chain a nested `<iframe>` selector inside this frame."""
        ...

    def locator(self, query: str, *, strict: bool = False) -> Locator:
        """Create a lazy `Locator` scoped to this iframe chain."""
        ...

    def get_by_role(
        self,
        role: Union[AriaRole, str],
        *,
        name: Optional[str] = None,
        exact: bool = False,
        strict: bool = False,
    ) -> Locator:
        """Locate an element by ARIA role and optional accessible name inside this iframe."""
        ...

    def get_by_text(self, text: str, *, exact: bool = False, strict: bool = False) -> Locator:
        """Locate an element by visible text inside this iframe."""
        ...

    def get_by_label(self, label: str, *, exact: bool = False, strict: bool = False) -> Locator:
        """Locate a form control by its `<label>` or `aria-label` inside this iframe."""
        ...

    def get_by_placeholder(
        self,
        placeholder: str,
        *,
        exact: bool = False,
        strict: bool = False,
    ) -> Locator:
        """Locate an input/textarea by its `placeholder` inside this iframe."""
        ...

    def get_by_test_id(
        self,
        test_id: str,
        *,
        attribute: str = "data-testid",
        strict: bool = False,
    ) -> Locator:
        """Locate an element by `data-testid` (or custom attribute) inside this iframe."""
        ...


class TraceRecorder:
    """Background trace recorder capturing timeline events, network waterfall, and screenshots."""

    started_at: str
    events: list[dict[str, Any]]
    snapshots: list[dict[str, Any]]

    async def capture_snapshot(self, label: str = "snapshot") -> dict[str, Any]:
        """Capture an immediate labeled screenshot + URL snapshot."""
        ...

    async def stop(self) -> dict[str, Any]:
        """Stop recording and return the structured trace dictionary."""
        ...

    def to_dict(self) -> dict[str, Any]:
        """Return a snapshot dictionary of all recorded trace events and screenshots."""
        ...


class BrowserContext:
    """Isolated incognito browser context (separate cookies, storage, and optional proxy) inside one Chromium process."""

    @property
    def context_id(self) -> str:
        """Chromium CDP `browserContextId`."""
        ...

    @property
    def proxy(self) -> Optional[str]:
        """Proxy URL bound specifically to this context, or `None`."""
        ...

    async def add_init_script(
        self,
        script: str,
        isolated: bool = False,
        world_name: Optional[str] = None,
    ) -> None:
        """Inject JavaScript before any page script runs for all current and future tabs in this context (`isolated=True` runs in a stealth V8 isolated world)."""
        ...

    async def main_tab(self) -> Tab:
        """Return the primary active tab in this context (creating one if none exist)."""
        ...

    async def new_tab(
        self,
        url: str = "about:blank",
        new_window: bool = False,
        width: Optional[int] = None,
        height: Optional[int] = None,
    ) -> Tab:
        """Open a new isolated tab (or separate window when `new_window=True`) inside this `BrowserContext`."""
        ...

    async def tabs(self) -> list[Tab]:
        """List all open page tabs belonging to this `BrowserContext`."""
        ...

    async def get(
        self,
        url: str,
        new_tab: bool = False,
        wait_until: WaitUntil = "load",
        new_window: bool = False,
    ) -> Tab:
        """Navigate a tab (or a new tab/window) in this context to `url`."""
        ...

    async def close(self) -> None:
        """Dispose this `BrowserContext` via `Target.disposeBrowserContext`, wiping its tabs, cookies, and storage."""
        ...

    async def __aenter__(self) -> BrowserContext: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...


class Browser:
    """Chromium instance managed over a single flattened browser-level CDP WebSocket."""

    @property
    def port(self) -> int:
        """Loopback remote debugging TCP port assigned by the OS."""
        ...

    @property
    def user_data_dir(self) -> str:
        """Filesystem path of the active Chromium profile directory."""
        ...

    @property
    def ws_url(self) -> str:
        """Browser-level CDP WebSocket endpoint URL."""
        ...

    @property
    def proxy(self) -> Optional[str]:
        """Proxy URL passed to `best_driver.start(proxy=...)`, or `None`."""
        ...

    async def is_alive(self) -> bool:
        """Return `True` if the Chromium process / CDP WebSocket is still running."""
        ...

    def detach(self) -> None:
        """Detach Chromium from lifecycle cleanup so it stays open after `stop()`, `async with`, or process exit."""
        ...

    async def wait_until_closed(self, poll_ms: int = 250) -> None:
        """Block asynchronously until the Chromium window is closed or the CDP WebSocket disconnects."""
        ...

    async def main_tab(self) -> Tab:
        """Return the primary active tab (creating one if none exist)."""
        ...

    async def new_tab(
        self,
        url: str = "about:blank",
        new_window: bool = False,
        width: Optional[int] = None,
        height: Optional[int] = None,
    ) -> Tab:
        """Open a new tab (or a separate OS browser window sharing this live profile when `new_window=True`) via `Target.createTarget` with evasion armed before navigation."""
        ...

    async def tabs(self) -> list[Tab]:
        """List all currently open page tabs via `Target.getTargets`."""
        ...

    async def get(
        self,
        url: str,
        new_tab: bool = False,
        wait_until: WaitUntil = "load",
        new_window: bool = False,
    ) -> Tab:
        """Navigate the main tab (or a new tab/window when `new_tab=True` or `new_window=True`) to `url`."""
        ...

    @property
    def adblock_enabled(self) -> bool:
        """Whether native Rust adblocking is enabled at the browser level."""
        ...

    async def apply_window_chrome(
        self,
        *,
        frameless: bool = False,
        icon: Optional[PathLike] = None,
        app_id: Optional[str] = None,
        title: Optional[str] = None,
        wait_ms: int = 0,
    ) -> int:
        """Customize native OS window chrome (`frameless`, `.ico` icon, `AppUserModelID`, title).

        On Windows uses raw Win32/COM FFI with original state saved for `restore_window_chrome()`.
        Safe no-op returning `0` on non-Windows platforms.
        """
        ...

    async def restore_window_chrome(self) -> int:
        """Restore native OS window chrome saved by `apply_window_chrome()`. Returns restored HWND count."""
        ...

    def adblock_stats(self) -> AdblockStats:
        """Return aggregated adblock counters across the shared browser engine."""
        ...

    async def set_adblock(
        self,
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
    ) -> None:
        """Enable, reconfigure, or disable native Rust adblocking for all current and future tabs."""
        ...

    async def new_context(
        self,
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
    ) -> BrowserContext:
        """Create an isolated incognito `BrowserContext` with separate cookies, storage, proxy, adblock, and emulation overrides."""
        ...

    async def stop(self) -> None:
        """Gracefully close Chromium (`Browser.close`), flushing profile state before terminating."""
        ...

    async def __aenter__(self) -> Browser: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...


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
) -> Browser:
    """Launch Chromium over a single flattened browser-level CDP WebSocket.

    Args:
        headless: Run with `--headless=new` (auto-strips `HeadlessChrome` from UA & Sec-CH-UA).
        user_data_dir: Persistent profile directory; auto-cleaned temp directory when `None`.
        browser_path: Explicit path to Chrome/Brave/Edge/Chromium binary; auto-detected when `None`.
        extra_args: Additional Chromium command-line flags.
        proxy: Proxy URL (`"http://host:port"`, `"http://user:pass@host:port"`, `"socks5://host:port"`).
        keep_open: Keep Chromium running independently after `stop()`, `async with`, or Python exit.
        start_url: Optional initial URL argument passed to Chromium (`None` skips `about:blank` by default).
        stealth: Stealth profile — `"standard"` (zero-lie lazy prototype stealth + OS-consistent WebGL fallback), `"minimal"` (pure C++ flags + zero injected JS, Patchright-grade), `"aggressive"` (adds Canvas/Audio micro-noise), or `"off"`.
        adblock: Native Rust adblock configuration (`True`, `AdblockEngine`, config dict, filter file path, or rule list).
        hide_window: Windows-only Win32 stealth cloak for headful Chromium (`headless=False`): hides the OS window from screen, Taskbar, and Alt-Tab (`WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`, alpha=0, `HWND_BOTTOM`, `--disable-features=CalculateNativeWinOcclusion`) while preserving real GPU rendering, `document.visibilityState == "visible"`, full rAF cadence, extensions/DRM, and screenshots. No-op when `headless=True` or on non-Windows OSes.
        reuse_existing: When `user_data_dir` is set, serialize launch/attach via OS file locks (`LockFileEx`/`flock`): if a Chromium instance is already running on that profile, attach to it instead of colliding with `SingletonLock`. Each attached client holds an OS shared lease so exiting one thread/process never kills Chromium while another client is still active; only the last remaining client (unless `keep_open=True`) closes Chromium cleanly. Combine with `browser.new_tab(url, new_window=True)` to run multiple independent windows against one live logged-in account.
    """
    ...


class CleanupReport(TypedDict):
    """Structured statistics returned by `best_driver.cleanup()`."""

    removed_dirs: list[str]
    freed_bytes: int
    killed_pids: list[int]
    skipped_in_use: list[str]
    skipped_recent: list[str]
    errors: list[str]
    dry_run: bool


def cleanup(
    *,
    kill_orphans: bool = False,
    min_age_seconds: float = 0.0,
    exclude_dirs: Optional[Sequence[PathLike]] = None,
    dry_run: bool = False,
    temp_dir: Optional[PathLike] = None,
) -> CleanupReport:
    """Safely clean stale `best_driver_profile_*` temporary Chromium directories and optional orphan processes.

    Never touches personal Chrome/Edge/Brave profiles or browsers owned by live scripts.
    On Windows, atomically stages each directory before deletion so locked profiles are skipped
    without partial-deletion corruption.
    """
    ...


class PoolStats(TypedDict):
    """Runtime execution metrics returned by `BrowserPool.stats()`."""

    submitted: int
    completed: int
    failed: int
    retried: int
    restarts: int
    active: int
    browsers: int


class PoolStream(Generic[_T, _R]):
    """Async iterator and async context manager returned by `BrowserPool.iter_completed()`."""

    async def aclose(self) -> None: ...
    def __aiter__(self) -> AsyncIterator[tuple[int, _T, _R]]: ...
    async def __anext__(self) -> tuple[int, _T, _R]: ...
    async def __aenter__(self) -> PoolStream[_T, _R]: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...


class BrowserPool:
    """Managed pool of Chromium browsers or isolated `BrowserContext`s for concurrent automation."""

    def __init__(
        self,
        concurrency: int = 4,
        *,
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
        restart_on_crash: bool = True,
    ) -> None: ...

    @property
    def concurrency(self) -> int: ...

    @property
    def mode(self) -> PoolMode: ...

    @property
    def browser_count(self) -> int: ...

    @property
    def is_running(self) -> bool: ...

    @property
    def browsers(self) -> list[Browser]: ...

    def stats(self) -> PoolStats: ...

    def adblock_stats(self) -> AdblockStats: ...

    async def start(self) -> BrowserPool: ...

    async def stop(self) -> None: ...

    async def __aenter__(self) -> BrowserPool: ...

    async def __aexit__(self, *args: Any) -> Literal[False]: ...

    async def run(
        self,
        fn: Callable[[Tab], Awaitable[_R]],
        *,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> _R: ...

    @overload
    async def map(
        self,
        items: Iterable[_T],
        fn: Callable[[Tab, _T], Awaitable[_R]],
        *,
        return_exceptions: Literal[False] = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> list[_R]: ...

    @overload
    async def map(
        self,
        items: Iterable[_T],
        fn: Callable[[Tab, _T], Awaitable[_R]],
        *,
        return_exceptions: Literal[True],
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> list[Union[_R, BaseException]]: ...

    @overload
    async def map(
        self,
        items: Iterable[_T],
        fn: Callable[[Tab, _T], Awaitable[_R]],
        *,
        return_exceptions: bool = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> list[Any]: ...

    @overload
    def iter_completed(
        self,
        items: Iterable[_T],
        fn: Callable[[Tab, _T], Awaitable[_R]],
        *,
        return_exceptions: Literal[False] = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> PoolStream[_T, _R]: ...

    @overload
    def iter_completed(
        self,
        items: Iterable[_T],
        fn: Callable[[Tab, _T], Awaitable[_R]],
        *,
        return_exceptions: Literal[True],
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> PoolStream[_T, Union[_R, BaseException]]: ...

    @overload
    def iter_completed(
        self,
        items: Iterable[_T],
        fn: Callable[[Tab, _T], Awaitable[_R]],
        *,
        return_exceptions: bool = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> PoolStream[_T, Any]: ...


@overload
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
    return_exceptions: Literal[False] = False,
    restart_on_crash: bool = True,
) -> list[_R]: ...


@overload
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
    return_exceptions: Literal[True],
    restart_on_crash: bool = True,
) -> list[Union[_R, BaseException]]: ...


@overload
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
) -> list[Any]: ...


async def connect(
    endpoint: Union[int, str],
    proxy: Optional[str] = None,
    adblock: Optional[AdblockOption] = None,
) -> Browser:
    """Connect to an already-running Chromium instance over CDP without taking process ownership.

    Args:
        endpoint: DevTools port (`9222`), HTTP URL (`"http://127.0.0.1:9222"`), `host:port`, or full `"ws://..."` URL.
        proxy: Optional proxy URL metadata for `tab.tls_session()` handoff.
        adblock: Native Rust adblock configuration (`True`, `AdblockEngine`, config dict, filter file path, or rule list).
    """
    ...


@overload
async def tls_session(tab: Tab, async_mode: Literal[True] = True, **kwargs: Any) -> HttpTlsAsyncSession:
    """Create an `http_tls.AsyncSession` synchronized with `tab`."""
    ...


@overload
async def tls_session(tab: Tab, async_mode: Literal[False], **kwargs: Any) -> HttpTlsSession:
    """Create a synchronous `http_tls.Session` synchronized with `tab`."""
    ...


@overload
async def tls_session(
    tab: Tab,
    async_mode: bool = True,
    **kwargs: Any,
) -> Union[HttpTlsAsyncSession, HttpTlsSession]:
    """Create an `http_tls.AsyncSession` (or `Session`) synchronized with `tab`."""
    ...


async def sync_from_tls(
    tab: Tab,
    session: Union[HttpTlsAsyncSession, HttpTlsSession, Any],
    default_url: Optional[str] = None,
) -> int:
    """Push cookies from an `http_tls` session back into `tab`."""
    ...


class MobileDevice:
    """Mobile (Android Chrome or iOS Safari) device emulation profile."""

    name: str
    width: int
    height: int
    scale: float
    model: str
    android_version: str
    max_touch_points: int
    accept_language: Optional[str]
    emit_touch_for_mouse: bool
    os: Literal["android", "ios"]
    ios_version: str

    def __init__(
        self,
        name: str,
        width: int,
        height: int,
        scale: float,
        model: str,
        android_version: str = "14",
        max_touch_points: int = 5,
        accept_language: Optional[str] = None,
        emit_touch_for_mouse: bool = True,
        os: Literal["android", "ios"] = "android",
        ios_version: str = "18.3",
    ) -> None: ...


ANDROID_DEVICES: dict[str, MobileDevice]
IOS_DEVICES: dict[str, MobileDevice]
MOBILE_DEVICES: dict[str, MobileDevice]


class DesktopOptions:
    """Configuration for desktop/mobile app UX and native OS window chrome."""

    title: Optional[str]
    icon: Optional[PathLike]
    app_id: Optional[str]
    size: tuple[int, int]
    position: Optional[tuple[int, int]]
    frameless: bool
    context_menu: Literal["native", "block"]
    allow_edit_menu: bool
    block_shortcuts: bool
    dialogs: Literal["native", "dismiss", "accept", "toast"]
    notifications: Literal["keep", "grant"]
    world_name: str
    on_notification: Optional[Callable[[str, str], Any]]
    mobile: Union[bool, str, MobileDevice, None]
    new_window_mode: NewWindowMode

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
    def resolved_mobile(self) -> Optional[MobileDevice]: ...
    def has_window_chrome(self) -> bool: ...
    def has_dom_guards(self) -> bool: ...


class DesktopHandle:
    """Lifecycle handle for an active desktop-mode `Tab` (and optional owning `Browser`)."""

    tab: Tab
    browser: Optional[Browser]
    opts: DesktopOptions
    mode: Literal["app", "browser"]
    script_ids: list[str]
    active: bool

    @property
    def child_handles(self) -> list[DesktopHandle]: ...
    async def notify(
        self,
        title: str,
        message: str = "",
        *,
        level: ToastLevel = "info",
        duration_ms: int = 3500,
    ) -> None: ...
    async def new_window(self, url: Optional[str] = None) -> DesktopHandle: ...
    async def restore(self) -> None: ...
    async def switch_mode(
        self,
        mode: Literal["app", "browser"],
        *,
        url: Optional[str] = None,
        open_browser_window: bool = False,
        close_previous: bool = False,
        keep_open: bool = False,
        **start_kwargs: Any,
    ) -> DesktopHandle: ...
    async def close(self) -> None: ...
    async def __aenter__(self) -> DesktopHandle: ...
    async def __aexit__(self, *args: Any) -> Literal[False]: ...


async def apply_desktop_mode(
    tab: Tab,
    opts: Optional[DesktopOptions] = None,
    *,
    browser: Optional[Browser] = None,
    mode: Literal["app", "browser"] = "browser",
    **overrides: Any,
) -> DesktopHandle:
    """Attach desktop-app behavior (isolated-world guards, dialogs, Win32 chrome) to an open `Tab`."""
    ...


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
) -> DesktopHandle:
    """Launch Chromium in standalone desktop-app mode (`--app=<url>`) and apply `DesktopOptions`."""
    ...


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
) -> DesktopHandle:
    """Launch Chromium in portrait Android mobile app mode (`--app=` + Android UA/Client Hints + touch)."""
    ...


__all__ = [
    "ANDROID_DEVICES",
    "AdblockCheckResult",
    "AdblockConfigDict",
    "AdblockCosmeticPlan",
    "AdblockEngine",
    "AdblockOption",
    "AdblockStats",
    "AriaRole",
    "Browser",
    "BrowserContext",
    "BrowserFingerprint",
    "BrowserPool",
    "CleanupReport",
    "ConsoleMessage",
    "ConsoleStream",
    "Cookie",
    "CrashEvent",
    "CrashStream",
    "DesktopHandle",
    "DesktopOptions",
    "DownloadInfo",
    "Element",
    "ElementDict",
    "ElementRect",
    "EventStream",
    "FetchResponse",
    "FrameInfo",
    "FrameLocator",
    "HarRecorder",
    "IOS_DEVICES",
    "ImageFormat",
    "LoadedStorageState",
    "Locator",
    "LocatorState",
    "MOBILE_DEVICES",
    "MobileDevice",
    "MouseButton",
    "NetworkResponse",
    "NewWindowMode",
    "PageError",
    "PageErrorStream",
    "PathLike",
    "PermissionName",
    "PoolMode",
    "PoolStats",
    "PoolStream",
    "PopupExpectation",
    "PopupStream",
    "RequestStream",
    "ResponseStream",
    "Route",
    "RouteHandler",
    "RouteStage",
    "SpecialKey",
    "StealthMode",
    "StorageState",
    "StreamedRequest",
    "StreamedResponse",
    "Tab",
    "TraceRecorder",
    "ViewportSize",
    "WaitUntil",
    "WindowBounds",
    "WindowState",
    "apply_desktop_mode",
    "cleanup",
    "connect",
    "run_parallel",
    "start",
    "start_app",
    "start_mobile_app",
    "sync_from_tls",
    "tls_session",
]
