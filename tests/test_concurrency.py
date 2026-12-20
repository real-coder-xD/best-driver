"""Multithreading and multiprocessing concurrency stress tests for best-driver.

Tests:
1. 10 Python threads hammering a shared Rust `AdblockEngine` + concurrent `.dat` snapshot writes/reads.
2. 4 Python threads each running an independent `asyncio.run()` + Chrome browser + `adblock` + `tab.route()` + `listen_console()`.
3. 4 independent OS processes (`multiprocessing` spawn) launching Chrome simultaneously, sharing a `.dat` snapshot file, verifying distinct ports/profiles and zero corruption.
4. 1 Browser with 4 isolated `BrowserContext`s x 3 tabs (12 parallel tabs) mixing `adblock=True/False`, `route()`, `HAR`, and `listen_console()` with strict zero-leak eviction checks.
"""

from __future__ import annotations

import asyncio
import concurrent.futures
import http.server
import multiprocessing
import threading
import time
from pathlib import Path
from typing import Any, Dict, Iterator, List

import pytest

import best_driver
from best_driver.events import _RUNTIME_REFS
from best_driver.network import _CONTROLLERS, _HAR_RECORDERS


class _ConcurrencyHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, format: str, *args: Any) -> None:
        return

    def do_GET(self) -> None:
        if self.path.startswith("/worker"):
            html = """<!doctype html>
<html>
<head><title>Concurrency Fixture</title></head>
<body>
  <div id="ad-slot" class="ad-banner">Ad</div>
  <div id="ok-slot">OK</div>
  <script src="/ads/track.js"></script>
  <script src="/ok/app.js"></script>
</body>
</html>""".encode("utf-8")
            self._send(200, "text/html; charset=utf-8", html)
        elif self.path == "/ads/track.js":
            self._send(200, "application/javascript", b"window.__adRan = true;")
        elif self.path == "/ok/app.js":
            self._send(200, "application/javascript", b"window.__okRan = true;")
        else:
            self._send(404, "text/plain", b"not found")

    def _send(self, code: int, ctype: str, body: bytes) -> None:
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


class _ConcurrencyServer(http.server.ThreadingHTTPServer):
    request_queue_size = 64
    daemon_threads = True


@pytest.fixture(scope="module")
def conc_server() -> Iterator[str]:
    srv = _ConcurrencyServer(("127.0.0.1", 0), _ConcurrencyHandler)
    port = srv.server_address[1]
    thread = threading.Thread(target=srv.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{port}"
    finally:
        srv.shutdown()
        srv.server_close()


def _mp_worker(args: tuple[int, str, str]) -> Dict[str, Any]:
    """Top-level picklable worker for Windows `spawn` multiprocessing."""
    worker_id, base_url, snap_path_str = args
    snap_path = Path(snap_path_str)

    async def _run() -> Dict[str, Any]:
        # Each process concurrently writes & reads the shared .dat snapshot file
        eng = best_driver.AdblockEngine(
            rules=[
                "||127.0.0.1^*/ads/track.js$script",
                "127.0.0.1##.ad-banner",
            ],
            include_defaults=True,
        )
        eng.save_snapshot(snap_path)
        reloaded = best_driver.AdblockEngine.from_snapshot(snap_path)

        async with await best_driver.start(headless=True, adblock=reloaded) as browser:
            port = browser.port
            profile_dir = browser.user_data_dir
            tab = await browser.get(f"{base_url}/worker?mp={worker_id}", wait_until="load")
            await tab.sleep(0.1)
            ad_blocked = await tab.evaluate("window.__adRan === undefined")
            ok_ran = await tab.evaluate("window.__okRan === true")
            cosmetic_hidden = (
                await tab.evaluate("getComputedStyle(document.getElementById('ad-slot')).display")
                == "none"
            )
            stats = browser.adblock_stats()
            return {
                "worker_id": worker_id,
                "port": port,
                "profile_dir": profile_dir,
                "ad_blocked": ad_blocked,
                "ok_ran": ok_ran,
                "cosmetic_hidden": cosmetic_hidden,
                "blocked": stats["blocked"],
            }

    return asyncio.run(_run())


def test_multithreaded_shared_adblock_engine_and_snapshot_race(tmp_path: Path) -> None:
    """10 threads concurrently hammering one shared AdblockEngine + writing/reading the same .dat file."""
    shared_eng = best_driver.AdblockEngine(
        rules=[
            "||ads.stress.test^",
            "||pagead2.googlesyndication.com/pagead/js/adsbygoogle.js$script,redirect=googlesyndication_adsbygoogle.js",
            "stress.test##.banner",
        ],
        include_defaults=True,
    )
    snap_path = tmp_path / "shared_race.dat"
    shared_eng.save_snapshot(snap_path)

    errors: List[Exception] = []
    barrier = threading.Barrier(10)

    def _worker(tid: int) -> int:
        try:
            barrier.wait(timeout=10)
            checked = 0
            for i in range(400):
                r1 = shared_eng.check(
                    f"https://ads.stress.test/item/{tid}/{i}.js",
                    source_url="https://stress.test/",
                    resource_type="Script",
                )
                assert r1["action"] == "block"
                r2 = shared_eng.check(
                    f"https://stress.test/app/{i}.js",
                    source_url="https://stress.test/",
                    resource_type="Script",
                )
                assert r2["action"] == "allow"
                if i % 40 == 0:
                    cos = shared_eng.cosmetic_for_url("https://stress.test/page")
                    assert ".banner" in cos["css"]
                if i % 80 == 0:
                    if tid % 2 == 0:
                        shared_eng.save_snapshot(snap_path)
                    else:
                        loaded = best_driver.AdblockEngine.from_snapshot(snap_path)
                        assert (
                            loaded.check(
                                "https://ads.stress.test/x.js",
                                "https://stress.test/",
                                "Script",
                            )["action"]
                            == "block"
                        )
                checked += 2
            return checked
        except Exception as exc:
            errors.append(exc)
            raise

    with concurrent.futures.ThreadPoolExecutor(max_workers=10) as pool:
        futs = [pool.submit(_worker, i) for i in range(10)]
        counts = [f.result(timeout=60) for f in futs]

    assert not errors
    assert sum(counts) == 10 * 400 * 2


def test_multithreaded_parallel_browsers_separate_event_loops(conc_server: str) -> None:
    """4 OS threads each running its own asyncio.run() loop + Chrome browser sharing 1 AdblockEngine."""
    shared_eng = best_driver.AdblockEngine(
        rules=["||127.0.0.1^*/ads/track.js$script"],
        include_defaults=True,
    )
    barrier = threading.Barrier(4)

    def _thread_worker(tid: int) -> Dict[str, Any]:
        barrier.wait(timeout=10)

        async def _run() -> Dict[str, Any]:
            async with await best_driver.start(headless=True, adblock=shared_eng) as browser:
                tab = await browser.main_tab()
                port = browser.port
                profile_dir = browser.user_data_dir

                # Mix route(), listen_console(), and adblock in parallel across separate thread event loops
                async def tag_route(route):
                    await route.continue_()

                await tab.route("*/ok/app.js", tag_route)
                async with tab.listen_console(types=["log"]) as cstream:
                    await tab.get(f"{conc_server}/worker?t={tid}", wait_until="load")
                    await tab.sleep(0.1)
                    await tab.evaluate(f"console.log('thread-{tid}')")
                    msg = await cstream.next(timeout_ms=5000)

                await tab.unroute()
                ad_blocked = await tab.evaluate("window.__adRan === undefined")
                ok_ran = await tab.evaluate("window.__okRan === true")
                cosmetic_hidden = (
                    await tab.evaluate("getComputedStyle(document.getElementById('ad-slot')).display")
                    == "none"
                )
                return {
                    "tid": tid,
                    "port": port,
                    "profile_dir": profile_dir,
                    "console": msg.text if msg else None,
                    "ad_blocked": ad_blocked,
                    "ok_ran": ok_ran,
                    "cosmetic_hidden": cosmetic_hidden,
                    "blocked": browser.adblock_stats()["blocked"],
                }

        return asyncio.run(_run())

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        results = [f.result(timeout=90) for f in [pool.submit(_thread_worker, i) for i in range(4)]]

    ports = {r["port"] for r in results}
    profiles = {r["profile_dir"] for r in results}
    assert len(ports) == 4, f"Duplicate CDP ports across threads: {results}"
    assert len(profiles) == 4, f"Duplicate profile dirs across threads: {results}"
    for r in results:
        assert r["ad_blocked"] is True
        assert r["ok_ran"] is True
        assert r["cosmetic_hidden"] is True
        assert r["console"] == f"thread-{r['tid']}"
        assert r["blocked"] >= 1


def test_multiprocessing_spawn_parallel_browsers_and_shared_snapshot(
    conc_server: str, tmp_path: Path
) -> None:
    """4 independent OS processes (Windows spawn) launching Chrome simultaneously + racing on 1 .dat file."""
    snap_path = tmp_path / "mp_shared.dat"
    ctx = multiprocessing.get_context("spawn")
    tasks = [(i, conc_server, str(snap_path)) for i in range(4)]

    with ctx.Pool(processes=4) as pool:
        results = pool.map_async(_mp_worker, tasks).get(timeout=120)

    ports = {r["port"] for r in results}
    profiles = {r["profile_dir"] for r in results}
    assert len(ports) == 4, f"Duplicate CDP ports across processes: {results}"
    assert len(profiles) == 4, f"Duplicate profile dirs across processes: {results}"
    for r in results:
        assert r["ad_blocked"] is True
        assert r["ok_ran"] is True
        assert r["cosmetic_hidden"] is True
        assert r["blocked"] >= 1
        # Temp profiles must be cleaned up automatically after each process exits
        for _ in range(10):
            if not Path(r["profile_dir"]).exists():
                break
            time.sleep(0.1)
        assert not Path(r["profile_dir"]).exists(), f"Leaked temp profile: {r['profile_dir']}"


def test_single_browser_multi_context_multi_tab_isolation_and_zero_leaks(conc_server: str) -> None:
    """4 isolated contexts x 3 tabs = 12 concurrent tabs inside 1 shared browser + WebSocket."""
    eng = best_driver.AdblockEngine(
        rules=["||127.0.0.1^*/ads/track.js$script"],
        include_defaults=True,
    )

    async def _run() -> None:
        tracked_sids: List[str] = []
        async with await best_driver.start(headless=True, adblock=eng) as browser:
            async def _run_context(idx: int) -> None:
                use_ab = idx % 2 == 0
                async with await browser.new_context(adblock=use_ab) as ctx:
                    tabs = await asyncio.gather(*[ctx.new_tab("about:blank") for _ in range(3)])
                    for t in tabs:
                        tracked_sids.append(t.session_id)
                    await asyncio.gather(
                        *[
                            t.set_cookie("ctx_tag", f"ctx_{idx}", domain="127.0.0.1", path="/")
                            for t in tabs[:1]
                        ]
                    )
                    await asyncio.gather(*[t.record_har(include_bodies=False) for t in tabs])
                    await asyncio.gather(
                        *[t.get(f"{conc_server}/worker?c={idx}&n={j}", wait_until="load") for j, t in enumerate(tabs)]
                    )
                    for t in tabs:
                        await t.sleep(0.05)
                        ad_ran = await t.evaluate("window.__adRan === true")
                        ok_ran = await t.evaluate("window.__okRan === true")
                        cookies = await t.cookies()
                        tag_vals = {c["value"] for c in cookies if c["name"] == "ctx_tag"}
                        assert ok_ran is True
                        assert ad_ran is (not use_ab), f"ctx={idx} use_ab={use_ab} got ad_ran={ad_ran}"
                        assert tag_vals == {f"ctx_{idx}"}, f"Cookie leakage in ctx {idx}: {tag_vals}"
                    await asyncio.gather(*[t.stop_har() for t in tabs])

            await asyncio.gather(*[_run_context(i) for i in range(4)])

        # Zero leaked Python controllers/recorders/runtime refs after browser closes
        for sid in tracked_sids:
            assert sid not in _CONTROLLERS
            assert sid not in _HAR_RECORDERS
            assert sid not in _RUNTIME_REFS

    asyncio.run(_run())
