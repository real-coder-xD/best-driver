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


def test_stealth_isolated_init_script_and_visual_overlays_level1_and_level2(server_url: str) -> None:
    """Verifies:
    - Level 1: `add_init_script(..., isolated=True, world_name=...)` runs before page scripts inside
      an isolated V8 world (invisible to Main World), shares state with `evaluate(..., world_name=...)`,
      and `highlight(..., mode="shadow")` + `draw_hud(...)` mount inside a Closed `#shadow-root`
      with `pointer-events: none` and clean removal via `clear_overlay("shadow")`.
    - Level 2: `highlight(..., mode="cdp")` highlights both selectors (including Closed Shadow DOM)
      and `(x, y, width, height)` rects with **zero DOM mutations** (`MutationObserver` count == 0),
      and cleans up via `clear_overlay("cdp")`.
    """

    async def _run() -> None:
        async with await best_driver.start(headless=True, stealth="standard") as browser:
            tab = await browser.main_tab()
            # Level 1 Foundation: isolated init script persists across navigations in named world
            script_id = await tab.add_init_script(
                "globalThis.__isoInitToken = 'stealth_world_ok';",
                isolated=True,
                world_name="my_stealth_world",
            )
            assert isinstance(script_id, str) and len(script_id) > 0

            await tab.get(server_url + "/", wait_until="load")

            # Main World MUST NOT see the isolated world variable
            assert await tab.evaluate("typeof window.__isoInitToken") == "undefined"
            # Matching named isolated world DOES see it
            assert (
                await tab.evaluate("globalThis.__isoInitToken", isolated=True, world_name="my_stealth_world")
                == "stealth_world_ok"
            )

            # Set up a DOM MutationObserver + visible target button + Closed Shadow DOM target
            await tab.evaluate("""(() => {
                const btn = document.createElement('button');
                btn.id = 'hl-btn';
                btn.textContent = 'Target Button';
                btn.style.cssText = 'position:fixed;left:40px;top:40px;width:160px;height:40px;';
                document.body.appendChild(btn);

                const shHost = document.createElement('div');
                shHost.id = 'closed-hl-host';
                const sh = shHost.attachShadow({ mode: 'closed' });
                const inner = document.createElement('button');
                inner.id = 'closed-hl-btn';
                inner.textContent = 'Inside Closed Shadow';
                inner.style.cssText = 'position:fixed;left:40px;top:110px;width:180px;height:36px;';
                sh.appendChild(inner);
                document.body.appendChild(shHost);

                window.__domMutations = 0;
                const mo = new MutationObserver((list) => { window.__domMutations += list.length; });
                mo.observe(document.documentElement, { childList: true, subtree: true, attributes: true });
            })()""")

            # ── Level 2: CDP Overlay (ZERO DOM nodes, ZERO JS) ──
            await tab.highlight("#hl-btn", mode="cdp", color="#38bdf844", outline_color="#38bdf8")
            await tab.highlight("#closed-hl-btn", mode="cdp")  # pierces Closed Shadow DOM!
            await tab.highlight((20, 20, 220, 80), mode="cdp", color="rgba(52,211,153,0.25)")
            await tab.highlight({"x": 30, "y": 30, "width": 100, "height": 50}, mode="cdp", duration_ms=120)
            await tab.sleep(0.18)
            assert await tab.evaluate("window.__domMutations") == 0
            await tab.clear_overlay("cdp")
            assert await tab.evaluate("window.__domMutations") == 0

            # ── Level 1: Isolated World + Closed `#shadow-root` (60fps smooth, rich HUD & labels) ──
            before_children = await tab.evaluate("document.documentElement.children.length")
            await tab.highlight(
                "#hl-btn",
                mode="shadow",
                label="CLICK TARGET",
                color="rgba(56,189,248,0.25)",
                outline_color="#38bdf8",
            )
            await tab.highlight((240, 40, 140, 40), mode="shadow", label="RECT BOX", duration_ms=100)
            await tab.draw_hud("RUNNING: 2 tasks", position="top-right")
            await tab.draw_hud(
                "<b>HTML</b> HUD",
                html=True,
                position="bottom-left",
                theme="glass",
                accent="#34d399",
                style={"font-size": "15px"},
            )
            await tab.toast("Step 1 ok", level="info", theme="dark", duration_ms=0, position="bottom-right")
            await tab.toast("Login done", level="success", theme="light", duration_ms=150, position="bottom-right")
            await tab.toast("Rate limit", level="warn", theme="glass", duration_ms=0, position="bottom-right")
            await tab.toast("Minimal note", level="info", theme="minimal", icon="", duration_ms=0, position="bottom-right")
            await tab.toast(
                "Neon custom",
                level="error",
                theme="neon",
                accent="#a855f7",
                icon="★",
                style={"border-radius": "14px", "letter-spacing": "0.5px"},
                duration_ms=0,
                position="bottom-right",
            )

            # Verify stacked toasts & themed HUD computed styles via adoptedStyleSheets (no inline style attributes)
            toast_count_before = await tab.evaluate(
                "globalThis.__bdOverlay.toasts.br.children.length",
                isolated=True,
                world_name="__bd_overlay",
            )
            assert toast_count_before == 5
            style_check = await tab.evaluate(
                """(() => {
                    const lastToast = globalThis.__bdOverlay.toasts.br.lastElementChild;
                    const hud = globalThis.__bdOverlay.hud;
                    return {
                        toastRadius: getComputedStyle(lastToast).borderTopLeftRadius,
                        toastInlineStyle: lastToast.getAttribute('style'),
                        hudFontSize: getComputedStyle(hud).fontSize,
                        hudInlineStyle: hud.getAttribute('style'),
                    };
                })()""",
                isolated=True,
                world_name="__bd_overlay",
            )
            assert style_check["toastRadius"] == "14px"
            assert style_check["toastInlineStyle"] is None
            assert style_check["hudFontSize"] == "15px"
            assert style_check["hudInlineStyle"] is None
            await tab.sleep(0.45)
            toast_count_after = await tab.evaluate(
                "globalThis.__bdOverlay.toasts.br.children.length",
                isolated=True,
                world_name="__bd_overlay",
            )
            assert toast_count_after == 4

            # Verify host is opaque Closed Shadow DOM (host.shadowRoot === null in Main World),
            # has zero attributes (no id/class/style fingerprint), and pointer-events pass straight through to #hl-btn!
            probe = await tab.evaluate("""(() => {
                const kids = Array.from(document.documentElement.children);
                const host = kids[kids.length - 1];
                const hit = document.elementFromPoint(80, 60);
                return {
                    count: kids.length,
                    shadowRoot: host.shadowRoot,
                    id: host.id,
                    cls: host.className,
                    attrCount: host.attributes.length,
                    styleAttr: host.getAttribute('style'),
                    hitId: hit ? hit.id : null,
                    mainWorldLeak: typeof window.__bdOverlay,
                };
            })()""")
            assert probe["count"] == before_children + 1
            assert probe["shadowRoot"] is None
            assert probe["id"] == "" and probe["cls"] == ""
            assert probe["attrCount"] == 0 and probe["styleAttr"] is None
            assert probe["hitId"] == "hl-btn"
            assert probe["mainWorldLeak"] == "undefined"

            # Verify clean removal leaves zero leftover DOM nodes
            await tab.clear_overlay("shadow")
            after_children = await tab.evaluate("document.documentElement.children.length")
            assert after_children == before_children

            # ── Strict CSP (`style-src 'none'`) + Live Scroll Tracking verification ──
            await tab.get(server_url + "/strict-csp", wait_until="load")
            await tab.highlight(
                "#scroll-target",
                mode="shadow",
                label="TRACKED",
                outline_color="#38bdf8",
            )
            await tab.draw_hud(
                "<span id='csp-span' style='color: rgb(52, 211, 153); font-weight: 700;'>CSP SAFE HUD</span>",
                html=True,
                theme="neon",
                accent="#34d399",
                style={"font-size": "16px"},
                position="top-right",
            )
            await tab.toast(
                "CSP SAFE TOAST",
                theme="light",
                style={"border-radius": "10px"},
                duration_ms=0,
                position="bottom-right",
            )

            before_scroll = await tab.evaluate(
                """(() => {
                    const el = document.getElementById('scroll-target');
                    const box = globalThis.__bdOverlay.layer.firstElementChild;
                    const hud = globalThis.__bdOverlay.hud;
                    const span = hud.querySelector('#csp-span');
                    const toast = globalThis.__bdOverlay.toasts.br.firstElementChild;
                    return {
                        elTop: el.getBoundingClientRect().top,
                        elWidth: el.getBoundingClientRect().width,
                        boxTop: box.getBoundingClientRect().top,
                        boxWidth: box.getBoundingClientRect().width,
                        boxBorder: getComputedStyle(box).borderTopWidth,
                        hudFont: getComputedStyle(hud).fontSize,
                        spanColor: span ? getComputedStyle(span).color : null,
                        spanInlineStyle: span ? span.getAttribute('style') : 'missing',
                        toastRadius: getComputedStyle(toast).borderTopLeftRadius,
                        trackerCount: globalThis.__bdOverlay.trackers.size,
                    };
                })()""",
                isolated=True,
                world_name="__bd_overlay",
            )
            assert abs(before_scroll["boxTop"] - before_scroll["elTop"]) <= 2.0, before_scroll
            assert abs(before_scroll["boxWidth"] - before_scroll["elWidth"]) <= 2.0, before_scroll
            assert before_scroll["boxBorder"] == "2px", before_scroll
            assert before_scroll["hudFont"] == "16px", before_scroll
            assert before_scroll["spanColor"] == "rgb(52, 211, 153)", before_scroll
            assert before_scroll["spanInlineStyle"] is None, before_scroll
            assert before_scroll["toastRadius"] == "10px", before_scroll
            assert before_scroll["trackerCount"] == 1, before_scroll

            # Trigger layout shift + element resize WITHOUT scrolling (verifies ResizeObserver tracking)
            await tab.evaluate("""(() => {
                const sp = document.getElementById('spacer-top');
                for (let i = 0; i < 6; i++) sp.appendChild(document.createElement('br'));
                document.getElementById('scroll-target').textContent = 'Much Wider Scroll Target Button Label';
            })()""")
            await tab.sleep(0.15)
            after_resize = await tab.evaluate(
                """(() => {
                    const el = document.getElementById('scroll-target');
                    const box = globalThis.__bdOverlay.layer.firstElementChild;
                    return {
                        elTop: el.getBoundingClientRect().top,
                        elWidth: el.getBoundingClientRect().width,
                        boxTop: box.getBoundingClientRect().top,
                        boxWidth: box.getBoundingClientRect().width,
                    };
                })()""",
                isolated=True,
                world_name="__bd_overlay",
            )
            assert after_resize["elTop"] > before_scroll["elTop"] + 40, (before_scroll, after_resize)
            assert after_resize["elWidth"] > before_scroll["elWidth"] + 40, (before_scroll, after_resize)
            assert abs(after_resize["boxTop"] - after_resize["elTop"]) <= 2.0, after_resize
            assert abs(after_resize["boxWidth"] - after_resize["elWidth"]) <= 2.0, after_resize

            # Scroll page by 200px and verify shadow highlight tracks `#scroll-target` live
            await tab.evaluate("window.scrollTo(0, 200)")
            await tab.sleep(0.15)
            after_scroll = await tab.evaluate(
                """(() => {
                    const el = document.getElementById('scroll-target');
                    const box = globalThis.__bdOverlay.layer.firstElementChild;
                    return {
                        scrollY: window.scrollY,
                        elTop: el.getBoundingClientRect().top,
                        boxTop: box.getBoundingClientRect().top,
                    };
                })()""",
                isolated=True,
                world_name="__bd_overlay",
            )
            assert after_scroll["scrollY"] >= 150, after_scroll
            assert abs(after_scroll["boxTop"] - after_scroll["elTop"]) <= 2.0, after_scroll
            assert abs((after_resize["boxTop"] - after_scroll["boxTop"]) - after_scroll["scrollY"]) <= 3.0, (
                after_resize,
                after_scroll,
            )

            await tab.clear_overlay("shadow")
            assert await tab.evaluate("globalThis.__bdOverlay === null", isolated=True, world_name="__bd_overlay") is True

            # Invalid mode / level / position / theme / style raise ValueError
            with pytest.raises(ValueError):
                await tab.highlight("#scroll-target", mode="invalid")  # type: ignore[arg-type]
            with pytest.raises(ValueError):
                await tab.draw_hud("x", position="center")  # type: ignore[arg-type]
            with pytest.raises(ValueError):
                await tab.draw_hud("x", theme="retro")  # type: ignore[arg-type]
            with pytest.raises(ValueError):
                await tab.draw_hud("x", style=123)  # type: ignore[arg-type]
            with pytest.raises(ValueError):
                await tab.toast("x", level="fatal")  # type: ignore[arg-type]
            with pytest.raises(ValueError):
                await tab.toast("x", position="center")  # type: ignore[arg-type]
            with pytest.raises(ValueError):
                await tab.toast("x", theme="retro")  # type: ignore[arg-type]

    asyncio.run(_run())
