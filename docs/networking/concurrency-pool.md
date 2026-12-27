# Concurrency (`BrowserPool` & `run_parallel`)

`best-driver` ships a production-grade concurrency manager (`BrowserPool` and the one-shot `run_parallel()` helper) designed for scraping thousands of pages, rotating proxies, managing persistent multi-account profiles, and auto-recovering from renderer or browser crashes.

---

## 1. Choosing a Mode: `mode="context"` vs. `mode="browser"`

| Feature | `mode="context"` *(default)* | `mode="browser"` |
| :--- | :--- | :--- |
| **Isolation Unit** | Lightweight incognito `BrowserContext` inside shared Chromium process(es) | Dedicated OS Chromium process per worker slot |
| **RAM per Worker** | ~30–60 MB | ~150–300 MB |
| **Cookies & Storage** | 100% isolated per job (disposed after job finishes) | Isolated per process; supports persistent `user_data_dirs` |
| **Proxy Rotation** | Per-context proxy (`proxies=[...]`) | Per-browser proxy (`proxies=[...]`) |
| **Adblock Sharing** | One compiled Rust `AdblockEngine` shared across all slots | One compiled Rust `AdblockEngine` shared across all slots |
| **Best Used For** | High-throughput stateless scraping (10–50+ concurrent tabs) | Persistent multi-account workflows (`user_data_dirs`), strict GPU/process isolation, `hide_window=True` |

---

## 2. One-Line Batch Execution (`run_parallel()`)

```python
import asyncio
import best_driver


async def scrape_title(tab: best_driver.Tab, url: str) -> dict[str, str]:
    await tab.get(url, wait_until="domcontentloaded")
    return {"url": url, "title": await tab.title()}


async def main() -> None:
    urls = [f"https://example.com/?page={i}" for i in range(1, 21)]

    results = await best_driver.run_parallel(
        urls,
        scrape_title,
        concurrency=6,
        mode="context",
        headless=True,
        adblock=True,
        retries=2,
        timeout=25.0,
        return_exceptions=False,
    )
    print(f"Scraped {len(results)} pages")


if __name__ == "__main__":
    asyncio.run(main())
```

`run_parallel()` preserves exact input order, bounds in-flight memory to `O(concurrency)`, pre-compiles any custom `adblock` config once, and closes all Chromium instances cleanly on exit.

---

## 3. Reusable `BrowserPool` (Multi-Chrome + Proxy Rotation + Shared Adblock)

When running multiple batches or serving a queue, keep a `BrowserPool` alive with `async with`:

```python
import asyncio
import best_driver


async def fetch_ip(tab: best_driver.Tab, idx: int) -> tuple[int, str]:
    await tab.get("https://api.ipify.org?format=json", wait_until="load")
    return idx, (await tab.text("body")) or ""


async def main() -> None:
    # Compile filter engine once — shared across all Chrome processes with zero duplicate RAM
    engine = best_driver.AdblockEngine.default()

    async with best_driver.BrowserPool(
        concurrency=6,
        mode="context",
        browsers=2,                   # 2 Chrome processes × 3 contexts each = 6 concurrent workers
        headless=True,
        adblock=engine,
        proxies=[
            "http://user:pass@proxy-us.example.com:8080",
            "http://user:pass@proxy-eu.example.com:8080",
            "http://user:pass@proxy-sg.example.com:8080",
        ],
        context_kwargs={"viewport": {"width": 1366, "height": 768}},
        retries=2,
        retry_delay=0.75,
        timeout=30.0,
        restart_on_crash=True,
    ) as pool:
        # 1) Single ad-hoc job
        health = await pool.run(lambda tab: tab.evaluate("navigator.userAgent"))
        print("Worker UA:", health)

        # 2) Ordered batch map
        rows = await pool.map(range(12), fetch_ip, return_exceptions=True)
        print("Completed:", len(rows))
        print("Pool stats:", pool.stats())
        print("Aggregated adblock stats:", pool.adblock_stats())


if __name__ == "__main__":
    asyncio.run(main())
```

---

## 4. Persistent Multi-Profile Execution (`mode="browser"` + `user_data_dirs`)

Run multiple logged-in accounts concurrently — each Chromium slot permanently bound to its own profile directory:

```python
async with best_driver.BrowserPool(
    concurrency=3,
    mode="browser",
    headless=False,
    hide_window=True,                 # Windows invisible real headful (auto-sets headless=False)
    user_data_dirs=[
        "./profiles/account_1",
        "./profiles/account_2",
        "./profiles/account_3",
    ],
    proxies=[
        "http://u1:p1@proxy1.example.com:8080",
        "http://u2:p2@proxy2.example.com:8080",
        "http://u3:p3@proxy3.example.com:8080",
    ],
    adblock=True,
) as pool:
    results = await pool.map(account_tasks, run_account_job)
```

---

## 5. Streaming Huge Batches (`iter_completed()`) & Safe Early Break

For 10,000+ URLs or search-until-found workloads, stream `(index, item, result)` tuples as each worker finishes — without holding all results in memory. Exiting early with `break` automatically cancels in-flight workers and disposes their contexts cleanly:

```python
async with best_driver.BrowserPool(concurrency=8, headless=True, adblock=True) as pool:
    async with pool.iter_completed(
        huge_url_generator(),
        check_stock,
        return_exceptions=True,
        timeout=20.0,
    ) as stream:
        async for idx, url, result in stream:
            if isinstance(result, BaseException):
                print(f"[ERR] #{idx} {url}: {result}")
                continue
            if result["in_stock"]:
                print("Found in stock:", url)
                break  # safely cancels remaining tasks & disposes tabs/contexts
```

---

## 6. Retries, Timeouts & Crash Auto-Recovery

- **`retries` & `retry_delay`**: Failed jobs are retried with exponential/linear backoff; `pool.stats()["retried"]` tracks total retry attempts.
- **`timeout`**: Per-job wall-clock timeout in seconds (overrides can be passed per `run()` / `map()` / `iter_completed()` call).
- **`return_exceptions=True`**: Returns exception objects inline at their item index instead of aborting the entire batch.
- **`restart_on_crash=True`**: If a Chromium process dies (`is_alive() == False` or CDP disconnect), the pool automatically respawns a fresh browser slot, increments `pool.stats()["restarts"]`, and continues processing queued jobs.

### Threading & Multiprocessing Note

Because `best-driver`'s Rust Tokio runtime runs outside Python's GIL, a **single `asyncio` event loop** with `BrowserPool` handles dozens of concurrent tabs effortlessly with minimal RAM. If you do use multiple OS threads (`threading.Thread`) or `multiprocessing`, give each thread/process its own `asyncio.run(...)` loop — and if they share a single `user_data_dir`, pass `reuse_existing=True` so OS file locks coordinate access safely.
