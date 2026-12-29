"""Desktop-app mode helpers built on top of Rust Win32 window chrome and isolated-world scripts.

Additive API — leaves `best_driver.start()`, `Browser`, and `Tab` defaults untouched:
- `start_app(url, ...)` launches Chromium with `--app=<url>` (no tab bar or address bar) and
  applies `DesktopOptions`.
- `apply_desktop_mode(tab, ...)` turns an existing tab/browser into desktop-app behavior without
  touching Main World JS globals (`isolated=True`, `world_name="__bd_app"`).
- `DesktopHandle.restore()` removes the persistent init script (`tab.remove_init_script()`),
  detaches live event listeners, disables dialog handling, and restores Win32 window chrome.
- `DesktopHandle.switch_mode("browser" | "app")` transitions between desktop and standard browser
  modes while preserving login state.
"""

from __future__ import annotations

import asyncio
import inspect
import os
from dataclasses import dataclass, replace
from typing import Any, Callable, Dict, List, Literal, Optional, Sequence, Tuple, Union
from urllib.parse import urlsplit

from .best_driver import Browser, Tab, start  # type: ignore

PathLike = Union[str, os.PathLike[str]]
ContextMenuMode = Literal["native", "block"]
DialogMode = Literal["native", "dismiss", "accept", "toast"]
NotificationMode = Literal["keep", "grant"]
DesktopMode = Literal["app", "browser"]
NewWindowMode = Literal["inherit", "block", "native"]
StealthMode = Literal["standard", "minimal", "aggressive", "off"]

_DEFAULT_WORLD = "__bd_app"
_DEFAULT_DESKTOP_SIZE: Tuple[int, int] = (1100, 720)
_NORMAL_BROWSER_CHROME_DELTA_PX = 60
_NEWTAB_PREFIXES = (
    "chrome://newtab",
    "chrome://new-tab-page",
    "edge://newtab",
    "brave://newtab",
    "vivaldi://newtab",
    "about:newtab",
)


@dataclass(frozen=True)
class MobileDevice:
    """Mobile (Android Chrome or iOS Safari) device emulation profile."""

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

    def __post_init__(self) -> None:
        if self.os not in ("android", "ios"):
            raise ValueError(f"Unsupported MobileDevice os: {self.os!r} (expected 'android' or 'ios')")
        if self.width <= 0 or self.height <= 0 or self.scale <= 0:
            raise ValueError(
                f"MobileDevice width, height, and scale must be > 0, got {(self.width, self.height, self.scale)!r}"
            )
        if self.max_touch_points <= 0:
            raise ValueError(f"max_touch_points must be > 0, got {self.max_touch_points!r}")


ANDROID_DEVICES: Dict[str, MobileDevice] = {
    "pixel_8": MobileDevice(
        name="pixel_8",
        width=412,
        height=915,
        scale=2.625,
        model="Pixel 8",
        android_version="14",
    ),
    "pixel_9_pro": MobileDevice(
        name="pixel_9_pro",
        width=412,
        height=924,
        scale=3.0,
        model="Pixel 9 Pro",
        android_version="15",
    ),
    "galaxy_s24": MobileDevice(
        name="galaxy_s24",
        width=384,
        height=832,
        scale=2.8125,
        model="SM-S921B",
        android_version="14",
    ),
    "galaxy_s24_ultra": MobileDevice(
        name="galaxy_s24_ultra",
        width=412,
        height=915,
        scale=3.5,
        model="SM-S928B",
        android_version="14",
    ),
    "android_compact": MobileDevice(
        name="android_compact",
        width=360,
        height=800,
        scale=3.0,
        model="Pixel 7a",
        android_version="14",
    ),
}

IOS_DEVICES: Dict[str, MobileDevice] = {
    "iphone_16": MobileDevice(
        name="iphone_16",
        width=393,
        height=852,
        scale=3.0,
        model="iPhone 16",
        os="ios",
        ios_version="18.3",
    ),
    "iphone_16_pro_max": MobileDevice(
        name="iphone_16_pro_max",
        width=440,
        height=956,
        scale=3.0,
        model="iPhone 16 Pro Max",
        os="ios",
        ios_version="18.3",
    ),
    "iphone_15_pro": MobileDevice(
        name="iphone_15_pro",
        width=393,
        height=852,
        scale=3.0,
        model="iPhone 15 Pro",
        os="ios",
        ios_version="18.2",
    ),
    "iphone_14": MobileDevice(
        name="iphone_14",
        width=390,
        height=844,
        scale=3.0,
        model="iPhone 14",
        os="ios",
        ios_version="17.6",
    ),
    "iphone_se": MobileDevice(
        name="iphone_se",
        width=375,
        height=667,
        scale=2.0,
        model="iPhone SE",
        os="ios",
        ios_version="17.6",
    ),
}

MOBILE_DEVICES: Dict[str, MobileDevice] = {**ANDROID_DEVICES, **IOS_DEVICES}

MobileOption = Union[bool, str, MobileDevice, None]


def resolve_mobile_device(mobile: MobileOption) -> Optional[MobileDevice]:
    """Resolve `bool`, preset name (`'pixel_8'`, `'iphone_16'`, `'ios'`, `'android'`, ...), or `MobileDevice`."""
    if mobile is None or mobile is False:
        return None
    if mobile is True:
        return ANDROID_DEVICES["pixel_8"]
    if isinstance(mobile, MobileDevice):
        return mobile
    if isinstance(mobile, str):
        key = mobile.strip().lower().replace("-", "_").replace(" ", "_")
        if key == "android":
            return ANDROID_DEVICES["pixel_8"]
        if key in ("ios", "iphone"):
            return IOS_DEVICES["iphone_16"]
        if key in MOBILE_DEVICES:
            return MOBILE_DEVICES[key]
        valid = ", ".join(sorted(MOBILE_DEVICES))
        raise ValueError(f"Unknown mobile device preset {mobile!r}; valid presets: {valid}")
    raise TypeError(f"Unsupported mobile option type: {type(mobile).__name__}")


@dataclass
class DesktopOptions:
    """Configuration for desktop/mobile app UX and native OS window chrome."""

    title: Optional[str] = None
    icon: Optional[PathLike] = None
    app_id: Optional[str] = None
    size: Tuple[int, int] = _DEFAULT_DESKTOP_SIZE
    position: Optional[Tuple[int, int]] = None
    frameless: bool = False
    context_menu: ContextMenuMode = "block"
    allow_edit_menu: bool = True
    block_shortcuts: bool = True
    dialogs: DialogMode = "toast"
    notifications: NotificationMode = "keep"
    world_name: str = _DEFAULT_WORLD
    on_notification: Optional[Callable[[str, str], Any]] = None
    mobile: MobileOption = None
    new_window_mode: NewWindowMode = "inherit"

    def __post_init__(self) -> None:
        if self.context_menu not in ("native", "block"):
            raise ValueError(f"Unsupported context_menu mode: {self.context_menu!r}")
        if self.dialogs not in ("native", "dismiss", "accept", "toast"):
            raise ValueError(f"Unsupported dialogs mode: {self.dialogs!r}")
        if self.notifications not in ("keep", "grant"):
            raise ValueError(f"Unsupported notifications mode: {self.notifications!r}")
        if self.new_window_mode not in ("inherit", "block", "native"):
            raise ValueError(f"Unsupported new_window_mode: {self.new_window_mode!r}")
        if len(self.size) != 2 or self.size[0] <= 0 or self.size[1] <= 0:
            raise ValueError(f"size must be (width, height) with positive values, got {self.size!r}")
        if self.position is not None and len(self.position) != 2:
            raise ValueError(f"position must be (x, y) or None, got {self.position!r}")
        if not self.world_name or not self.world_name.strip():
            self.world_name = _DEFAULT_WORLD
        else:
            self.world_name = self.world_name.strip()
        # Validate `mobile` preset eagerly so invalid names fail immediately.
        resolve_mobile_device(self.mobile)

    def resolved_mobile(self) -> Optional[MobileDevice]:
        return resolve_mobile_device(self.mobile)

    def has_window_chrome(self) -> bool:
        return bool(
            self.frameless
            or self.title is not None
            or (self.icon is not None and str(self.icon).strip())
            or (self.app_id is not None and self.app_id.strip())
        )

    def has_dom_guards(self) -> bool:
        return self.context_menu == "block" or self.block_shortcuts


def build_app_launch_args(
    url: str,
    opts: DesktopOptions,
    extra_args: Optional[Sequence[str]] = None,
    *,
    defer_navigation: bool = False,
) -> List[str]:
    """Build Chromium command-line flags for `--app=<url>` launch without clobbering user flags."""
    cleaned_url = url.strip()
    if not cleaned_url:
        raise ValueError("url must be a non-empty string")
    user_args = list(extra_args) if extra_args else []
    dev = opts.resolved_mobile()
    # When Android/iOS mobile emulation or adblock deferral is requested, boot a blank `data:` URL
    # in `--app=` mode: Chromium rejects `--app=about:blank` (falling back to a full browser window
    # with tab + URL bars), whereas `--app=data:text/html,...` opens a true chromeless app window
    # (39px titlebar, no tab/address bar) with zero external request before emulation/adblock arms.
    boot_url = (
        "data:text/html,<!doctype html><html><head><title></title></head><body></body></html>"
        if (dev is not None or defer_navigation)
        else cleaned_url
    )
    args: List[str] = [f"--app={boot_url}"]
    if not any(a.startswith("--window-size=") for a in user_args):
        if dev is not None and opts.size == _DEFAULT_DESKTOP_SIZE:
            win_w = dev.width if opts.frameless else dev.width + 16
            win_h = dev.height if opts.frameless else dev.height + 39
            args.append(f"--window-size={win_w},{win_h}")
        else:
            args.append(f"--window-size={opts.size[0]},{opts.size[1]}")
    if opts.position is not None and not any(a.startswith("--window-position=") for a in user_args):
        args.append(f"--window-position={opts.position[0]},{opts.position[1]}")
    args.extend(user_args)
    return args


def build_desktop_init_script(opts: DesktopOptions) -> str:
    """Build isolated-world JS installing reversible `contextmenu` and browser-shortcut guards.

    Leaves Main World globals/prototypes completely untouched.
    """
    if not opts.has_dom_guards():
        return ""

    block_ctx = "true" if opts.context_menu == "block" else "false"
    allow_edit = "true" if opts.allow_edit_menu else "false"
    block_keys = "true" if opts.block_shortcuts else "false"

    return (
        "(() => {\n"
        "  if (typeof globalThis.__bd_app_cleanup === 'function') {\n"
        "    try { globalThis.__bd_app_cleanup(); } catch (_) {}\n"
        "  }\n"
        f"  const BLOCK_CTX = {block_ctx};\n"
        f"  const ALLOW_EDIT = {allow_edit};\n"
        f"  const BLOCK_KEYS = {block_keys};\n"
        "  const onContextMenu = (e) => {\n"
        "    if (!BLOCK_CTX) return;\n"
        "    if (ALLOW_EDIT) {\n"
        "      const t = e.target;\n"
        "      const editable = t && typeof t.closest === 'function' &&\n"
        "        t.closest('input, textarea, [contenteditable=\"true\"], [contenteditable=\"\"]');\n"
        "      const sel = typeof window.getSelection === 'function' ? String(window.getSelection() || '') : '';\n"
        "      if (editable || sel.length > 0) return;\n"
        "    }\n"
        "    e.preventDefault();\n"
        "  };\n"
        "  const onKeyDown = (e) => {\n"
        "    if (!BLOCK_KEYS) return;\n"
        "    const k = String(e.key || '').toLowerCase();\n"
        "    const ctrl = Boolean(e.ctrlKey || e.metaKey);\n"
        "    const block =\n"
        "      k === 'f5' || k === 'f12' ||\n"
        "      (ctrl && (k === 'r' || k === 'p' || k === 's' || k === 'u' || k === 'f')) ||\n"
        "      (ctrl && e.shiftKey && (k === 'i' || k === 'j' || k === 'c'));\n"
        "    if (block) {\n"
        "      e.preventDefault();\n"
        "      e.stopPropagation();\n"
        "    }\n"
        "  };\n"
        "  if (BLOCK_CTX) document.addEventListener('contextmenu', onContextMenu, true);\n"
        "  if (BLOCK_KEYS) document.addEventListener('keydown', onKeyDown, true);\n"
        "  globalThis.__bd_app_active = true;\n"
        "  globalThis.__bd_app_cleanup = () => {\n"
        "    document.removeEventListener('contextmenu', onContextMenu, true);\n"
        "    document.removeEventListener('keydown', onKeyDown, true);\n"
        "    globalThis.__bd_app_active = false;\n"
        "    delete globalThis.__bd_app_cleanup;\n"
        "  };\n"
        "})();"
    )


def _extract_origin(url: Optional[str]) -> Optional[str]:
    if not url:
        return None
    parts = urlsplit(url.strip())
    if parts.scheme in ("http", "https") and parts.netloc:
        return f"{parts.scheme}://{parts.netloc}"
    return None


def _is_newtab_url(url: Optional[str]) -> bool:
    if not url:
        return False
    low = url.strip().lower()
    return any(low.startswith(prefix) for prefix in _NEWTAB_PREFIXES)


def _compute_app_inner_size(opts: DesktopOptions) -> Tuple[int, int]:
    dev = opts.resolved_mobile()
    if dev is not None and opts.size == _DEFAULT_DESKTOP_SIZE:
        return (dev.width, dev.height)
    chrome_w = 0 if opts.frameless else 16
    chrome_h = 0 if opts.frameless else 39
    return (max(200, opts.size[0] - chrome_w), max(200, opts.size[1] - chrome_h))


async def _read_target_url(tab: Tab, target_id: Optional[str] = None) -> str:
    """Read tab URL safely via CDP `Target.getTargetInfo` first, falling back to `tab.url()`.

    Using `Target.getTargetInfo` avoids `Runtime.evaluate` errors on privileged `chrome://`
    or `edge://` pages (such as `chrome://newtab/` created by Ctrl+N).
    """
    tid = target_id or getattr(tab, "target_id", None)
    if isinstance(tid, str) and tid:
        send_fn = getattr(tab, "send", None)
        if callable(send_fn):
            try:
                res = send_fn("Target.getTargetInfo", {"targetId": tid})
                if inspect.isawaitable(res):
                    info = await res
                    if isinstance(info, dict):
                        url = (info.get("targetInfo") or {}).get("url")
                        if isinstance(url, str) and url.strip():
                            return url.strip()
            except Exception:
                pass
    try:
        cur = await tab.url()
        if isinstance(cur, str):
            return cur.strip()
    except Exception:
        pass
    return ""


async def _measure_window_metrics(tab: Tab, world_name: str) -> Tuple[int, int]:
    """Return `(outer_height, chrome_delta)` via isolated world (zero Main World touch)."""
    try:
        val = await tab.evaluate(
            "({ oh: Math.round(window.outerHeight || 0), d: Math.max(0, Math.round((window.outerHeight || 0) - (window.innerHeight || 0))) })",
            isolated=True,
            world_name=world_name,
        )
        if isinstance(val, dict):
            return int(val.get("oh") or 0), int(val.get("d") or 0)
    except Exception:
        pass
    return (0, 0)


async def _measure_chrome_delta(tab: Tab, world_name: str) -> int:
    _, delta = await _measure_window_metrics(tab, world_name)
    return delta


async def _read_nav_fallback_url(tab: Tab) -> str:
    """Fallback to CDP `Page.getNavigationHistory` if `Target.getTargetInfo` still shows blank."""
    send_fn = getattr(tab, "send", None)
    if not callable(send_fn):
        return ""
    try:
        res = send_fn("Page.getNavigationHistory", {})
        if inspect.isawaitable(res):
            hist = await res
            if isinstance(hist, dict):
                entries = hist.get("entries") or []
                idx = hist.get("currentIndex", len(entries) - 1)
                if isinstance(entries, list) and entries:
                    entry = entries[idx] if 0 <= idx < len(entries) else entries[-1]
                    if isinstance(entry, dict):
                        u = entry.get("url") or entry.get("userTypedURL") or ""
                        if isinstance(u, str) and u.strip():
                            return u.strip()
    except Exception:
        pass
    return ""


def _merge_opts(
    opts: Optional[DesktopOptions],
    overrides: Dict[str, Any],
) -> DesktopOptions:
    if opts is None:
        return DesktopOptions(**overrides)
    if not overrides:
        return opts
    return replace(opts, **overrides)


class DesktopHandle:
    """Lifecycle handle for an active desktop-mode `Tab` (and optional owning `Browser`)."""

    def __init__(
        self,
        *,
        tab: Tab,
        opts: DesktopOptions,
        browser: Optional[Browser] = None,
        mode: DesktopMode = "browser",
        owns_browser: bool = False,
        start_kwargs: Optional[Dict[str, Any]] = None,
        initial_url: Optional[str] = None,
        _shared_state: Optional[Dict[str, Any]] = None,
        _is_child: bool = False,
    ) -> None:
        self.tab: Tab = tab
        self.browser: Optional[Browser] = browser
        self.opts: DesktopOptions = opts
        self.mode: DesktopMode = mode
        self._owns_browser: bool = owns_browser
        self._start_kwargs: Dict[str, Any] = dict(start_kwargs or {})
        self._initial_url: Optional[str] = initial_url
        self._is_child: bool = _is_child
        self._shared_state: Dict[str, Any] = (
            _shared_state
            if _shared_state is not None
            else {
                "targets": set(),
                "children": [],
                "spawn_lock": asyncio.Lock(),
                "suppress_opener": None,
                "suspended": False,
            }
        )
        tid = getattr(tab, "target_id", None)
        if isinstance(tid, str) and tid:
            self._shared_state["targets"].add(tid)
        self.script_ids: List[str] = []
        self._event_stream: Any = None
        self._event_task: Optional[asyncio.Task[None]] = None
        self._popup_stream: Any = None
        self._popup_task: Optional[asyncio.Task[None]] = None
        self._chrome_applied: bool = False
        self._dialog_configured: bool = False
        self._mobile_applied: bool = False
        self.active: bool = False

    @property
    def child_handles(self) -> List["DesktopHandle"]:
        """Child `DesktopHandle` instances created via `new_window()` or `new_window_mode='inherit'`."""
        return list(self._shared_state["children"])

    async def _activate(self) -> None:
        opts = self.opts
        dev = opts.resolved_mobile()
        if dev is not None:
            if dev.os == "ios":
                await self.tab.emulate_ios(
                    width=dev.width,
                    height=dev.height,
                    scale=dev.scale,
                    ios_version=dev.ios_version,
                    max_touch_points=dev.max_touch_points,
                    accept_language=dev.accept_language,
                    emit_touch_for_mouse=dev.emit_touch_for_mouse,
                )
            else:
                await self.tab.emulate_android(
                    width=dev.width,
                    height=dev.height,
                    scale=dev.scale,
                    model=dev.model,
                    android_version=dev.android_version,
                    max_touch_points=dev.max_touch_points,
                    accept_language=dev.accept_language,
                    emit_touch_for_mouse=dev.emit_touch_for_mouse,
                )
            self._mobile_applied = True

        script = build_desktop_init_script(opts)
        if script:
            ident = await self.tab.add_init_script(
                script,
                isolated=True,
                world_name=opts.world_name,
            )
            if ident:
                self.script_ids.append(ident)
            # Apply immediately to the already-loaded document without requiring a reload.
            try:
                await self.tab.evaluate(script, isolated=True, world_name=opts.world_name)
            except Exception:
                pass

        if opts.dialogs == "accept":
            self.tab.auto_dialog(True)
            self._dialog_configured = True
        elif opts.dialogs == "dismiss":
            self.tab.auto_dialog(False)
            self._dialog_configured = True
        elif opts.dialogs == "toast":
            self.tab.auto_dialog(False)
            self._dialog_configured = True

        if opts.notifications == "grant":
            origin = _extract_origin(self._initial_url)
            if origin is None:
                try:
                    origin = _extract_origin(await self.tab.url())
                except Exception:
                    origin = None
            try:
                if origin is not None:
                    await self.tab.grant_permissions(["notifications"], origin=origin)
                else:
                    await self.tab.grant_permissions(["notifications"])
            except Exception:
                pass

        if self.browser is not None and opts.has_window_chrome():
            wait_ms = 2500 if (self.mode == "app" and not self._start_kwargs.get("hide_window")) else 0
            await self.browser.apply_window_chrome(
                frameless=opts.frameless,
                icon=opts.icon,
                app_id=opts.app_id,
                title=opts.title,
                wait_ms=wait_ms,
            )
            self._chrome_applied = True

        self._start_event_watcher()
        self._start_popup_watcher()
        self.active = True

    def _prune_self_from_shared(self) -> None:
        """Remove this child handle from shared tracking once its tab closes or is restored."""
        if self._is_child:
            children: List[DesktopHandle] = self._shared_state["children"]
            if self in children:
                try:
                    children.remove(self)
                except ValueError:
                    pass
        tid = getattr(self.tab, "target_id", None)
        if isinstance(tid, str) and tid:
            self._shared_state["targets"].discard(tid)

    def _on_tab_detached(self) -> None:
        """Clean up sibling background tasks & shared child list when Chromium closes this tab."""
        self.active = False
        self._prune_self_from_shared()
        if self._event_stream is not None:
            try:
                self._event_stream.close()
            except Exception:
                pass
            self._event_stream = None
        if self._popup_stream is not None:
            try:
                self._popup_stream.close()
            except Exception:
                pass
            self._popup_stream = None

    def _start_event_watcher(self) -> None:
        watch_dialogs = self.opts.dialogs == "toast"
        watch_title = self.browser is not None and self.opts.title is not None
        if not watch_dialogs and not watch_title:
            return
        stream_factory = getattr(self.tab, "_event_stream", None)
        if stream_factory is None:
            return

        methods: List[str] = []
        if watch_dialogs:
            methods.append("Page.javascriptDialogOpening")
        if watch_title:
            methods.append("Page.loadEventFired")

        stream = stream_factory(methods)
        self._event_stream = stream

        async def _pump() -> None:
            stream_ended = False
            try:
                while True:
                    nxt = stream.next()
                    if not inspect.isawaitable(nxt):
                        break
                    ev = await nxt
                    if ev is None:
                        stream_ended = True
                        break
                    method = ev.get("method")
                    if method == "Page.javascriptDialogOpening" and watch_dialogs:
                        params = ev.get("params") or {}
                        dtype = str(params.get("type") or "dialog").upper()
                        message = str(params.get("message") or "")
                        text = f"{dtype}: {message}" if message else dtype
                        try:
                            await self.tab.toast(text, level="warn", duration_ms=3500)
                        except Exception:
                            pass
                    elif method == "Page.loadEventFired" and watch_title and self.browser is not None:
                        # Re-apply native OS title after Chromium overwrites it from `<title>`,
                        # without mutating `document.title` in the page's Main World.
                        try:
                            await self.browser.apply_window_chrome(title=self.opts.title)
                        except Exception:
                            pass
            except asyncio.CancelledError:
                pass
            except Exception:
                pass
            finally:
                if stream_ended and self._is_child and self.active:
                    self._on_tab_detached()

        self._event_task = asyncio.create_task(_pump())

    def _start_popup_watcher(self) -> None:
        if self.opts.new_window_mode == "native":
            return
        popup_factory = getattr(self.tab, "_popup_event_stream", None)
        if popup_factory is None or not callable(popup_factory):
            return
        attach_fn = getattr(self.tab, "_attach_target", None)
        if attach_fn is None or not callable(attach_fn):
            return

        stream = popup_factory()
        self._popup_stream = stream

        async def _pump_popups() -> None:
            stream_ended = False
            try:
                while True:
                    nxt = stream.next()
                    if not inspect.isawaitable(nxt):
                        break
                    ev = await nxt
                    if not ev:
                        stream_ended = True
                        break
                    if self._shared_state["suspended"] or not self.active:
                        continue
                    info = (ev.get("params") or {}).get("targetInfo") or {}
                    tid = info.get("targetId")
                    if not isinstance(tid, str) or not tid:
                        continue
                    opener = info.get("openerId")
                    if (
                        isinstance(opener, str)
                        and opener
                        and self._shared_state["suppress_opener"] == opener
                    ):
                        continue
                    targets = self._shared_state["targets"]
                    if tid in targets:
                        continue
                    targets.add(tid)
                    ctx_id = info.get("browserContextId") or getattr(self.tab, "context_id", None)
                    asyncio.create_task(
                        self._handle_new_target(
                            tid,
                            ctx_id if isinstance(ctx_id, str) else None,
                            opener if isinstance(opener, str) and opener else None,
                        )
                    )
            except asyncio.CancelledError:
                pass
            except Exception:
                pass
            finally:
                if stream_ended and self._is_child and self.active:
                    self._on_tab_detached()

        self._popup_task = asyncio.create_task(_pump_popups())

    async def _pick_live_tab(self) -> Optional[Tab]:
        """Return `self.tab` if still alive, else fall back to the first live child tab."""
        candidates: List[Tab] = [self.tab]
        for ch in list(self._shared_state["children"]):
            if ch.tab not in candidates:
                candidates.append(ch.tab)
        for cand in candidates:
            alive_fn = getattr(cand, "is_alive", None)
            if callable(alive_fn):
                try:
                    res = alive_fn()
                    if inspect.isawaitable(res):
                        if await res:
                            return cand
                        continue
                except Exception:
                    continue
            return cand
        return None

    async def _resolve_current_url(self) -> str:
        live = await self._pick_live_tab()
        target_tab = live if live is not None else self.tab
        try:
            cur = await target_tab.url()
            if isinstance(cur, str) and cur.strip() and cur.strip().lower() != "about:blank":
                return cur.strip()
        except Exception:
            pass
        if self._initial_url and self._initial_url.strip():
            return self._initial_url.strip()
        return "about:blank"

    async def _adopt_child_tab(
        self,
        child_tab: Tab,
        *,
        mode: DesktopMode,
        initial_url: Optional[str] = None,
        match_mobile_bounds: bool = False,
    ) -> "DesktopHandle":
        tid = getattr(child_tab, "target_id", None)
        if isinstance(tid, str) and tid:
            self._shared_state["targets"].add(tid)
        child = DesktopHandle(
            tab=child_tab,
            opts=self.opts,
            browser=self.browser,
            mode=mode,
            owns_browser=False,
            start_kwargs=self._start_kwargs,
            initial_url=initial_url,
            _shared_state=self._shared_state,
            _is_child=True,
        )
        await child._activate()
        self._shared_state["children"].append(child)

        if match_mobile_bounds and mode == "app":
            dev = self.opts.resolved_mobile()
            if dev is not None and self.opts.size == _DEFAULT_DESKTOP_SIZE:
                win_w = dev.width if self.opts.frameless else dev.width + 16
                win_h = dev.height if self.opts.frameless else dev.height + 39
                try:
                    await child_tab.set_window_bounds(width=win_w, height=win_h)
                except Exception:
                    pass

        # New child HWNDs on Windows may materialize slightly after CDP attaches; re-apply
        # Win32 chrome after a short settle so Window 2 reliably receives frameless/icon/title.
        if self.browser is not None and self.opts.has_window_chrome():
            async def _settle_chrome() -> None:
                await asyncio.sleep(0.15)
                if not child.active or self._shared_state["suspended"] or self.browser is None:
                    return
                try:
                    await self.browser.apply_window_chrome(
                        frameless=self.opts.frameless,
                        icon=self.opts.icon,
                        app_id=self.opts.app_id,
                        title=self.opts.title,
                    )
                except Exception:
                    pass

            asyncio.create_task(_settle_chrome())

        return child

    async def _spawn_app_child(
        self,
        target_url: str,
        *,
        clear_opener: bool = True,
    ) -> Optional["DesktopHandle"]:
        """Spawn a genuine chromeless `TYPE_APP_POPUP` child window inheriting `self.opts`."""
        inner_w, inner_h = _compute_app_inner_size(self.opts)
        host_tab = await self._pick_live_tab()
        if host_tab is None:
            return None
        host_tid = getattr(host_tab, "target_id", None)
        lock: asyncio.Lock = self._shared_state["spawn_lock"]
        child_tab: Optional[Tab] = None

        async with lock:
            prev_suppress = self._shared_state["suppress_opener"]
            self._shared_state["suppress_opener"] = host_tid
            try:
                async with host_tab.expect_popup(timeout_ms=5000) as pop:
                    opened = await host_tab.evaluate(
                        f"Boolean(window.open('about:blank', '_blank', 'popup=yes,width={inner_w},height={inner_h}'))",
                        isolated=True,
                        world_name=self.opts.world_name,
                    )
                    if not opened:
                        raise RuntimeError("window.open returned null")
                child_tab = await pop.value
                ctid = getattr(child_tab, "target_id", None)
                if isinstance(ctid, str) and ctid:
                    self._shared_state["targets"].add(ctid)
            except Exception:
                child_tab = None
            finally:
                self._shared_state["suppress_opener"] = prev_suppress

        if child_tab is None:
            if self.browser is None:
                return None
            child_tab = await self.browser.new_tab("about:blank", new_window=True)

        # Clear `window.opener` while still on `about:blank` (before any target page loads)
        # so Ctrl+N / `new_window()` windows do not leak a reference back to Window 1.
        if clear_opener:
            try:
                await child_tab.evaluate("try { window.opener = null; } catch (_) {}")
            except Exception:
                pass

        child = await self._adopt_child_tab(child_tab, mode="app", initial_url=target_url)
        cleaned = (target_url or "").strip()
        if cleaned and cleaned.lower() != "about:blank" and not _is_newtab_url(cleaned):
            try:
                await child_tab.get(cleaned, wait_until="load")
            except Exception:
                pass
            if self.browser is not None and self.opts.has_window_chrome():
                try:
                    await self.browser.apply_window_chrome(
                        frameless=self.opts.frameless,
                        icon=self.opts.icon,
                        app_id=self.opts.app_id,
                        title=self.opts.title,
                    )
                except Exception:
                    pass
        return child

    async def _handle_new_target(
        self,
        target_id: str,
        ctx_id: Optional[str],
        opener_id: Optional[str],
    ) -> None:
        if self._shared_state["suspended"] or not self.active:
            return
        attach_fn = getattr(self.tab, "_attach_target", None)
        if not callable(attach_fn):
            self._shared_state["targets"].discard(target_id)
            return
        try:
            res = attach_fn(target_id, ctx_id)
            if not inspect.isawaitable(res):
                self._shared_state["targets"].discard(target_id)
                return
            child_tab: Tab = await res
        except Exception:
            self._shared_state["targets"].discard(target_id)
            return

        if self.opts.new_window_mode == "block":
            try:
                await child_tab.close()
            except Exception:
                pass
            self._shared_state["targets"].discard(target_id)
            return

        # `new_window_mode == "inherit"`
        if self.mode == "browser":
            # browser -> browser: keep the native browser window/tab and apply identical options.
            child_url = await _read_target_url(child_tab, target_id)
            try:
                await self._adopt_child_tab(child_tab, mode="browser", initial_url=child_url or None)
            except Exception:
                pass
            return

        # app -> app: detect stray TYPE_NORMAL browser windows (e.g. Ctrl+N `chrome://newtab/`
        # or `<a target="_blank">` opening a full tabbed window) and convert into a true app window.
        # Poll briefly so slow navigations and freshly painted window geometry settle before deciding.
        child_url = ""
        outer_h = 0
        delta = 0
        for attempt in range(10):
            child_url = await _read_target_url(child_tab, target_id)
            if not child_url or child_url.lower() == "about:blank":
                fb = await _read_nav_fallback_url(child_tab)
                if fb:
                    child_url = fb
            if _is_newtab_url(child_url):
                break
            outer_h, delta = await _measure_window_metrics(child_tab, self.opts.world_name)
            has_real_url = bool(child_url) and child_url.lower() != "about:blank"
            if has_real_url and (outer_h > 0 or attempt >= 2):
                break
            if attempt >= 4 and outer_h > 0:
                break
            await asyncio.sleep(0.035)

        if _is_newtab_url(child_url):
            reopen_url = await self._resolve_current_url()
            try:
                await child_tab.close()
            except Exception:
                pass
            self._shared_state["targets"].discard(target_id)
            await self._spawn_app_child(reopen_url, clear_opener=True)
            return

        if delta > _NORMAL_BROWSER_CHROME_DELTA_PX:
            reopen_url = (
                child_url
                if (child_url and child_url.lower() != "about:blank")
                else await self._resolve_current_url()
            )
            try:
                await child_tab.close()
            except Exception:
                pass
            self._shared_state["targets"].discard(target_id)
            await self._spawn_app_child(reopen_url, clear_opener=(opener_id is None))
            return

        # Already a true app popup window (or headless): adopt directly so it inherits guards & mobile.
        try:
            await self._adopt_child_tab(
                child_tab,
                mode="app",
                initial_url=child_url or None,
                match_mobile_bounds=True,
            )
        except Exception:
            pass

    async def new_window(self, url: Optional[str] = None) -> "DesktopHandle":
        """Open a second window matching this handle's current mode (`app -> app` or `browser -> browser`)."""
        target_url = (url.strip() if isinstance(url, str) and url.strip() else None) or await self._resolve_current_url()
        if self.mode == "app":
            child = await self._spawn_app_child(target_url)
            if child is None:
                raise RuntimeError("Failed to spawn new app window")
            return child

        if self.browser is None:
            raise RuntimeError("new_window() in browser mode requires an attached Browser handle")
        child_tab = await self.browser.new_tab(target_url, new_window=True)
        if self.active:
            return await self._adopt_child_tab(child_tab, mode="browser", initial_url=target_url)
        return DesktopHandle(
            tab=child_tab,
            opts=self.opts,
            browser=self.browser,
            mode="browser",
            owns_browser=False,
            start_kwargs=self._start_kwargs,
            initial_url=target_url,
            _shared_state=self._shared_state,
            _is_child=True,
        )

    async def notify(
        self,
        title: str,
        message: str = "",
        *,
        level: Literal["info", "success", "warn", "error"] = "info",
        duration_ms: int = 3500,
    ) -> None:
        """Dispatch an in-app Closed Shadow toast and optional Python OS-notification callback."""
        cb = self.opts.on_notification
        if cb is not None:
            res = cb(title, message)
            if inspect.isawaitable(res):
                await res
        body = f"{title} — {message}" if message else title
        await self.tab.toast(body, level=level, duration_ms=duration_ms)

    async def restore(self) -> None:
        """Reversibly undo desktop/mobile guards, dialog overrides, mobile emulation, popup watchers, and Win32 chrome."""
        if (
            not self.active
            and not self.script_ids
            and not self._chrome_applied
            and not self._dialog_configured
            and not self._mobile_applied
            and self._popup_stream is None
            and self._popup_task is None
            and (self._is_child or not self._shared_state["children"])
        ):
            return

        if not self._is_child:
            self._shared_state["suspended"] = True
            children = list(self._shared_state["children"])
            self._shared_state["children"].clear()
            for child in children:
                try:
                    await child.restore()
                except Exception:
                    pass
        else:
            self._prune_self_from_shared()

        if self._popup_stream is not None:
            try:
                self._popup_stream.close()
            except Exception:
                pass
            self._popup_stream = None
        if self._popup_task is not None:
            self._popup_task.cancel()
            try:
                await self._popup_task
            except (asyncio.CancelledError, Exception):
                pass
            self._popup_task = None

        if self._event_stream is not None:
            try:
                self._event_stream.close()
            except Exception:
                pass
            self._event_stream = None
        if self._event_task is not None:
            self._event_task.cancel()
            try:
                await self._event_task
            except (asyncio.CancelledError, Exception):
                pass
            self._event_task = None

        if self._dialog_configured:
            try:
                self.tab.auto_dialog(None)
            except Exception:
                pass
            self._dialog_configured = False

        if self.script_ids:
            ids = list(self.script_ids)
            self.script_ids.clear()
            for ident in ids:
                try:
                    await self.tab.remove_init_script(ident)
                except Exception:
                    pass

        if self.opts.has_dom_guards():
            try:
                await self.tab.evaluate(
                    "if (typeof globalThis.__bd_app_cleanup === 'function') globalThis.__bd_app_cleanup();",
                    isolated=True,
                    world_name=self.opts.world_name,
                )
            except Exception:
                pass

        if self._mobile_applied:
            try:
                await self.tab.clear_mobile_emulation()
            except Exception:
                pass
            self._mobile_applied = False

        if self._chrome_applied and self.browser is not None and not self._is_child:
            try:
                await self.browser.restore_window_chrome()
            except Exception:
                pass
        self._chrome_applied = False

        self.active = False

    async def switch_mode(
        self,
        mode: DesktopMode,
        *,
        url: Optional[str] = None,
        open_browser_window: bool = False,
        close_previous: bool = False,
        keep_open: bool = False,
        **start_kwargs: Any,
    ) -> "DesktopHandle":
        """Switch between `"browser"` and `"app"` modes while preserving session state.

        - Switching to `"browser"` calls `restore()` live without restarting Chromium. When
          `open_browser_window=True` and a `Browser` handle is attached, opens a regular browser
          window via `browser.new_tab(target_url, new_window=True)` sharing the live profile
          (pass `close_previous=True` to close the old app window(s) after opening the new one).
        - Switching to `"app"` requires a Chromium relaunch with `--app=<url>` (hard Chromium
          limitation). Preserves `user_data_dir` when persistent, or exports/restores
          `storage_state()` when using a temporary profile.
        """
        if mode not in ("app", "browser"):
            raise ValueError(f"Unsupported mode: {mode!r} (expected 'app' or 'browser')")

        target_url = url
        if target_url is None:
            target_url = await self._resolve_current_url()

        if mode == "browser":
            self._shared_state["suspended"] = True
            prior_children = list(self._shared_state["children"])
            await self.restore()
            self.mode = "browser"
            if open_browser_window and self.browser is not None:
                old_tab = self.tab
                self.tab = await self.browser.new_tab(target_url or "about:blank", new_window=True)
                if close_previous:
                    for ch in prior_children:
                        try:
                            await ch.tab.close()
                        except Exception:
                            pass
                    try:
                        await old_tab.close()
                    except Exception:
                        pass
            return self

        if self.mode == "app" and self.active:
            return self

        merged_kwargs = dict(self._start_kwargs)
        merged_kwargs.update(start_kwargs)
        merged_kwargs.pop("start_url", None)
        merged_kwargs.pop("headless", None)

        state: Any = None
        has_persistent_dir = bool(merged_kwargs.get("user_data_dir"))
        if not has_persistent_dir:
            state_tab = await self._pick_live_tab() or self.tab
            try:
                state = await state_tab.storage_state()
            except Exception:
                state = None

        await self.restore()
        if self.browser is not None and not keep_open:
            await self.browser.stop()
            self._owns_browser = False

        new_handle = await start_app(
            target_url or "about:blank",
            opts=self.opts,
            **merged_kwargs,
        )
        if state is not None:
            try:
                await new_handle.tab.load_storage_state(state)
                await new_handle.tab.reload()
            except Exception:
                pass
        return new_handle

    async def close(self) -> None:
        """Restore desktop-app modifications and stop the browser if owned by this handle."""
        await self.restore()
        if self._owns_browser and self.browser is not None:
            await self.browser.stop()
            self._owns_browser = False

    async def __aenter__(self) -> "DesktopHandle":
        return self

    async def __aexit__(self, *args: Any) -> Literal[False]:
        await self.close()
        return False


async def apply_desktop_mode(
    tab: Tab,
    opts: Optional[DesktopOptions] = None,
    *,
    browser: Optional[Browser] = None,
    mode: DesktopMode = "browser",
    **overrides: Any,
) -> DesktopHandle:
    """Attach desktop-app behavior (isolated-world guards, dialogs, Win32 chrome) to an open `Tab`."""
    resolved = _merge_opts(opts, overrides)
    handle = DesktopHandle(
        tab=tab,
        opts=resolved,
        browser=browser,
        mode=mode,
        owns_browser=False,
    )
    await handle._activate()
    return handle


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
    adblock: Any = None,
    hide_window: bool = False,
    reuse_existing: bool = False,
    **overrides: Any,
) -> DesktopHandle:
    """Launch Chromium in standalone desktop-app mode (`--app=<url>`) and apply `DesktopOptions`."""
    resolved = _merge_opts(opts, overrides)
    defer_nav = resolved.resolved_mobile() is not None or bool(adblock)
    launch_args = build_app_launch_args(
        url,
        resolved,
        extra_args=extra_args,
        defer_navigation=defer_nav,
    )

    start_kwargs: Dict[str, Any] = {
        "user_data_dir": user_data_dir,
        "browser_path": browser_path,
        "extra_args": extra_args,
        "proxy": proxy,
        "keep_open": keep_open,
        "stealth": stealth,
        "adblock": adblock,
        "hide_window": hide_window,
        "reuse_existing": reuse_existing,
    }

    browser = await start(
        headless=False,
        user_data_dir=user_data_dir,
        browser_path=browser_path,
        extra_args=launch_args,
        proxy=proxy,
        keep_open=keep_open,
        start_url=None,
        stealth=stealth,
        adblock=adblock,
        hide_window=hide_window,
        reuse_existing=reuse_existing,
    )
    try:
        tab = await browser.main_tab()
        handle = DesktopHandle(
            tab=tab,
            opts=resolved,
            browser=browser,
            mode="app",
            owns_browser=not keep_open,
            start_kwargs=start_kwargs,
            initial_url=url,
        )
        await handle._activate()
        if defer_nav and url.strip().lower() != "about:blank":
            await tab.get(url.strip(), wait_until="load")
        return handle
    except Exception:
        if not keep_open:
            await browser.stop()
        raise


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
    adblock: Any = None,
    hide_window: bool = False,
    reuse_existing: bool = False,
    **overrides: Any,
) -> DesktopHandle:
    """Launch Chromium in portrait Android mobile app mode (`--app=` + Android UA/Client Hints + touch)."""
    overrides.setdefault("mobile", device)
    return await start_app(
        url,
        opts=opts,
        user_data_dir=user_data_dir,
        browser_path=browser_path,
        extra_args=extra_args,
        proxy=proxy,
        keep_open=keep_open,
        stealth=stealth,
        adblock=adblock,
        hide_window=hide_window,
        reuse_existing=reuse_existing,
        **overrides,
    )
