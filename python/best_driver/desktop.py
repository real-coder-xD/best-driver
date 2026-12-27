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
StealthMode = Literal["standard", "minimal", "aggressive", "off"]

_DEFAULT_WORLD = "__bd_app"
_DEFAULT_DESKTOP_SIZE: Tuple[int, int] = (1100, 720)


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

    def __post_init__(self) -> None:
        if self.context_menu not in ("native", "block"):
            raise ValueError(f"Unsupported context_menu mode: {self.context_menu!r}")
        if self.dialogs not in ("native", "dismiss", "accept", "toast"):
            raise ValueError(f"Unsupported dialogs mode: {self.dialogs!r}")
        if self.notifications not in ("keep", "grant"):
            raise ValueError(f"Unsupported notifications mode: {self.notifications!r}")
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
    ) -> None:
        self.tab: Tab = tab
        self.browser: Optional[Browser] = browser
        self.opts: DesktopOptions = opts
        self.mode: DesktopMode = mode
        self._owns_browser: bool = owns_browser
        self._start_kwargs: Dict[str, Any] = dict(start_kwargs or {})
        self._initial_url: Optional[str] = initial_url
        self.script_ids: List[str] = []
        self._event_stream: Any = None
        self._event_task: Optional[asyncio.Task[None]] = None
        self._chrome_applied: bool = False
        self._dialog_configured: bool = False
        self._mobile_applied: bool = False
        self.active: bool = False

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
        self.active = True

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
            try:
                while True:
                    ev = await stream.next()
                    if ev is None:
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

        self._event_task = asyncio.create_task(_pump())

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
        """Reversibly undo desktop/mobile guards, dialog overrides, Android emulation, and Win32 chrome."""
        if (
            not self.active
            and not self.script_ids
            and not self._chrome_applied
            and not self._dialog_configured
            and not self._mobile_applied
        ):
            return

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

        if self._chrome_applied and self.browser is not None:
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
          (pass `close_previous=True` to close the old app window after opening the new one).
        - Switching to `"app"` requires a Chromium relaunch with `--app=<url>` (hard Chromium
          limitation). Preserves `user_data_dir` when persistent, or exports/restores
          `storage_state()` when using a temporary profile.
        """
        if mode not in ("app", "browser"):
            raise ValueError(f"Unsupported mode: {mode!r} (expected 'app' or 'browser')")

        target_url = url
        if target_url is None:
            try:
                target_url = await self.tab.url()
            except Exception:
                target_url = "about:blank"

        if mode == "browser":
            await self.restore()
            self.mode = "browser"
            if open_browser_window and self.browser is not None:
                old_tab = self.tab
                self.tab = await self.browser.new_tab(target_url or "about:blank", new_window=True)
                if close_previous:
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

        state: Any = None
        has_persistent_dir = bool(merged_kwargs.get("user_data_dir"))
        if not has_persistent_dir:
            try:
                state = await self.tab.storage_state()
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
        "headless": False,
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
