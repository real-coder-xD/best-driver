"""Stealth Engine v2 verification: standard (zero-lie), minimal (zero-JS), aggressive, and CDP traps."""

from __future__ import annotations

import asyncio

import pytest
import best_driver


def test_stealth_standard_zero_webdriver_lie_and_cdp_traps(server_url: str) -> None:
    async def _run() -> None:
        async with await best_driver.start(headless=True, stealth="standard") as browser:
            tab = await browser.get(server_url + "/")
            res = await tab.evaluate("""(async () => {
                // 1. Cross-realm Function.prototype.toString probe (CreepJS lie detector)
                const iframe = document.createElement('iframe');
                document.body.appendChild(iframe);
                const xToString = iframe.contentWindow.Function.prototype.toString;
                const isNative = (fn) => typeof fn !== 'function' || xToString.call(fn).includes('[native code]');
                const wdDesc = Object.getOwnPropertyDescriptor(Navigator.prototype, 'webdriver');
                const wdCrossRealm = wdDesc && wdDesc.get ? xToString.call(wdDesc.get) : '';
                const canvasCrossRealm = xToString.call(HTMLCanvasElement.prototype.toDataURL);
                const audioCrossRealm = window.AudioBuffer ? xToString.call(AudioBuffer.prototype.getChannelData) : '[native code]';
                const owDesc = Object.getOwnPropertyDescriptor(window, 'outerWidth');
                const ohDesc = Object.getOwnPropertyDescriptor(window, 'outerHeight');

                // 2. Runtime.enable Error.stack getter trap
                let stackTrap = false;
                const err = new Error();
                Object.defineProperty(err, 'stack', { get() { stackTrap = true; return ''; } });
                console.debug(err);

                // 3. WebGL OS consistency
                const cv = document.createElement('canvas');
                const gl = cv.getContext('webgl');
                let vendor = '', renderer = '';
                if (gl) {
                    const ext = gl.getExtension('WEBGL_debug_renderer_info');
                    if (ext) {
                        vendor = gl.getParameter(ext.UNMASKED_VENDOR_WEBGL) || '';
                        renderer = gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) || '';
                    }
                }

                // 4. High-entropy UA-CH real build version (not truncated .0.0.0)
                let uaFullVersion = '';
                if (navigator.userAgentData && navigator.userAgentData.getHighEntropyValues) {
                    const hev = await navigator.userAgentData.getHighEntropyValues(['uaFullVersion', 'fullVersionList']);
                    uaFullVersion = hev.uaFullVersion || '';
                }

                iframe.remove();
                return {
                    ua: navigator.userAgent,
                    webdriver: navigator.webdriver,
                    wdCrossRealm,
                    canvasCrossRealm,
                    audioCrossRealm,
                    permQueryNative: isNative(Permissions.prototype.query),
                    voicesNative: isNative(window.SpeechSynthesis && SpeechSynthesis.prototype.getVoices),
                    mediaEnumNative: isNative(window.MediaDevices && MediaDevices.prototype.enumerateDevices),
                    batteryNative: isNative(Navigator.prototype.getBattery),
                    outerWidthNative: isNative(owDesc && owDesc.get),
                    outerHeightNative: isNative(ohDesc && ohDesc.get),
                    hasFakeChromeRuntime: Boolean(window.chrome && Object.prototype.hasOwnProperty.call(window.chrome, 'runtime')),
                    navOwn: Object.getOwnPropertyNames(navigator),
                    stackTrap,
                    vendor,
                    renderer,
                    uaFullVersion,
                    screen: [screen.width, screen.height, screen.availWidth, screen.availHeight],
                    outer: [window.outerWidth, window.outerHeight],
                    inner: [window.innerWidth, window.innerHeight],
                };
            })()""")

            assert "HeadlessChrome" not in res["ua"]
            assert res["webdriver"] is False
            assert "[native code]" in res["wdCrossRealm"], res["wdCrossRealm"]
            assert "[native code]" in res["canvasCrossRealm"], res["canvasCrossRealm"]
            assert "[native code]" in res["audioCrossRealm"], res["audioCrossRealm"]
            assert res["permQueryNative"] is True
            assert res["voicesNative"] is True
            assert res["mediaEnumNative"] is True
            assert res["batteryNative"] is True
            assert res["outerWidthNative"] is True
            assert res["outerHeightNative"] is True
            assert res["hasFakeChromeRuntime"] is False
            assert res["navOwn"] == []
            assert res["stackTrap"] is False
            assert "swiftshader" not in res["renderer"].lower()
            # Real Chromium build number in UA-CH high-entropy version
            assert res["uaFullVersion"] and not res["uaFullVersion"].endswith(".0.0.0"), res["uaFullVersion"]
            # Realistic headless screen geometry (screen >= outer >= inner, with taskbar availHeight inset)
            sw, sh, aw, ah = res["screen"]
            ow, oh = res["outer"]
            iw, ih = res["inner"]
            assert sw >= 1920 and sh >= 1080, res["screen"]
            assert aw == sw and ah < sh, res["screen"]
            assert iw <= ow <= sw, (res["inner"], res["outer"], res["screen"])
            assert ih <= oh <= sh, (res["inner"], res["outer"], res["screen"])

    asyncio.run(_run())


def test_stealth_minimal_zero_injected_js(server_url: str) -> None:
    async def _run() -> None:
        async with await best_driver.start(headless=True, stealth="minimal") as browser:
            tab = await browser.get(server_url + "/")
            res = await tab.evaluate("""(() => {
                const iframe = document.createElement('iframe');
                document.body.appendChild(iframe);
                const xToString = iframe.contentWindow.Function.prototype.toString;
                return {
                    headlessUa: navigator.userAgent.includes('HeadlessChrome'),
                    webdriver: navigator.webdriver,
                    toStringNative: xToString.call(Function.prototype.toString).includes('[native code]'),
                    permQueryNative: xToString.call(Permissions.prototype.query).includes('[native code]'),
                };
            })()""")
            assert res["headlessUa"] is False
            assert res["webdriver"] is False
            assert res["toStringNative"] is True
            assert res["permQueryNative"] is True

    asyncio.run(_run())


def test_stealth_invalid_mode_raises_value_error() -> None:
    async def _run() -> None:
        with pytest.raises(ValueError):
            await best_driver.start(headless=True, stealth="invalid_mode")  # type: ignore[arg-type]

    asyncio.run(_run())


def test_stealth_evaluate_isolated_world_bypasses_main_world_traps(server_url: str) -> None:
    async def _run() -> None:
        async with await best_driver.start(headless=True, stealth="standard") as browser:
            tab = await browser.get(server_url + "/")
            # Page installs a Rebrowser-style main-world trap on document.getElementsByClassName & a main-world global
            await tab.evaluate("""(() => {
                window.__mainWorldSecret = 'page-only';
                window.__trapTriggered = 0;
                const orig = Document.prototype.getElementsByClassName;
                Document.prototype.getElementsByClassName = function(...args) {
                    window.__trapTriggered += 1;
                    return orig.apply(this, args);
                };
            })()""")

            # 1. Isolated world shares the real DOM, cannot see main-world globals, and does NOT trigger the trap
            iso = await tab.evaluate("""(() => ({
                hasH1: Boolean(document.querySelector('h1')),
                byClassLen: document.getElementsByClassName('nonexistent').length,
                seesMainSecret: typeof window.__mainWorldSecret !== 'undefined',
            }))()""", isolated=True)
            assert iso["hasH1"] is True
            assert iso["byClassLen"] == 0
            assert iso["seesMainSecret"] is False
            assert await tab.evaluate("window.__trapTriggered") == 0

            # 2. Main world evaluate (default isolated=False) still accesses main-world globals normally
            assert await tab.evaluate("window.__mainWorldSecret") == "page-only"
            await tab.evaluate("document.getElementsByClassName('nonexistent').length")
            assert await tab.evaluate("window.__trapTriggered") == 1

    asyncio.run(_run())


def test_stealth_hide_window_win32_headful_visible_and_screenshots(server_url: str) -> None:
    import sys

    if sys.platform != "win32":
        pytest.skip("hide_window Win32 cloak is Windows-only")

    async def _run() -> None:
        async with await best_driver.start(
            headless=False,
            hide_window=True,
            stealth="standard",
        ) as browser:
            tab = await browser.get(server_url + "/", wait_until="load")
            res = await tab.evaluate("""(async () => {
                const rafFrames = await new Promise(resolve => {
                    let n = 0;
                    const t0 = performance.now();
                    function step() {
                        n++;
                        if (performance.now() - t0 >= 250) resolve(n);
                        else requestAnimationFrame(step);
                    }
                    requestAnimationFrame(step);
                });
                return {
                    vis: document.visibilityState,
                    hidden: document.hidden,
                    rafFrames,
                    screenX: window.screenX,
                    screenY: window.screenY,
                    outer: [window.outerWidth, window.outerHeight],
                    inner: [window.innerWidth, window.innerHeight],
                    ua: navigator.userAgent,
                    webdriver: navigator.webdriver,
                };
            })()""")
            png = await tab.screenshot()
            assert res["vis"] == "visible"
            assert res["hidden"] is False
            assert res["rafFrames"] >= 5, res
            assert res["screenX"] > -1000 and res["screenY"] > -1000, res
            assert res["outer"][0] >= res["inner"][0] and res["outer"][1] >= res["inner"][1], res
            assert "HeadlessChrome" not in res["ua"]
            assert res["webdriver"] is False
            assert png[:8] == b"\x89PNG\r\n\x1a\n" and len(png) > 2000

        # Also verify explicit --window-position is preserved (not snapped to 10,10)
        async with await best_driver.start(
            headless=False,
            hide_window=True,
            extra_args=["--window-position=180,140"],
        ) as positioned:
            ptab = await positioned.get(server_url + "/", wait_until="load")
            pos = await ptab.evaluate("[window.screenX, window.screenY]")
            assert pos == [180, 140], pos

        # Also verify BrowserPool(hide_window=True) auto-defaults headless=False and works cleanly
        async def _check_title(tab: best_driver.Tab, path: str) -> str:
            await tab.get(server_url + path, wait_until="load")
            assert await tab.evaluate("document.visibilityState") == "visible"
            return await tab.title()

        titles = await best_driver.run_parallel(["/", "/"], _check_title, concurrency=2, hide_window=True)
        assert len(titles) == 2 and all(titles)

    asyncio.run(_run())
