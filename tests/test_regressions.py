"""Targeted regression tests covering Rust CDP, stealth, locator, network, tracing, and cleanup bug fixes."""

from __future__ import annotations

import asyncio
import time
from pathlib import Path

import pytest
import best_driver
from best_driver.cleanup import _extract_profile_dir
from best_driver.events import _RUNTIME_REFS
from best_driver.network import _CONTROLLERS, _HAR_RECORDERS, _split_proxy_creds
from best_driver.tracing import _TRACERS, render_trace_html


def test_proxy_creds_password_with_at_sign() -> None:
    assert _split_proxy_creds("http://alice:p@ss@1.2.3.4:8080") == ("alice", "p@ss")
    assert _split_proxy_creds("socks5://user:a:b@c@10.0.0.1:1080") == ("user", "a:b@c")
    assert _split_proxy_creds("http://1.2.3.4:8080") is None
    assert _split_proxy_creds(None) is None


def test_cleanup_extract_profile_dir_preserves_spaces() -> None:
    cmd = '"/usr/bin/chrome" "--user-data-dir=/tmp/my user dir/best_driver_profile_abc123" --headless=new'
    extracted = _extract_profile_dir(cmd)
    assert extracted is not None
    assert extracted.endswith("best_driver_profile_abc123")
    assert "my user dir" in extracted.lower()


def test_trace_html_xss_escape_unit_and_browser(server_url: str, tmp_path: Path) -> None:
    malicious_trace = {
        "tool": "best-driver",
        "version": "0.4.0",
        "started_at": '2026-01-01<script>window.__xss=1</script>',
        "duration_ms": 12.5,
        "event_count": 2,
        "snapshot_count": 1,
        "events": [
            {
                "t_ms": 1.0,
                "kind": "console",
                "title": '<img src=x onerror="window.__xss=2">',
                "detail": '</script><script>window.__xss=3</script>\u2028ok',
            },
            {
                "t_ms": 2.0,
                "kind": "snapshot",
                "title": "<b>snap</b>",
                "detail": "safe",
                "snapshot_idx": 0,
            },
        ],
        "snapshots": [
            {
                "t_ms": 2.0,
                "label": '<img src=x onerror="window.__xss=4">',
                "url": "https://example.com/?a=<script>",
                "title": "<em>Title</em>",
                "image_jpeg_b64": "",
            }
        ],
    }
    html = render_trace_html(malicious_trace)
    assert "</script><script>window.__xss" not in html
    out_file = tmp_path / "xss_trace.html"
    out_file.write_text(html, encoding="utf-8")

    async def _run() -> None:
        async with await best_driver.start(headless=True) as browser:
            tab = await browser.get(out_file.as_uri())
            xss = await tab.evaluate("window.__xss ?? null")
            assert xss is None
            ev_text = await tab.evaluate("document.getElementById('events').textContent")
            assert '<img src=x onerror="window.__xss=2">' in ev_text

    asyncio.run(_run())


def test_stealth_permission_status_and_aggressive_canvas_args(server_url: str) -> None:
    async def _run() -> None:
        async with await best_driver.start(headless=True, stealth="standard") as browser:
            tab = await browser.get(server_url + "/")
            res = await tab.evaluate("""(async () => {
                const st = await navigator.permissions.query({ name: 'notifications' });
                return {
                    isPermStatus: st instanceof PermissionStatus,
                    hasAddListener: typeof st.addEventListener === 'function',
                    pluginsIterable: Array.isArray(Array.from(navigator.plugins)),
                    outerFitsScreen: !screen.width || window.outerWidth <= screen.width,
                };
            })()""")
            assert res["isPermStatus"] is True
            assert res["hasAddListener"] is True
            assert res["pluginsIterable"] is True
            assert res["outerFitsScreen"] is True

        async with await best_driver.start(headless=True, stealth="aggressive") as browser:
            tab = await browser.get(server_url + "/")
            px = await tab.evaluate("""(() => {
                const c = document.createElement('canvas');
                c.width = 20; c.height = 20;
                const ctx = c.getContext('2d');
                ctx.fillStyle = '#336699';
                ctx.fillRect(0, 0, 20, 20);
                const img = ctx.getImageData(0, 0, 20, 20, { colorSpace: 'srgb' });
                return img.data.length;
            })()""")
            assert px == 20 * 20 * 4

    asyncio.run(_run())


def test_locator_dedup_closed_shadow_label_mixed_child_and_aria_checkbox(server_url: str) -> None:
    async def _run() -> None:
        async with await best_driver.start(headless=True) as browser:
            tab = await browser.get(server_url + "/")

            # 1. Closed shadow DOM label: + click_text() + explicit role="presentation" suppression
            await tab.get_by_label("Shadow Secret").fill("PIN-777")
            assert await tab.get_by_placeholder("Secret Code").value() == "PIN-777"
            links = await tab.locator("#closed-host").locator("role:link").all(timeout_ms=300)
            assert len(links) == 0
            await tab.click_text("Verify Human", exact=True, timeout_ms=5000)
            assert await tab.evaluate("window.__csClicked === true") is True

            # 1B. set_user_agent strips duplicate ;q= weights cleanly
            await tab.set_user_agent("TestUA/1.0", accept_language="fr-FR,fr;q=0.9", platform="Linux x86_64")
            nav_lang = await tab.evaluate("navigator.language")
            assert nav_lang == "fr-FR"

            # 2. Chained locator deduplication across nested ancestors (strict=True must pass!)
            await tab.evaluate("""(() => {
                const wrap = document.createElement('div');
                wrap.className = 'nest';
                wrap.innerHTML = '<div class="nest"><button id="unique-nested">OnlyOne</button></div>';
                document.body.appendChild(wrap);
            })()""")
            loc = tab.locator(".nest").locator("#unique-nested").with_strict(True)
            assert await loc.count() == 1
            assert await loc.text() == "OnlyOne"

            # 3. Mixed comma child locator with role: / label: / text=:
            mixed = tab.locator("#login-form").locator("#nope, role:button[name='Sign In' exact]")
            assert await mixed.text() == "Sign In"

            # 4. Custom ARIA checkbox respects aria-checked="true" in tab.check() / uncheck()
            await tab.evaluate("""(() => {
                const cb = document.createElement('div');
                cb.id = 'aria-cb';
                cb.setAttribute('role', 'checkbox');
                cb.setAttribute('aria-checked', 'true');
                cb.style.cssText = 'width:40px;height:40px;background:#ccc;';
                cb.onclick = () => {
                    const cur = cb.getAttribute('aria-checked') === 'true';
                    cb.setAttribute('aria-checked', cur ? 'false' : 'true');
                };
                document.body.appendChild(cb);
            })()""")
            await tab.check("#aria-cb")  # Already aria-checked="true" -> must NOT toggle off
            assert await tab.attr("#aria-cb", "aria-checked") == "true"
            await tab.uncheck("#aria-cb")
            assert await tab.attr("#aria-cb", "aria-checked") == "false"

            # 5. FrameLocator press_key + scrolled iframe element screenshot
            fl = tab.frame_locator("#reloading-frame")
            iframe_tab = await tab.iframe("#reloading-frame")
            await tab.evaluate("document.body.style.height = '2400px'; window.scrollTo(0, 200);")
            shot = await iframe_tab.screenshot(selector="#f-btn")
            assert shot.startswith(b"\x89PNG")
            await fl.locator("#f-btn").press_key("Enter")

            # 6. tab.swipe() drags native <input type="range"> cleanly (buttons=1 + button="left")
            await tab.evaluate("""(() => {
                window.scrollTo(0, 0);
                const r = document.createElement('input');
                r.id = 'range-test';
                r.type = 'range';
                r.min = '0'; r.max = '100'; r.value = '0';
                r.style.cssText = 'position:fixed;top:20px;left:20px;width:200px;height:24px;z-index:9999;';
                document.body.appendChild(r);
            })()""")
            rng = await tab.ele("#range-test")
            assert rng is not None
            b = rng.rect
            await tab.swipe(b["x"] + 8, b["y"] + b["height"] / 2, b["x"] + b["width"] * 0.85, b["y"] + b["height"] / 2)
            assert int(await tab.value("#range-test") or "0") >= 60

    asyncio.run(_run())


def test_event_stream_wakeup_console_str_filter_popups_context_cookies_and_eviction(
    server_url: str,
) -> None:
    async def _run() -> None:
        async with await best_driver.start(headless=True) as browser:
            tab = await browser.get(server_url + "/")

            # 1. PyEventStream.close() wakes blocked next() immediately (< 0.5s, not hanging)
            stream = tab._event_stream(["Page.javascriptDialogOpening"])
            t0 = time.monotonic()

            async def _close_soon() -> None:
                await asyncio.sleep(0.08)
                stream.close()

            closer = asyncio.create_task(_close_soon())
            ev = await stream.next()
            await closer
            assert ev is None
            assert (time.monotonic() - t0) < 0.8

            # 2. ConsoleStream(types="warn") single-string filter + sync close() releases Runtime.enable
            cstream = tab.listen_console(types="warn")
            await cstream._ensure_started()
            await tab.evaluate("console.log('ignored_log'); console.warn('caught_warn');")
            msg = await cstream.next(timeout_ms=3000)
            assert msg is not None and msg.type == "warning" and "caught_warn" in msg.text
            cstream.close()
            await asyncio.sleep(0.1)
            assert tab.session_id not in _RUNTIME_REFS
            # Confirm Runtime.disable restored zero-trap stealth
            trapped = await tab.evaluate("""(() => {
                let hit = false;
                const e = new Error();
                Object.defineProperty(e, 'stack', { get() { hit = true; return ''; } });
                console.debug(e);
                return hit;
            })()""")
            assert trapped is False

            # 3. set_cookies ignores None/null optional fields + wait_for_response sets base64_encoded=False for UTF-8
            await tab.set_cookies(
                [
                    {
                        "name": "null_fields_ok",
                        "value": "v1",
                        "domain": "127.0.0.1",
                        "expires": None,
                        "secure": None,
                        "httpOnly": None,
                        "sameSite": None,
                    }
                ]
            )
            cookies = await tab.get_cookies()
            assert any(c.get("name") == "null_fields_ok" for c in cookies)

            wfut = asyncio.ensure_future(tab.wait_for_response("*/api/data?b64check=1", timeout_ms=5000))
            await asyncio.sleep(0.05)
            await tab.fetch(server_url + "/api/data?b64check=1")
            wres = await wfut
            assert wres["base64_encoded"] is False

            # 4. scroll_down(NaN) raises ValueError instead of looping forever
            with pytest.raises(ValueError):
                await tab.scroll_down(float("nan"))

            # 5. browser.new_tab() must NOT falsely trigger popup stream; real popup emits once;
            #    and JS window.close() auto-evicts Python route/HAR/tracer controllers
            async with tab.listen_popups() as pstream:
                extra = await browser.new_tab(server_url + "/popup")
                await asyncio.sleep(0.15)
                await tab.click("#popup-link")
                pop = await pstream.next(timeout_ms=5000)
                assert pop is not None and pop.target_id != extra.target_id
                # No duplicate popup event for the same target
                dup = await pstream.next(timeout_ms=300)
                assert dup is None

                pop_sid = pop.session_id
                await pop.record_har()
                await pop.start_tracing(screenshots=False)
                assert pop_sid in _HAR_RECORDERS and pop_sid in _TRACERS
                t_close = time.monotonic()
                try:
                    await pop.evaluate("window.close()")
                except RuntimeError:
                    pass
                assert (time.monotonic() - t_close) < 3.0
                await asyncio.sleep(0.25)
                assert pop_sid not in _HAR_RECORDERS
                assert pop_sid not in _TRACERS
                assert pop_sid not in _CONTROLLERS
                await extra.close()

            # 6. browser.tabs() preserves isolated BrowserContext.context_id
            async with await browser.new_context() as ctx:
                ctab = await ctx.get(server_url + "/")
                all_tabs = await browser.tabs()
                matched = [t for t in all_tabs if t.target_id == ctab.target_id]
                assert len(matched) == 1
                assert matched[0].context_id == ctx.context_id

            # 7. HarRecorder stop_har() flushes immediately without manual sleep
            await tab.record_har()
            await tab.fetch(server_url + "/api/data?har_flush=1")
            await tab.fetch(server_url + "/api/data?har_flush=2")
            har = await tab.stop_har()
            urls = [e["request"]["url"] for e in har["log"]["entries"]]
            assert any("har_flush=1" in u for u in urls) and any("har_flush=2" in u for u in urls)

    asyncio.run(_run())


def test_cross_origin_oopif_interaction_screenshot_and_close_guard(server_url: str) -> None:
    """Cross-origin iframe (`127.0.0.1` -> `localhost`) OOPIF text, click, fill, screenshot & close guard."""
    port = server_url.rsplit(":", 1)[-1]

    async def _run() -> None:
        async with await best_driver.start(headless=True, extra_args=["--site-per-process"]) as browser:
            tab = await browser.get(server_url + "/")
            await tab.evaluate(
                f"""(() => {{
                    const ifr = document.createElement('iframe');
                    ifr.id = 'oopif-frame';
                    ifr.src = 'http://localhost:{port}/frame/oopif';
                    ifr.style.cssText = 'display:block;width:300px;height:140px;margin-top:20px;';
                    document.body.appendChild(ifr);
                }})()"""
            )
            fl = tab.frame_locator("#oopif-frame")
            assert await fl.locator("#f-ver").text(timeout_ms=8000) == "Frame oopif"
            await fl.locator("#f-btn").click(timeout_ms=8000)
            assert await fl.locator("#f-out").text(timeout_ms=5000) == "clicked-oopif"

            # Screenshot on OOPIF iframe + element must delegate to top-level target without -32000 error
            f_tab = await tab.iframe("#oopif-frame")
            el_png = await fl.locator("#f-btn").screenshot(timeout_ms=5000)
            frame_png = await f_tab.screenshot()
            assert el_png.startswith(b"\x89PNG") and frame_png.startswith(b"\x89PNG")

            # close() on OOPIF handle must raise ValueError cleanly
            with pytest.raises(ValueError):
                await f_tab.close()

    asyncio.run(_run())


def test_round3_spa_sr_only_crlf_shadow_upload_and_parallel_tabs(server_url: str, tmp_path: Path) -> None:
    """Covers Round 3 fixes: SPA pushState back/forward, sr-only checkbox label fallback,
    Windows CRLF + Tab in type_text/send_keys, wait_for_text closed Shadow DOM,
    upload_file([]) clearing, and concurrent asyncio.gather new_tab() without debugger deadlock."""

    async def _run() -> None:
        async with await best_driver.start(headless=True) as browser:
            tab = await browser.get(server_url + "/")

            # 1. SPA history.pushState back()/forward() must return immediately (not hang for timeout_ms)
            await tab.evaluate("history.pushState({}, '', '/spa-a'); history.pushState({}, '', '/spa-b');")
            t0 = time.monotonic()
            assert await tab.back(timeout_ms=4000) is True
            assert (time.monotonic() - t0) < 2.0
            assert "/spa-a" in await tab.url()
            t1 = time.monotonic()
            assert await tab.forward(timeout_ms=4000) is True
            assert (time.monotonic() - t1) < 2.0
            assert "/spa-b" in await tab.url()

            # Inject widgets for checks 2–5
            await tab.evaluate(
                """(() => {
                    const box = document.createElement('div');
                    box.innerHTML = `
                        <label for="sr-cb" style="display:inline-block;padding:8px 14px;cursor:pointer;">
                            <input id="sr-cb" type="checkbox" style="position:absolute;width:1px;height:1px;opacity:0;overflow:hidden;clip:rect(0,0,0,0);" />
                            Accept SR Terms
                        </label>
                        <input id="tab-a" type="text" />
                        <input id="tab-b" type="text" />
                        <textarea id="crlf-box"></textarea>
                        <input id="up-multi" type="file" multiple />
                        <div id="closed-text-host"></div>
                    `;
                    document.body.appendChild(box);
                })()"""
            )

            # 2. Tailwind sr-only checkbox works via tab.check() and get_by_label().check()/uncheck()
            await tab.check("#sr-cb", timeout_ms=3000)
            assert await tab.evaluate("document.getElementById('sr-cb').checked") is True
            await tab.get_by_label("Accept SR Terms").uncheck(timeout_ms=3000)
            assert await tab.evaluate("document.getElementById('sr-cb').checked") is False
            await tab.get_by_label("Accept SR Terms").check(timeout_ms=3000)
            assert await tab.evaluate("document.getElementById('sr-cb').checked") is True

            # 3. Windows CRLF (\r\n) produces single newline and \t moves focus via Tab key
            await tab.send_keys("#crlf-box", "A\r\nB\r\nC", clear=True, delay_ms=2)
            assert await tab.value("#crlf-box") == "A\nB\nC"
            await tab.focus("#tab-a")
            await tab.type_text("one\ttwo", delay_ms=2)
            assert await tab.value("#tab-a") == "one"
            assert await tab.value("#tab-b") == "two"

            # 4. wait_for_text() pierces #shadow-root (closed)
            await tab.evaluate(
                """(() => {
                    setTimeout(() => {
                        const sr = document.getElementById('closed-text-host').attachShadow({ mode: 'closed' });
                        sr.innerHTML = '<p>ASYNC_CLOSED_TEXT_OK</p>';
                    }, 120);
                })()"""
            )
            await tab.wait_for_text("ASYNC_CLOSED_TEXT_OK", timeout_ms=3000)

            # 5. upload_file(selector, []) clears previously selected files and fires change
            f1 = tmp_path / "f1.txt"
            f2 = tmp_path / "f2.txt"
            f1.write_text("one", encoding="utf-8")
            f2.write_text("two", encoding="utf-8")
            await tab.evaluate("window.__upCh = 0; document.getElementById('up-multi').addEventListener('change', () => window.__upCh++);")
            await tab.upload_file("#up-multi", [f1, f2])
            assert await tab.evaluate("document.getElementById('up-multi').files.length") == 2
            await tab.upload_file("#up-multi", [])
            assert await tab.evaluate("document.getElementById('up-multi').files.length") == 0
            assert await tab.evaluate("window.__upCh") >= 2

            # 6. Concurrent asyncio.gather new_tab() stress (no per-session waitingForDebugger deadlock)
            for _ in range(3):
                tabs = await asyncio.wait_for(
                    asyncio.gather(
                        browser.new_tab(server_url + "/"),
                        browser.new_tab(server_url + "/popup"),
                        browser.new_tab(server_url + "/"),
                    ),
                    timeout=15.0,
                )
                titles = await asyncio.gather(*(t.title() for t in tabs))
                assert len(titles) == 3 and all(isinstance(s, str) for s in titles)
                await asyncio.gather(*(t.close() for t in tabs))

    asyncio.run(_run())
