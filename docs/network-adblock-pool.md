# Adblock, Network, Concurrency Pool & `http_tls`

## Native Rust Adblock (`AdblockEngine`)

`best-driver` embeds Brave's multi-threaded `adblock-rust` (`0.13`, `Send + Sync`, outside the Python GIL) directly inside the Tokio CDP multiplexer:

- **Zero MITM certificates** (100% native TLS/JA4 parity) and **zero `--load-extension`** flags.
- Supports EasyList / EasyPrivacy / uBlock Origin network rules (`$third-party`, `@@`, `$removeparam`, `$subdocument`), built-in `$redirect` surrogates, CSP-safe `adoptedStyleSheets` cosmetic hiding (`##`, `#@#`, `:style()`, `$generichide`), and uBlock scriptlets.
- Works seamlessly across `start()`, `start_app()`, `start_mobile_app()`, `BrowserPool`, `BrowserContext`, `tab.route()`, and authenticated proxies.

=== "One-Line Built-In"

    ```python
    async with await best_driver.start(headless=True, adblock=True) as browser:
        tab = await browser.get("https://example.com")
        print(browser.adblock_stats())
    ```

=== "EasyList + Fast `.dat` Snapshot"

    ```python
    from pathlib import Path
    import best_driver

    snap = Path("filters.dat")
    if snap.exists():
        engine = best_driver.AdblockEngine.from_snapshot(snap)  # ~4–5 ms
    else:
        engine = best_driver.AdblockEngine(lists=["easylist.txt", "easyprivacy.txt"])
        engine.save_snapshot(snap)

    async with await best_driver.start(
        headless=True,
        adblock={"engine": engine, "allow_domains": ["trusted-partner.com"]},
    ) as browser:
        tab = await browser.get("https://example.com")
    ```

---

## Network Interception, Streams & HAR 1.2

### Request & Response Routing (`tab.route`)

```python
async def handle_route(route: best_driver.Route) -> None:
    if route.resource_type in ("Image", "Font"):
        await route.abort()
    elif "/api/config" in route.url:
        await route.fulfill(status=200, json={"feature_x": True})
    else:
        await route.continue_()

await tab.route("*", handle_route)
await tab.get("https://example.com")
await tab.unroute()
```

### Live Request/Response Streams & HAR Recording

```python
har = await tab.record_har()
async with tab.listen_responses("*/api/*") as responses:
    await tab.get("https://example.com", wait_until="networkidle")
    first = await responses.next(timeout_ms=5000)
    if first is not None:
        print(first.status, first.url)

await tab.export_har("session.har")
await tab.stop_har()
```

---

## Concurrent Execution (`BrowserPool` & `run_parallel`)

Scale across bounded concurrent workers with shared compiled `AdblockEngine`, per-job proxy rotation, retries, timeouts, and automatic crash recovery:

```python
import asyncio
import best_driver


async def scrape(tab: best_driver.Tab, url: str) -> dict[str, str]:
    await tab.get(url, wait_until="domcontentloaded")
    return {"url": url, "title": await tab.title()}


async def main() -> None:
    urls = [f"https://example.com/?p={i}" for i in range(20)]

    # One-shot parallel batch over isolated BrowserContexts (low RAM)
    results = await best_driver.run_parallel(
        urls,
        scrape,
        concurrency=6,
        mode="context",           # or "browser" for dedicated Chromium processes
        adblock=True,
        proxies=["http://p1:8080", "http://p2:8080"],
        retries=2,
        timeout=30.0,
    )
    print(f"Scraped {len(results)} pages")


if __name__ == "__main__":
    asyncio.run(main())
```

For streaming results as they finish (with safe early-break cleanup), use `async with pool.iter_completed(items, fn) as stream:`.

---

## Shared Live Persistent Profiles (`reuse_existing=True`)

Run multiple concurrent threads or separate Python processes against **one live logged-in profile** without `SingletonLock` collisions using pure-Rust OS advisory file locks (`LockFileEx` on Windows, `flock` on Linux/macOS):

```python
async with await best_driver.start(
    headless=False,
    user_data_dir="profiles/shared_account",
    reuse_existing=True,
) as browser:
    # Open an independent visible OS window sharing live cookies & localStorage
    tab = await browser.new_tab("https://example.com/dashboard", new_window=True, width=1000, height=700)
    print(await tab.title())
```

Exiting (or crashing) one process never kills Chromium while another process holds a shared lease; only the last active client closes Chromium cleanly (unless `keep_open=True`).

---

## 1-Line `http_tls` Session Handoff

Log in or solve challenges once in Chromium, then transfer live `HttpOnly` cookies, `User-Agent`, `Sec-CH-UA*`, `Accept-Language`, proxy, and derived JA4 impersonation preset directly into `http_tls`:

```python
async with await best_driver.start(headless=True) as browser:
    tab = await browser.get("https://example.com/login", wait_until="networkidle")
    # ... complete login in browser ...

    async with await tab.tls_session() as client:
        resp = await client.get("https://example.com/api/orders")
        print(resp.status_code, resp.json())

        # Push rotated cookies back into Chromium if needed
        await tab.sync_from_tls(client)
```

---

## Failure Tracing & 24/7 Safe `cleanup()`

- **Interactive HTML Trace Viewer (`tab.start_tracing()`):** records timestamped actions, screenshots, and network events into a self-contained `trace.html` report.
- **Conflict-Safe Cleanup (`best_driver.cleanup()`):** safely removes stale `best_driver_profile_*` temp directories (and optional orphaned Chromium PIDs) without touching active or user-managed profiles.

See the [Production Guide](GUIDE.md) for deep-dive operational patterns and multi-threading/multiprocessing recipes.
