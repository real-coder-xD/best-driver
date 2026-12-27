# Quickstart

## Installation

`best-driver` ships pre-built Rust wheels across Windows (`x64`, `x86`, `arm64`), Linux (`manylinux` `x86_64`, `aarch64`, `x86`, `armv7`), Alpine (`musllinux`), and macOS (`x86_64`, `arm64`) with **zero Python runtime dependencies**:

=== "pip"

    ```bash
    pip install best-driver
    ```

=== "With http_tls Handoff"

    ```bash
    pip install "best-driver[tls]"
    ```

=== "uv"

    ```bash
    uv add best-driver
    ```

!!! note "Browser requirement"
    `best-driver` auto-detects installed **Google Chrome**, **Chromium**, **Brave**, or **Microsoft Edge**. You can also pass an explicit `browser_path="/path/to/chrome"`.

---

## Your First Undetected Browser

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start(headless=True) as browser:
        tab = await browser.get("https://bot.sannysoft.com", wait_until="networkidle")

        print("Title:", await tab.title())
        print("navigator.webdriver:", await tab.evaluate("navigator.webdriver"))  # False

        # Smart Locator (CSS, XPath //, text:, @attr=val — pierces open & closed Shadow DOM)
        heading = await tab.ele("h1")
        if heading is not None:
            print("Heading:", heading.tag, heading.text)

        await tab.screenshot("sannysoft.png", full_page=True)


if __name__ == "__main__":
    asyncio.run(main())
```

---

## Launch Options (`best_driver.start`)

| Parameter | Default | Description |
| :--- | :--- | :--- |
| `headless` | `False` | Run with `--headless=new` (auto-strips `HeadlessChrome` from UA, Client Hints & ServiceWorkers, adds realistic desktop `--screen-info`). |
| `user_data_dir` | `None` | Persistent profile directory; auto-cleaned temporary directory when `None`. |
| `browser_path` | `None` | Explicit path to Chrome/Brave/Edge/Chromium binary; auto-detected when `None`. |
| `extra_args` | `None` | Additional Chromium CLI flags (`--disable-features=...` merges safely with built-in flags). |
| `proxy` | `None` | `"http://host:port"`, `"http://user:pass@host:port"`, or `"socks5://host:port"`. |
| `keep_open` | `False` | Keep Chromium running after `stop()`, `async with`, or Python exit. |
| `start_url` | `None` | Optional initial URL passed to Chromium (`None` avoids an extra `about:blank` load). |
| `stealth` | `"standard"` | `"standard"`, `"minimal"` (zero injected JS), `"aggressive"`, or `"off"`. |
| `adblock` | `None` | `True`, `AdblockEngine`, config `dict`, `.txt`/`.dat` filter path, or rule list. |
| `hide_window` | `False` | *(Windows)* Native Rust Win32 cloaking for real headful Chromium (invisible, zero taskbar/Alt-Tab, zero focus steal). |
| `reuse_existing` | `False` | Share one persistent `user_data_dir` safely across threads and OS processes via `LockFileEx`/`flock`. |

---

## Profiles, `keep_open`, and Re-Attaching (`connect`)

### Persistent Profile (Keep Cookies & Login)

```python
async with await best_driver.start(
    headless=False,
    user_data_dir="profiles/main_account",
) as browser:
    tab = await browser.get("https://example.com")
    # Cookies, localStorage, and IndexedDB persist automatically in profiles/main_account
```

### Detach & Reconnect Later

```python
# Process 1: launch and leave Chromium running
browser = await best_driver.start(
    headless=False,
    user_data_dir="profiles/live",
    keep_open=True,
    extra_args=["--remote-debugging-port=9222"],
)
await browser.get("https://example.com")
await browser.stop()  # closes CDP WebSocket only; Chromium stays open

# Process 2: attach to the running browser
async with await best_driver.connect(9222) as browser:
    tab = await browser.main_tab()
    print("Current URL:", await tab.url())
```

### Isolated Incognito Contexts (`BrowserContext`)

Run multiple accounts or per-session proxies inside a single Chromium process with ~5–10× lower RAM:

```python
async with await best_driver.start(headless=True) as browser:
    ctx_us = await browser.new_context(
        proxy="http://user:pass@us-proxy:8080",
        locale="en-US",
        timezone="America/New_York",
        viewport={"width": 1440, "height": 900, "scale": 1.0, "mobile": False},
    )
    async with ctx_us:
        tab = await ctx_us.get("https://httpbin.org/ip")
        print(await tab.text("body"))
```

---

## Next Steps

- [Locators & Input](locators-input.md) — Smart Locators, Closed Shadow DOM, `FrameLocator`, and biological input.
- [Stealth & Overlays](stealth-overlays.md) — `hide_window=True`, Isolated World JS, and HUD/toast overlays.
- [Desktop & Mobile Apps](desktop-mobile.md) — Standalone Desktop, Android, and iOS app windows.
- [Adblock, Network & Pool](network-adblock-pool.md) — Native Rust adblock, request routing, `BrowserPool`, and `http_tls`.
