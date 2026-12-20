"""Comprehensive E2E & edge-case tests for `BrowserPool` and `run_parallel`.

Covers:
1. Input validation, lifecycle guards, and empty-input fast path.
2. `mode="context"` with multi-browser spreading (`browsers=2`), bounded concurrency,
   cookie/localStorage isolation, shared Rust `AdblockEngine`, and zero registry leaks.
3. `mode="browser"` with distinct `user_data_dirs`, anchor-tab retention, worker-tab cleanup,
   and proxy rotation (in both `browser` and `context` modes).
4. `retries`, `timeout`, `return_exceptions=True`, and fail-fast cancellation recovery.
5. `iter_completed()` streaming out-of-order results and early `break` clean cancellation.
6. Automatic crash recovery (`restart_on_crash=True`) in both `context` and `browser` modes.
7. `run_parallel()` one-liner shortcut.
"""

from __future__ import annotations

import asyncio
import http.server
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any, Dict, Iterator, List, Tuple

import pytest

import best_driver
from best_driver.events import _RUNTIME_REFS
from best_driver.network import _CONTROLLERS, _HAR_RECORDERS


class _PoolFixtureHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, format: str, *args: Any) -> None:
        return

    def do_GET(self) -> None:
        parsed = urllib.parse.urlsplit(self.path)
        qs = urllib.parse.parse_qs(parsed.query)

        if parsed.path == "/item":
            item_id = qs.get("id", ["0"])[0]
            delay_ms = int(qs.get("ms", ["0"])[0])
            if delay_ms > 0:
                time.sleep(delay_ms / 1000.0)
            html = f"""<!doctype html>
<html>
<head><title>Item-{item_id}</title></head>
<body>
  <div id="ad-slot" class="ad-banner">Ad</div>
  <div id="item-val">{item_id}</div>
  <script src="/ads/track.js"></script>
  <script src="/ok/app.js"></script>
</body>
</html>""".encode("utf-8")
            self._send(200, "text/html; charset=utf-8", html)
        elif parsed.path == "/ads/track.js":
            self._send(200, "application/javascript", b"window.__adRan = true;")
        elif parsed.path == "/ok/app.js":
            self._send(200, "application/javascript", b"window.__okRan = true;")
        elif parsed.path == "/favicon.ico":
            self._send(204, "image/x-icon", b"")
        else:
            self._send(404, "text/plain", b"not found")

    def _send(self, code: int, ctype: str, body: bytes) -> None:
        try:
            self.send_response(code)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            if body:
                self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            pass


@pytest.fixture(scope="module")
def pool_server() -> Iterator[str]:
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), _PoolFixtureHandler)
    srv.daemon_threads = True
    port = srv.server_address[1]
    thread = threading.Thread(target=srv.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{port}"
    finally:
        srv.shutdown()
        srv.server_close()


def _start_counting_proxy(tag: str) -> Tuple[http.server.ThreadingHTTPServer, str, List[str]]:
    seen: List[str] = []

    class _ProxyHandler(http.server.BaseHTTPRequestHandler):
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
            if not self.path.startswith("http://127.0.0.1:"):
                try:
                    self.send_response(403)
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                    pass
                return
            seen.append(self.path)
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
                self.send_header("X-Proxy-Tag", tag)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                if data:
                    self.wfile.write(data)
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                pass

    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), _ProxyHandler)
    srv.daemon_threads = True
    port = srv.server_address[1]
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    return srv, f"http://127.0.0.1:{port}", seen


def test_pool_validation_and_lifecycle_errors(tmp_path: Path) -> None:
    with pytest.raises(ValueError, match="concurrency"):
        best_driver.BrowserPool(concurrency=0)
    with pytest.raises(ValueError, match="mode"):
        best_driver.BrowserPool(mode="invalid")  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="retries"):
        best_driver.BrowserPool(retries=-1)
    with pytest.raises(ValueError, match="retry_delay"):
        best_driver.BrowserPool(retry_delay=-0.1)
    with pytest.raises(ValueError, match="timeout"):
        best_driver.BrowserPool(timeout=0.0)
    with pytest.raises(ValueError, match="distinct"):
        p = tmp_path / "dup"
        best_driver.BrowserPool(concurrency=2, mode="browser", user_data_dirs=[p, p])
    with pytest.raises(ValueError, match="requires 2"):
        best_driver.BrowserPool(concurrency=2, mode="browser", user_data_dirs=[tmp_path / "only1"])
    with pytest.raises(ValueError, match="mode='browser'"):
        best_driver.BrowserPool(concurrency=3, mode="browser", browsers=2)
    with pytest.raises(ValueError, match="context_kwargs"):
        best_driver.BrowserPool(concurrency=2, mode="browser", context_kwargs={"locale": "en-US"})

    async def _noop(tab: best_driver.Tab, item: int) -> int:
        return item

    async def _run_checks() -> None:
        # Empty items fast-path does not launch Chrome
        assert await best_driver.run_parallel([], _noop, concurrency=4) == []
        with pytest.raises(ValueError, match="concurrency"):
            await best_driver.run_parallel([], _noop, concurrency=0)

        pool = best_driver.BrowserPool(concurrency=2)
        with pytest.raises(RuntimeError, match="not started"):
            await pool.map([1], _noop)
        await pool.stop()
        with pytest.raises(RuntimeError, match="already been stopped"):
            await pool.start()

    asyncio.run(_run_checks())


def test_pool_context_mode_parallel_isolation_adblock_and_multi_browser(pool_server: str) -> None:
    async def _run() -> None:
        in_flight = 0
        max_in_flight = 0

        async def worker(tab: best_driver.Tab, idx: int) -> Dict[str, Any]:
            nonlocal in_flight, max_in_flight
            in_flight += 1
            max_in_flight = max(max_in_flight, in_flight)
            try:
                await tab.get(f"{pool_server}/item?id={idx}&ms=40", wait_until="load")
                await tab.sleep(0.05)

                # Verify strict cookie & localStorage isolation per job context
                existing_cookies = await tab.cookies()
                existing_ls = await tab.storage_get("pool_job_marker")
                await tab.set_cookie("pool_job", f"v{idx}", domain="127.0.0.1", path="/")
                await tab.storage_set("pool_job_marker", f"m{idx}")

                title = await tab.title()
                ad_blocked = await tab.evaluate("window.__adRan === undefined")
                ok_ran = await tab.evaluate("window.__okRan === true")
                cosmetic_hidden = (
                    await tab.evaluate("getComputedStyle(document.getElementById('ad-slot')).display")
                    == "none"
                )
                return {
                    "idx": idx,
                    "title": title,
                    "had_prior_cookie": any(c.get("name") == "pool_job" for c in existing_cookies),
                    "had_prior_ls": existing_ls is not None,
                    "ad_blocked": ad_blocked,
                    "ok_ran": ok_ran,
                    "cosmetic_hidden": cosmetic_hidden,
                }
            finally:
                in_flight -= 1

        async with best_driver.BrowserPool(
            concurrency=6,
            mode="context",
            browsers=2,
            headless=True,
            adblock={
                "rules": [
                    "||127.0.0.1^*/ads/track.js$script",
                    "127.0.0.1##.ad-banner",
                ],
                "include_defaults": True,
            },
        ) as pool:
            assert pool.is_running is True
            assert pool.browser_count == 2
            assert pool.concurrency == 6

            items = list(range(12))
            results = await pool.map(items, worker)

            assert len(results) == 12
            assert [r["idx"] for r in results] == items
            assert [r["title"] for r in results] == [f"Item-{i}" for i in items]
            assert max_in_flight >= 2
            assert max_in_flight <= 6

            for r in results:
                assert r["had_prior_cookie"] is False
                assert r["had_prior_ls"] is False
                assert r["ad_blocked"] is True
                assert r["ok_ran"] is True
                assert r["cosmetic_hidden"] is True

            st = pool.stats()
            assert st["submitted"] == 12
            assert st["completed"] == 12
            assert st["failed"] == 0
            assert st["active"] == 0
            assert st["browsers"] == 2

            astats = pool.adblock_stats()
            assert astats["blocked"] >= 12
            assert astats["cosmetic_injected"] >= 12

        assert not pool.is_running
        assert len(_RUNTIME_REFS) == 0
        assert len(_CONTROLLERS) == 0
        assert len(_HAR_RECORDERS) == 0

    asyncio.run(_run())


def test_pool_browser_mode_persistent_profiles_and_proxy_rotation(
    pool_server: str, tmp_path: Path
) -> None:
    srv_a, proxy_a, seen_a = _start_counting_proxy("A")
    srv_b, proxy_b, seen_b = _start_counting_proxy("B")
    # Use a non-loopback alias or direct proxy URL: Chromium bypasses proxies for 127.0.0.1 unless
    # --proxy-bypass-list=<-loopback> is passed!
    extra = ["--proxy-bypass-list=<-loopback>"]
    dir1 = tmp_path / "prof_1"
    dir2 = tmp_path / "prof_2"

    try:
        async def _run() -> None:
            async def visit(tab: best_driver.Tab, idx: int) -> str:
                await tab.get(f"{pool_server}/item?id={idx}", wait_until="load")
                assert await tab.evaluate("window.__adRan === undefined") is True
                assert await tab.evaluate("window.__okRan === true") is True
                return await tab.title()

            # 1. mode="browser" with 2 distinct persistent profiles + 2 rotating proxies
            async with best_driver.BrowserPool(
                concurrency=2,
                mode="browser",
                headless=True,
                user_data_dirs=[dir1, dir2],
                proxies=[proxy_a, proxy_b],
                extra_args=extra,
                adblock=["||127.0.0.1^*/ads/track.js$script"],
            ) as pool:
                assert pool.browser_count == 2
                titles = await pool.map([10, 20, 30, 40], visit)
                assert titles == ["Item-10", "Item-20", "Item-30", "Item-40"]
                # Verify anchor tab kept both Chrome processes alive and worker tabs were closed
                for browser in pool.browsers:
                    assert await browser.is_alive() is True
                    tabs = await browser.tabs()
                    assert len(tabs) == 1

            assert dir1.exists()
            assert dir2.exists()
            assert len(seen_a) >= 1
            assert len(seen_b) >= 1

            # 2. mode="context" per-job proxy rotation across 4 jobs -> 2 hits per proxy
            seen_a.clear()
            seen_b.clear()
            async with best_driver.BrowserPool(
                concurrency=2,
                mode="context",
                headless=True,
                proxies=[proxy_a, proxy_b],
                extra_args=extra,
                context_kwargs={"proxy_bypass_list": "<-loopback>"},
                adblock=["||127.0.0.1^*/ads/track.js$script"],
            ) as pool:
                titles = await pool.map([1, 2, 3, 4], visit)
                assert titles == ["Item-1", "Item-2", "Item-3", "Item-4"]

            assert any("/item?id=1" in p for p in seen_a)
            assert any("/item?id=3" in p for p in seen_a)
            assert any("/item?id=2" in p for p in seen_b)
            assert any("/item?id=4" in p for p in seen_b)

        asyncio.run(_run())
    finally:
        srv_a.shutdown()
        srv_a.server_close()
        srv_b.shutdown()
        srv_b.server_close()


def test_pool_retries_timeout_return_exceptions_and_fail_fast(pool_server: str) -> None:
    async def _run() -> None:
        attempts: Dict[int, int] = {}

        async def flaky_worker(tab: best_driver.Tab, idx: int) -> str:
            attempts[idx] = attempts.get(idx, 0) + 1
            if idx == 1 and attempts[idx] == 1:
                raise RuntimeError("transient-boom")
            if idx == 2:
                await asyncio.sleep(2.5)
            if idx == 3:
                raise ValueError("permanent-boom")
            await tab.get(f"{pool_server}/item?id={idx}", wait_until="load")
            return await tab.title()

        async with best_driver.BrowserPool(
            concurrency=3,
            mode="context",
            headless=True,
            retries=1,
            retry_delay=0.05,
            timeout=0.8,
        ) as pool:
            # return_exceptions=True captures TimeoutError and ValueError while retrying item 1 to success
            res = await pool.map([0, 1, 2, 3], flaky_worker, return_exceptions=True)
            assert res[0] == "Item-0"
            assert res[1] == "Item-1"
            assert attempts[1] == 2
            assert isinstance(res[2], asyncio.TimeoutError)
            assert isinstance(res[3], ValueError)
            assert pool.stats()["retried"] >= 3
            assert pool.stats()["active"] == 0

            # fail-fast (return_exceptions=False) raises error & cancels siblings cleanly
            async def boom_worker(tab: best_driver.Tab, idx: int) -> str:
                if idx == 0:
                    raise RuntimeError("fatal-item-0")
                await asyncio.sleep(1.5)
                return f"slow-{idx}"

            with pytest.raises(RuntimeError, match="fatal-item-0"):
                await pool.map([0, 1, 2, 3, 4], boom_worker, return_exceptions=False, retries=0, timeout=5.0)

            assert pool.stats()["active"] == 0

            # Pool remains healthy after fail-fast cancellation
            async def single_job(tab: best_driver.Tab) -> str:
                await tab.get(f"{pool_server}/item?id=99", wait_until="load")
                return await tab.title()

            assert await pool.run(single_job, timeout=5.0) == "Item-99"

    asyncio.run(_run())


def test_pool_iter_completed_streaming_and_early_break(pool_server: str) -> None:
    async def _run() -> None:
        # Item 0 is slow (350ms), items 1..4 are fast (0ms) -> fast items should yield first
        delays = [350, 0, 0, 0, 0]

        async def fetch(tab: best_driver.Tab, item: Tuple[int, int]) -> str:
            idx, ms = item
            await tab.get(f"{pool_server}/item?id={idx}&ms={ms}", wait_until="load")
            return await tab.title()

        async with best_driver.BrowserPool(concurrency=3, mode="context", headless=True) as pool:
            seen_order: List[int] = []
            collected: Dict[int, str] = {}
            async for idx, _item, title in pool.iter_completed(enumerate(delays), fetch):
                seen_order.append(idx)
                collected[idx] = title

            assert len(collected) == 5
            assert all(collected[i] == f"Item-{i}" for i in range(5))
            # Slow item 0 should not finish first when 3 workers run in parallel
            assert seen_order[0] != 0

            # Early break after 2 items out of a lazy generator of 20 items:
            # `async with pool.iter_completed(...)` immediately cancels & disposes remaining workers
            def lazy_items() -> Iterator[Tuple[int, int]]:
                for i in range(20):
                    yield (i, 30)

            got = 0
            async with pool.iter_completed(lazy_items(), fetch) as stream:
                async for _idx, _item, _title in stream:
                    got += 1
                    if got == 2:
                        break

            assert got == 2
            assert pool.stats()["active"] == 0

        assert len(_CONTROLLERS) == 0

    asyncio.run(_run())


def test_pool_crash_recovery_both_modes(pool_server: str) -> None:
    async def _run() -> None:
        async def job(tab: best_driver.Tab) -> str:
            await tab.get(f"{pool_server}/item?id=7", wait_until="load")
            return await tab.title()

        for mode in ("context", "browser"):
            async with best_driver.BrowserPool(
                concurrency=1,
                mode=mode,
                headless=True,
                restart_on_crash=True,
                adblock=["||127.0.0.1^*/ads/track.js$script"],
            ) as pool:
                assert await pool.run(job) == "Item-7"
                old_browser = pool.browsers[0]
                old_port = old_browser.port
                before_blocked = pool.adblock_stats()["blocked"]
                assert before_blocked >= 1

                # Simulate unexpected Chromium process crash/exit
                await old_browser.stop()
                assert await old_browser.is_alive() is False

                # Next job auto-revives the dead browser slot even with retries=0
                assert await pool.run(job) == "Item-7"
                assert pool.stats()["restarts"] == 1
                revived = pool.browsers[0]
                assert await revived.is_alive() is True
                assert revived.port != old_port
                # Adblock stats from the retired browser are preserved & summed with the new one
                assert pool.adblock_stats()["blocked"] >= before_blocked + 1

    asyncio.run(_run())


def test_run_parallel_one_liner(pool_server: str) -> None:
    async def fetch(tab: best_driver.Tab, idx: int) -> str:
        await tab.get(f"{pool_server}/item?id={idx}", wait_until="load")
        assert await tab.evaluate("window.__adRan === undefined") is True
        return await tab.title()

    async def _run() -> None:
        titles = await best_driver.run_parallel(
            [1, 2, 3, 4, 5],
            fetch,
            concurrency=3,
            mode="context",
            headless=True,
            adblock=["||127.0.0.1^*/ads/track.js$script"],
        )
        assert titles == ["Item-1", "Item-2", "Item-3", "Item-4", "Item-5"]

    asyncio.run(_run())


def test_pool_adversarial_adblock_variants_popup_sweep_generator_error_and_concurrent_stop(
    pool_server: str, tmp_path: Path
) -> None:
    filter_file = tmp_path / "custom.txt"
    filter_file.write_text("||127.0.0.1^*/ads/track.js$script\n", encoding="utf-8")
    snap_file = tmp_path / "custom.dat"
    best_driver.AdblockEngine(lists=[filter_file], include_defaults=True).save_snapshot(snap_file)

    async def _run() -> None:
        async def check_blocked(tab: best_driver.Tab, idx: int) -> str:
            await tab.get(f"{pool_server}/item?id={idx}", wait_until="load")
            assert await tab.evaluate("window.__adRan === undefined") is True
            assert await tab.evaluate("window.__okRan === true") is True
            return await tab.title()

        # 1. Plain inline str rule, Path(.txt), and Path(.dat) all match start(adblock=...) semantics
        for adblock_opt in ("||127.0.0.1^*/ads/track.js$script", filter_file, snap_file):
            res = await best_driver.run_parallel(
                [1, 2],
                check_blocked,
                concurrency=2,
                headless=True,
                adblock=adblock_opt,
            )
            assert res == ["Item-1", "Item-2"]

        # 2. mode="browser" sweeps stray popup tabs opened by a job, leaving only the anchor tab
        async def open_popup_and_finish(tab: best_driver.Tab) -> str:
            await tab.get(f"{pool_server}/item?id=5", wait_until="load")
            await tab.evaluate(
                f"(() => {{ const a = document.createElement('a'); a.id = 'pop-link'; a.href = '{pool_server}/item?id=6'; a.target = '_blank'; a.textContent = 'Open'; document.body.appendChild(a); }})()"
            )
            await tab.click("#pop-link")
            await tab.sleep(0.2)
            return await tab.title()

        async with best_driver.BrowserPool(concurrency=1, mode="browser", headless=True) as pool:
            assert await pool.run(open_popup_and_finish) == "Item-5"
            tabs_after = await pool.browsers[0].tabs()
            assert len(tabs_after) == 1

        # 3. iter_completed() on empty input + broken input generator error propagation
        async with best_driver.BrowserPool(concurrency=2, mode="context", headless=True) as pool:
            empty_out = [x async for x in pool.iter_completed([], check_blocked)]
            assert empty_out == []

            def broken_gen() -> Iterator[int]:
                yield 1
                raise KeyError("bad-input-stream")

            with pytest.raises(KeyError, match="bad-input-stream"):
                async with pool.iter_completed(broken_gen(), check_blocked) as stream:
                    async for _ in stream:
                        pass

        # 4. Concurrent pool.stop() while jobs are waiting on semaphore raises clean RuntimeError/Exception
        pool = await best_driver.BrowserPool(concurrency=1, mode="context", headless=True).start()
        started_ev = asyncio.Event()

        async def slow_job(tab: best_driver.Tab) -> str:
            started_ev.set()
            await asyncio.sleep(2.0)
            return "done"

        t1 = asyncio.create_task(pool.run(slow_job))
        await started_ev.wait()
        t2 = asyncio.create_task(pool.run(slow_job))
        await asyncio.sleep(0.05)
        await pool.stop()

        outcomes = await asyncio.gather(t1, t2, return_exceptions=True)
        # Waiting job t2 must cleanly fail with RuntimeError (never TypeError/ValueError/AssertionError)
        assert isinstance(outcomes[1], RuntimeError)
        assert not pool.is_running

    asyncio.run(_run())
