# Native Rust Adblock & Concurrency Guide (`BrowserPool` / `run_parallel`)

Practical guide for two core features in `best-driver`:
1. **Native Rust Adblock (`AdblockEngine`)** — runs outside the Python GIL inside the Tokio CDP multiplexer, with zero MITM (100% TLS/JA4 parity) and no `--load-extension`.
2. **High-Performance Concurrency (`BrowserPool` & `run_parallel`)** — manages concurrent workloads using lightweight isolated `BrowserContext`s or dedicated `Browser` processes, sharing one compiled Rust adblock engine, rotating proxies, handling retries/timeouts, and auto-recovering crashed Chromium instances.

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
- [3. Using Real `threading` / `multiprocessing`](#3-using-real-threading--multiprocessing)
- [4. Quick Parameter Reference](#4-quick-parameter-reference)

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

## 3. Using Real `threading` / `multiprocessing`

Beyond `BrowserPool` (recommended for most workloads), `best-driver`'s Rust core is concurrency-safe if you prefer `ThreadPoolExecutor` or `multiprocessing`:

- **Sharing `AdblockEngine` across Python threads**: `AdblockEngine` is pure Rust `Send + Sync` — compile once on the main thread and pass `adblock=engine` into `start()` across worker threads without locks.
- **Sharing `.dat` snapshots across OS processes (`multiprocessing`)**: `save_snapshot()` writes to a temp file and performs an atomic retry-safe `rename`, preventing corruption on Windows and Linux.
- **Parallel Chromium spawns across processes**: launches with `--remote-debugging-port=0` (OS-assigned ephemeral port via `DevToolsActivePort`), avoiding port races and profile collisions.
- **Important rules**:
  - A `Browser` / `Tab` must always be `await`ed on the **same `asyncio` event loop** that created it (give each thread its own `asyncio.run(...)` + `start()` rather than passing a `Tab` across threads).
  - If a `BrowserPool` worker performs heavy synchronous CPU/I/O work (OpenCV, OCR, blocking DB writes), offload that block with `await asyncio.to_thread(heavy_fn, ...)` so the event loop stays responsive.

---

## 4. Quick Parameter Reference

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
