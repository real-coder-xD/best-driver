# Migration Guide & FAQ

Side-by-side translation patterns from Selenium, Playwright / Patchright, DrissionPage, and nodriver — plus answers to common production questions.

---

## 1. Migrating from Selenium

=== "Selenium"

    ```python
    from selenium import webdriver
    from selenium.webdriver.common.by import By
    from selenium.webdriver.support.ui import WebDriverWait
    from selenium.webdriver.support import expected_conditions as EC

    driver = webdriver.Chrome()
    driver.get("https://example.com")
    box = WebDriverWait(driver, 10).until(
        EC.presence_of_element_located((By.NAME, "q"))
    )
    box.send_keys("rust cdp")
    driver.find_element(By.XPATH, "//button[contains(text(),'Search')]").click()
    driver.quit()
    ```

=== "best-driver"

    ```python
    import asyncio
    import best_driver

    async def main() -> None:
        async with await best_driver.start(headless=False) as browser:
            tab = await browser.get("https://example.com")
            await tab.human_type("@name=q", "rust cdp")
            await tab.click("text:Search")

    asyncio.run(main())
    ```

Key differences:
- Zero `chromedriver` version-matching headaches.
- No `WebDriverWait` / `expected_conditions` boilerplate — `click()`, `human_type()`, and `locator()` auto-wait and check actionability.
- No `switch_to.frame()` / `switch_to.default_content()` state juggling — `tab.iframe()` and `tab.frame_locator()` return isolated frame controllers.

---

## 2. Migrating from Playwright / Patchright

=== "Playwright"

    ```python
    from playwright.async_api import async_playwright

    async with async_playwright() as p:
        browser = await p.chromium.launch(headless=True)
        context = await browser.new_context()
        page = await context.new_page()
        await page.goto("https://example.com")
        await page.frame_locator("#frame").get_by_role("button", name="Submit").click()
        await browser.close()
    ```

=== "best-driver"

    ```python
    import best_driver

    async with await best_driver.start(headless=True) as browser:
        async with await browser.new_context() as ctx:
            tab = await ctx.get("https://example.com")
            await tab.frame_locator("#frame").get_by_role("button", name="Submit").click()
    ```

Key differences:
- Familiar Playwright ergonomics (`new_context`, `locator`, `frame_locator`, `get_by_role/text/label/placeholder/test_id`, `route`, `expect_popup`, `storage_state`, `start_tracing`) — backed by a single pure-Rust binary instead of a Node.js driver subprocess.
- Adds native **Closed `#shadow-root` piercing**, **biological Bézier/QWERTY input**, **built-in `adblock-rust`**, **Win32 `hide_window=True`**, **Desktop & Mobile App Mode**, and **1-line `http_tls` handoff**.

---

## 3. Migrating from DrissionPage

=== "DrissionPage (Sync Python)"

    ```python
    from DrissionPage import ChromiumPage

    page = ChromiumPage()
    page.get("https://example.com")
    card = page.ele(".product-card")
    title = card.ele(".title").text
    page.quit()
    ```

=== "best-driver (GIL-Free Async Rust)"

    ```python
    import asyncio
    import best_driver

    async def main() -> None:
        async with await best_driver.start(headless=False) as browser:
            tab = await browser.get("https://example.com")
            card = await tab.ele(".product-card")
            if card is not None:
                title_el = await card.ele(".title")
                print(title_el.text if title_el else "")

    asyncio.run(main())
    ```

Key differences:
- Same intuitive Smart Locator ergonomics (`tab.ele()`, `tab.eles()`, `text:`, `@attr=val`, `//xpath`, CSS) — upgraded with **zero-DOM-mutation `backendNodeId` handles**, **closed Shadow DOM piercing**, **single flattened WebSocket concurrency**, and **GIL-free Rust I/O**.

---

## 4. Frequently Asked Questions (FAQ)

### Does `best-driver` require `chromedriver`, Selenium, or Node.js?
No. `best-driver` compiles to a single native Rust extension (`cdylib`) and talks directly to your locally installed Chrome, Chromium, Brave, or Edge over a single flattened CDP WebSocket.

### Does `best-driver` leak `HeadlessChrome` when `headless=True`?
No. At launch, `BrowserCore` queries `Browser.getVersion` and automatically strips `HeadlessChrome/` from `User-Agent` and `Sec-CH-UA*` Client Hints across every tab, popup, and OOPIF. It passes **57/57** on `bot.sannysoft.com` in headless mode.

### Does `ele()` or `eles()` mutate the DOM?
No. `Element` handles bind directly to Chromium's internal `backendNodeId`. Calling `ele()` or `eles()` injects zero synthetic DOM attributes, so `MutationObserver` detectors observe `[]`.

### Why did `wait_for_response()` or `wait_for_download()` time out when I called `click()` first?
Because PyO3 Rust futures do not begin polling inside Tokio until scheduled. Always start concurrent waiters **before** triggering the action:

```python
task = asyncio.create_task(tab.wait_for_response("/api/data", timeout_ms=15000))
await asyncio.sleep(0)
await tab.click("#load-btn")
resp = await task
```

For popups and continuous streams, prefer `async with tab.expect_popup() as p:` or `async with tab.listen_responses(...) as s:` which subscribe inside `__aenter__` automatically.

### How do I share one logged-in Chrome profile across multiple Python scripts at the same time?
Pass the same `user_data_dir` and `reuse_existing=True` to `best_driver.start()`. OS kernel file locks (`LockFileEx`/`flock`) and shared lease refcounting coordinate launch/attach automatically without `SingletonLock` crashes, and each script can open its own OS window with `await browser.new_tab(url, new_window=True)`.

### Does `adblock=True` work in Desktop App Mode, Mobile App Mode, and `hide_window=True`?
Yes. `adblock-rust` runs inside the Rust CDP Fetch multiplexer for every mode (`start()`, `start_app()`, `start_mobile_app()`, `hide_window=True`, `new_context()`, popups, OOPIFs, and `BrowserPool`) with zero MITM proxy and zero TLS/JA4 impact.

### How do I avoid triggering `mainWorldExecution` when running custom JavaScript?
Pass `isolated=True` (and optionally a custom `world_name`) to `tab.evaluate(..., isolated=True)` and `tab.add_init_script(..., isolated=True)`. Your code shares the live DOM inside a private V8 Isolated World without touching Main World globals or triggering page-level monkey-patch traps.

### Can I run `best-driver` inside Docker / Linux servers?
Yes. Pre-built wheels exist for both `manylinux` (glibc) and `musllinux` (Alpine) on `x86_64`, `i686`, `aarch64`, and `armv7l`. Pass `headless=True` and `extra_args=["--no-sandbox", "--disable-dev-shm-usage"]`.
