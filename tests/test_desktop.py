"""Unit and E2E tests for desktop-app mode, Win32 chrome hooks, and `remove_init_script`."""

from __future__ import annotations

import asyncio
from unittest.mock import AsyncMock, MagicMock

import pytest

import best_driver
from best_driver.desktop import (
    ANDROID_DEVICES,
    IOS_DEVICES,
    MOBILE_DEVICES,
    DesktopHandle,
    DesktopOptions,
    MobileDevice,
    apply_desktop_mode,
    build_app_launch_args,
    build_desktop_init_script,
    resolve_mobile_device,
)


def test_desktop_options_defaults_and_validation() -> None:
    opts = DesktopOptions()
    assert opts.context_menu == "block"
    assert opts.allow_edit_menu is True
    assert opts.block_shortcuts is True
    assert opts.dialogs == "toast"
    assert opts.notifications == "keep"
    assert opts.world_name == "__bd_app"
    assert opts.has_dom_guards() is True
    assert opts.has_window_chrome() is False

    assert DesktopOptions(frameless=True).has_window_chrome() is True
    assert DesktopOptions(title="My App").has_window_chrome() is True
    assert DesktopOptions(app_id="com.example.app").has_window_chrome() is True
    assert DesktopOptions(icon="app.ico").has_window_chrome() is True
    assert DesktopOptions(context_menu="native", block_shortcuts=False).has_dom_guards() is False
    assert DesktopOptions(world_name="   ").world_name == "__bd_app"

    with pytest.raises(ValueError, match="context_menu"):
        DesktopOptions(context_menu="bogus")  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="dialogs"):
        DesktopOptions(dialogs="bogus")  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="notifications"):
        DesktopOptions(notifications="bogus")  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="size"):
        DesktopOptions(size=(0, 720))
    with pytest.raises(ValueError, match="position"):
        DesktopOptions(position=(10,))  # type: ignore[arg-type]


def test_build_app_launch_args_preserves_user_overrides() -> None:
    opts = DesktopOptions(size=(900, 640), position=(100, 50))
    args = build_app_launch_args("https://example.com", opts)
    assert args == [
        "--app=https://example.com",
        "--window-size=900,640",
        "--window-position=100,50",
    ]

    overridden = build_app_launch_args(
        "  https://example.org  ",
        opts,
        extra_args=["--window-size=1440,900", "--window-position=0,0", "--lang=en-US"],
    )
    assert overridden == [
        "--app=https://example.org",
        "--window-size=1440,900",
        "--window-position=0,0",
        "--lang=en-US",
    ]

    with pytest.raises(ValueError, match="url"):
        build_app_launch_args("   ", opts)


def test_build_desktop_init_script_toggle_flags() -> None:
    assert build_desktop_init_script(DesktopOptions(context_menu="native", block_shortcuts=False)) == ""

    js = build_desktop_init_script(DesktopOptions(context_menu="block", allow_edit_menu=True, block_shortcuts=True))
    assert "const BLOCK_CTX = true;" in js
    assert "const ALLOW_EDIT = true;" in js
    assert "const BLOCK_KEYS = true;" in js
    assert "__bd_app_cleanup" in js

    js_strict = build_desktop_init_script(DesktopOptions(context_menu="block", allow_edit_menu=False, block_shortcuts=False))
    assert "const BLOCK_CTX = true;" in js_strict
    assert "const ALLOW_EDIT = false;" in js_strict
    assert "const BLOCK_KEYS = false;" in js_strict


def test_desktop_handle_apply_notify_restore_and_switch_unit() -> None:
    async def run() -> None:
        tab = MagicMock()
        tab.add_init_script = AsyncMock(return_value="script-1")
        tab.remove_init_script = AsyncMock(return_value=None)
        tab.evaluate = AsyncMock(return_value=None)
        tab.toast = AsyncMock(return_value=None)
        tab.grant_permissions = AsyncMock(return_value=None)
        tab.auto_dialog = MagicMock()
        tab.url = AsyncMock(return_value="https://example.com/dashboard")
        tab.close = AsyncMock(return_value=None)
        tab._event_stream = None

        browser = MagicMock()
        browser.apply_window_chrome = AsyncMock(return_value=1)
        browser.restore_window_chrome = AsyncMock(return_value=1)
        new_tab = MagicMock()
        browser.new_tab = AsyncMock(return_value=new_tab)

        received: list[tuple[str, str]] = []

        async def on_notify(title: str, body: str) -> None:
            received.append((title, body))

        handle = await apply_desktop_mode(
            tab,
            browser=browser,
            mode="app",
            title="My Desk App",
            frameless=True,
            dialogs="accept",
            notifications="grant",
            on_notification=on_notify,
        )

        assert handle.active is True
        assert handle.mode == "app"
        assert handle.script_ids == ["script-1"]
        tab.add_init_script.assert_awaited_once()
        tab.auto_dialog.assert_called_with(True)
        tab.grant_permissions.assert_awaited_once_with(["notifications"], origin="https://example.com")
        browser.apply_window_chrome.assert_awaited_once_with(
            frameless=True,
            icon=None,
            app_id=None,
            title="My Desk App",
            wait_ms=2500,
        )

        await handle.notify("Sync Done", "42 rows", level="success")
        assert received == [("Sync Done", "42 rows")]
        tab.toast.assert_awaited_once_with("Sync Done — 42 rows", level="success", duration_ms=3500)

        switched = await handle.switch_mode("browser", open_browser_window=True, close_previous=True)
        assert switched is handle
        assert handle.mode == "browser"
        assert not handle.active
        assert handle.tab is new_tab
        tab.remove_init_script.assert_awaited_once_with("script-1")
        tab.auto_dialog.assert_called_with(None)
        browser.restore_window_chrome.assert_awaited_once()
        browser.new_tab.assert_awaited_once_with("https://example.com/dashboard", new_window=True)
        tab.close.assert_awaited_once()

        # Calling restore again must be a safe idempotent no-op.
        await handle.restore()
        assert tab.remove_init_script.await_count == 1
        assert browser.restore_window_chrome.await_count == 1

    asyncio.run(run())


def test_desktop_mode_e2e_guards_dialogs_and_restore(server_url: str) -> None:
    async def run() -> None:
        async with await best_driver.start(headless=True) as browser:
            tab = await browser.get(f"{server_url}/strict-csp", wait_until="load")

            # Missing icon must fail cleanly without breaking existing browser methods.
            with pytest.raises(ValueError, match="icon"):
                await browser.apply_window_chrome(icon="__missing_best_driver_icon__.ico")

            # Empty/no-op restore is always safe.
            assert await browser.restore_window_chrome() == 0

            # Attach desktop mode on an existing tab (isolated world, zero Main World globals).
            handle = await best_driver.apply_desktop_mode(
                tab,
                browser=browser,
                context_menu="block",
                allow_edit_menu=True,
                block_shortcuts=True,
                dialogs="dismiss",
            )
            assert handle.active is True
            assert len(handle.script_ids) == 1

            # Main world must NOT see isolated-world state variables.
            assert await tab.evaluate("typeof globalThis.__bd_app_active") == "undefined"
            assert await tab.evaluate("globalThis.__bd_app_active", isolated=True, world_name="__bd_app") is True

            # Verify right-click is blocked on normal elements, allowed on <input>.
            await tab.evaluate(
                "const i = document.createElement('input'); i.id = 'edit-box'; document.body.appendChild(i);"
            )
            blocked_btn = await tab.evaluate(
                "(() => {"
                "  const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });"
                "  document.getElementById('scroll-target').dispatchEvent(ev);"
                "  return ev.defaultPrevented;"
                "})()"
            )
            allowed_input = await tab.evaluate(
                "(() => {"
                "  const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });"
                "  document.getElementById('edit-box').dispatchEvent(ev);"
                "  return ev.defaultPrevented;"
                "})()"
            )
            assert blocked_btn is True
            assert allowed_input is False

            # Verify browser shortcuts (F5, Ctrl+R, F12) are prevented while normal keys pass.
            key_results = await tab.evaluate(
                "(() => {"
                "  const fire = (init) => {"
                "    const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });"
                "    document.dispatchEvent(e);"
                "    return e.defaultPrevented;"
                "  };"
                "  return {"
                "    f5: fire({ key: 'F5' }),"
                "    f12: fire({ key: 'F12' }),"
                "    ctrlR: fire({ key: 'r', ctrlKey: true }),"
                "    ctrlShiftI: fire({ key: 'I', ctrlKey: true, shiftKey: true }),"
                "    letterA: fire({ key: 'a' }),"
                "  };"
                "})()"
            )
            assert key_results == {
                "f5": True,
                "f12": True,
                "ctrlR": True,
                "ctrlShiftI": True,
                "letterA": False,
            }

            # Verify notify() renders a Closed Shadow toast without breaking strict CSP.
            await handle.notify("Desktop Mode", "Ready", level="success", duration_ms=1000)

            # Restore must remove both live listeners AND the persistent init script across reloads.
            await handle.restore()
            assert not handle.active
            assert await tab.evaluate("Boolean(globalThis.__bd_app_active)", isolated=True, world_name="__bd_app") is False

            blocked_after_restore = await tab.evaluate(
                "(() => {"
                "  const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });"
                "  document.getElementById('scroll-target').dispatchEvent(ev);"
                "  return ev.defaultPrevented;"
                "})()"
            )
            assert blocked_after_restore is False

            await tab.reload()
            await tab.sleep(0.2)
            assert await tab.evaluate("typeof globalThis.__bd_app_active", isolated=True, world_name="__bd_app") == "undefined"

    asyncio.run(run())


def test_desktop_event_watcher_reapplies_title_and_toasts_dialogs() -> None:
    async def run() -> None:
        events = [
            {"method": "Page.loadEventFired", "params": {}},
            {"method": "Page.javascriptDialogOpening", "params": {"type": "alert", "message": "Hello"}},
            None,
        ]
        stream = MagicMock()
        stream.next = AsyncMock(side_effect=events)
        stream.close = MagicMock()

        tab = MagicMock()
        tab.add_init_script = AsyncMock(return_value="s-2")
        tab.remove_init_script = AsyncMock(return_value=None)
        tab.evaluate = AsyncMock(return_value=None)
        tab.toast = AsyncMock(return_value=None)
        tab.auto_dialog = MagicMock()
        tab._event_stream = MagicMock(return_value=stream)

        browser = MagicMock()
        browser.apply_window_chrome = AsyncMock(return_value=1)
        browser.restore_window_chrome = AsyncMock(return_value=1)

        handle = await apply_desktop_mode(
            tab,
            browser=browser,
            title="Sticky Title",
            dialogs="toast",
        )
        await asyncio.sleep(0.05)

        tab._event_stream.assert_called_once_with(
            ["Page.javascriptDialogOpening", "Page.loadEventFired"]
        )
        assert browser.apply_window_chrome.await_count == 2
        assert browser.apply_window_chrome.await_args_list[-1].kwargs == {"title": "Sticky Title"}
        tab.toast.assert_awaited_once_with("ALERT: Hello", level="warn", duration_ms=3500)

        await handle.restore()
        stream.close.assert_called_once()

    asyncio.run(run())


def test_android_mobile_presets_and_launch_args() -> None:
    assert resolve_mobile_device(None) is None
    assert resolve_mobile_device(False) is None
    p8 = resolve_mobile_device(True)
    assert p8 == ANDROID_DEVICES["pixel_8"]
    assert resolve_mobile_device("Galaxy-S24") == ANDROID_DEVICES["galaxy_s24"]
    assert resolve_mobile_device("ios") == IOS_DEVICES["iphone_16"]
    assert resolve_mobile_device("iPhone 16 Pro Max") == IOS_DEVICES["iphone_16_pro_max"]
    assert set(MOBILE_DEVICES) == set(ANDROID_DEVICES) | set(IOS_DEVICES)

    custom = MobileDevice(name="custom", width=400, height=850, scale=2.5, model="CustomPhone")
    assert resolve_mobile_device(custom) == custom

    with pytest.raises(ValueError, match="Unknown mobile device preset"):
        resolve_mobile_device("iphone_99")
    with pytest.raises(ValueError, match="must be > 0"):
        MobileDevice(name="bad", width=0, height=800, scale=2.0, model="Bad")

    opts = DesktopOptions(mobile="pixel_8")
    args = build_app_launch_args("https://example.com", opts)
    # Must boot data:text/html (NOT about:blank, which Chromium opens as a full browser window
    # with tab + address bars) so desktop UA never leaks before `emulate_android()` arms.
    assert args[0].startswith("--app=data:text/html,")
    assert args[1:] == ["--window-size=428,954"]

    opts_fl = DesktopOptions(mobile="pixel_8", frameless=True)
    args_fl = build_app_launch_args("https://example.com", opts_fl)
    assert args_fl[0].startswith("--app=data:text/html,")
    assert args_fl[1:] == ["--window-size=412,915"]


def test_android_emulation_e2e_touch_client_hints_and_restore(server_url: str) -> None:
    async def run() -> None:
        async with await best_driver.start(headless=True) as browser:
            tab = await browser.main_tab()
            handle = await best_driver.apply_desktop_mode(
                tab,
                browser=browser,
                mobile="pixel_8",
                dialogs="dismiss",
            )
            await tab.get(f"{server_url}/", wait_until="load")

            info = await tab.evaluate(
                """(async () => {
                    const he = navigator.userAgentData
                        ? await navigator.userAgentData.getHighEntropyValues(['model', 'platform', 'platformVersion', 'uaFullVersion'])
                        : null;
                    return {
                        ua: navigator.userAgent,
                        platform: navigator.platform,
                        maxTouchPoints: navigator.maxTouchPoints,
                        mobile: navigator.userAgentData ? navigator.userAgentData.mobile : null,
                        he,
                        screenW: screen.width,
                        screenH: screen.height,
                        innerW: window.innerWidth,
                        dpr: window.devicePixelRatio,
                    };
                })()""",
                isolated=True,
                world_name="__bd_app",
            )
            assert "Android 10; K" in info["ua"]
            assert "Mobile Safari/537.36" in info["ua"]
            assert info["platform"] == "Linux armv81"
            assert info["maxTouchPoints"] == 5
            assert info["mobile"] is True
            assert info["he"]["platform"] == "Android"
            assert info["he"]["platformVersion"] == "14.0.0"
            assert info["he"]["model"] == "Pixel 8"
            assert info["screenW"] == 412
            assert info["screenH"] == 915
            assert abs(info["dpr"] - 2.625) < 0.01

            # Verify dedicated Web Worker matches main thread `navigator.platform` & `userAgent` (Rebrowser workerConsistency).
            worker_info = await tab.evaluate(
                """new Promise((resolve, reject) => {
                    const blob = new Blob([
                        "self.postMessage({ ua: navigator.userAgent, platform: navigator.platform });"
                    ], { type: "application/javascript" });
                    const url = URL.createObjectURL(blob);
                    const w = new Worker(url);
                    const timer = setTimeout(() => { w.terminate(); reject(new Error('worker timeout')); }, 5000);
                    w.onerror = (err) => { clearTimeout(timer); w.terminate(); reject(new Error(err.message || 'worker error')); };
                    w.onmessage = (e) => { clearTimeout(timer); w.terminate(); URL.revokeObjectURL(url); resolve(e.data); };
                })"""
            )
            assert worker_info["platform"] == "Linux armv81"
            assert "Android 10; K" in worker_info["ua"]

            # Verify real touch tap & swipe dispatch TouchEvents on the page.
            await tab.evaluate(
                """(() => {
                    window.__touchLog = [];
                    document.addEventListener('touchstart', () => window.__touchLog.push('start'));
                    document.addEventListener('touchmove', () => window.__touchLog.push('move'));
                    document.addEventListener('touchend', () => window.__touchLog.push('end'));
                })()"""
            )
            await tab.tap(100, 120)
            await tab.touch_swipe(100, 300, 100, 140)
            log = await tab.evaluate("window.__touchLog")
            assert "start" in log and "move" in log and "end" in log

            # Restore must revert Android emulation cleanly back to desktop.
            await handle.restore()
            await tab.reload()
            after = await tab.evaluate(
                "({ touch: navigator.maxTouchPoints, mobile: navigator.userAgentData ? navigator.userAgentData.mobile : false })"
            )
            assert after["touch"] == 0
            assert after["mobile"] is False

    asyncio.run(run())


def test_ios_emulation_e2e_touch_worker_platform_and_restore(server_url: str) -> None:
    async def run() -> None:
        async with await best_driver.start(headless=True) as browser:
            tab = await browser.main_tab()
            handle = await best_driver.apply_desktop_mode(
                tab,
                browser=browser,
                mobile="iphone_16",
                dialogs="dismiss",
            )
            await tab.get(f"{server_url}/", wait_until="load")

            info = await tab.evaluate(
                """({
                    ua: navigator.userAgent,
                    platform: navigator.platform,
                    hasDeviceMemory: 'deviceMemory' in navigator,
                    hasChrome: 'chrome' in window,
                    maxTouchPoints: navigator.maxTouchPoints,
                    screenW: screen.width,
                    screenH: screen.height,
                    dpr: window.devicePixelRatio,
                })"""
            )
            assert "iPhone; CPU iPhone OS 18_3 like Mac OS X" in info["ua"]
            assert "Safari/604.1" in info["ua"]
            assert info["platform"] == "iPhone"
            assert info["hasDeviceMemory"] is False
            assert info["hasChrome"] is False
            assert info["maxTouchPoints"] == 5
            assert info["screenW"] == 393
            assert info["screenH"] == 852
            assert abs(info["dpr"] - 3.0) < 0.01

            worker_info = await tab.evaluate(
                """new Promise((resolve, reject) => {
                    const blob = new Blob([
                        "self.postMessage({ ua: navigator.userAgent, platform: navigator.platform, hasDeviceMemory: 'deviceMemory' in navigator });"
                    ], { type: "application/javascript" });
                    const url = URL.createObjectURL(blob);
                    const w = new Worker(url);
                    const timer = setTimeout(() => { w.terminate(); reject(new Error('worker timeout')); }, 5000);
                    w.onerror = (err) => { clearTimeout(timer); w.terminate(); reject(new Error(err.message || 'worker error')); };
                    w.onmessage = (e) => { clearTimeout(timer); w.terminate(); URL.revokeObjectURL(url); resolve(e.data); };
                })"""
            )
            assert worker_info["platform"] == "iPhone"
            assert worker_info["hasDeviceMemory"] is False
            assert "iPhone; CPU iPhone OS 18_3" in worker_info["ua"]

            await handle.restore()
            await tab.reload()
            after = await tab.evaluate(
                "({ touch: navigator.maxTouchPoints, platform: navigator.platform, hasDeviceMemory: 'deviceMemory' in navigator })"
            )
            assert after["touch"] == 0
            assert after["platform"] != "iPhone"
            assert after["hasDeviceMemory"] is True

    asyncio.run(run())


def test_stealth_matrix_web_app_android_ios_zero_detection(server_url: str) -> None:
    """Offline anti-detection matrix verifying web, desktop-app, Android, and iOS modes.

    Checks across all 4 modes:
    - `navigator.webdriver` is falsy and not an own property on `navigator`
    - `Runtime.enable` console.debug Error.stack getter trap is NOT triggered
    - Cross-realm `Function.prototype.toString` on `navigator.webdriver` getter is `[native code]`
    - Isolated-world `__bd_app` state never leaks into Main World globals
    - Main-world `document.getElementsByClassName` trap is NOT tripped by isolated evaluation
    - Dedicated Web Worker `navigator.platform` & `navigator.userAgent` match the main thread
    """

    probe_js = """(async () => {
        // 1. Runtime.enable leak check (Cloudflare / Rebrowser console.debug trap)
        let cdpTrap = false;
        const err = new Error();
        Object.defineProperty(err, 'stack', {
            get() { cdpTrap = true; return ''; }
        });
        console.debug(err);

        // 2. Cross-realm Function.prototype.toString check
        const iframe = document.createElement('iframe');
        document.body.appendChild(iframe);
        const nativeToString = iframe.contentWindow.Function.prototype.toString;
        const wdDesc = Object.getOwnPropertyDescriptor(Navigator.prototype, 'webdriver');
        const wdNative = wdDesc && wdDesc.get
            ? nativeToString.call(wdDesc.get).includes('[native code]')
            : true;
        iframe.remove();

        // 3. Dedicated Web Worker consistency check
        const worker = await new Promise((resolve, reject) => {
            const blob = new Blob([
                "self.postMessage({ ua: navigator.userAgent, platform: navigator.platform });"
            ], { type: "application/javascript" });
            const url = URL.createObjectURL(blob);
            const w = new Worker(url);
            const timer = setTimeout(() => { w.terminate(); reject(new Error('worker timeout')); }, 5000);
            w.onerror = (e) => { clearTimeout(timer); w.terminate(); reject(new Error(e.message || 'worker err')); };
            w.onmessage = (e) => { clearTimeout(timer); w.terminate(); URL.revokeObjectURL(url); resolve(e.data); };
        });

        // 4. Install Rebrowser-style mainWorldExecution trap
        window.__mainTrapHit = false;
        const origGet = document.getElementsByClassName.bind(document);
        document.getElementsByClassName = function(...args) {
            window.__mainTrapHit = true;
            return origGet(...args);
        };

        return {
            webdriver: navigator.webdriver,
            ownNavKeys: Object.getOwnPropertyNames(navigator),
            cdpTrap,
            wdNative,
            isoLeak: typeof globalThis.__bd_app_active,
            mainUa: navigator.userAgent,
            mainPlatform: navigator.platform,
            workerUa: worker.ua,
            workerPlatform: worker.platform,
            maxTouchPoints: navigator.maxTouchPoints,
            mobileHint: navigator.userAgentData ? navigator.userAgentData.mobile : null,
        };
    })()"""

    async def check_mode(mode: str) -> None:
        async with await best_driver.start(headless=True) as browser:
            tab = await browser.main_tab()
            handle = None
            if mode == "app":
                handle = await best_driver.apply_desktop_mode(tab, browser=browser, dialogs="dismiss")
            elif mode == "android":
                handle = await best_driver.apply_desktop_mode(
                    tab, browser=browser, mobile="pixel_8", dialogs="dismiss"
                )
            elif mode == "ios":
                handle = await best_driver.apply_desktop_mode(
                    tab, browser=browser, mobile="iphone_16", dialogs="dismiss"
                )

            await tab.get(f"{server_url}/", wait_until="load")
            res = await tab.evaluate(probe_js)

            assert res["webdriver"] is False, f"[{mode}] webdriver={res['webdriver']}"
            assert res["ownNavKeys"] == [], f"[{mode}] ownNavKeys={res['ownNavKeys']}"
            assert res["cdpTrap"] is False, f"[{mode}] Runtime.enable trap fired!"
            assert res["wdNative"] is True, f"[{mode}] webdriver getter not native!"
            assert res["isoLeak"] == "undefined", f"[{mode}] __bd_app leaked into Main World!"
            assert res["workerPlatform"] == res["mainPlatform"], (
                f"[{mode}] worker platform mismatch: main={res['mainPlatform']} vs worker={res['workerPlatform']}"
            )
            assert res["workerUa"] == res["mainUa"], (
                f"[{mode}] worker UA mismatch: main={res['mainUa']} vs worker={res['workerUa']}"
            )

            # Isolated-world DOM query must NOT trigger the main-world trap
            await tab.evaluate("document.getElementsByClassName('x').length", isolated=True)
            assert await tab.evaluate("window.__mainTrapHit") is False, f"[{mode}] mainWorldExecution trap hit!"

            if mode in ("web", "app"):
                assert res["maxTouchPoints"] == 0
                assert res["mobileHint"] is False
            elif mode == "android":
                assert res["maxTouchPoints"] == 5
                assert res["mobileHint"] is True
                assert res["mainPlatform"] == "Linux armv81"
            elif mode == "ios":
                assert res["maxTouchPoints"] == 5
                assert res["mainPlatform"] == "iPhone"

            if handle is not None:
                await handle.restore()

    async def run_all() -> None:
        for mode in ("web", "app", "android", "ios"):
            await check_mode(mode)

    asyncio.run(run_all())


def test_desktop_and_mobile_work_with_native_adblock(server_url: str) -> None:
    """Verify native Rust adblock blocks requests alongside desktop/mobile modes and survives restore()."""

    async def run() -> None:
        async with await best_driver.start(
            headless=True,
            adblock={"rules": ["||127.0.0.1^*/blocked.js"], "include_defaults": False},
        ) as browser:
            tab = await browser.main_tab()
            handle = await best_driver.apply_desktop_mode(
                tab,
                browser=browser,
                mobile="pixel_8",
                dialogs="dismiss",
            )
            await tab.get(f"{server_url}/", wait_until="load")
            blocked_ok = await tab.evaluate(
                """new Promise((resolve) => {
                    const s = document.createElement('script');
                    s.src = '/blocked.js';
                    s.onload = () => resolve('loaded');
                    s.onerror = () => resolve('blocked');
                    document.head.appendChild(s);
                })"""
            )
            assert blocked_ok == "blocked"
            assert browser.adblock_stats()["blocked"] >= 1

            # Restoring desktop/mobile mode must NOT disable or break adblock.
            await handle.restore()
            assert browser.adblock_enabled is True
            assert tab.adblock_enabled is True

    asyncio.run(run())


def test_behavioral_typing_codes_shift_and_non_zero_mouse_origin(server_url: str) -> None:
    """Verify `human_type` dispatches authentic `code`/`keyCode`/`Shift` and first mouse move avoids `(0,0)`."""

    async def run() -> None:
        async with await best_driver.start(headless=True) as browser:
            tab = await browser.get(f"{server_url}/", wait_until="load")
            await tab.evaluate(
                """(() => {
                    const inp = document.createElement('input');
                    inp.id = 'beh-inp';
                    inp.style.margin = '120px';
                    document.body.appendChild(inp);
                    window.__kd = [];
                    window.__mm = [];
                    inp.addEventListener('keydown', (e) => {
                        window.__kd.push({ key: e.key, code: e.code, keyCode: e.keyCode, shift: e.shiftKey, trusted: e.isTrusted });
                    });
                    document.addEventListener('mousemove', (e) => {
                        window.__mm.push([Math.round(e.clientX), Math.round(e.clientY)]);
                    });
                })()"""
            )
            await tab.click("#beh-inp")
            await tab.human_type("#beh-inp", "Ab@1.")

            val = await tab.value("#beh-inp")
            kd = await tab.evaluate("window.__kd")
            mm = await tab.evaluate("window.__mm")

            assert val == "Ab@1."
            assert len(mm) >= 10
            assert mm[0] != [0, 0] and (mm[0][0] >= 10 or mm[0][1] >= 10)
            by_key = {e["key"]: e for e in kd}
            assert by_key["A"]["code"] == "KeyA" and by_key["A"]["keyCode"] == 65 and by_key["A"]["shift"] is True
            assert by_key["b"]["code"] == "KeyB" and by_key["b"]["keyCode"] == 66 and by_key["b"]["shift"] is False
            assert by_key["@"]["code"] == "Digit2" and by_key["@"]["keyCode"] == 50 and by_key["@"]["shift"] is True
            assert by_key["1"]["code"] == "Digit1" and by_key["1"]["keyCode"] == 49
            assert by_key["."]["code"] == "Period" and by_key["."]["keyCode"] == 190
            assert "Shift" in by_key and by_key["Shift"]["code"] == "ShiftLeft"
            assert all(e["trusted"] is True for e in kd)

    asyncio.run(run())


def test_mixed_desktop_and_android_tabs_in_single_browser_worker_isolation(server_url: str) -> None:
    """Verify Desktop and Android tabs sharing one Browser keep independent Web Worker platforms."""

    worker_js = """new Promise((resolve, reject) => {
        const blob = new Blob([
            "self.postMessage({ ua: navigator.userAgent, platform: navigator.platform });"
        ], { type: "application/javascript" });
        const url = URL.createObjectURL(blob);
        const w = new Worker(url);
        const timer = setTimeout(() => { w.terminate(); reject(new Error('worker timeout')); }, 5000);
        w.onerror = (err) => { clearTimeout(timer); w.terminate(); reject(new Error(err.message || 'worker error')); };
        w.onmessage = (e) => { clearTimeout(timer); w.terminate(); URL.revokeObjectURL(url); resolve(e.data); };
    })"""

    async def run() -> None:
        async with await best_driver.start(headless=True) as browser:
            desk_tab = await browser.get(f"{server_url}/", wait_until="load")
            mob_tab = await browser.new_tab("about:blank")
            await mob_tab.emulate_android(model="Pixel 8")
            await mob_tab.get(f"{server_url}/", wait_until="load")

            desk_w = await desk_tab.evaluate(worker_js)
            mob_w = await mob_tab.evaluate(worker_js)

            assert mob_w["platform"] == "Linux armv81"
            assert "Android 10; K" in mob_w["ua"]
            assert desk_w["platform"] != "Linux armv81"
            assert "Android 10; K" not in desk_w["ua"]

    asyncio.run(run())


def test_desktop_public_exports() -> None:
    for name in (
        "ANDROID_DEVICES",
        "IOS_DEVICES",
        "MOBILE_DEVICES",
        "DesktopOptions",
        "DesktopHandle",
        "MobileDevice",
        "apply_desktop_mode",
        "start_app",
        "start_mobile_app",
    ):
        assert hasattr(best_driver, name), f"missing export: {name}"
        assert name in best_driver.__all__, f"missing from __all__: {name}"
    assert isinstance(DesktopHandle, type)
