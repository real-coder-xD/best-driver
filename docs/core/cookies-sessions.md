# Cookies, Sessions, Profiles & Proxies

This chapter covers managing authentication state across runs, isolating multiple accounts inside one Chromium process, safely sharing one live logged-in profile across concurrent scripts, and routing traffic through authenticated HTTP/SOCKS5 proxies.

---

## 1. Cookies & Web Storage

### Cookie Operations

```python
# Quick single cookie injection
await tab.set_cookie("session_id", "abc123", domain="example.com", path="/")

# Read all cookies (or filter by URL list); tab.cookies() is an alias for tab.get_cookies()
all_cookies = await tab.cookies()
site_cookies = await tab.get_cookies(["https://example.com"])

# Bulk inject CDP Cookie dicts
await tab.set_cookies([
    {"name": "theme", "value": "dark", "domain": "example.com", "path": "/", "secure": True},
])

# Delete one cookie or wipe the profile jar
await tab.delete_cookies("session_id", domain="example.com")
await tab.clear_cookies()

# Save & restore cookie jars on disk (accepts str or pathlib.Path)
saved_count = await tab.save_cookies("cookies.json")
loaded_count = await tab.load_cookies("cookies.json")
```

### `localStorage` & `sessionStorage`

```python
# localStorage (session=False, default)
await tab.storage_set("auth_token", "jwt_xyz")
token = await tab.storage_get("auth_token")       # Optional[str]
all_ls = await tab.storage_get()                  # dict[str, str]
await tab.storage_clear()

# sessionStorage (session=True)
await tab.storage_set("draft", "hello", session=True)
draft = await tab.storage_get("draft", session=True)
await tab.storage_clear(session=True)
```

### Symmetric `storage_state()` (Playwright & `http_tls` Compatible)

`storage_state()` exports **all CDP cookies (including `HttpOnly`)**, active-origin `localStorage`, and live Chromium headers/TLS fingerprint metadata in a single JSON file — symmetrically restorable in another Chromium context or directly inside `http_tls.Session`:

```python
# Export after login
state = await tab.storage_state("auth_state.json")

# Restore into a fresh incognito BrowserContext or Tab
await fresh_tab.get("https://example.com", wait_until="domcontentloaded")
counts = await fresh_tab.load_storage_state("auth_state.json")
print(counts)  # {"cookies": 14, "local_storage": 3}
```

---

## 2. Isolated Incognito Contexts (`browser.new_context()`)

Instead of launching 10 separate Chromium processes, use `browser.new_context()` to create lightweight incognito contexts inside **one** Chromium process. Each `BrowserContext` has:

- Completely isolated cookies, `localStorage`, `IndexedDB`, and cache
- Optional dedicated **per-context proxy** (even with different credentials per account!)
- Optional dedicated **per-context adblock**, **viewport**, **user-agent**, **locale**, **timezone**, and **extra headers**

```python
async with await best_driver.start(headless=True) as browser:
    async with await browser.new_context(
        proxy="http://user1:pass1@proxy.example.com:8080",
        viewport={"width": 1366, "height": 768, "scale": 1.0, "mobile": False},
        timezone="America/New_York",
        locale="en-US",
        adblock=True,
    ) as ctx_a, await browser.new_context(
        proxy="http://user2:pass2@proxy.example.com:8080",
        timezone="Europe/London",
        locale="en-GB",
    ) as ctx_b:
        tab_a = await ctx_a.get("https://example.com")
        tab_b = await ctx_b.get("https://example.com")
        # Cookies and proxies are 100% isolated; closing context disposes everything
```

---

## 3. Shared Live Profiles (`reuse_existing=True` + `new_window=True`)

Normally, Chromium enforces `SingletonLock` on `user_data_dir`: launching two scripts against the same profile folder crashes the second process or corrupts SQLite databases.

With `reuse_existing=True`, `best-driver` serializes launch/attach using OS kernel file locks (`LockFileEx` on Windows, `flock` on POSIX) and **OS shared lease refcounting**:

- **First client** launches Chromium on `user_data_dir` and writes the active endpoint metadata.
- **Subsequent clients** (concurrent threads or separate Python processes) detect the live Chromium instance and attach over CDP automatically without colliding with `SingletonLock`.
- Each client holds a shared OS lease. When one script exits, Chromium **stays alive** for all other active clients.
- Only when the **last remaining client** exits (unless `keep_open=True`) does Chromium shut down cleanly.

### Architecture Decision: Same Account vs. Different Accounts

| Goal | Recommended Pattern |
| :--- | :--- |
| Multiple concurrent tasks on **one logged-in account** | Same `user_data_dir` + `reuse_existing=True` + `new_window=True` (or `new_tab=True`) |
| Multiple **different persistent accounts** in parallel | `BrowserPool(mode="browser", user_data_dirs=[dir1, dir2, ...])` |
| Many stateless / disposable isolated sessions | `BrowserPool(mode="context")` or `browser.new_context()` |

### Running Concurrent Scripts on One Live Account with Tiled OS Windows

```python
import asyncio
import best_driver

PROFILE = "./profiles/shared_account"


async def worker(idx: int, url: str) -> str:
    async with await best_driver.start(
        headless=False,
        user_data_dir=PROFILE,
        reuse_existing=True,
    ) as browser:
        # Each worker gets its own OS browser window sharing the logged-in cookies
        tab = await browser.new_tab(url, new_window=True, width=640, height=720)
        await tab.set_window_bounds(left=idx * 650, top=40, width=640, height=720)
        await tab.wait_for_load("domcontentloaded")
        return await tab.title()


async def main() -> None:
    titles = await asyncio.gather(
        worker(0, "https://example.com/?task=1"),
        worker(1, "https://example.com/?task=2"),
    )
    print(titles)


if __name__ == "__main__":
    asyncio.run(main())
```

---

## 4. Authenticated HTTP & SOCKS5 Proxies

`best-driver` natively intercepts CDP `Fetch.authRequired` in Rust for authenticated HTTP/HTTPS proxies — no Chrome extension required and zero main-world leakage:

```python
# Browser-level authenticated HTTP proxy
async with await best_driver.start(
    headless=True,
    proxy="http://username:password@proxy.example.com:8080",
) as browser:
    tab = await browser.get("https://api.ipify.org?format=json")
    print(await tab.text("body"))

# SOCKS5 proxy (unauthenticated — Chromium native limitation on SOCKS5 auth)
async with await best_driver.start(
    headless=True,
    proxy="socks5://127.0.0.1:1080",
) as browser:
    tab = await browser.get("https://api.ipify.org?format=json")
```

!!! note "SOCKS5 with Username/Password"
    Chromium itself does not support `socks5://user:pass@host:port` natively in `--proxy-server`. If your upstream proxy requires SOCKS5 credentials, forward it through a lightweight local HTTP-to-SOCKS5 bridge (or use HTTP/HTTPS authenticated proxies, which `best-driver` handles natively via CDP `Fetch.authRequired`).

---

## 5. Conflict-Safe 24/7 Cleanup (`best_driver.cleanup()`)

If a host machine loses power or a script is killed with `SIGKILL` / `Task Manager`, temporary `best_driver_profile_*` folders may remain in the OS temp directory.

`best_driver.cleanup()` safely cleans stale temp profiles **without ever touching personal Chrome/Edge/Brave profiles or browsers owned by live running scripts**:

- **Windows**: Atomically stages each candidate folder via rename before deletion — any directory locked by a live Chrome process is skipped cleanly without partial corruption.
- **Linux / macOS**: Inspects `SingletonLock` and parent-launcher PID trees before removing anything.

```python
import best_driver

# Preview what would be cleaned without deleting anything
preview = best_driver.cleanup(min_age_seconds=3600, dry_run=True)
print("Would free bytes:", preview["freed_bytes"])

# Production scheduled cleanup (e.g., hourly cron / background task)
report = best_driver.cleanup(
    kill_orphans=True,      # terminate Chromium orphans whose parent Python PID is dead
    min_age_seconds=1800,   # ignore profiles created in the last 30 minutes
)
print(
    f"Removed {len(report['removed_dirs'])} dirs, "
    f"freed {report['freed_bytes'] / 1024 / 1024:.1f} MB, "
    f"killed {len(report['killed_pids'])} orphans"
)
```
