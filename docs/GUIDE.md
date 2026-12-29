# `best-driver` Production Guide

> Looking for Quickstart, Installation, or the full API Reference? See [`README.md`](https://github.com/real-coder-xD/best-driver/blob/main/README.md) or [Home](index.md).

Practical deep-dive guide for advanced production patterns in `best-driver`:
1. **Native Rust Adblock (`AdblockEngine`)** — runs outside the Python GIL inside the Tokio CDP multiplexer, with zero MITM (100% TLS/JA4 parity) and no `--load-extension`.
2. **High-Performance Concurrency (`BrowserPool` & `run_parallel`)** — manages concurrent workloads using lightweight isolated `BrowserContext`s or dedicated `Browser` processes, sharing one compiled Rust adblock engine, rotating proxies, handling retries/timeouts, and auto-recovering crashed Chromium instances.
3. **Shared Live Profiles & Win32 Cloaking (`reuse_existing=True`, `new_window=True`, `hide_window=True`)** — run multiple threads/scripts and separate OS windows against one logged-in profile with OS file locks, or cloak real headful Chromium invisibly on Windows.
4. **Hybrid `http_tls` Handoff, Closed Shadow DOM / OOPIFs & Production Ops** — hand off browser sessions to `http_tls` (`~200–350 req/s`), survive reloading cross-origin iframes, capture interactive HTML failure traces, and run 24/7 conflict-safe profile cleanup.

---

## Table of Contents

- [1. Native Rust Adblock (`AdblockEngine`)](#1-native-rust-adblock-adblockengine)
  - [1.1 One-Line Quickstart (`adblock=True`)](#11-one-line-quickstart-adblocktrue)
  - [1.2 Loading Large Filter Lists (EasyList / EasyPrivacy / uBlock) & Binary `.dat` Snapshots](#12-loading-large-filter-lists-easylist--easyprivacy--ublock--binary-dat-snapshots)
  - [1.3 Detailed Configuration (`dict` config, `allow_domains`, `intercept_xhr`)](#13-detailed-configuration-dict-config-allow_domains-intercept_xhr)
  - [1.4 Runtime Toggle per `BrowserContext` or `Tab`](#14-runtime-toggle-per-browsercontext-or-tab)
  - [1.5 Notes on YouTube, Facebook, Proxies & `tab.route()`](#15-notes-on-youtube-facebook-proxies--tabroute)
- [2. Concurrent Execution with `BrowserPool` & `run_parallel`](#2-concurrent-execution-with-browserpool--run_parallel)
  - [2.1 Choosing a Mode: `mode="context"` vs `mode="browser"`](#21-choosing-a-mode-modecontext-vs-modebrowser)
  - [2.2 One-Line Batch Execution with `run_parallel()`](#22-one-line-batch-execution-with-run_parallel)
  - [2.3 Reusable `BrowserPool` (Multi-Chrome + Proxy Rotation + Shared Adblock)](#23-reusable-browserpool-multi-chrome--proxy-rotation--shared-adblock)
  - [2.4 Persistent Multi-Profile Execution (`mode="browser"` + `user_data_dirs`)](#24-persistent-multi-profile-execution-modebrowser--user_data_dirs)
  - [2.5 Streaming Large Batches (`iter_completed`) & Safe Early Break](#25-streaming-large-batches-iter_completed--safe-early-break)
  - [2.6 Retries, Timeouts, `return_exceptions`, and Crash Auto-Recovery](#26-retries-timeouts-return_exceptions-and-crash-auto-recovery)
- [3. Shared Live Profiles & Multi-Window Tasks (`reuse_existing=True` + `new_window=True`)](#3-shared-live-profiles--multi-window-tasks-reuse_existingtrue--new_windowtrue)
  - [3.1 Architecture Decision: Same Account vs. Different Accounts](#31-architecture-decision-same-account-vs-different-accounts)
  - [3.2 Running Concurrent Scripts / Threads on One Account with Separate OS Windows](#32-running-concurrent-scripts--threads-on-one-account-with-separate-os-windows)
  - [3.3 Tiling Multiple Windows Side-by-Side (`new_window=True` + `set_window_bounds()`)](#33-tiling-multiple-windows-side-by-side-new_windowtrue--set_window_bounds)
  - [3.4 How OS Locks, Lease Refcounting & Crash Safety Work](#34-how-os-locks-lease-refcounting--crash-safety-work)
  - [3.5 `keep_open=True` Handoff, Rules & Pitfalls](#35-keep_opentrue-handoff-rules--pitfalls)
- [4. Invisible Real Headful Mode (`hide_window=True`), Isolated World & Visual Overlays](#4-invisible-real-headful-mode-hide_windowtrue-isolated-world--visual-overlays)
  - [4.1 `headless=True` vs. `hide_window=True` Decision Matrix](#41-headlesstrue-vs-hide_windowtrue-decision-matrix)
  - [4.2 Usage with `start()`, `BrowserPool`, and Shared Profiles](#42-usage-with-start-browserpool-and-shared-profiles)
  - [4.3 Stealth Isolated World JS (`evaluate` & `add_init_script` with `isolated=True`)](#43-stealth-isolated-world-js-evaluate--add_init_script-with-isolatedtrue)
  - [4.4 Drawing on Pages: Level 1 (`mode="shadow"` / `draw_hud`) vs. Level 2 (`mode="cdp"`)](#44-drawing-on-pages-level-1-modeshadow--draw_hud-vs-level-2-modecdp)
  - [4.5 Desktop & Mobile App Mode (`start_app`, `start_mobile_app`, Android/iOS & Win32 Chrome)](#45-desktop--mobile-app-mode-start_app-start_mobile_app-androidios--win32-chrome)
- [5. Hybrid Browser → `http_tls` Session Handoff (`tab.tls_session()`)](#5-hybrid-browser--http_tls-session-handoff-tabtls_session)
  - [5.1 Browser Login / Challenge Once → Burst API Calls at 200–350 req/s](#51-browser-login--challenge-once--burst-api-calls-at-200350-reqs)
  - [5.2 Bi-Directional Cookie Sync & JA4 Parity Notes](#52-bi-directional-cookie-sync--ja4-parity-notes)
- [6. Closed Shadow DOM, Cross-Origin OOPIF Iframes & Actionability](#6-closed-shadow-dom-cross-origin-oopif-iframes--actionability)
  - [6.1 Piercing `#shadow-root (closed)` Without Injecting Wrappers](#61-piercing-shadow-root-closed-without-injecting-wrappers)
  - [6.2 Surviving Reloading Cross-Origin Iframes (`frame_locator()`)](#62-surviving-reloading-cross-origin-iframes-frame_locator)
  - [6.3 Actionability, Overlays, `sr-only` Checkboxes & `force=True`](#63-actionability-overlays-sr-only-checkboxes--forcetrue)
- [7. Production Ops: HTML Trace Viewer, HAR & 24/7 Safe `cleanup()`](#7-production-ops-html-trace-viewer-har--247-safe-cleanup)
  - [7.1 Auto-Capturing Interactive `trace.html` on Failed Headless / Cloaked Runs](#71-auto-capturing-interactive-tracehtml-on-failed-headless--cloaked-runs)
  - [7.2 Recording HAR Waterfalls & Scheduled Server Cleanup (`cleanup()`)](#72-recording-har-waterfalls--scheduled-server-cleanup-cleanup)
- [8. Using Real `threading` / `multiprocessing`](#8-using-real-threading--multiprocessing)
- [9. Quick Parameter Reference](#9-quick-parameter-reference)

---

## 1. Native Rust Adblock (`AdblockEngine`)

### 1.1 One-Line Quickstart (`adblock=True`)

Pass `adblock=True` to `best_driver.start(...)` or `best_driver.connect(...)`:

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start(headless=False, adblock=True) as browser:
        tab = await browser.get("https://www.speedtest.net/", wait_until="domcontentloaded")
        await tab.sleep(2.0)

        print("Tab stats:", tab.adblock_stats())
        # {'checked': ..., 'blocked': ..., 'redirected': ..., 'rewritten': ..., 'cosmetic_injected': ...}
        print("Browser stats:", browser.adblock_stats())


if __name__ == "__main__":
    asyncio.run(main())
```

Built-in defaults (`adblock=True`) include:
- Network blocking for major ad networks and trackers (DoubleClick, Google Ads, Taboola, Outbrain, PopAds, PopCash, ExoClick, TrafficJunky, MGID, PropellerAds, etc.).
- **Surrogate Redirects (`$redirect`)**: returns `200 OK` drop-in stubs for `adsbygoogle.js`, `analytics.js`, `ga.js`, `gtm.js`, `gpt.js`, `1x1.gif`, `noopjs`, etc. so anti-adblock checks and callbacks keep working.
- **Cosmetic Hiding (`##`, `#@#`, `:style()`)**: hides ad containers via `document.adoptedStyleSheets` (bypasses strict `Content-Security-Policy: style-src 'none'`, makes zero `<body>` DOM mutations, and never enables `Runtime.enable`).
- **uBlock Scriptlets (`##+js(...)`)**: built-in `set-constant`, `json-prune`, `json-prune-objects`, `no-window-open-if`, `no-setTimeout-if`, `abort-on-property-read/write`, etc., including rules for YouTube and Facebook Sponsored posts.

---

### 1.2 Loading Large Filter Lists (EasyList / EasyPrivacy / uBlock) & Binary `.dat` Snapshots

For full-strength filtering (~100k–150k rules), compile once into a binary `.dat` snapshot. Subsequent runs reload in **~4–5 ms** and match at **~3.7 µs/request**:

```python
import asyncio
from pathlib import Path
import best_driver

SNAPSHOT = Path("filters.dat")


def load_engine() -> best_driver.AdblockEngine:
    if SNAPSHOT.exists():
        # Near-instant reload (~4-5 ms)
        return best_driver.AdblockEngine.from_snapshot(SNAPSHOT)

    # Compile once from standard ABP / uBlock filter lists
    engine = best_driver.AdblockEngine(
        lists=[
            "easylist.txt",
            "easyprivacy.txt",
            "ublock-filters.txt",
        ],
        rules=[
            "||custom-ads.example^",
            "example.com##.promo-banner",
        ],
        include_defaults=True,
    )
    engine.save_snapshot(SNAPSHOT)  # Atomic write (safe across processes)
    return engine


async def main() -> None:
    engine = load_engine()
    async with await best_driver.start(headless=True, adblock=engine) as browser:
        tab = await browser.get("https://example.com", wait_until="load")
        print(browser.adblock_stats())


if __name__ == "__main__":
    asyncio.run(main())
```

---

### 1.3 Detailed Configuration (`dict` config, `allow_domains`, `intercept_xhr`)

```python
async with await best_driver.start(
    headless=True,
    adblock={
        "enabled": True,
        "rules": [
            "||ads.example.com^",
            "||example.com^$removeparam=utm_source",
            "example.com##.sponsored-box",
        ],
        "lists": ["easylist.txt"],       # optional: text filter lists or .dat snapshots
        "include_defaults": True,
        "cosmetic": True,                # enable CSS hiding + scriptlets
        "surrogates": True,              # return 200 OK stubs instead of hard-blocking on $redirect
        "intercept_xhr": False,          # default False so streaming POST APIs (YouTube Shorts) never stall
        "allow_domains": [               # bypass adblock on these domains (and subdomains)
            "checkout.myshop.com",
            "payment.example.com",
        ],
    },
) as browser:
    tab = await browser.get("https://example.com")
```

> **When should you enable `intercept_xhr=True`?**
> By default (`intercept_xhr=False`), CDP `Fetch.enable` intercepts `Document`, `Script`, `Image`, `Stylesheet`, `Media`, `Font`, `Ping`, and `Other` while skipping `XHR`/`Fetch` so Chromium's `DevToolsURLLoaderInterceptor` never stalls streaming `POST` requests (such as YouTube Shorts). Enable `intercept_xhr=True` only when you explicitly need `$xhr` or `$removeparam` rules applied to in-page `fetch()` / `XMLHttpRequest` calls.

---

### 1.4 Runtime Toggle per `BrowserContext` or `Tab`

```python
async with await best_driver.start(headless=True, adblock=True) as browser:
    # Context A inherits Browser adblock; Context B disables it completely
    async with (
        await browser.new_context() as ctx_clean,
        await browser.new_context(adblock=False) as ctx_raw,
    ):
        tab_a = await ctx_clean.get("https://example.com")
        tab_b = await ctx_raw.get("https://example.com")

    # Toggle directly on an open tab
    tab = await browser.main_tab()
    await tab.set_adblock(False)
    await tab.reload()
    await tab.set_adblock(True, rules=["||tracker.example^"], intercept_xhr=False)
```

---

### 1.5 Notes on YouTube, Facebook, Proxies & `tab.route()`

- **YouTube / Facebook**: `adblock=True` handles `ytInitialPlayerResponse` out of the box (pruning `adPlacements` / `playerAds` while keeping Shorts smooth) and filters Facebook Sponsored GraphQL/DOM items without breaking media playback.
- **Coexistence with `tab.route()`**: when a Python handler is attached via `await tab.route(...)`, Rust continues running **cosmetic hiding** in the background and evaluates network adblock rules before dispatching requests to your route callback. Calling `await tab.unroute()` automatically restores the native Rust `Fetch` loop.
- **Authenticated Proxies (`http://user:pass@host:port`)**: the Tokio loop handles both `Fetch.authRequired` (proxy authentication) and adblock filtering on the same pipeline with zero conflicts.

---

## 2. Concurrent Execution with `BrowserPool` & `run_parallel`

### 2.1 Choosing a Mode: `mode="context"` vs `mode="browser"`

| Mode | Architecture | Memory Usage | When to Use |
| :--- | :--- | :--- | :--- |
| **`mode="context"`** *(default)* | `1..K` Chromium processes (`browsers=1` default); each job runs in a fresh isolated `BrowserContext` (separate cookies, `localStorage`, proxy) and disposes on exit. | **Very low** (~5–10× less RAM than spawning one Chrome per worker). | Crawling/scraping hundreds or thousands of URLs, link checking, per-job proxy rotation, stateless sessions. |
| **`mode="browser"`** | `N` independent Chromium processes (`concurrency=N`); each worker owns a dedicated browser + `user_data_dir`. | Higher (~150–300 MB / Chrome). | Running multiple accounts with persistent disk profiles (`user_data_dir`), or when full OS-process isolation is required. |

---

### 2.2 One-Line Batch Execution with `run_parallel()`

Best for one-shot batches — automatically launches the pool, preserves input ordering in results, and shuts down every browser cleanly:

```python
import asyncio
import best_driver


async def scrape_title(tab: best_driver.Tab, url: str) -> dict:
    await tab.get(url, wait_until="domcontentloaded")
    return {
        "url": url,
        "title": await tab.title(),
    }


async def main() -> None:
    urls = [f"https://example.com/?page={i}" for i in range(1, 21)]

    results = await best_driver.run_parallel(
        urls,
        scrape_title,
        concurrency=5,         # up to 5 concurrent workers
        mode="context",        # low RAM, fresh context per URL
        headless=True,
        adblock=True,          # single shared Rust adblock engine for the entire pool
        retries=1,             # retry once on transient errors
        timeout=20.0,          # 20s max per attempt
    )
    for row in results:
        print(row)


if __name__ == "__main__":
    asyncio.run(main())
```

---

### 2.3 Reusable `BrowserPool` (Multi-Chrome + Proxy Rotation + Shared Adblock)

Use `BrowserPool` when running multiple consecutive batches against warm browsers (avoiding repeated Chromium startup overhead):

```python
import asyncio
import best_driver


async def fetch_page(tab: best_driver.Tab, url: str) -> str:
    await tab.get(url, wait_until="domcontentloaded")
    return await tab.title()


async def main() -> None:
    urls = [f"https://example.com/?p={i}" for i in range(30)]

    async with best_driver.BrowserPool(
        concurrency=6,
        mode="context",
        browsers=2,                                   # spread 6 contexts across 2 Chromium processes
        headless=True,
        adblock={"lists": ["filters.dat"]},           # loaded/compiled once, shared across both Chromes
        proxies=[                                     # round-robin proxy rotation per job
            "http://user1:pass1@proxy1:8080",
            "http://user2:pass2@proxy2:8080",
        ],
        context_kwargs={"viewport": {"width": 1280, "height": 720}},
        retries=1,
        retry_delay=0.5,
        timeout=25.0,
    ) as pool:
        # Run a full batch preserving input order
        titles = await pool.map(urls, fetch_page, return_exceptions=True)

        # Or submit an ad-hoc single job on the warm pool
        single = await pool.run(lambda tab: tab.evaluate("navigator.userAgent"))

        print("Pool stats:", pool.stats())
        print("Adblock stats:", pool.adblock_stats())


if __name__ == "__main__":
    asyncio.run(main())
```

---

### 2.4 Persistent Multi-Profile Execution (`mode="browser"` + `user_data_dirs`)

Each worker slot is bound to a dedicated `user_data_dir` and proxy. After each job, the pool closes the worker tab and sweeps any stray `target="_blank"` popups while keeping the anchor tab alive and preserving on-disk cookies/storage:

```python
import asyncio
import best_driver


async def check_account(tab: best_driver.Tab, task: str) -> str:
    await tab.get(task, wait_until="load")
    return await tab.title()


async def main() -> None:
    async with best_driver.BrowserPool(
        concurrency=3,
        mode="browser",
        headless=False,
        # hide_window=True,  # Windows: real headful Chrome cloaked invisibly (no taskbar/focus steal)
        user_data_dirs=[
            "./profiles/acc_01",
            "./profiles/acc_02",
            "./profiles/acc_03",
        ],
        proxies=[
            "http://u1:p1@proxy1:8080",
            "http://u2:p2@proxy2:8080",
            "http://u3:p3@proxy3:8080",
        ],
        adblock=True,
    ) as pool:
        results = await pool.map(
            ["https://example.com/a", "https://example.com/b", "https://example.com/c"],
            check_account,
        )
        print(results)


if __name__ == "__main__":
    asyncio.run(main())
```

> Note: In `mode="browser"`, every directory in `user_data_dirs` must be distinct (preventing Chrome profile-lock contention), and the list length must be `>= concurrency`. `context_kwargs` applies to `mode="context"` only.

---

### 2.5 Streaming Large Batches (`iter_completed`) & Safe Early Break

For thousands of URLs (or lazy generators), use `pool.iter_completed(...)` to yield `(index, item, result)` as each job finishes with bounded `O(concurrency)` memory:

```python
async with best_driver.BrowserPool(concurrency=5, adblock=True) as pool:
    # Wrap with `async with` when breaking early so in-flight workers cancel cleanly
    async with pool.iter_completed(huge_url_generator(), fetch_page, return_exceptions=True) as stream:
        async for idx, url, result in stream:
            if isinstance(result, Exception):
                print(f"[{idx}] Error {url}: {result}")
                continue
            print(f"[{idx}] Done {url} -> {result}")
            if "target-keyword" in result:
                break  # Cancels remaining in-flight tabs/contexts immediately, zero leaks
```

---

### 2.6 Retries, Timeouts, `return_exceptions`, and Crash Auto-Recovery

- **`retries=N, retry_delay=0.5`**: retries a failed job up to `N` times on network errors, timeouts, or page crashes.
- **`timeout=20.0`**: hard deadline per job attempt (`asyncio.TimeoutError`).
- **`return_exceptions=False` (default)**: fail-fast — the first unrecoverable failure cancels all remaining in-flight workers in the batch and re-raises the exception.
- **`return_exceptions=True`**: continues running other jobs and places the `Exception` instance at that item's index in the result list.
- **`restart_on_crash=True` (default)**: if a Chromium process crashes or disconnects mid-run, the pool automatically revives that exact slot (preserving `user_data_dir`, `proxy`, and `adblock`) and carries forward cumulative `adblock_stats()`.

---

## 3. Shared Live Profiles & Multi-Window Tasks (`reuse_existing=True` + `new_window=True`)

### 3.1 Architecture Decision: Same Account vs. Different Accounts

Choose the isolation model that matches your accounts:

| Scenario | Recommended Pattern | Why |
| :--- | :--- | :--- |
| **1 logged-in account** running multiple concurrent tasks (e.g. Script A scraping feeds while Script B replies/posts) | `start(user_data_dir="./profiles/acc_a", reuse_existing=True)` + `browser.new_tab(url, new_window=True)` | Runs **1 Chromium process** with N independent OS windows sharing live cookies, `localStorage`, proxy, and device fingerprint (`datr`/`sb`). Avoids `SingletonLock` crashes, avoids duplicate-device alerts, and uses far less RAM than N Chrome processes. |
| **N different accounts** needing long-term persistent sessions (e.g. managing multiple Facebook/social profiles) | `BrowserPool(mode="browser", user_data_dirs=["./profiles/acc_1", "./profiles/acc_2", ...], proxies=[...])` | **Never share one `user_data_dir` across two different accounts.** Separate directories isolate cookies (`c_user`/`xs`), device tokens (`datr`/`sb`), caches, and per-account proxies completely. |
| **N different accounts** loaded from exported cookies / `storage_state` with minimal RAM | `BrowserPool(mode="context", browsers=1, proxies=[...])` + `load_cookies()` / `load_storage_state()` | Each job gets an isolated Incognito `BrowserContext` (separate cookies, storage, and proxy) inside 1 Chrome process (~5–10× less RAM). |

---

### 3.2 Running Concurrent Scripts / Threads on One Account with Separate OS Windows

You can run two completely separate Python scripts (or two OS threads via `ThreadPoolExecutor`) targeting the **exact same `user_data_dir`** at the exact same millisecond. The first caller launches Chromium; every subsequent caller attaches seamlessly over CDP and opens its own independent OS window (`new_window=True`, identical to pressing `Ctrl+N` in Chrome):

```python
import asyncio
import concurrent.futures
import best_driver

PROFILE = "./profiles/account_a"


def run_worker(task_name: str, url: str) -> dict:
    async def _run() -> dict:
        async with await best_driver.start(
            headless=False,
            hide_window=True,          # Windows: cloak all windows invisibly (or False to see them)
            user_data_dir=PROFILE,
            reuse_existing=True,       # attach if already running; close only when last worker exits
            adblock=True,
        ) as browser:
            # Open an independent OS window sharing the live cookies & localStorage
            tab = await browser.new_tab(url, new_window=True, width=1000, height=720)
            try:
                return {
                    "task": task_name,
                    "port": browser.port,
                    "window_id": (await tab.get_window_bounds())["window_id"],
                    "visibility": await tab.evaluate("document.visibilityState"),  # "visible"
                    "title": await tab.title(),
                }
            finally:
                # Close ONLY this task's window — never affects other workers' windows
                await tab.close()

    return asyncio.run(_run())


if __name__ == "__main__":
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        f1 = pool.submit(run_worker, "monitor", "https://example.com/?task=monitor")
        f2 = pool.submit(run_worker, "poster", "https://example.com/?task=poster")
        print(f1.result())
        print(f2.result())
```

The exact same code works across **two independent terminal processes** (`python worker_monitor.py` and `python worker_poster.py` started at any time).

---

### 3.3 Tiling Multiple Windows Side-by-Side (`new_window=True` + `set_window_bounds()`)

When running visibly (`headless=False, hide_window=False`), combine `new_window=True` with `tab.set_window_bounds(...)` to arrange each worker cleanly on screen without overlapping:

```python
async with await best_driver.start(
    headless=False,
    user_data_dir="./profiles/account_a",
    reuse_existing=True,
) as browser:
    left_tab = await browser.new_tab("https://example.com/1", new_window=True, width=640, height=760)
    await left_tab.set_window_bounds(left=0, top=0, width=640, height=760)

    right_tab = await browser.new_tab("https://example.com/2", new_window=True, width=640, height=760)
    await right_tab.set_window_bounds(left=650, top=0, width=640, height=760)

    # Both windows have `document.visibilityState === "visible"` and live-synced cookies
    await asyncio.gather(left_tab.sleep(3.0), right_tab.sleep(3.0))
    await left_tab.close()
    await right_tab.close()
```

---

### 3.4 How OS Locks, Lease Refcounting & Crash Safety Work

`reuse_existing=True` coordinates across both Python threads and independent OS processes using pure-Rust kernel advisory locks (`LockFileEx` on Windows, `flock` on Linux/macOS — zero external dependencies):

1. **Serialized Launch/Attach/Shutdown (`<user_data_dir>/.best_driver.lock`)**:
   - Acquires an exclusive OS lock (`LOCK_EX`) before probing `<user_data_dir>/DevToolsActivePort` over live loopback TCP.
   - If Chromium is already alive on that profile, the caller attaches immediately via CDP without touching `SingletonLock`.
   - If not (or if a prior crash left a stale `DevToolsActivePort`), the caller launches Chromium while holding `LOCK_EX` until CDP is ready, then releases `LOCK_EX` so waiting callers attach immediately.
2. **Active Client Lease Tracking (`<user_data_dir>/.best_driver.users`)**:
   - Every connected client (both launcher and attached peers) holds a shared OS lock (`LOCK_SH`).
   - On `browser.stop()` (or `async with` exit), the client acquires `.best_driver.lock`, releases its own `LOCK_SH`, and tests `try_lock_exclusive()` on `.best_driver.users`:
     - **Another client is still active** (`try_lock_exclusive` returns `False`): closes only this client's CDP WebSocket and leaves Chromium alive.
     - **This is the last client** (`try_lock_exclusive` returns `True`, and `keep_open=False`): sends graceful `Browser.close` and waits for both the CDP port and the recorded Chromium PID (`<user_data_dir>/.best_driver.pid`) to exit before releasing `.best_driver.lock` — preventing TOCTOU collisions if a new script starts right during shutdown.
3. **Abrupt Process Kill & GC Safety**:
   - If the original launcher process is hard-killed (`SIGKILL` / `TerminateProcess` / `os._exit(1)`), the OS kernel automatically releases its `LOCK_SH` handle. Surviving attached clients keep running uninterrupted, and the last surviving client closes Chromium cleanly when it finishes.
   - If a script forgets `await browser.stop()` and drops the `Browser` handle via Python GC while another client is active, `BrowserCore::drop` detects the active peer and detaches instead of killing the shared browser.
4. **Windows `hide_window=True` Continuity**:
   - When both launcher and attached clients pass `hide_window=True`, attached clients read `.best_driver.pid` and run their own lightweight `CloakWatcher`, so new windows opened even *after* the launcher exits remain fully cloaked.

---

### 3.5 `keep_open=True` Handoff, Rules & Pitfalls

- **Handoff with `keep_open=True`**: Script 1 can launch with `start(user_data_dir=P, reuse_existing=True, keep_open=True)` and exit leaving Chromium open; Script 2 can later attach with `start(user_data_dir=P, reuse_existing=True, keep_open=False)` and cleanly close Chromium when done.
- **Always use `new_tab()` + `tab.close()` (avoid fighting over `main_tab()`)**: when multiple tasks share one browser, each task should create its own tab/window via `new_tab(..., new_window=True)` (or `new_tab(...)`) and close it in a `finally:` block.
- **Browser-level launch flags are fixed by the first launcher**: flags like `headless`, `browser_path`, `proxy`, and `extra_args` apply when Chromium starts; subsequent attaching callers reuse the already-running process (use `browser.new_context(proxy=...)` if you need an isolated incognito context with a different proxy).
- **Manual Chrome without remote debugging**: if a normal Chrome window opened manually by hand (without `--remote-debugging-port`) already locks `user_data_dir`, there is no `DevToolsActivePort` to attach to — close that manual window first; `best-driver` fails fast with a clear error message.
- **`user_data_dir=None` fallback**: passing `reuse_existing=True` without `user_data_dir` safely launches isolated temporary profiles as usual.

---

## 4. Invisible Real Headful Mode (`hide_window=True`), Isolated World & Visual Overlays

### 4.1 `headless=True` vs. `hide_window=True` Decision Matrix

| Criteria | `headless=True` (`--headless=new`) | `hide_window=True` (`headless=False`, Windows) |
| :--- | :--- | :--- |
| **Supported OS** | Windows, Linux, macOS, Docker/VPS | **Windows only** (safe no-op on Linux/macOS) |
| **Anti-Bot Resilience** | Strong (`v0.5.2+`: Sannysoft 57/57, Rebrowser 16/16, CreepJS 0% headless/stealth) | **Maximum** — 100% genuine desktop headful Chromium binary & compositor |
| **Chrome Extensions & DRM** | Limited / unsupported for many extensions | **Full native support** |
| **Visual / Input Disruption** | None | **None** — 0 ms screen flash, absent from Taskbar & Alt-Tab, click-through, zero focus stealing, zero spinning busy cursor (`STARTF_FORCEOFFFEEDBACK`) |
| **DOM Visibility & Rendering** | `visibilityState="visible"` | `visibilityState="visible"`, full hardware GPU, `requestAnimationFrame`, full-page & element screenshots, downloads |
| **RAM / GPU Overhead** | Lowest (best for high-volume server scraping) | Slightly higher (desktop compositor) |

---

### 4.2 Usage with `start()`, `BrowserPool`, and Shared Profiles

```python
import asyncio
import best_driver


async def main() -> None:
    # 1. Single invisible headful browser
    async with await best_driver.start(
        headless=False,
        hide_window=True,
        adblock=True,
    ) as browser:
        tab = await browser.get("https://bot.sannysoft.com", wait_until="networkidle")
        print("visibilityState:", await tab.evaluate("document.visibilityState"))  # "visible"
        await tab.screenshot("sannysoft_hidden.png", full_page=True)

    # 2. BrowserPool / run_parallel: passing `hide_window=True` automatically sets `headless=False`
    async def check(tab: best_driver.Tab, url: str) -> str:
        await tab.get(url, wait_until="domcontentloaded")
        return await tab.title()

    titles = await best_driver.run_parallel(
        ["https://example.com/?1", "https://example.com/?2"],
        check,
        concurrency=2,
        mode="browser",
        hide_window=True,
        adblock=True,
    )
    print(titles)


if __name__ == "__main__":
    asyncio.run(main())
```

> **Note:** On Windows, `hide_window=True` also cloaks any popup OS windows (`window.open(...)`), windows created via `new_tab(..., new_window=True)`, and preserves explicit `--window-position=X,Y` if passed in `extra_args`.

---

### 4.3 Stealth Isolated World JS (`evaluate` & `add_init_script` with `isolated=True`)

Chromium can run two completely separate V8 JavaScript worlds against the **same live DOM**:
- **Main World (`isolated=False`)**: the page's own JS environment (`window`, React/Vue globals, and anti-bot monkey-patch traps such as Rebrowser's `mainWorldExecution` detector).
- **Isolated World (`isolated=True`)**: a private V8 world created via `Page.createIsolatedWorld` / `Page.addScriptToEvaluateOnNewDocument(worldName=...)` (zero `Runtime.enable`). It reads and manipulates the live DOM while completely invisible to Main World globals, prototype checks, and call-stack traps.

Use a shared `world_name` when you want `add_init_script(..., isolated=True)` (which runs automatically before page scripts on every navigation) to share private state with later `tab.evaluate(..., isolated=True, world_name=...)` calls:

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start(headless=True) as browser:
        tab = await browser.main_tab()

        # Runs before every page script inside private V8 world "bot_world"
        # (also works on `BrowserContext`: `await ctx.add_init_script(..., isolated=True)`)
        await tab.add_init_script(
            "globalThis.__seen = []; document.addEventListener('DOMContentLoaded', () => globalThis.__seen.push(location.href));",
            isolated=True,
            world_name="bot_world",
        )
        await tab.get("https://example.com", wait_until="load")

        # Main World cannot see `globalThis.__seen` at all -> "undefined"
        print("Main world:", await tab.evaluate("typeof window.__seen"))

        # Matching isolated world reads both live DOM and private state with zero traps triggered
        data = await tab.evaluate(
            "({ seen: globalThis.__seen, links: Array.from(document.querySelectorAll('a')).map(a => a.href) })",
            isolated=True,
            world_name="bot_world",
        )
        print("Isolated world:", data)


if __name__ == "__main__":
    asyncio.run(main())
```

> **Note on hooking Main World APIs (`window.fetch`, `JSON.parse`, `navigator`):** Any JS monkey-patch on Main World prototypes can be caught by cross-realm `iframe.contentWindow.Function.prototype.toString` checks. To inspect or rewrite network requests/responses invisibly, use Rust CDP **`tab.route()`** or **`adblock=...`** instead of hooking `window.fetch` in JS.

---

### 4.4 Drawing on Pages: Level 1 (`mode="shadow"` / `draw_hud`) vs. Level 2 (`mode="cdp"`)

When you want to highlight target elements, draw bounding boxes, or display a live status HUD directly on the browser viewport at native 60fps (zero external-window lag), choose the mode that fits your stealth vs. visual needs:

| Criteria | Level 1 — `mode="shadow"` & `draw_hud()` | Level 2 — `mode="cdp"` |
| :--- | :--- | :--- |
| **Mechanism** | Isolated V8 world (`__bd_overlay`) + opaque Closed `#shadow-root` on `document.documentElement` | Chromium native CDP `Overlay.highlightNode` / `Overlay.highlightRect` |
| **DOM Mutations (`MutationObserver`)** | 1 empty anonymous `<div>` host (`host.shadowRoot === null`, no `id`/`class`) | **0 DOM nodes, 0 DOM mutations, 0 JS** |
| **Main World JS / Prototype Leak** | **Zero** (`window.__bdOverlay === undefined`, zero prototype patches) | **Zero** |
| **Strict CSP (`style-src 'none'`)** | **Yes** (`shadow.adoptedStyleSheets`, zero inline `style` attributes — even inline `style="..."` inside `draw_hud(html=True)` is auto-migrated before mount) | **Yes** (browser compositor, no CSS/DOM) |
| **Live Scroll / Layout Tracking** | **Yes** (`rAF`-throttled `scroll`/`resize` + `ResizeObserver` on target & document — 0% CPU when idle) | **Yes** (native compositor tracks node) |
| **Click / Hover Pass-Through** | Yes (`pointer-events: none`; `elementFromPoint` hits underlying page elements) | Yes (rendered by browser compositor above DOM) |
| **Multiple Simultaneous Boxes** | **Yes** (stack as many highlights as needed) | Single active highlight at a time (Chrome CDP behavior) |
| **Custom Labels & Floating HUD** | **Yes** (`label="TARGET"`, `draw_hud()` text or rich HTML in any corner) | Native Chrome element info tooltip (on selector highlight) |
| **Closed `#shadow-root` Target Support** | **Yes** (Smart Locator resolves elements inside Closed Shadow DOM) | **Yes** (`Overlay.highlightNode` via pierced `backendNodeId`) |
| **Best For** | Rich live HUDs, multi-box visual debugging, labeled targets | Strictest DOM-integrity pages where even 1 host node must not touch DOM |

#### Complete Example: Switching Between Level 2 (`cdp`) and Level 1 (`shadow` + `draw_hud`)

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start(headless=False) as browser:
        tab = await browser.get("https://example.com", wait_until="load")

        # ── Level 2: Zero-DOM CDP Overlay (`mode="cdp"`) ──
        # Highlight any Smart Locator (CSS, XPath, text:, @attr — even inside Closed Shadow DOM)
        await tab.highlight("h1", mode="cdp", color="#38bdf844", outline_color="#38bdf8")
        await tab.sleep(1.0)

        # Or highlight a raw viewport rectangle (x, y, width, height) with auto-clear
        await tab.highlight((20, 20, 320, 90), mode="cdp", color="rgba(52,211,153,0.25)", duration_ms=1200)
        await tab.sleep(1.3)
        await tab.clear_overlay("cdp")  # hides highlight and calls Overlay.disable cleanly

        # ── Level 1: 60fps Isolated World + Closed Shadow DOM (`mode="shadow"` & `draw_hud`) ──
        # Stack multiple labeled bounding boxes (click-through, opaque Closed Shadow DOM)
        await tab.highlight("h1", mode="shadow", label="TITLE", outline_color="#38bdf8")
        await tab.highlight("a", mode="shadow", label="NEXT LINK", color="#34d39933", outline_color="#34d399")
        await tab.highlight({"x": 40, "y": 260, "width": 200, "height": 50}, mode="shadow", label="ZONE", duration_ms=1500)

        # Floating HUD badge + stacked toasts (built-in themes: dark / light / glass / minimal / neon, or custom)
        await tab.draw_hud("WORKER #1\nStatus: RUNNING", position="top-right")
        await tab.toast("Login succeeded", level="success", theme="glass", duration_ms=2500, position="bottom-right")
        await tab.toast("Rate limit hit, backing off 5s", level="warn", theme="neon", duration_ms=2500, position="bottom-right")
        await tab.toast(
            "Custom brand alert",
            theme="light",
            accent="#a855f7",
            icon="★",
            style={"border-radius": "14px", "font-size": "13px"},
            position="bottom-right",
        )
        await tab.sleep(1.0)
        await tab.draw_hud(
            "<span style='color:#34d399'>● DONE</span> · 12 items scraped",
            html=True,
            position="bottom-left",
            style="border-color:#34d399;",
        )
        await tab.sleep(1.5)

        # Clean restore: removes Closed Shadow host (and disables CDP Overlay if active)
        await tab.clear_overlay("all")  # or "shadow" / "cdp"


if __name__ == "__main__":
    asyncio.run(main())
```

**Supported color formats** for `color` and `outline_color`: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(r,g,b)`, and `rgba(r,g,b,a)`.

#### Customizing `toast()` & `draw_hud()` Themes, Colors & Sizes

Both `tab.toast(...)` and `tab.draw_hud(...)` render through **`shadow.adoptedStyleSheets`** (zero inline `style` attributes — works even under strict `Content-Security-Policy: style-src 'none'`), share **5 built-in themes**, and accept custom `accent` and CSS `style` (`str` or `dict[str, str]`) to control exact colors, font size, padding, width, and border radius (`toast()` also accepts `icon`, or `""` to hide the badge):

| Theme | Visual Style |
| :--- | :--- |
| **`"dark"`** *(default)* | Deep slate (`rgba(15,23,42,0.92)`), crisp accent border + left bar, subtle shadow. |
| **`"light"`** | Clean white card (`rgba(255,255,255,0.97)`), dark slate text, soft elevation shadow. |
| **`"glass"`** | Frosted translucent glass (`backdrop-filter: blur(12px)`), subtle bright border. |
| **`"minimal"`** | Compact flat dark pill (`padding: 6px 10px`, no heavy drop shadow). |
| **`"neon"`** | High-contrast dark card with glowing neon border & text matching `level` or `accent`. |

Default level colors (`level`): `"info"` (`#38bdf8`), `"success"` (`#34d399`), `"warn"` (`#fbbf24`), `"error"` (`#f87171`).

```python
# Full color & size customization on tab.toast(...)
await tab.toast(
    "Worker #1 · Processing batch 3/10",
    theme="dark",
    accent="#22c55e",              # overrides left bar, border, and icon badge color
    icon="⚡",                      # custom badge glyph (or "" to hide icon)
    style={
        "background": "linear-gradient(135deg, #1e1b4b, #0f172a)",
        "color": "#f8fafc",
        "font-size": "15px",       # text size
        "padding": "12px 18px",    # box padding
        "min-width": "280px",      # minimum width
        "max-width": "520px",      # maximum width
        "border-radius": "12px",
    },
    duration_ms=4000,              # 0 = stay until tab.clear_overlay()
    position="bottom-right",       # "top-right" | "top-left" | "bottom-right" | "bottom-left"
)

# Custom theme, accent, color & size on tab.draw_hud(...) (CSS str or dict)
await tab.draw_hud(
    "LIVE MONITOR · 42 req/s",
    position="top-left",
    theme="glass",
    accent="#34d399",
    style={"font-size": "14px", "padding": "10px 16px", "max-width": "480px"},
)

# Custom color & dimensions on tab.highlight(...)
await tab.highlight(
    (50, 80, 400, 120),            # (x, y, width, height) in viewport pixels
    mode="shadow",                 # or "cdp" for zero-DOM overlay
    color="#f43f5e33",             # translucent fill (#rrggbbaa or rgba(...))
    outline_color="#f43f5e",       # border & label color
    label="TARGET ZONE",
)
```

---

### 4.5 Desktop & Mobile App Mode (`start_app`, `start_mobile_app`, Android/iOS & Win32 Chrome)

Use `best_driver.start_app()` / `best_driver.start_mobile_app()` (or attach to an existing tab via `best_driver.apply_desktop_mode()`) to run Chromium as a standalone desktop or portrait mobile app window (`--app=`, zero tab bar or address bar) while retaining full stealth, profiles, and CDP control.

```python
import asyncio
import best_driver


async def main() -> None:
    # Standalone Desktop App (Windows: optional custom .ico + AUMID taskbar identity)
    async with await best_driver.start_app(
        "https://example.com",
        title="My Desktop App",
        app_id="com.example.myapp",    # separates taskbar grouping/icon from Chrome on Windows
        # icon="assets/my_app.ico",    # user-provided .ico path (no-op on macOS/Linux)
        size=(1100, 720),
        context_menu="block",          # blocks Chrome context menu; keeps copy/paste in inputs
        block_shortcuts=True,          # blocks F5, F12, Ctrl+R/P/S/U, Ctrl+Shift+I/J/C
        dialogs="toast",               # routes alert()/confirm()/prompt() into Closed Shadow toasts
        new_window_mode="inherit",     # "inherit" (Ctrl+N/popup stays app->app) | "block" | "native"
    ) as app:
        await app.notify("App Ready", "Running in standalone app mode", level="success")
        # Open a second chromeless app window (or press Ctrl+N directly):
        # win2 = await app.new_window()
        # Live toggle app -> browser -> app (keeps session/cookies live):
        # br = await app.switch_mode("browser", open_browser_window=True, close_previous=True)
        # app2 = await br.switch_mode("app")

    # Standalone Portrait Mobile App (Android or iOS)
    async with await best_driver.start_mobile_app(
        "https://bot-detector.rebrowser.net/",
        device="pixel_8",              # Android: pixel_8, pixel_9_pro, galaxy_s24, galaxy_s24_ultra, android_compact
                                       # iOS:     iphone_16, iphone_16_pro_max, iphone_15_pro, iphone_14, iphone_se
        title="Android Pixel 8",
    ) as mobile:
        await mobile.tab.tap(200, 320)
        await mobile.tab.touch_swipe(200, 620, 200, 200)


if __name__ == "__main__":
    asyncio.run(main())
```

**Design & Stealth Notes:**
- **Zero Main World Pollution & Consistent New Windows:** context-menu and shortcut guards live inside an isolated V8 world (`world_name="__bd_app"`), never touching Main World globals. With `new_window_mode="inherit"` (default), `Ctrl+N`, `target="_blank"` popups, and `await handle.new_window()` keep every child window in the exact same mode (`app → app` opens a chromeless window from `about:blank` first so Android/iOS UA never leaks; `browser → browser` keeps regular browser chrome). `await handle.restore()` removes all init scripts (including `child_handles`), detaches live listeners, restores Win32 chrome, and clears mobile emulation.
- **Custom Icon (`icon=`) & Taskbar Identity (`app_id=`):** `best-driver` ships with zero extra image dependencies — users pass their own `.ico` path (`icon="path/to/app.ico"`). On Windows, `apply_window_chrome()` pre-validates the `.ico` atomically via `LoadImageW`, applies `WM_SETICON` (small + large) and `PKEY_AppUserModel_ID`, and destroys owned `HICON`s on restore/`stop()`/`Drop`. Pair `icon=` with `app_id="com.yourorg.app"` so Windows Explorer groups your app separately from Chrome.
- **`frameless=True` Stealth Footgun:** stripping `WS_CAPTION | WS_THICKFRAME` sets `outerHeight - innerHeight == 0`. Keep `frameless=False` (default `--app=` thin titlebar, `39px` delta) on strict anti-bot sites; reserve `frameless=True` for internal/custom desktop UIs.
- **Android vs. iOS Parity:**
  - **Android (`pixel_8`, `galaxy_s24`, ...):** highest stealth parity on Chromium (same Blink/V8 engine, authentic reduced UA `Android 10; K`, live-matched Chrome version & GREASE Client Hints, `Sec-CH-UA-Mobile: ?1`, `navigator.maxTouchPoints == 5`, and Web Worker `platform = "Linux armv81"` sync).
  - **iOS (`iphone_16`, `iphone_16_pro_max`, ...):** sets iOS Safari UA, `navigator.platform = "iPhone"` (including Web Workers), touch events, and cleanly deletes `Navigator.prototype.deviceMemory` & `window.chrome` so modern anti-bots (`Rebrowser`, `BotD`, `BrowserScan`, `deviceandbrowserinfo`, `CreepJS`) pass cleanly. Note that Chromium's Blink engine still differs from native iOS WebKit at deep hardware/CSS levels, so prefer Android presets for maximum anti-bot stealth.
- **Interactive Demo:** see [`examples/desktop_app_demo.py`](https://github.com/real-coder-xD/best-driver/blob/main/examples/desktop_app_demo.py) (`--site`, `--mobile [preset]`, `--frameless`, `--new-window-mode`).

---

## 5. Hybrid Browser → `http_tls` Session Handoff (`tab.tls_session()`)

Install the optional Rust BoringSSL HTTP bridge with `pip install "best-driver[tls]"`.

### 5.1 Browser Login / Challenge Once → Burst API Calls at 200–350 req/s

Instead of loading hundreds of JSON/HTML pages inside Chromium, open the site once in real Chromium to complete JS challenges or login, then hand off the live session to `http_tls`:

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start(
        headless=False,
        hide_window=True,
        proxy="http://user:pass@proxy.example.com:8080",
        adblock=True,
    ) as browser:
        tab = await browser.get("https://example.com/dashboard", wait_until="networkidle")

        # 1 line: inherits exact proxy or IPv4/IPv6 local_address, HTTP/2, TLS preset,
        # 13-header Chromium wire order, User-Agent, Sec-CH-UA*, and all HttpOnly cookies
        async with await tab.tls_session() as tls:
            pages = await asyncio.gather(
                *[tls.get(f"https://example.com/api/items?page={i}") for i in range(1, 51)]
            )
            print("Fetched:", len(pages), "HTTP version:", pages[0].http_version)

            # Push any refreshed session/CSRF cookies from `http_tls` back into Chromium
            await tab.sync_from_tls(tls)


if __name__ == "__main__":
    asyncio.run(main())
```

### 5.2 Bi-Directional Cookie Sync & JA4 Parity Notes

- **Dual-stack IPv4 / IPv6 safety**: when no proxy is configured, `tab.tls_session()` inspects CDP `remoteIPAddress` and auto-binds `local_address="::"` or `"0.0.0.0"` so dual-stack CDNs never see an IP family jump between Chromium and `http_tls`.
- **Domain-scoped `HttpOnly` jar**: cookies are loaded into `http_tls`'s Rust cookie jar per domain/path (zero cross-domain cookie leakage), and `await tab.sync_from_tls(tls)` writes refreshed or host-only cookies back into Chromium's active `BrowserContext`.
- **Exact 12-char `JA4` suffix**: Chrome 156+ hardcodes post-quantum `mldsa44/65/87` signature algorithms in `JA4_R`. If an endpoint pins byte-for-byte `JA4` equality across browser and HTTP client, pass `browser_path` pointing at a Chrome for Testing `131–149` binary so Chromium and `http_tls` emit the exact same `JA4` (`t13d1516h2_8daaf6152771_d8a2da3f94cd`).

---

## 6. Closed Shadow DOM, Cross-Origin OOPIF Iframes & Actionability

### 6.1 Piercing `#shadow-root (closed)` Without Injecting Wrappers

`best-driver` never monkey-patches `Element.prototype.attachShadow` (which anti-bot scripts detect). Instead, when a selector misses in the light/open DOM, it automatically falls back to CDP `DOM.getDocument(pierce=True)` / `DOM.describeNode(pierce=True)` across `ele`, `eles`, `wait_for`, `click`, `fill`, `human_type`, `attr`, `upload_file`, and `screenshot`:

```python
# Works transparently even when the input/button lives inside `#shadow-root (closed)`
await tab.get_by_label("Email address").fill("alice@example.com")
await tab.get_by_role("button", name="Continue", exact=True).click()
await tab.click("@data-testid=submit-btn")
```

### 6.2 Surviving Reloading Cross-Origin Iframes (`frame_locator()`)

Static `tab.iframe(...)` handles go stale whenever an SPA re-mounts or reloads a payment/verification `<iframe>`. Use lazy, auto-retrying `tab.frame_locator(...)` (supports nested iframes and cross-origin OOPIFs, including screenshots clipped to the parent viewport):

```python
# Re-resolves the OOPIF chain on every action — survives full iframe reloads
checkout_frame = tab.frame_locator("iframe[src*='checkout']")
nested = checkout_frame.frame_locator("iframe.card-input")

await nested.get_by_placeholder("Card number").fill("4242...")
await checkout_frame.get_by_role("button", name="Pay now").click()
```

### 6.3 Actionability, Overlays, `sr-only` Checkboxes & `force=True`

By default, `tab.click()`, `el.click()`, and `locator.click()` run Playwright-grade actionability checks before firing Bézier cursor input:
1. Visible (`display != none`, `visibility != hidden`, `opacity > 0`, non-zero rect).
2. Enabled (`!disabled`, `aria-disabled !== "true"`).
3. **2-frame bounding-box stability** (waits for CSS transitions / layout shifts to settle).
4. **Shadow-DOM-aware `elementFromPoint` hit-test** (waits for transient spinners/modals obscuring the button to vanish).

- **Tailwind / Bootstrap `sr-only` hidden checkboxes**: `tab.check("#agree")` / `locator.check()` automatically falls back to clicking the visible associated `<label>` (Light DOM & Shadow DOM) and checks `aria-checked="true"`.
- **When to pass `force=True`**: only when a site intentionally places a permanent transparent pointer-capturing layer over the real control (`await tab.click("#custom-toggle", force=True)`).

---

## 7. Production Ops: HTML Trace Viewer, HAR & 24/7 Safe `cleanup()`

### 7.1 Auto-Capturing Interactive `trace.html` on Failed Headless / Cloaked Runs

When a job fails inside `headless=True`, `hide_window=True`, or `BrowserPool`, wrap the worker with `start_tracing()` and export a self-contained dark-mode HTML Trace Viewer (filmstrip screenshots + network waterfall + console/page errors) only on failure:

```python
from pathlib import Path
import best_driver


async def debuggable_worker(tab: best_driver.Tab, url: str) -> str:
    await tab.start_tracing(screenshots=True, network=True, console=True, page_errors=True)
    failed = False
    try:
        await tab.get(url, wait_until="networkidle")
        await tab.wait_for("#main-content", timeout_ms=10000)
        return await tab.title()
    except Exception:
        failed = True
        raise
    finally:
        if failed:
            out = Path("traces") / f"fail_{abs(hash(url))}.html"
            out.parent.mkdir(exist_ok=True)
            await tab.stop_tracing(out)  # Open directly in any browser — zero server needed
        else:
            await tab.stop_tracing()     # Discard cleanly on success
```

### 7.2 Recording HAR Waterfalls & Scheduled Server Cleanup (`cleanup()`)

- **HAR export**: call `await tab.record_har(include_bodies=True)` before navigation and `await tab.export_har("capture.har")` afterwards (importable directly into Chrome DevTools Network panel).
- **24/7 server temp profile hygiene**: if external crashes or `kill -9` leave behind old `best_driver_profile_*` temp folders, run `best_driver.cleanup(...)` periodically (e.g. every hour or at service startup):

```python
report = best_driver.cleanup(
    kill_orphans=True,       # terminates only true orphan Chromium trees whose parent PID is dead
    min_age_seconds=3600.0,  # skips any temp profile touched in the last hour
    dry_run=False,
)
print(
    f"Removed {len(report['removed_dirs'])} dirs, "
    f"freed {report['freed_bytes'] // (1024 * 1024)} MB, "
    f"skipped active: {len(report['skipped_in_use'])}"
)
```

`cleanup()` uses Windows atomic directory rename staging and POSIX `SingletonLock` + live process/PPID tree inspection, so active bots and personal Chrome profiles are never touched.

---

## 8. Using Real `threading` / `multiprocessing`

Beyond `BrowserPool` (recommended for most workloads), `best-driver`'s Rust core is concurrency-safe if you prefer `ThreadPoolExecutor` or `multiprocessing`:

- **Sharing `AdblockEngine` across Python threads**: `AdblockEngine` is pure Rust `Send + Sync` — compile once on the main thread and pass `adblock=engine` into `start()` across worker threads without locks.
- **Sharing `.dat` snapshots across OS processes (`multiprocessing`)**: `save_snapshot()` writes to a temp file and performs an atomic retry-safe `rename`, preventing corruption on Windows and Linux.
- **Parallel Chromium spawns across processes**: launches with `--remote-debugging-port=0` (OS-assigned ephemeral port via `DevToolsActivePort`), avoiding port races and profile collisions.
- **Sharing one persistent profile across threads/processes**: use `start(user_data_dir=..., reuse_existing=True)` + `new_tab(..., new_window=True)` (see [Section 3](#3-shared-live-profiles--multi-window-tasks-reuse_existingtrue--new_windowtrue)).
- **Important rules**:
  - A `Browser` / `Tab` must always be `await`ed on the **same `asyncio` event loop** that created it (give each thread its own `asyncio.run(...)` + `start()` rather than passing a `Tab` across threads).
  - If a `BrowserPool` worker performs heavy synchronous CPU/I/O work (OpenCV, OCR, blocking DB writes), offload that block with `await asyncio.to_thread(heavy_fn, ...)` so the event loop stays responsive.

---

## 9. Quick Parameter Reference

### `best_driver.start(...)`

| Parameter | Default | Description |
| :--- | :--- | :--- |
| `headless` | `False` | Run with `--headless=new` (auto-strips `HeadlessChrome` UA & Client Hints, sets desktop `--screen-info`). |
| `user_data_dir` | `None` | Persistent profile directory; auto-cleaned temporary profile when `None`. |
| `browser_path` | `None` | Explicit Chrome / Brave / Edge / Chromium binary path; auto-detected when `None`. |
| `extra_args` | `None` | Extra Chromium CLI flags (`--disable-features=` values are merged cleanly). |
| `proxy` | `None` | `http://host:port`, `http://user:pass@host:port`, or `socks5://host:port`. |
| `keep_open` | `False` | Keep Chromium running after `stop()`, `async with`, or Python exit. |
| `start_url` | `None` | Optional startup URL (`None` skips `about:blank` by default). |
| `stealth` | `"standard"` | `"standard"`, `"minimal"`, `"aggressive"`, or `"off"`. |
| `adblock` | `None` | `True`, `AdblockEngine`, `dict` config, `.txt`/`.dat` path, rule `str`, or `list[str]`. |
| `hide_window` | `False` | *(Windows)* Cloak real headful Chromium invisibly via native Rust Win32 (zero flash, zero focus steal, zero spinning cursor). |
| `reuse_existing` | `False` | Share one live Chromium process across threads/processes for the same `user_data_dir` via OS file locks (`LockFileEx`/`flock`) + lease refcounting. |

### `browser.new_tab(...)` / `context.new_tab(...)`

| Parameter | Default | Description |
| :--- | :--- | :--- |
| `url` | `"about:blank"` | Initial URL to open (evasion and adblock are armed before navigation). |
| `new_window` | `False` | When `True`, opens an independent OS window (`Target.createTarget` `newWindow: true`) sharing this browser/context's live profile. |
| `width` / `height` | `None` | Optional initial window dimensions in pixels (applied when `> 0`). |

### Isolated World & Visual Overlays (`Tab`)

| Method | Signature | Description |
| :--- | :--- | :--- |
| `tab.evaluate(...)` | `(expression, isolated=False, world_name=None)` | Evaluates JS (`isolated=True` or `world_name` runs inside a stealth V8 isolated world). |
| `tab.add_init_script(...)` | `(script, isolated=False, world_name=None)` | Injects script on every navigation (`isolated=True` runs inside private `worldName`, default `"__bd_iso"`). Also supported on `BrowserContext`. |
| `tab.highlight(...)` | `(target, *, mode="cdp", color=None, outline_color=None, label=None, duration_ms=0)` | Highlights a Smart Locator `str` (piercing Closed Shadow DOM) or rect `(x, y, w, h)` / `{x, y, width, height}` via Level 2 zero-DOM CDP (`"cdp"`) or Level 1 60fps Closed Shadow DOM (`"shadow"`). |
| `tab.draw_hud(...)` | `(content, *, html=False, position="top-right", theme="dark", accent=None, style=None)` | Draws or updates a strict-CSP-safe (`adoptedStyleSheets`) floating HUD badge/panel inside Closed Shadow DOM (`theme`: `"dark"`/`"light"`/`"glass"`/`"minimal"`/`"neon"`, custom `accent`, CSS `str` or `dict` `style`). |
| `tab.toast(...)` | `(message, *, level="info", duration_ms=3000, position="top-right", theme="dark", accent=None, icon=None, style=None)` | Shows a stacked, auto-dismissing toast notification inside Closed Shadow DOM (`level`: `"info"`/`"success"`/`"warn"`/`"error"`, `theme`: `"dark"`/`"light"`/`"glass"`/`"minimal"`/`"neon"`, custom `accent`, `icon`, CSS `str` or `dict` `style`). |
| `tab.clear_overlay(...)` | `(mode="all")` | Clears `"cdp"` (calls `Overlay.hideHighlight` + `Overlay.disable`), `"shadow"` (removes Closed Shadow host), or `"all"`. |
| `tab.remove_init_script(...)` | `(identifier)` | Removes a persistent init script previously registered via `tab.add_init_script(...)`. |

### Desktop & Mobile App Mode (`desktop.py`, `Tab`, `Browser`)

| API | Signature | Description |
| :--- | :--- | :--- |
| `best_driver.start_app(...)` | `(url, *, opts=None, title=None, icon=None, app_id=None, size=(1100, 720), frameless=False, mobile=None, ...)` | Launches standalone `--app=` Chromium window, applies `DesktopOptions` & Win32 chrome, returns `DesktopHandle`. |
| `best_driver.start_mobile_app(...)` | `(url, *, device="pixel_8", ...)` | Portrait Android/iOS mobile app launcher (`device`: any key in `ANDROID_DEVICES` / `IOS_DEVICES` / `MOBILE_DEVICES`, `"android"`, `"ios"`, or `MobileDevice`). |
| `best_driver.apply_desktop_mode(...)` | `(tab, opts=None, *, browser=None, mode="browser", **overrides)` | Attaches reversible desktop/mobile app mode to an existing `Tab` and returns `DesktopHandle`. |
| `handle.restore()` / `handle.switch_mode(...)` | `async ()` / `async ("browser" \| "app", *, open_browser_window=False, close_previous=False)` | Cleanly undoes guards/chrome/mobile emulation, or transitions live between app and regular browser modes. |
| `tab.emulate_android(...)` / `tab.emulate_ios(...)` / `tab.clear_mobile_emulation()` | `async (...) -> None` | Direct CDP Android Chrome or iOS Safari emulation (screen/DPR, touch, UA/Client Hints, Web Worker `platform`) and clean reset. |
| `tab.tap(...)` / `tab.touch_swipe(...)` / `tab.set_touch_emulation(...)` | `async (...) -> None` | Native `Input.dispatchTouchEvent` tap/swipe and `Emulation.setTouchEmulationEnabled` control. |
| `browser.apply_window_chrome(...)` / `browser.restore_window_chrome()` | `async (*, frameless=False, icon=None, app_id=None, title=None, wait_ms=0) -> int` | *(Windows)* Native Rust Win32 chrome customization and restore (safe no-op returning `0` on macOS/Linux). |

### `BrowserPool(...)` / `run_parallel(items, fn, ...)`

| Parameter | Default | Description |
| :--- | :--- | :--- |
| `concurrency` | `4` | Maximum number of concurrent workers. |
| `mode` | `"context"` | `"context"` (low RAM, isolated cookies/proxies) or `"browser"` (dedicated Chromium per worker). |
| `browsers` | `None` | Number of Chromium instances in `mode="context"` (defaults to `1`, or `len(user_data_dirs)`). |
| `headless` | `None` *(defaults to `True`, or `False` when `hide_window=True`)* | Run headless (`--headless=new`) or headful (`False`). |
| `hide_window` | `False` | *(Windows)* Launches **real headful** Chromium cloaked natively in Rust via Win32 (`WS_EX_TOOLWINDOW \| WS_EX_LAYERED \| WS_EX_TRANSPARENT \| WS_EX_NOACTIVATE`, `alpha=0`, `ITaskbarList::DeleteTab`, `STARTF_FORCEOFFFEEDBACK` — zero screen flash, no Taskbar/Alt-Tab entry, no focus steal, no spinning busy cursor, full hardware GPU/rAF/`visibilityState="visible"`/screenshots/extensions). |
| `stealth` | `"standard"` | `"standard"`, `"minimal"`, `"aggressive"`, or `"off"`. |
| `adblock` | `None` | `True`, `AdblockEngine`, `dict` config, `.txt`/`.dat` path, rule `str`, or `list[str]`. |
| `proxy` / `proxies` | `None` | Single shared proxy or list of proxies rotated per job (`context`) or per slot (`browser`). |
| `user_data_dirs` | `None` | Distinct persistent profile directories (must be unique and `>=` browser count). |
| `context_kwargs` | `None` | Extra kwargs forwarded to `browser.new_context(...)` (`mode="context"` only). |
| `retries` / `retry_delay` | `0` / `0.5` | Retry count on failure and delay between retries (seconds). |
| `timeout` | `None` | Per-attempt timeout (seconds). |
| `restart_on_crash` | `True` | Automatically restart crashed Chromium worker slots. |
| `return_exceptions` | `False` | *(`map`, `iter_completed`, `run_parallel` only)* Return exceptions inline instead of aborting the batch. |
