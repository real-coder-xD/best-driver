# Quickstart & Core Workflow

This guide walks through launching Chromium, navigating, querying elements, interacting with forms, managing profiles, and understanding key lifecycle guarantees.

---

## 1. Your First Undetected Browser

Always wrap `best_driver.start()` in `async with` so Chromium closes gracefully (`Browser.close` → process reap → temp profile removal) even when exceptions occur.

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start(headless=True) as browser:
        tab = await browser.get("https://bot.sannysoft.com", wait_until="networkidle")

        print("Title:", await tab.title())
        print("URL:", await tab.url())
        print("navigator.webdriver:", await tab.evaluate("navigator.webdriver"))  # False

        # Smart Locator: CSS, XPath (//), text:, or @attr=val
        heading = await tab.ele("h1")
        if heading is not None:
            print("Heading:", heading.tag, heading.text)

        # Full-page screenshot (accepts str or pathlib.Path)
        await tab.screenshot("sannysoft.png", full_page=True)


if __name__ == "__main__":
    asyncio.run(main())
```

---

## 2. Understanding `best_driver.start()` Parameters

```python
browser = await best_driver.start(
    headless=False,           # True uses --headless=new with UA & Client Hints stripped
    user_data_dir=None,       # Persistent profile path; auto-cleaned temp dir when None
    browser_path=None,        # Custom Chrome/Brave/Edge binary; auto-detected when None
    extra_args=None,          # Extra Chromium CLI flags (list[str])
    proxy=None,               # "http://host:port", "http://user:pass@host:port", "socks5://..."
    keep_open=False,          # Leave Chromium running after stop() / async with / script exit
    start_url=None,           # Initial URL CLI arg (None skips about:blank by default)
    stealth="standard",       # "standard" | "minimal" | "aggressive" | "off"
    adblock=None,             # True | AdblockEngine | dict | Path | list[str]
    hide_window=False,        # Windows-only: invisible real headful cloak (headless=False)
    reuse_existing=False,     # OS-locked live profile sharing when user_data_dir is set
)
```

### Parameter Deep Dive

| Parameter | Default | Behavior & Notes |
| :--- | :--- | :--- |
| `headless` | `False` | Launches with `--headless=new` when `True`. `BrowserCore` automatically strips `HeadlessChrome` from `User-Agent` and `Sec-CH-UA*` across every tab, popup, and OOPIF. |
| `user_data_dir` | `None` | When `None`, allocates an isolated temp profile (`best_driver_profile_*`) cleaned automatically on `stop()`/`Drop`. When set, persists cookies, IndexedDB, localStorage, and extensions across runs. |
| `start_url` | `None` | Leaves Chromium's startup URL untouched (respects session restore and avoids extra blank tabs). Pass `"about:blank"` or `"https://..."` to force a startup URL. |
| `stealth` | `"standard"` | `"standard"` (zero-lie lazy prototype stealth), `"minimal"` (pure C++ flags + zero JS), `"aggressive"` (+ Canvas/Audio micro-noise), `"off"` (raw Chromium). |
| `adblock` | `None` | Enables the native Rust `adblock-rust` engine across every tab, popup, and context. See [Native Rust Adblock Engine](../networking/adblock.md). |
| `hide_window` | `False` | Windows-only stealth cloak for real headful Chromium (`headless=False`). Zero Taskbar/Alt-Tab/focus steal while keeping real GPU rendering and `document.visibilityState == "visible"`. |
| `reuse_existing` | `False` | Serializes launch/attach on a shared `user_data_dir` via OS file locks (`LockFileEx`/`flock`). Multiple scripts/threads safely share one live logged-in Chrome instance. |

---

## 3. Navigation & Load States

`browser.get()` and `tab.get()` support five `wait_until` strategies:

| `wait_until` Value | When It Resolves | Best Used For |
| :--- | :--- | :--- |
| `"load"` *(default)* | `Page.loadEventFired` (HTML + stylesheets + images loaded) | Standard pages and multi-page forms |
| `"domcontentloaded"` | `Page.domContentEventFired` (DOM parsed, subresources may still load) | Fast scraping when images/ads don't matter |
| `"networkidle"` | No active network requests for a quiet window | Heavy SPAs (React, Next.js, Vue) and anti-bot checks |
| `"commit"` | As soon as response navigation commits | Instant handoff before JS executes |
| `"none"` | Immediately after `Page.navigate` returns | Polling custom conditions with `wait_for()` / `wait_for_response()` |

```python
tab = await browser.get("https://example.com", wait_until="domcontentloaded")
await tab.wait_for("#main-content", visible=True, timeout_ms=10000)

await tab.reload(ignore_cache=True)
await tab.back()
await tab.forward()
```

### Working with Multiple Tabs & Windows

Every tab shares the **single flattened CDP WebSocket**, so opening 20 tabs concurrently takes under `300 ms`:

```python
tab1 = await browser.main_tab()
tab2 = await browser.new_tab("https://example.org")

# Open a separate OS browser window sharing the exact same cookies/login
win_tab = await browser.new_tab("https://example.net", new_window=True, width=900, height=700)

# Open & navigate in one step
tab3 = await browser.get("https://httpbin.org/get", new_tab=True, wait_until="domcontentloaded")

# Concurrent navigation across tabs
await asyncio.gather(
    tab1.get("https://example.com"),
    tab2.get("https://example.org"),
)

all_tabs = await browser.tabs()
await tab2.bring_to_front()
await tab2.close()
```

---

## 4. Important Rule on PyO3 Async Futures

!!! warning "Concurrent Event Waiters (`wait_for_response`, `wait_for_download`, `expect_popup`)"
    Rust `pyo3-async-runtimes` futures **do not start polling inside Tokio until they are awaited or scheduled as a task**.

    Always wrap concurrent waiters with `asyncio.create_task(...)` (and `await asyncio.sleep(0)` so the CDP subscription registers before triggering the navigation or click):

    ```python
    # CORRECT: start listening before clicking
    resp_task = asyncio.create_task(tab.wait_for_response("/api/search", timeout_ms=15000))
    await asyncio.sleep(0)  # lets the Rust CDP stream subscribe
    await tab.click("#search-btn")
    resp = await resp_task
    print(resp["status"], resp["body"])
    ```

    Or even better, use the async context managers `tab.expect_popup()`, `tab.listen_responses()`, and `tab.listen_requests()`, which automatically subscribe inside `__aenter__` before your block executes.

---

## 5. Persistent Profiles, Detach & Re-Attach (`connect`)

### Persist Login State Across Runs

```python
async with await best_driver.start(
    headless=False,
    user_data_dir="./profiles/work_account",
) as browser:
    tab = await browser.get("https://example.com/login")
    # Cookies, IndexedDB, and localStorage are flushed cleanly on exit
```

### Keep Chromium Open & Reconnect Later

```python
# Process A: launch and hand off to user or another script
browser = await best_driver.start(
    headless=False,
    user_data_dir="./profiles/live_session",
    keep_open=True,
)
print("Attach later using port:", browser.port)
print("Or WebSocket URL:", browser.ws_url)
await browser.stop()  # disconnects cleanly; Chrome stays open!

# Process B: attach without taking process ownership
async with await best_driver.connect(9222) as attached:
    tab = await attached.main_tab()
    print("Attached to:", await tab.url())
    # Exiting `async with` disconnects only — does NOT kill Chrome
```

You can also detach an already-running `Browser` dynamically with `browser.detach()`, or block until the user manually closes the browser window with `await browser.wait_until_closed()`.

---

## 6. Next Steps

- [Smart Locators, Shadow DOM & Elements](../core/locators-elements.md) — master unified selectors, Closed Shadow DOM piercing, and lazy `Locator` chains.
- [Biological Input, Keyboard & Forms](../core/input-forms.md) — Bézier cursor physics, authentic QWERTY typing, and file uploads.
- [Anti-Detection Architecture](../stealth/anti-detection.md) — understand all 7 stealth layers and benchmark results.
- [Desktop & Mobile App Mode](../stealth/desktop-mobile.md) — build standalone Desktop and Android/iOS app windows.
- [Native Rust Adblock Engine](../networking/adblock.md) — block ads and trackers outside the Python GIL with zero MITM.
