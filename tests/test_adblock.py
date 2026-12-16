"""End-to-end & stress tests for the native Rust adblock engine.

Covers:
- EasyList/uBO network blocking, @@ exceptions, $redirect surrogates, $removeparam, $subdocument
- Cosmetic filtering (domain-specific, generic class/id, #@# exceptions, $generichide, strict CSP)
- Scriptlets (set-constant, json-prune on JSON.parse & Response.prototype.json)
- Cross-host click & HTTP 302 redirect cosmetic fallback
- Coexistence with `tab.route()`, live-page `set_adblock(True)`, context `adblock=False`, `allow_domains`
- Per-browser stats isolation, stealth parity, error handling, 8-tab concurrency burst, and auth proxy + adblock
"""

from __future__ import annotations

import asyncio
import base64
import http.server
import json
import threading
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any, Iterator, List

import pytest

import best_driver


class _AdblockFixtureHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, format: str, *args: Any) -> None:
        return

    def do_GET(self) -> None:
        host_hdr = self.headers.get("Host", "")
        if ":" in host_hdr:
            port = host_hdr.split(":")[1]
        elif isinstance(self.server, http.server.HTTPServer):
            port = str(self.server.server_port)
        else:
            port = ""

        if self.path == "/page":
            html = f"""<!doctype html>
<html>
<head>
  <title>Adblock E2E</title>
  <script>
    window.__preScriptletSeen = window.__bdTestConst;
  </script>
</head>
<body>
  <div id="ad-generic" class="ad-banner">Generic Ad</div>
  <div id="ad-generic-2" class="ad-container">Generic Ad 2</div>
  <div id="ad-domain" class="local-promo">Domain Promo</div>
  <div id="real-content">Real Content</div>

  <a id="to-localhost" href="http://localhost:{port}/localhost-page">Go Localhost</a>
  <a id="to-redirect" href="/redirect-to-localhost">Redirect Localhost</a>

  <script src="/ads/banner.js"></script>
  <script src="/ads/surrogate.js"></script>
  <script src="/ok/app.js"></script>
</body>
</html>""".encode("utf-8")
            self._send(200, "text/html; charset=utf-8", html)

        elif self.path == "/localhost-page":
            html = """<!doctype html>
<html>
<head><title>Localhost Target</title></head>
<body>
  <div id="lh-domain-ad" class="lh-only-ad">Localhost Ad</div>
  <div id="lh-generic-ad" class="ad-banner">Generic Ad</div>
  <div id="lh-real">Localhost Real</div>
</body>
</html>""".encode("utf-8")
            self._send(200, "text/html; charset=utf-8", html)

        elif self.path == "/redirect-to-localhost":
            self.send_response(302)
            self.send_header("Location", f"http://localhost:{port}/localhost-page")
            self.send_header("Content-Length", "0")
            self.end_headers()

        elif self.path == "/strict-csp":
            html = """<!doctype html>
<html>
<head><title>Strict CSP</title></head>
<body>
  <div id="csp-ad" class="ad-banner">CSP Ad</div>
  <div id="csp-domain" class="local-promo">CSP Domain Ad</div>
  <div id="csp-ok">Safe Content</div>
</body>
</html>""".encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Security-Policy", "default-src 'self'; style-src 'none';")
            self.send_header("Content-Length", str(len(html)))
            self.end_headers()
            self.wfile.write(html)

        elif self.path == "/iframes":
            html = """<!doctype html>
<html>
<head><title>Iframe Blocking</title></head>
<body>
  <iframe id="ad-frame" src="/ads/adframe.html"></iframe>
  <iframe id="ok-frame" src="/ok/frame.html"></iframe>
</body>
</html>""".encode("utf-8")
            self._send(200, "text/html; charset=utf-8", html)

        elif self.path == "/ads/adframe.html":
            self._send(
                200,
                "text/html; charset=utf-8",
                b"<!doctype html><html><body><div id='adframe-loaded'>ADFRAME</div></body></html>",
            )

        elif self.path == "/ok/frame.html":
            self._send(
                200,
                "text/html; charset=utf-8",
                b"<!doctype html><html><body><div id='okframe-loaded'>OKFRAME</div></body></html>",
            )

        elif self.path == "/json-prune-page":
            html = """<!doctype html>
<html>
<head><title>JSON Prune</title></head>
<body>
  <script>
    window.__parsedSync = JSON.parse('{"adPlacements":[1,2],"video":"ok"}');
  </script>
</body>
</html>""".encode("utf-8")
            self._send(200, "text/html; charset=utf-8", html)

        elif self.path == "/api/player":
            payload = json.dumps({"adPlacements": ["preroll"], "video": "ready"}).encode("utf-8")
            self._send(200, "application/json", payload)

        elif self.path == "/social-feed":
            html = """<!doctype html>
<html>
<head><title>Social Feed Fixture</title></head>
<body>
  <div id="sponsored-article" role="article">
    <a href="/ads/about/?id=999">Sponsored</a>
    <p>Buy Product</p>
  </div>
  <div id="organic-article" role="article">
    <a href="/user/alice/posts/1">Alice</a>
    <p>Hello Friends</p>
  </div>
  <script>
    const rawGraphql = JSON.stringify({
      data: {
        viewer: {
          news_feed: {
            edges: [
              { category: "ORGANIC", node: { id: "post_1", text: "Friend update" } },
              { category: "SPONSORED", node: { id: "ad_1", text: "Sponsored 1" } },
              { category: "ORGANIC", node: { id: "ad_2", comet_sections: { content: { story: { sponsored_data: { ad_id: "55" } } } } } },
              { category: "ORGANIC", node: { id: "post_2", text: "Second organic" } }
            ],
            page_info: { end_cursor: "CUR_123", has_next_page: true }
          }
        }
      }
    });
    window.__feedParsed = JSON.parse(rawGraphql);
  </script>
</body>
</html>""".encode("utf-8")
            self._send(200, "text/html; charset=utf-8", html)

        elif self.path == "/burst":
            scripts = []
            for i in range(15):
                scripts.append(f'<script src="/ads/burst_{i}.js"></script>')
                scripts.append(f'<script src="/ok/burst_{i}.js"></script>')
            html = (
                "<!doctype html><html><head><title>Burst</title>"
                "<script>window.__okCount = 0; window.__adCount = 0;</script>"
                "</head><body>"
                + "".join(scripts)
                + "</body></html>"
            ).encode("utf-8")
            self._send(200, "text/html; charset=utf-8", html)

        elif self.path.startswith("/ads/burst_") and self.path.endswith(".js"):
            self._send(200, "application/javascript", b"window.__adCount = (window.__adCount||0) + 1;")

        elif self.path.startswith("/ok/burst_") and self.path.endswith(".js"):
            self._send(200, "application/javascript", b"window.__okCount = (window.__okCount||0) + 1;")

        elif self.path == "/stealth-page":
            html = """<!doctype html>
<html>
<head>
  <title>Stealth + Adblock</title>
  <script>
    window.__bodyMutations = 0;
    document.addEventListener('DOMContentLoaded', () => {
      const mo = new MutationObserver((list) => { window.__bodyMutations += list.length; });
      mo.observe(document.body, { childList: true, subtree: true, attributes: true });
    });
  </script>
</head>
<body>
  <div id="ad-stealth" class="ad-banner">Ad</div>
  <div id="ok-stealth">Content</div>
</body>
</html>""".encode("utf-8")
            self._send(200, "text/html; charset=utf-8", html)

        elif self.path == "/ads/banner.js":
            self._send(200, "application/javascript", b"window.__adBannerRan = true;")

        elif self.path == "/ads/surrogate.js":
            self._send(200, "application/javascript", b"window.__realSurrogateRan = true;")

        elif self.path == "/ok/app.js":
            self._send(200, "application/javascript", b"window.__okAppRan = 'server';")

        elif self.path.startswith("/echo-query"):
            body = json.dumps({"path": self.path}).encode("utf-8")
            self._send(200, "application/json", body)

        else:
            self._send(404, "text/plain", b"not found")

    def _send(self, code: int, ctype: str, body: bytes) -> None:
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


@pytest.fixture(scope="module")
def adblock_server() -> Iterator[str]:
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), _AdblockFixtureHandler)
    srv.daemon_threads = True
    port = srv.server_address[1]
    thread = threading.Thread(target=srv.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{port}"
    finally:
        srv.shutdown()
        srv.server_close()


def test_adblock_engine_unit_and_snapshot(tmp_path: Path) -> None:
    default_eng = best_driver.AdblockEngine.default()
    assert default_eng.rule_count > 50

    res_block = default_eng.check(
        "https://ad.doubleclick.net/ddm/ad.js",
        source_url="https://news.example.com/",
        resource_type="Script",
    )
    assert res_block["action"] == "block"
    assert res_block["blocked"] is True

    res_surrogate = default_eng.check(
        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
        source_url="https://blog.example.com/",
        resource_type="Script",
    )
    assert res_surrogate["action"] == "redirect"
    assert res_surrogate["mime"] == "application/javascript"

    # surrogates=False forces hard block instead of redirect
    res_no_surrogate = default_eng.check(
        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
        source_url="https://blog.example.com/",
        resource_type="Script",
        surrogates=False,
    )
    assert res_no_surrogate["action"] == "block"

    res_allow = default_eng.check(
        "https://news.example.com/static/main.js",
        source_url="https://news.example.com/",
        resource_type="Script",
    )
    assert res_allow["action"] == "allow"
    assert res_allow["blocked"] is False

    # Custom filter list file + binary .dat snapshot roundtrip
    txt_list = tmp_path / "custom.txt"
    txt_list.write_text(
        "\n".join(
            [
                "||ads.custom.test^",
                "@@||ads.custom.test/ok.js$script",
                "||shop.test^$removeparam=fbclid",
                "shop.test##.promo-strip",
                "shop.test##+js(set-constant, __flag, 123)",
            ]
        ),
        encoding="utf-8",
    )
    eng = best_driver.AdblockEngine(lists=txt_list, include_defaults=False)
    assert eng.check("https://ads.custom.test/a.js", "https://shop.test/", "Script")["action"] == "block"
    assert eng.check("https://ads.custom.test/ok.js", "https://shop.test/", "Script")["action"] == "allow"
    rewritten = eng.check("https://shop.test/p?id=7&fbclid=xyz", "https://shop.test/", "Document")
    assert rewritten["action"] == "rewrite"
    assert rewritten["url"] == "https://shop.test/p?id=7"

    cosmetic = eng.cosmetic_for_url("https://shop.test/p")
    assert ".promo-strip" in cosmetic["css"]
    assert "__flag" in cosmetic["scriptlet_js"]

    snap_path = tmp_path / "engine.dat"
    written = eng.save_snapshot(snap_path)
    assert written > 0 and snap_path.exists()

    loaded_file = best_driver.AdblockEngine.from_snapshot(snap_path)
    assert loaded_file.check("https://ads.custom.test/a.js", "https://shop.test/", "Script")["action"] == "block"

    loaded_bytes = best_driver.AdblockEngine.from_snapshot(eng.to_snapshot())
    assert loaded_bytes.check("https://ads.custom.test/a.js", "https://shop.test/", "Script")["action"] == "block"

    # Error handling: missing file and corrupt snapshot
    with pytest.raises(RuntimeError):
        best_driver.AdblockEngine(lists=tmp_path / "does_not_exist.txt")
    with pytest.raises(ValueError):
        best_driver.AdblockEngine.from_snapshot(b"not-a-valid-dat-snapshot")


def test_adblock_e2e_network_surrogate_cosmetic_scriptlet_and_removeparam(adblock_server: str) -> None:
    rules = [
        "||127.0.0.1^*/ads/banner.js$script",
        "||127.0.0.1^*/ads/surrogate.js$script,redirect=googlesyndication_adsbygoogle.js",
        "||127.0.0.1^*/echo-query$removeparam=utm_track",
        "127.0.0.1##.local-promo",
        "127.0.0.1##+js(set-constant, __bdTestConst, 42)",
    ]
    engine = best_driver.AdblockEngine(rules=rules, include_defaults=True)

    async def _run() -> None:
        async with await best_driver.start(headless=True, adblock=engine) as browser:
            assert browser.adblock_enabled is True
            tab = await browser.get(adblock_server + "/page", wait_until="load")
            await tab.sleep(0.1)

            assert tab.adblock_enabled is True
            assert await tab.evaluate("window.__adBannerRan === undefined") is True
            assert await tab.evaluate("window.__realSurrogateRan === undefined") is True
            assert await tab.evaluate("Boolean(window.adsbygoogle && window.adsbygoogle.loaded === true)") is True
            assert await tab.evaluate("window.__okAppRan") == "server"
            assert await tab.evaluate("window.__preScriptletSeen") == 42
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-domain')).display") == "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-generic')).display") == "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('real-content')).display") != "none"

            # $removeparam on Document navigation strips tracking param cleanly (default intercept_xhr=False)
            await tab.get(adblock_server + "/echo-query?keep=1&utm_track=secret", wait_until="load")
            body_text = await tab.text("body")
            assert body_text is not None
            assert json.loads(body_text)["path"] == "/echo-query?keep=1"

            stats = tab.adblock_stats()
            assert stats["blocked"] >= 1
            assert stats["redirected"] >= 1
            assert stats["rewritten"] >= 1
            assert stats["cosmetic_injected"] >= 1

            bstats = browser.adblock_stats()
            assert bstats["blocked"] >= stats["blocked"]
            assert bstats["redirected"] >= stats["redirected"]

            # Opt-in intercept_xhr=True also rewrites in-page fetch() / XHR requests
            await tab.set_adblock(True, engine=engine, intercept_xhr=True)
            res = await tab.fetch(adblock_server + "/echo-query?keep=2&utm_track=secret")
            assert json.loads(res["body"])["path"] == "/echo-query?keep=2"
            assert tab.adblock_stats()["rewritten"] >= 1

    asyncio.run(_run())


def test_adblock_coexists_with_route_cosmetic_context_and_allow_domains(adblock_server: str) -> None:
    rules = [
        "||127.0.0.1^*/ads/banner.js$script",
        "127.0.0.1##.local-promo",
    ]
    engine = best_driver.AdblockEngine(rules=rules, include_defaults=True)

    async def _run() -> None:
        async with await best_driver.start(headless=True, adblock=engine) as browser:
            tab = await browser.main_tab()

            # Register user route alongside active adblock (network + cosmetic MUST BOTH keep working)
            async def mock_app(route):
                await route.fulfill(
                    status=200,
                    content_type="application/javascript",
                    body="window.__okAppRan = 'mocked';",
                )

            await tab.route("*/ok/app.js", mock_app)
            await tab.get(adblock_server + "/page", wait_until="load")
            await tab.sleep(0.1)
            assert await tab.evaluate("window.__adBannerRan === undefined") is True
            assert await tab.evaluate("window.__okAppRan") == "mocked"
            # Both domain-specific AND generic cosmetic hiding still work while tab.route() is active
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-domain')).display") == "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-generic')).display") == "none"

            # Unroute -> pure-Rust Tokio adblock automatically resumes
            await tab.unroute()
            await tab.reload()
            await tab.sleep(0.1)
            assert await tab.evaluate("window.__adBannerRan === undefined") is True
            assert await tab.evaluate("window.__okAppRan") == "server"
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-generic')).display") == "none"

            # Context-level adblock=False disables adblock strictly inside that context
            async with await browser.new_context(adblock=False) as clean_ctx:
                clean_tab = await clean_ctx.get(adblock_server + "/page", wait_until="load")
                assert clean_tab.adblock_enabled is False
                assert await clean_tab.evaluate("window.__adBannerRan") is True
                assert await clean_tab.evaluate("getComputedStyle(document.getElementById('ad-generic')).display") != "none"

            # Tab-level allow_domains bypasses blocking (including uppercase URLs)
            await tab.set_adblock(True, engine=engine, allow_domains=["127.0.0.1", "LOCALHOST"])
            await tab.reload()
            assert await tab.evaluate("window.__adBannerRan") is True
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-generic')).display") != "none"

            # Disable adblock at runtime
            await tab.set_adblock(False)
            assert tab.adblock_enabled is False

    asyncio.run(_run())


def test_adblock_edge_cases_csp_subdocument_exceptions_redirects_and_live_toggle(
    adblock_server: str, tmp_path: Path
) -> None:
    async def _run() -> None:
        # 1. Missing pathlib.Path raises cleanly instead of silently acting as a rule
        with pytest.raises(RuntimeError):
            await best_driver.start(headless=True, adblock=tmp_path / "missing_list.txt")

        # 2. Strict CSP (style-src 'none'), $subdocument iframe block, cross-host click & 302 redirect cosmetic fallback
        rules = [
            "||127.0.0.1^*/ads/adframe.html$subdocument",
            "||127.0.0.1^*/ads/surrogate.js$script,redirect=googlesyndication_adsbygoogle.js",
            "127.0.0.1##.local-promo",
            "localhost##.lh-only-ad",
            "127.0.0.1##+js(json-prune, adPlacements)",
        ]
        eng = best_driver.AdblockEngine(rules=rules, include_defaults=True)

        async with await best_driver.start(
            headless=True,
            adblock={"engine": eng, "cosmetic": True, "surrogates": False},
        ) as browser:
            tab = await browser.get(adblock_server + "/strict-csp", wait_until="load")
            await tab.sleep(0.1)
            # adoptedStyleSheets bypasses strict style-src 'none' CSP cleanly
            assert await tab.evaluate("getComputedStyle(document.getElementById('csp-ad')).display") == "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('csp-domain')).display") == "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('csp-ok')).display") != "none"

            # surrogates=False hard-blocks surrogate.js instead of providing window.adsbygoogle
            await tab.get(adblock_server + "/page", wait_until="load")
            assert await tab.evaluate("window.__realSurrogateRan === undefined") is True
            assert await tab.evaluate("window.adsbygoogle === undefined") is True

            # Cross-host navigation via <a href> click (127.0.0.1 -> localhost) applies localhost cosmetic CSS
            await tab.click("#to-localhost")
            await tab.wait_for_url("localhost", timeout_ms=5000)
            await tab.sleep(0.15)
            assert await tab.evaluate("getComputedStyle(document.getElementById('lh-domain-ad')).display") == "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('lh-generic-ad')).display") == "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('lh-real')).display") != "none"

            # Cross-host navigation via HTTP 302 redirect (127.0.0.1 -> localhost)
            await tab.get(adblock_server + "/redirect-to-localhost", wait_until="load")
            await tab.sleep(0.15)
            assert "localhost" in (await tab.url())
            assert await tab.evaluate("getComputedStyle(document.getElementById('lh-domain-ad')).display") == "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('lh-generic-ad')).display") == "none"

            # $subdocument blocks ad iframe while allowing normal iframe
            await tab.get(adblock_server + "/iframes", wait_until="load")
            await tab.sleep(0.15)
            ok_frame = await tab.iframe("#ok-frame")
            assert await ok_frame.text("#okframe-loaded") == "OKFRAME"
            ad_loaded = await tab.evaluate(
                "(() => { try { return Boolean(document.getElementById('ad-frame').contentDocument?.getElementById('adframe-loaded')); } catch(_) { return false; } })()"
            )
            assert ad_loaded is False

            # json-prune scriptlet works on BOTH JSON.parse AND fetch().then(r => r.json())
            await tab.get(adblock_server + "/json-prune-page", wait_until="load")
            sync_obj = await tab.evaluate("window.__parsedSync")
            assert sync_obj == {"video": "ok"}
            async_obj = await tab.evaluate(
                "(async () => await (await fetch('/api/player')).json())()"
            )
            assert async_obj == {"video": "ready"}

        # 2b. Social GraphQL sponsored edge pruning (`json-prune-objects`) + native `:has()` hiding
        social_eng = best_driver.AdblockEngine(
            rules=[
                "127.0.0.1##+js(json-prune-objects, sponsored_data|category=SPONSORED)",
                '127.0.0.1##div[role="article"]:has(a[href*="/ads/about"])',
            ],
            include_defaults=False,
        )
        async with await best_driver.start(headless=True, adblock=social_eng) as browser:
            tab = await browser.get(adblock_server + "/social-feed", wait_until="load")
            await tab.sleep(0.1)
            edges = await tab.evaluate("window.__feedParsed.data.viewer.news_feed.edges")
            assert [e["node"]["id"] for e in edges] == ["post_1", "post_2"]
            # Pagination cursor preserved intact
            assert await tab.evaluate("window.__feedParsed.data.viewer.news_feed.page_info.end_cursor") == "CUR_123"
            # Sponsored article hidden via native :has(), organic article stays visible
            assert await tab.evaluate("getComputedStyle(document.getElementById('sponsored-article')).display") == "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('organic-article')).display") != "none"

        # 3. Cosmetic #@# exception & $generichide
        exc_eng = best_driver.AdblockEngine(
            rules=[
                "127.0.0.1#@#.ad-banner",
                "127.0.0.1##.local-promo",
            ],
            include_defaults=True,
        )
        async with await best_driver.start(headless=True, adblock=exc_eng) as browser:
            tab = await browser.get(adblock_server + "/page", wait_until="load")
            await tab.sleep(0.1)
            # .ad-banner excepted on 127.0.0.1, .ad-container & .local-promo still hidden
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-generic')).display") != "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-generic-2')).display") == "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-domain')).display") == "none"

        gh_eng = best_driver.AdblockEngine(
            rules=[
                "@@||127.0.0.1^$generichide",
                "127.0.0.1##.local-promo",
            ],
            include_defaults=True,
        )
        async with await best_driver.start(headless=True, adblock=gh_eng) as browser:
            tab = await browser.get(adblock_server + "/page", wait_until="load")
            await tab.sleep(0.1)
            # $generichide suppresses generic .ad-banner, keeps domain-specific .local-promo hidden
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-generic')).display") != "none"
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-domain')).display") == "none"

        # 4. Live-page set_adblock(True) hides ads immediately without reload
        async with await best_driver.start(headless=True, adblock=False) as browser:
            tab = await browser.get(adblock_server + "/page", wait_until="load")
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-generic')).display") != "none"
            await tab.set_adblock(True)
            assert await tab.evaluate("getComputedStyle(document.getElementById('ad-generic')).display") == "none"

    asyncio.run(_run())


def test_adblock_browser_stats_isolation_and_stealth_parity(adblock_server: str) -> None:
    async def _run() -> None:
        # Browser 1 uses adblock=True (shared cached DEFAULT_ENGINE)
        async with await best_driver.start(headless=True, adblock=True) as b1:
            t1 = await b1.get(adblock_server + "/stealth-page", wait_until="load")
            await t1.sleep(0.15)
            assert b1.adblock_stats()["cosmetic_injected"] >= 1

            # Verify stealth invariants hold with adblock=True
            assert await t1.evaluate("navigator.webdriver") is False
            assert await t1.evaluate("Object.getOwnPropertyNames(navigator)") == []
            assert await t1.evaluate("getComputedStyle(document.getElementById('ad-stealth')).display") == "none"
            # adoptedStyleSheets injects CSS with ZERO body DOM mutations
            assert await t1.evaluate("window.__bodyMutations") == 0
            # Runtime.enable console.debug Error.stack trap stays False
            trap = await t1.evaluate(
                "(() => { let hit = false; const e = new Error(); Object.defineProperty(e, 'stack', { get() { hit = true; return ''; } }); console.debug(e); return hit; })()"
            )
            assert trap is False

        # Browser 2 starts fresh with adblock=True -> browser-scoped stats MUST start at 0
        async with await best_driver.start(headless=True, adblock=True) as b2:
            assert b2.adblock_stats() == {
                "checked": 0,
                "blocked": 0,
                "redirected": 0,
                "rewritten": 0,
                "cosmetic_injected": 0,
            }

    asyncio.run(_run())


def test_adblock_concurrency_burst_and_authenticated_proxy(adblock_server: str) -> None:
    # 1. Concurrency stress test: 8 parallel tabs x 30 subresources = 240 simultaneous Fetch pauses
    burst_eng = best_driver.AdblockEngine(
        rules=["||127.0.0.1^*/ads/burst_*.js$script"],
        include_defaults=False,
    )

    async def _run_burst() -> None:
        async with await best_driver.start(headless=True, adblock=burst_eng) as browser:
            tabs = await asyncio.gather(*[browser.new_tab("about:blank") for _ in range(8)])
            await asyncio.gather(*[t.get(adblock_server + "/burst", wait_until="load") for t in tabs])
            results = await asyncio.gather(
                *[t.evaluate("[window.__okCount, window.__adCount]") for t in tabs]
            )
            for ok_c, ad_c in results:
                assert ok_c == 15
                assert ad_c == 0
            assert browser.adblock_stats()["blocked"] == 8 * 15

    asyncio.run(_run_burst())

    # 2. Authenticated HTTP proxy + adblock running simultaneously in the unified Rust Tokio loop
    proxy_seen: List[str] = []
    expected_auth = "Basic " + base64.b64encode(b"alice:s3cr3t").decode("ascii")

    class _AuthProxyHandler(http.server.BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: Any) -> None:
            return

        def do_CONNECT(self) -> None:
            try:
                self.send_response(501)
                self.send_header("Content-Length", "0")
                self.end_headers()
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                pass

        def do_GET(self) -> None:
            if self.headers.get("Proxy-Authorization") != expected_auth:
                try:
                    self.send_response(407)
                    self.send_header("Proxy-Authenticate", 'Basic realm="test"')
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                    pass
                return
            if not self.path.startswith(("http://localhost:", "http://127.0.0.1:")):
                try:
                    self.send_response(403)
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                    pass
                return
            proxy_seen.append(self.path)
            try:
                with urllib.request.urlopen(self.path, timeout=3) as resp:
                    data = resp.read()
                    status = resp.status
                    ctype = resp.headers.get("Content-Type", "application/octet-stream")
            except urllib.error.HTTPError as err:
                data = b""
                status = err.code
                ctype = "text/plain"
            try:
                self.send_response(status)
                self.send_header("Content-Type", ctype)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                if data:
                    self.wfile.write(data)
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                pass

    proxy_srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), _AuthProxyHandler)
    proxy_srv.daemon_threads = True
    proxy_port = proxy_srv.server_address[1]
    threading.Thread(target=proxy_srv.serve_forever, daemon=True).start()

    try:
        proxy_eng = best_driver.AdblockEngine(
            rules=["||localhost^*/ads/banner.js$script"],
            include_defaults=False,
        )
        target_port = adblock_server.rsplit(":", 1)[1]
        # Use `localhost` URL because Chrome bypasses proxies for 127.0.0.1 by default unless overridden
        proxied_url = f"http://localhost:{target_port}/page"

        async def _run_proxy() -> None:
            async with await best_driver.start(
                headless=True,
                proxy=f"http://alice:s3cr3t@127.0.0.1:{proxy_port}",
                extra_args=["--proxy-bypass-list=<-loopback>"],
                adblock=proxy_eng,
            ) as browser:
                tab = await browser.get(proxied_url, wait_until="load")
                assert await tab.evaluate("window.__adBannerRan === undefined") is True
                assert await tab.evaluate("window.__okAppRan") == "server"
                assert any("/ok/app.js" in u for u in proxy_seen)
                # Blocked request was aborted in Rust Fetch BEFORE ever reaching the proxy!
                assert not any("/ads/banner.js" in u for u in proxy_seen)

        asyncio.run(_run_proxy())
    finally:
        proxy_srv.shutdown()
        proxy_srv.server_close()
