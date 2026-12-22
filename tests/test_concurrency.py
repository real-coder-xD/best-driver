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
import gc
import http.server
import multiprocessing
import subprocess
import sys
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


def _mp_shared_profile_worker(args: tuple[int, str, str]) -> Dict[str, Any]:
    """Top-level worker (picklable on Windows spawn) sharing one persistent profile via reuse_existing=True."""
    wid, server_url, profile_dir = args

    async def _run() -> Dict[str, Any]:
        async with await best_driver.start(
            headless=True,
            user_data_dir=profile_dir,
            reuse_existing=True,
        ) as browser:
            port = browser.port
            tab = await browser.new_tab(f"{server_url}/worker?mp_shared={wid}", new_window=True)
            try:
                win_id = (await tab.get_window_bounds())["window_id"]
                # Worker 0 exits earlier than worker 1 to prove early exit never kills the shared Chrome
                if wid == 1:
                    await tab.sleep(1.2)
                ok_ran = await tab.evaluate("window.__okRan === true")
                return {
                    "wid": wid,
                    "port": port,
                    "window_id": win_id,
                    "ok_ran": ok_ran,
                }
            finally:
                await tab.close()

    return asyncio.run(_run())


def test_reuse_existing_shared_profile_multithread_and_new_window(
    conc_server: str, tmp_path: Path
) -> None:
    """3 OS threads racing on 1 user_data_dir with reuse_existing=True + new_window=True share 1 Chrome,
    get distinct OS windows with shared live cookies, survive early-exiting threads, and close cleanly on last exit."""
    shared_dir = tmp_path / "shared_profile_mt"
    barrier = threading.Barrier(3)
    ready_barrier = threading.Barrier(3)
    first_exited = threading.Event()

    def _worker(tid: int) -> Dict[str, Any]:
        barrier.wait(timeout=15)

        async def _run() -> Dict[str, Any]:
            async with await best_driver.start(
                headless=True,
                user_data_dir=shared_dir,
                reuse_existing=True,
            ) as browser:
                port = browser.port
                tab = await browser.new_tab(
                    f"{conc_server}/worker?shared_t={tid}",
                    new_window=True,
                    width=820,
                    height=620,
                )
                try:
                    bounds = await tab.get_window_bounds()
                    if tid == 0:
                        await tab.set_cookie("shared_acc", "nick_A_live", domain="127.0.0.1", path="/")
                    ready_barrier.wait(timeout=20)
                    # Wait for tid 0 to exit completely while tid 1 and tid 2 are still active
                    if tid > 0:
                        await asyncio.to_thread(first_exited.wait, 20)
                        await tab.sleep(0.2)
                    cookies = await tab.cookies()
                    shared_vals = {c["value"] for c in cookies if c["name"] == "shared_acc"}
                    ok_ran = await tab.evaluate("window.__okRan === true")
                    return {
                        "tid": tid,
                        "port": port,
                        "window_id": bounds["window_id"],
                        "shared_vals": shared_vals,
                        "ok_ran": ok_ran,
                    }
                finally:
                    await tab.close()

        res = asyncio.run(_run())
        if tid == 0:
            first_exited.set()
        return res

    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
        results = [f.result(timeout=90) for f in [pool.submit(_worker, i) for i in range(3)]]

    ports = {r["port"] for r in results}
    win_ids = {r["window_id"] for r in results}
    assert len(ports) == 1, f"Expected all 3 threads to share 1 Chrome port, got {results}"
    assert len(win_ids) == 3, f"Expected 3 distinct OS windows with new_window=True, got {results}"
    for r in results:
        assert r["ok_ran"] is True
        assert r["shared_vals"] == {"nick_A_live"}, f"Expected live shared cookie, got {r}"

    # After the last client exits, Chrome must have shut down cleanly
    shared_port = next(iter(ports))

    async def _verify_closed() -> None:
        with pytest.raises(RuntimeError):
            await best_driver.connect(shared_port)

    asyncio.run(_verify_closed())


def test_reuse_existing_shared_profile_multiprocess(
    conc_server: str, tmp_path: Path
) -> None:
    """2 independent OS processes (Windows spawn) racing on 1 user_data_dir with reuse_existing=True."""
    shared_dir = tmp_path / "shared_profile_mp"
    ctx = multiprocessing.get_context("spawn")
    tasks = [(i, conc_server, str(shared_dir)) for i in range(2)]

    with ctx.Pool(processes=2) as pool:
        results = pool.map_async(_mp_shared_profile_worker, tasks).get(timeout=120)

    ports = {r["port"] for r in results}
    win_ids = {r["window_id"] for r in results}
    assert len(ports) == 1, f"Expected both OS processes to share 1 Chrome port, got {results}"
    assert len(win_ids) == 2, f"Expected 2 distinct OS windows across processes, got {results}"
    for r in results:
        assert r["ok_ran"] is True

    shared_port = next(iter(ports))

    async def _verify_closed() -> None:
        with pytest.raises(RuntimeError):
            await best_driver.connect(shared_port)

    asyncio.run(_verify_closed())


def test_reuse_existing_abrupt_process_crash_and_stale_recovery(
    conc_server: str, tmp_path: Path
) -> None:
    """Adversarial crash test:
    1. Launcher Python process is hard-killed (`proc.kill()`, zero `stop()`/`Drop`) while an attached
       client is still running: the attached client MUST stay alive, see live cookies, and cleanly
       shut down Chromium as the last surviving lease holder (kernel auto-released dead proc's lock).
    2. Both Python launcher AND Chromium are hard-killed leaving stale `DevToolsActivePort` and lock
       dotfiles on disk: the next `start(..., reuse_existing=True)` MUST recover cleanly without hanging.
    """
    shared_dir = tmp_path / "shared_crash_profile"

    # Subprocess script that launches Chrome with reuse_existing=True, sets a cookie, prints port+pid,
    # and then sleeps until externally killed.
    launcher_code = f"""
import asyncio, best_driver
async def main():
    b = await best_driver.start(headless=True, user_data_dir={str(shared_dir)!r}, reuse_existing=True)
    t = await b.new_tab({(conc_server + '/worker?crash_owner=1')!r}, new_window=True)
    await t.set_cookie("crash_survive", "yes_live", domain="127.0.0.1", path="/")
    print(f"READY:{{b.port}}", flush=True)
    await asyncio.sleep(300)
asyncio.run(main())
"""
    proc1 = subprocess.Popen(
        [sys.executable, "-c", launcher_code],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        assert proc1.stdout is not None
        ready_line = ""
        deadline = time.monotonic() + 30.0
        while time.monotonic() < deadline:
            line = proc1.stdout.readline()
            if line.startswith("READY:"):
                ready_line = line.strip()
                break
            if proc1.poll() is not None:
                err = proc1.stderr.read() if proc1.stderr else ""
                raise AssertionError(f"Launcher exited early ({proc1.returncode}): {err}")
        assert ready_line.startswith("READY:"), "Timed out waiting for launcher subprocess"
        owner_port = int(ready_line.split(":", 1)[1])

        async def _attach_and_survive_kill() -> None:
            async with await best_driver.start(
                headless=True,
                user_data_dir=shared_dir,
                reuse_existing=True,
            ) as attached:
                assert attached.port == owner_port

                # HARD-KILL the original launcher process (SIGKILL / TerminateProcess — zero cleanup!)
                proc1.kill()
                proc1.wait(timeout=10)

                # Attached client MUST remain completely functional on the shared Chrome
                tab = await attached.new_tab(f"{conc_server}/worker?survivor=1", new_window=True)
                try:
                    assert await tab.evaluate("window.__okRan === true") is True
                    vals = {c["value"] for c in await tab.cookies() if c["name"] == "crash_survive"}
                    assert vals == {"yes_live"}
                finally:
                    await tab.close()
            # Exiting `async with` above made `attached` the LAST lease holder -> Chrome must close!

        asyncio.run(_attach_and_survive_kill())

        # Verify Chrome shut down cleanly after the last surviving client exited
        async def _verify_down(port: int) -> None:
            with pytest.raises(RuntimeError):
                await best_driver.connect(port)

        asyncio.run(_verify_down(owner_port))
    finally:
        if proc1.poll() is None:
            proc1.kill()
            proc1.wait(timeout=10)

    # Part 2: Stale DevToolsActivePort + stale .best_driver.pid left behind after hard crash -> clean recovery
    (shared_dir / "DevToolsActivePort").write_text("1\n/devtools/browser/stale-uuid\n", encoding="utf-8")
    (shared_dir / ".best_driver.pid").write_text("999999\n", encoding="utf-8")

    async def _recover_from_stale() -> int:
        async with await best_driver.start(
            headless=True,
            user_data_dir=shared_dir,
            reuse_existing=True,
        ) as browser:
            tab = await browser.new_tab(f"{conc_server}/worker?recovered=1", new_window=True)
            try:
                assert await tab.evaluate("window.__okRan === true") is True
                return browser.port
            finally:
                await tab.close()

    recovered_port = asyncio.run(_recover_from_stale())
    assert recovered_port > 1

    async def _verify_recovered_down() -> None:
        with pytest.raises(RuntimeError):
            await best_driver.connect(recovered_port)

    asyncio.run(_verify_recovered_down())


def test_reuse_existing_drop_without_stop_keep_open_and_dual_adblock(
    conc_server: str, tmp_path: Path
) -> None:
    """Tests 4 subtle lifecycle edge cases:
    A. Client 1 drops via GC without calling `stop()` while Client 2 is still running -> Chrome stays alive.
    B. Both shared clients enable `adblock=True` concurrently -> both block ads cleanly without Fetch conflict.
    C. `keep_open=True` hands off live Chrome to a later `keep_open=False` client which closes it cleanly.
    D. `reuse_existing=True` with `user_data_dir=None` still launches distinct isolated temp browsers.
    """
    shared_dir = tmp_path / "shared_lifecycle_edges"
    eng = best_driver.AdblockEngine(
        rules=["||127.0.0.1^*/ads/track.js$script"],
        include_defaults=True,
    )

    # A + B: Client 1 forgets `stop()` (GC drop) while Client 2 uses dual adblock + new_window=True
    attached_ready = threading.Event()
    owner_dropped = threading.Event()
    ports_seen: List[int] = []

    def _leaky_owner() -> None:
        async def _run() -> None:
            b1 = await best_driver.start(
                headless=True,
                user_data_dir=shared_dir,
                reuse_existing=True,
                adblock=eng,
            )
            ports_seen.append(b1.port)
            t1 = await b1.new_tab(f"{conc_server}/worker?ab1=1", new_window=True)
            assert await t1.evaluate("window.__adRan === undefined") is True
            assert await t1.evaluate("window.__okRan === true") is True
            await t1.close()
            await asyncio.to_thread(attached_ready.wait, 20)
            # Intentionally DO NOT call `await b1.stop()` — drop via GC while client 2 is active!
            del t1
            del b1
            gc.collect()

        asyncio.run(_run())
        gc.collect()
        owner_dropped.set()

    def _clean_peer() -> Dict[str, Any]:
        # Brief delay so owner starts first (though order doesn't matter)
        time.sleep(0.15)

        async def _run() -> Dict[str, Any]:
            async with await best_driver.start(
                headless=True,
                user_data_dir=shared_dir,
                reuse_existing=True,
                adblock=eng,
            ) as b2:
                port = b2.port
                attached_ready.set()
                await asyncio.to_thread(owner_dropped.wait, 20)
                await asyncio.sleep(0.25)
                # Must still be alive after owner dropped without stop()!
                assert await b2.is_alive() is True
                t2 = await b2.new_tab(f"{conc_server}/worker?ab2=1", new_window=True)
                try:
                    ad_blocked = await t2.evaluate("window.__adRan === undefined")
                    ok_ran = await t2.evaluate("window.__okRan === true")
                    return {"port": port, "ad_blocked": ad_blocked, "ok_ran": ok_ran}
                finally:
                    await t2.close()

        return asyncio.run(_run())

    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        f_owner = pool.submit(_leaky_owner)
        f_peer = pool.submit(_clean_peer)
        f_owner.result(timeout=60)
        peer_res = f_peer.result(timeout=60)

    assert len(ports_seen) == 1
    assert peer_res["port"] == ports_seen[0]
    assert peer_res["ad_blocked"] is True
    assert peer_res["ok_ran"] is True

    # Chrome must now be closed after the clean peer exited last
    async def _assert_closed(p: int) -> None:
        with pytest.raises(RuntimeError):
            await best_driver.connect(p)

    asyncio.run(_assert_closed(peer_res["port"]))

    # C: keep_open=True -> handoff to keep_open=False -> clean shutdown
    handoff_dir = tmp_path / "shared_keep_open_handoff"

    async def _handoff() -> None:
        async with await best_driver.start(
            headless=True,
            user_data_dir=handoff_dir,
            reuse_existing=True,
            keep_open=True,
        ) as b_keep:
            p1 = b_keep.port
            t = await b_keep.new_tab(f"{conc_server}/worker?keep=1", new_window=True)
            await t.set_cookie("handoff_ck", "kept_alive", domain="127.0.0.1", path="/")
            await t.close()

        # Chrome must STILL be alive after b_keep exited
        async with await best_driver.start(
            headless=True,
            user_data_dir=handoff_dir,
            reuse_existing=True,
            keep_open=False,
        ) as b_takeover:
            assert b_takeover.port == p1
            t2 = await b_takeover.new_tab(f"{conc_server}/worker?takeover=1", new_window=True)
            try:
                vals = {c["value"] for c in await t2.cookies() if c["name"] == "handoff_ck"}
                assert vals == {"kept_alive"}
            finally:
                await t2.close()

        # Now that b_takeover (keep_open=False) exited as last user, Chrome must be down
        with pytest.raises(RuntimeError):
            await best_driver.connect(p1)

    asyncio.run(_handoff())

    # D: reuse_existing=True with user_data_dir=None falls back to unique temp profiles
    async def _temp_fallback() -> None:
        async with (
            await best_driver.start(headless=True, reuse_existing=True) as a,
            await best_driver.start(headless=True, reuse_existing=True) as b,
        ):
            assert a.port != b.port
            assert a.user_data_dir != b.user_data_dir

    asyncio.run(_temp_fallback())


def test_reuse_existing_rapid_churn_wave_attach_during_shutdown(
    conc_server: str, tmp_path: Path
) -> None:
    """Staggered 6-thread churn across shutdown boundaries: ensures OS init-lock + PID exit wait
    prevents any TOCTOU collision when new callers arrive just as the previous last user closes Chrome."""
    shared_dir = tmp_path / "shared_churn_profile"
    delays = [0.0, 0.05, 0.35, 0.9, 1.4, 1.9]

    def _churn_worker(idx: int) -> int:
        time.sleep(delays[idx])

        async def _run() -> int:
            async with await best_driver.start(
                headless=True,
                user_data_dir=shared_dir,
                reuse_existing=True,
            ) as browser:
                tab = await browser.new_tab(f"{conc_server}/worker?churn={idx}", new_window=True)
                try:
                    assert await tab.evaluate("window.__okRan === true") is True
                    await tab.sleep(0.12)
                    return browser.port
                finally:
                    await tab.close()

        return asyncio.run(_run())

    with concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
        ports = [f.result(timeout=90) for f in [pool.submit(_churn_worker, i) for i in range(6)]]

    assert len(ports) == 6 and all(p > 0 for p in ports)

    # Every Chrome spawned during the churn wave must be fully closed now
    async def _verify_all_closed() -> None:
        for p in set(ports):
            with pytest.raises(RuntimeError):
                await best_driver.connect(p)

    asyncio.run(_verify_all_closed())
