"""High-level concurrent execution pool (`BrowserPool` & `run_parallel`) for `best-driver`.

Provides bounded concurrency over either:
- `mode="context"` (default): 1..K Chromium processes multiplexed across isolated
  `BrowserContext`s (separate cookies, storage, and proxies at ~5-10x lower RAM).
- `mode="browser"`: N dedicated Chromium processes (independent OS processes,
  `user_data_dir` profiles, and crash isolation).

Automatically compiles and shares a single native Rust `AdblockEngine` across
all browsers/contexts in the pool, handles per-job retries/timeouts, auto-restarts
crashed Chromium processes, and guarantees clean tab/context/browser disposal.
"""

from __future__ import annotations

import asyncio
import os
from dataclasses import dataclass, field
from typing import (
    Any,
    AsyncIterator,
    Awaitable,
    Callable,
    Dict,
    Generic,
    Iterable,
    Iterator,
    List,
    Literal,
    Optional,
    Sequence,
    Set,
    Tuple,
    TypedDict,
    TypeVar,
    Union,
    overload,
)

from .best_driver import AdblockEngine, Browser, Tab, start as _start_browser  # type: ignore[import-not-found]

T = TypeVar("T")
R = TypeVar("R")

PoolMode = Literal["context", "browser"]
PathLike = Union[str, os.PathLike[str]]


class PoolStats(TypedDict):
    """Runtime execution metrics returned by `BrowserPool.stats()`."""

    submitted: int
    completed: int
    failed: int
    retried: int
    restarts: int
    active: int
    browsers: int


@dataclass
class _BrowserSlot:
    slot_id: int
    browser: Browser
    anchor_tab: Optional[Tab] = None
    proxy: Optional[str] = None
    user_data_dir: Optional[str] = None
    in_flight: int = 0
    restart_lock: asyncio.Lock = field(default_factory=asyncio.Lock)


def _compile_shared_adblock(adblock: Any) -> Any:
    """Pre-compile custom adblock configs once so every browser/context shares one Rust engine.

    Matches `start(adblock=...)` semantics in Rust:
    - `os.PathLike` (not `str`): always load from file (`.dat` snapshot or filter list with defaults).
    - `str`: `.dat` or existing file loads from disk; otherwise parse as inline filter text.
    - `dict`: compiles `rules`/`lists` once into `engine` while preserving `cosmetic`/`surrogates`/`intercept_xhr`/`allow_domains`.
    - `Sequence[str]`: inline filter rules with defaults enabled.
    """
    if adblock is None or isinstance(adblock, (bool, AdblockEngine)):
        return adblock

    if isinstance(adblock, os.PathLike) and not isinstance(adblock, str):
        path_str = os.fspath(adblock)
        if path_str.lower().endswith(".dat"):
            return AdblockEngine.from_snapshot(path_str)
        return AdblockEngine(lists=[path_str], include_defaults=True)

    if isinstance(adblock, str):
        is_dat = adblock.lower().endswith(".dat")
        if is_dat:
            return AdblockEngine.from_snapshot(adblock)
        if os.path.isfile(adblock):
            return AdblockEngine(lists=[adblock], include_defaults=True)
        return AdblockEngine(rules=[adblock], include_defaults=True)

    if isinstance(adblock, dict):
        cfg = dict(adblock)
        if cfg.get("enabled") is False:
            return cfg
        if isinstance(cfg.get("engine"), AdblockEngine):
            return cfg

        include_defaults = bool(cfg.get("include_defaults", True))
        raw_lists = cfg.get("lists")
        raw_rules = cfg.get("rules")

        if raw_lists is not None:
            list_paths = [raw_lists] if isinstance(raw_lists, (str, os.PathLike)) else list(raw_lists)
            if len(list_paths) == 1 and os.fspath(list_paths[0]).lower().endswith(".dat") and not raw_rules:
                engine = AdblockEngine.from_snapshot(list_paths[0])
            else:
                rules_arg: Optional[Sequence[str]] = None
                if raw_rules is not None:
                    rules_arg = [raw_rules] if isinstance(raw_rules, str) else list(raw_rules)
                engine = AdblockEngine(
                    rules=rules_arg,
                    lists=list_paths,
                    include_defaults=include_defaults,
                )
        elif raw_rules is not None:
            rules_list = [raw_rules] if isinstance(raw_rules, str) else list(raw_rules)
            engine = AdblockEngine(rules=rules_list, include_defaults=include_defaults)
        elif not include_defaults:
            engine = AdblockEngine(rules=[], include_defaults=False)
        else:
            # Default rules already share Rust's process-wide OnceLock DEFAULT_ENGINE.
            return cfg

        cfg["engine"] = engine
        cfg.pop("rules", None)
        cfg.pop("lists", None)
        cfg.pop("include_defaults", None)
        return cfg

    if isinstance(adblock, Sequence) and not isinstance(adblock, (bytes, bytearray)):
        return AdblockEngine(rules=list(adblock), include_defaults=True)

    return adblock


class BrowserPool:
    """Managed pool of Chromium browsers or isolated `BrowserContext`s for concurrent automation.

    Example:
        ```python
        async with best_driver.BrowserPool(concurrency=5, adblock=True) as pool:
            titles = await pool.map(urls, fetch_title)
        ```
    """

    def __init__(
        self,
        concurrency: int = 4,
        *,
        mode: PoolMode = "context",
        browsers: Optional[int] = None,
        headless: Optional[bool] = None,
        hide_window: bool = False,
        browser_path: Optional[PathLike] = None,
        extra_args: Optional[Sequence[str]] = None,
        stealth: str = "standard",
        adblock: Any = None,
        proxy: Optional[str] = None,
        proxies: Optional[Sequence[str]] = None,
        user_data_dirs: Optional[Sequence[PathLike]] = None,
        context_kwargs: Optional[Dict[str, Any]] = None,
        retries: int = 0,
        retry_delay: float = 0.5,
        timeout: Optional[float] = None,
        restart_on_crash: bool = True,
    ) -> None:
        if concurrency < 1:
            raise ValueError("concurrency must be >= 1")
        if mode not in ("context", "browser"):
            raise ValueError(f"mode must be 'context' or 'browser', got {mode!r}")
        if retries < 0:
            raise ValueError("retries must be >= 0")
        if retry_delay < 0:
            raise ValueError("retry_delay must be >= 0")
        if timeout is not None and timeout <= 0:
            raise ValueError("timeout must be > 0 when set")

        resolved_dirs: Optional[List[str]] = None
        if user_data_dirs is not None:
            resolved_dirs = [os.fspath(p) for p in user_data_dirs]
            norm_dirs = {os.path.normcase(os.path.abspath(p)) for p in resolved_dirs}
            if len(norm_dirs) != len(resolved_dirs):
                raise ValueError("user_data_dirs must contain distinct profile directories")

        if mode == "browser":
            if browsers is not None and browsers != concurrency:
                raise ValueError(
                    "In mode='browser', each worker owns one browser; omit `browsers` or set `browsers == concurrency`."
                )
            if context_kwargs:
                raise ValueError("context_kwargs is only supported in mode='context'")
            browser_count = concurrency
        else:
            if browsers is not None:
                if browsers < 1:
                    raise ValueError("browsers must be >= 1")
                browser_count = browsers
            elif resolved_dirs:
                browser_count = len(resolved_dirs)
            else:
                browser_count = 1

        if resolved_dirs is not None and len(resolved_dirs) < browser_count:
            raise ValueError(
                f"user_data_dirs has {len(resolved_dirs)} entries, but pool requires {browser_count} browsers"
            )

        self._concurrency = concurrency
        self._mode: PoolMode = mode
        self._browser_count = browser_count
        self._headless = (not hide_window) if headless is None else headless
        self._hide_window = hide_window
        self._browser_path = os.fspath(browser_path) if browser_path is not None else None
        self._extra_args = list(extra_args) if extra_args is not None else None
        self._stealth = stealth
        self._raw_adblock = adblock
        self._shared_adblock: Any = None
        self._proxy = proxy
        self._proxies = list(proxies) if proxies is not None else None
        self._user_data_dirs = resolved_dirs
        self._context_kwargs: Dict[str, Any] = dict(context_kwargs) if context_kwargs else {}
        self._retries = retries
        self._retry_delay = retry_delay
        self._timeout = timeout
        self._restart_on_crash = restart_on_crash

        self._slots: List[_BrowserSlot] = []
        self._idle_slots: Optional[asyncio.Queue[_BrowserSlot]] = None
        self._sem: Optional[asyncio.Semaphore] = None
        self._open_streams: Set[PoolStream[Any, Any]] = set()
        self._started = False
        self._closed = False
        self._job_seq = 0

        # Pool telemetry
        self._submitted = 0
        self._completed = 0
        self._failed = 0
        self._retried = 0
        self._restarts = 0
        self._active = 0
        self._retired_adblock_stats: Dict[str, int] = {
            "checked": 0,
            "blocked": 0,
            "redirected": 0,
            "rewritten": 0,
            "cosmetic_injected": 0,
        }

    @property
    def concurrency(self) -> int:
        return self._concurrency

    @property
    def mode(self) -> PoolMode:
        return self._mode

    @property
    def browser_count(self) -> int:
        return self._browser_count

    @property
    def is_running(self) -> bool:
        return self._started and not self._closed

    @property
    def browsers(self) -> List[Browser]:
        """Return a snapshot list of active `Browser` instances owned by this pool."""
        return [slot.browser for slot in self._slots]

    def stats(self) -> PoolStats:
        return {
            "submitted": self._submitted,
            "completed": self._completed,
            "failed": self._failed,
            "retried": self._retried,
            "restarts": self._restarts,
            "active": self._active,
            "browsers": len(self._slots),
        }

    def adblock_stats(self) -> Dict[str, int]:
        totals = dict(self._retired_adblock_stats)
        for slot in self._slots:
            try:
                st = slot.browser.adblock_stats()
            except Exception:
                continue
            totals["checked"] += st["checked"]
            totals["blocked"] += st["blocked"]
            totals["redirected"] += st["redirected"]
            totals["rewritten"] += st["rewritten"]
            totals["cosmetic_injected"] += st["cosmetic_injected"]
        return totals

    def _slot_launch_kwargs(self, slot_id: int) -> Tuple[Optional[str], Optional[str], Dict[str, Any]]:
        slot_dir = self._user_data_dirs[slot_id] if self._user_data_dirs is not None else None
        if self._mode == "browser" and self._proxies:
            slot_proxy: Optional[str] = self._proxies[slot_id % len(self._proxies)]
        else:
            slot_proxy = self._proxy

        kwargs: Dict[str, Any] = {
            "headless": self._headless,
            "hide_window": self._hide_window,
            "stealth": self._stealth,
            "adblock": self._shared_adblock,
        }
        if self._browser_path is not None:
            kwargs["browser_path"] = self._browser_path
        if self._extra_args is not None:
            kwargs["extra_args"] = list(self._extra_args)
        if slot_proxy is not None:
            kwargs["proxy"] = slot_proxy
        if slot_dir is not None:
            kwargs["user_data_dir"] = slot_dir
        return slot_proxy, slot_dir, kwargs

    async def _launch_slot(self, slot_id: int) -> _BrowserSlot:
        slot_proxy, slot_dir, kwargs = self._slot_launch_kwargs(slot_id)
        browser: Browser = await _start_browser(**kwargs)
        anchor: Optional[Tab] = None
        if self._mode == "browser":
            # Keep one lightweight anchor tab open so closing worker tabs never exits Chromium.
            anchor = await browser.main_tab()
        return _BrowserSlot(
            slot_id=slot_id,
            browser=browser,
            anchor_tab=anchor,
            proxy=slot_proxy,
            user_data_dir=slot_dir,
        )

    async def start(self) -> BrowserPool:
        """Launch all pool browser slots (idempotent)."""
        if self._started and not self._closed:
            return self
        if self._closed:
            raise RuntimeError("BrowserPool has already been stopped; create a new BrowserPool instance.")

        self._shared_adblock = await asyncio.to_thread(_compile_shared_adblock, self._raw_adblock)

        launch_tasks = [asyncio.create_task(self._launch_slot(i)) for i in range(self._browser_count)]
        results = await asyncio.gather(*launch_tasks, return_exceptions=True)

        started_slots: List[_BrowserSlot] = []
        first_err: Optional[BaseException] = None
        for res in results:
            if isinstance(res, BaseException):
                if first_err is None:
                    first_err = res
            else:
                started_slots.append(res)

        if first_err is not None:
            await asyncio.gather(*(s.browser.stop() for s in started_slots), return_exceptions=True)
            raise first_err

        started_slots.sort(key=lambda s: s.slot_id)
        self._slots = started_slots
        self._sem = asyncio.Semaphore(self._concurrency)
        if self._mode == "browser":
            q: asyncio.Queue[_BrowserSlot] = asyncio.Queue()
            for slot in self._slots:
                q.put_nowait(slot)
            self._idle_slots = q
        self._started = True
        return self

    async def stop(self) -> None:
        """Close all Chromium instances in the pool cleanly (idempotent)."""
        if self._closed:
            return
        self._closed = True
        self._started = False
        streams = list(self._open_streams)
        self._open_streams.clear()
        if streams:
            await asyncio.gather(*(s.aclose() for s in streams), return_exceptions=True)
        slots = list(self._slots)
        self._slots.clear()
        self._idle_slots = None
        self._sem = None
        if slots:
            for slot in slots:
                self._snapshot_retired_stats(slot.browser)
            await asyncio.gather(*(s.browser.stop() for s in slots), return_exceptions=True)

    async def __aenter__(self) -> BrowserPool:
        await self.start()
        return self

    async def __aexit__(self, *args: Any) -> Literal[False]:
        await self.stop()
        return False

    def _ensure_running(self) -> None:
        if not self._started or self._closed or self._sem is None:
            raise RuntimeError(
                "BrowserPool is not started. Use `async with BrowserPool(...) as pool:` or `await pool.start()`."
            )

    def _snapshot_retired_stats(self, browser: Browser) -> None:
        try:
            st = browser.adblock_stats()
        except Exception:
            return
        self._retired_adblock_stats["checked"] += st["checked"]
        self._retired_adblock_stats["blocked"] += st["blocked"]
        self._retired_adblock_stats["redirected"] += st["redirected"]
        self._retired_adblock_stats["rewritten"] += st["rewritten"]
        self._retired_adblock_stats["cosmetic_injected"] += st["cosmetic_injected"]

    async def _maybe_restart_slot(self, slot: _BrowserSlot) -> bool:
        """Restart `slot.browser` if it has crashed/disconnected and `restart_on_crash` is enabled."""
        if not self._restart_on_crash or self._closed:
            return False
        async with slot.restart_lock:
            if self._closed:
                return False
            try:
                if await slot.browser.is_alive():
                    return False
            except Exception:
                pass
            old_browser = slot.browser
            self._snapshot_retired_stats(old_browser)
            try:
                await old_browser.stop()
            except Exception:
                pass
            new_slot = await self._launch_slot(slot.slot_id)
            slot.browser = new_slot.browser
            slot.anchor_tab = new_slot.anchor_tab
            self._restarts += 1
            return True

    def _pick_context_slot(self) -> _BrowserSlot:
        if not self._slots:
            raise RuntimeError("BrowserPool has been stopped.")
        return min(self._slots, key=lambda s: (s.in_flight, s.slot_id))

    async def _execute_once(
        self,
        job_id: int,
        invoke: Callable[[Tab], Awaitable[R]],
        timeout: Optional[float],
    ) -> R:
        self._ensure_running()
        if self._mode == "context":
            slot = self._pick_context_slot()
            slot.in_flight += 1
            ctx: Any = None
            try:
                ctx_opts = dict(self._context_kwargs)
                if self._proxies:
                    ctx_opts["proxy"] = self._proxies[job_id % len(self._proxies)]
                if "adblock" not in ctx_opts and self._shared_adblock is not None:
                    ctx_opts["adblock"] = self._shared_adblock

                try:
                    alive = await slot.browser.is_alive()
                except Exception:
                    alive = False
                if not alive:
                    await self._maybe_restart_slot(slot)

                ctx = await slot.browser.new_context(**ctx_opts)
                tab = await ctx.new_tab()
                coro = invoke(tab)
                if timeout is not None:
                    return await asyncio.wait_for(coro, timeout=timeout)
                return await coro
            except Exception:
                await self._maybe_restart_slot(slot)
                raise
            finally:
                if ctx is not None:
                    try:
                        await asyncio.wait_for(ctx.close(), timeout=5.0)
                    except Exception:
                        pass
                slot.in_flight = max(0, slot.in_flight - 1)
        else:
            idle_q = self._idle_slots
            if idle_q is None:
                raise RuntimeError("BrowserPool has been stopped.")
            slot = await idle_q.get()
            if self._closed:
                raise RuntimeError("BrowserPool has been stopped.")
            slot.in_flight += 1
            tab_to_close: Optional[Tab] = None
            try:
                # If the browser died externally while idle, revive it before creating a tab.
                try:
                    alive = await slot.browser.is_alive()
                except Exception:
                    alive = False
                if not alive:
                    await self._maybe_restart_slot(slot)

                tab = await slot.browser.new_tab()
                tab_to_close = tab
                coro = invoke(tab)
                if timeout is not None:
                    return await asyncio.wait_for(coro, timeout=timeout)
                return await coro
            except Exception:
                await self._maybe_restart_slot(slot)
                raise
            finally:
                if tab_to_close is not None:
                    try:
                        await asyncio.wait_for(tab_to_close.close(), timeout=5.0)
                    except Exception:
                        pass
                # Sweep any stray popup tabs opened by the job while preserving the anchor tab.
                if not self._closed and slot.anchor_tab is not None:
                    anchor_id = slot.anchor_tab.target_id
                    try:
                        open_tabs = await asyncio.wait_for(slot.browser.tabs(), timeout=3.0)
                        for extra_tab in open_tabs:
                            if extra_tab.target_id != anchor_id:
                                try:
                                    await asyncio.wait_for(extra_tab.close(), timeout=3.0)
                                except Exception:
                                    pass
                    except Exception:
                        pass
                slot.in_flight = max(0, slot.in_flight - 1)
                if not self._closed and self._idle_slots is not None:
                    self._idle_slots.put_nowait(slot)

    async def _run_job(
        self,
        invoke: Callable[[Tab], Awaitable[R]],
        *,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> R:
        self._ensure_running()
        sem = self._sem
        assert sem is not None
        max_retries = self._retries if retries is None else retries
        if max_retries < 0:
            raise ValueError("retries must be >= 0")
        eff_timeout = self._timeout if timeout is None else timeout
        if eff_timeout is not None and eff_timeout <= 0:
            raise ValueError("timeout must be > 0 when set")

        job_id = self._job_seq
        self._job_seq += 1
        self._submitted += 1

        attempt = 0
        while True:
            self._ensure_running()
            async with sem:
                self._ensure_running()
                self._active += 1
                try:
                    res = await self._execute_once(job_id, invoke, eff_timeout)
                    self._completed += 1
                    return res
                except asyncio.CancelledError:
                    raise
                except Exception:
                    if attempt < max_retries and not self._closed:
                        attempt += 1
                        self._retried += 1
                    else:
                        self._failed += 1
                        raise
                finally:
                    self._active = max(0, self._active - 1)

            if self._retry_delay > 0:
                await asyncio.sleep(self._retry_delay)

    async def run(
        self,
        fn: Callable[[Tab], Awaitable[R]],
        *,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> R:
        """Execute a single async job `fn(tab)` on the next available pool worker."""
        return await self._run_job(fn, retries=retries, timeout=timeout)

    @overload
    async def map(
        self,
        items: Iterable[T],
        fn: Callable[[Tab, T], Awaitable[R]],
        *,
        return_exceptions: Literal[False] = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> List[R]: ...

    @overload
    async def map(
        self,
        items: Iterable[T],
        fn: Callable[[Tab, T], Awaitable[R]],
        *,
        return_exceptions: Literal[True],
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> List[Union[R, BaseException]]: ...

    @overload
    async def map(
        self,
        items: Iterable[T],
        fn: Callable[[Tab, T], Awaitable[R]],
        *,
        return_exceptions: bool = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> List[Any]: ...

    async def map(
        self,
        items: Iterable[T],
        fn: Callable[[Tab, T], Awaitable[R]],
        *,
        return_exceptions: bool = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> List[Any]:
        """Run `fn(tab, item)` concurrently over `items`, preserving input order.

        Uses at most `concurrency` worker coroutines (O(concurrency) memory).
        When `return_exceptions=False`, the first unrecovered error cancels remaining
        workers cleanly and re-raises.
        """
        self._ensure_running()
        item_list = list(items)
        total = len(item_list)
        if total == 0:
            return []

        results: List[Any] = [None] * total
        next_idx = 0
        worker_count = min(self._concurrency, total)
        first_error: Optional[BaseException] = None
        workers: List[asyncio.Task[None]] = []

        async def _worker() -> None:
            nonlocal next_idx, first_error
            while True:
                if first_error is not None and not return_exceptions:
                    return
                if next_idx >= total:
                    return
                idx = next_idx
                next_idx += 1
                item = item_list[idx]

                async def _invoke(tab: Tab, _item: T = item) -> R:
                    return await fn(tab, _item)

                try:
                    results[idx] = await self._run_job(_invoke, retries=retries, timeout=timeout)
                except asyncio.CancelledError:
                    raise
                except BaseException as exc:
                    if return_exceptions:
                        results[idx] = exc
                    else:
                        if first_error is None:
                            first_error = exc
                        for t in workers:
                            if t is not asyncio.current_task() and not t.done():
                                t.cancel()
                        return

        workers = [asyncio.create_task(_worker()) for _ in range(worker_count)]
        try:
            await asyncio.gather(*workers, return_exceptions=True)
        except BaseException:
            for t in workers:
                if not t.done():
                    t.cancel()
            await asyncio.gather(*workers, return_exceptions=True)
            raise

        if first_error is not None:
            raise first_error
        return results

    @overload
    def iter_completed(
        self,
        items: Iterable[T],
        fn: Callable[[Tab, T], Awaitable[R]],
        *,
        return_exceptions: Literal[False] = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> PoolStream[T, R]: ...

    @overload
    def iter_completed(
        self,
        items: Iterable[T],
        fn: Callable[[Tab, T], Awaitable[R]],
        *,
        return_exceptions: Literal[True],
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> PoolStream[T, Union[R, BaseException]]: ...

    @overload
    def iter_completed(
        self,
        items: Iterable[T],
        fn: Callable[[Tab, T], Awaitable[R]],
        *,
        return_exceptions: bool = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> PoolStream[T, Any]: ...

    def iter_completed(
        self,
        items: Iterable[T],
        fn: Callable[[Tab, T], Awaitable[R]],
        *,
        return_exceptions: bool = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> PoolStream[T, Any]:
        """Stream `(index, item, result)` tuples as soon as each job completes.

        Supports both `async for idx, item, res in pool.iter_completed(...):` and
        `async with pool.iter_completed(...) as stream:` (recommended when breaking
        out of the loop early so in-flight workers cancel immediately on exit).
        """
        self._ensure_running()
        return PoolStream(
            self,
            items,
            fn,
            return_exceptions=return_exceptions,
            retries=retries,
            timeout=timeout,
        )


class PoolStream(Generic[T, R]):
    """Async iterator and async context manager returned by `BrowserPool.iter_completed()`."""

    def __init__(
        self,
        pool: BrowserPool,
        items: Iterable[T],
        fn: Callable[[Tab, T], Awaitable[Any]],
        *,
        return_exceptions: bool = False,
        retries: Optional[int] = None,
        timeout: Optional[float] = None,
    ) -> None:
        self._pool = pool
        self._it: Iterator[Tuple[int, T]] = enumerate(items)
        self._fn = fn
        self._return_exceptions = return_exceptions
        self._retries = retries
        self._timeout = timeout
        self._out_q: asyncio.Queue[Optional[Tuple[int, T, Any, bool]]] = asyncio.Queue()
        self._workers: List[asyncio.Task[None]] = []
        self._stop_feeding = False
        self._started = False
        self._closed = False
        self._active_workers = 0

    def _start_workers(self) -> None:
        if self._started or self._closed:
            return
        self._started = True
        self._pool._open_streams.add(self)
        self._active_workers = self._pool.concurrency

        async def _worker() -> None:
            try:
                while not self._stop_feeding:
                    try:
                        idx, item = next(self._it)
                    except StopIteration:
                        return
                    except BaseException as exc:
                        self._stop_feeding = True
                        await self._out_q.put((0, None, exc, True))  # type: ignore[arg-type]
                        return

                    async def _invoke(tab: Tab, _item: T = item) -> Any:
                        return await self._fn(tab, _item)

                    try:
                        val = await self._pool._run_job(
                            _invoke, retries=self._retries, timeout=self._timeout
                        )
                        await self._out_q.put((idx, item, val, False))
                    except asyncio.CancelledError:
                        raise
                    except BaseException as exc:
                        if self._return_exceptions:
                            await self._out_q.put((idx, item, exc, False))
                        else:
                            self._stop_feeding = True
                            await self._out_q.put((idx, item, exc, True))
                            return
            finally:
                self._active_workers -= 1
                if self._active_workers == 0:
                    await self._out_q.put(None)

        self._workers = [asyncio.create_task(_worker()) for _ in range(self._pool.concurrency)]

    async def aclose(self) -> None:
        """Cancel any in-flight workers and wait for clean tab/context disposal."""
        if self._closed:
            return
        self._closed = True
        self._stop_feeding = True
        self._pool._open_streams.discard(self)
        workers = list(self._workers)
        self._workers.clear()
        for t in workers:
            if not t.done():
                t.cancel()
        if workers:
            await asyncio.gather(*workers, return_exceptions=True)

    def __aiter__(self) -> AsyncIterator[Tuple[int, T, R]]:
        self._start_workers()
        return self

    async def __anext__(self) -> Tuple[int, T, R]:
        if self._closed:
            raise StopAsyncIteration
        if not self._started:
            self._start_workers()
        entry = await self._out_q.get()
        if entry is None:
            await self.aclose()
            raise StopAsyncIteration
        idx, item, payload, is_fatal = entry
        if is_fatal:
            await self.aclose()
            raise payload
        return idx, item, payload

    async def __aenter__(self) -> PoolStream[T, R]:
        self._start_workers()
        return self

    async def __aexit__(self, *args: Any) -> Literal[False]:
        await self.aclose()
        return False


@overload
async def run_parallel(
    items: Iterable[T],
    fn: Callable[[Tab, T], Awaitable[R]],
    *,
    concurrency: int = 4,
    mode: PoolMode = "context",
    browsers: Optional[int] = None,
    headless: Optional[bool] = None,
    hide_window: bool = False,
    browser_path: Optional[PathLike] = None,
    extra_args: Optional[Sequence[str]] = None,
    stealth: str = "standard",
    adblock: Any = None,
    proxy: Optional[str] = None,
    proxies: Optional[Sequence[str]] = None,
    user_data_dirs: Optional[Sequence[PathLike]] = None,
    context_kwargs: Optional[Dict[str, Any]] = None,
    retries: int = 0,
    retry_delay: float = 0.5,
    timeout: Optional[float] = None,
    return_exceptions: Literal[False] = False,
    restart_on_crash: bool = True,
) -> List[R]: ...


@overload
async def run_parallel(
    items: Iterable[T],
    fn: Callable[[Tab, T], Awaitable[R]],
    *,
    concurrency: int = 4,
    mode: PoolMode = "context",
    browsers: Optional[int] = None,
    headless: Optional[bool] = None,
    hide_window: bool = False,
    browser_path: Optional[PathLike] = None,
    extra_args: Optional[Sequence[str]] = None,
    stealth: str = "standard",
    adblock: Any = None,
    proxy: Optional[str] = None,
    proxies: Optional[Sequence[str]] = None,
    user_data_dirs: Optional[Sequence[PathLike]] = None,
    context_kwargs: Optional[Dict[str, Any]] = None,
    retries: int = 0,
    retry_delay: float = 0.5,
    timeout: Optional[float] = None,
    return_exceptions: Literal[True],
    restart_on_crash: bool = True,
) -> List[Union[R, BaseException]]: ...


@overload
async def run_parallel(
    items: Iterable[T],
    fn: Callable[[Tab, T], Awaitable[R]],
    *,
    concurrency: int = 4,
    mode: PoolMode = "context",
    browsers: Optional[int] = None,
    headless: Optional[bool] = None,
    hide_window: bool = False,
    browser_path: Optional[PathLike] = None,
    extra_args: Optional[Sequence[str]] = None,
    stealth: str = "standard",
    adblock: Any = None,
    proxy: Optional[str] = None,
    proxies: Optional[Sequence[str]] = None,
    user_data_dirs: Optional[Sequence[PathLike]] = None,
    context_kwargs: Optional[Dict[str, Any]] = None,
    retries: int = 0,
    retry_delay: float = 0.5,
    timeout: Optional[float] = None,
    return_exceptions: bool = False,
    restart_on_crash: bool = True,
) -> List[Any]: ...


async def run_parallel(
    items: Iterable[T],
    fn: Callable[[Tab, T], Awaitable[R]],
    *,
    concurrency: int = 4,
    mode: PoolMode = "context",
    browsers: Optional[int] = None,
    headless: Optional[bool] = None,
    hide_window: bool = False,
    browser_path: Optional[PathLike] = None,
    extra_args: Optional[Sequence[str]] = None,
    stealth: str = "standard",
    adblock: Any = None,
    proxy: Optional[str] = None,
    proxies: Optional[Sequence[str]] = None,
    user_data_dirs: Optional[Sequence[PathLike]] = None,
    context_kwargs: Optional[Dict[str, Any]] = None,
    retries: int = 0,
    retry_delay: float = 0.5,
    timeout: Optional[float] = None,
    return_exceptions: bool = False,
    restart_on_crash: bool = True,
) -> List[Any]:
    """One-shot convenience wrapper around `BrowserPool.map()`.

    Launches a `BrowserPool`, executes `fn(tab, item)` concurrently over `items`
    in input order, and closes all Chromium instances before returning.
    """
    if concurrency < 1:
        raise ValueError("concurrency must be >= 1")
    item_list = list(items)
    if not item_list:
        return []
    eff_concurrency = min(concurrency, len(item_list))
    eff_browsers = browsers
    if mode == "browser" and eff_browsers is not None:
        eff_browsers = min(eff_browsers, eff_concurrency)
    async with BrowserPool(
        concurrency=eff_concurrency,
        mode=mode,
        browsers=eff_browsers,
        headless=headless,
        hide_window=hide_window,
        browser_path=browser_path,
        extra_args=extra_args,
        stealth=stealth,
        adblock=adblock,
        proxy=proxy,
        proxies=proxies,
        user_data_dirs=user_data_dirs,
        context_kwargs=context_kwargs,
        retries=retries,
        retry_delay=retry_delay,
        timeout=timeout,
        restart_on_crash=restart_on_crash,
    ) as pool:
        return await pool.map(item_list, fn, return_exceptions=return_exceptions)


__all__ = [
    "BrowserPool",
    "PoolMode",
    "PoolStats",
    "PoolStream",
    "run_parallel",
]
