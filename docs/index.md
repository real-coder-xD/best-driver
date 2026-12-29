# `best-driver` Documentation

![best-driver v0.5.9](assets/banner.jpg)

**Undetected, GIL-Free Chromium CDP Automation Engine for Python — Built in Pure Rust (`PyO3` + `Tokio`).**

`best-driver` (`v0.5.9`) is a driverless browser automation, web scraping, and desktop/mobile app runtime for Python. Instead of wrapping `chromedriver` over HTTP or spawning a heavy Node.js sidecar, `best-driver` launches stock **Google Chrome, Chromium, Brave, or Microsoft Edge** directly and multiplexes every tab, popup, and cross-origin out-of-process iframe (OOPIF) over a **single browser-level Chrome DevTools Protocol (CDP) WebSocket** (`flatten: true`).

---

## Why `best-driver`?

- **Zero External Runtime**: Ships as a pre-compiled native Rust extension (`cdylib`) across **14 PyPI wheel platforms** (Windows, manylinux, musllinux, macOS Intel & Apple Silicon). No Node.js, no `chromedriver`, no Selenium Grid.
- **GIL-Free Tokio Multiplexer**: WebSocket framing, JSON-RPC 2.0 routing, Base64 decoding, concurrent `DOM.describeNode` fan-out, adblock matching, and Cubic Bézier trajectory physics run natively in Rust outside the Python GIL.
- **Zero `Runtime.enable` Stealth**: Passes **57 / 57** on `bot.sannysoft.com`, **Pixelscan** (`consistent`, `No masking detected`, `bot-check` all Clear), **CreepJS** (`0% headless`, `0% stealth`, `0` Lies), and **26 / 26** (`isBot: false`) on `are_you_a_bot_interactions` across Desktop, Android, and iOS. Immune to `console.debug(new Error())` and `mainWorldExecution` traps.
- **Unified Smart Locators & Closed Shadow DOM**: Query via CSS, XPath (`//`), visible text (`text:` / `t:`), attribute shorthand (`@name=q`), or Playwright-style ARIA locators (`get_by_role`, `get_by_label`, `get_by_test_id`) — transparently piercing both `mode: 'open'` and `mode: 'closed'` `#shadow-root` trees and cross-origin OOPIF `<iframe>`s without mutating the DOM.
- **Native Rust Adblock Engine (`adblock-rust`)**: GIL-free network blocking, `$redirect` surrogates, `$removeparam`, stealth `adoptedStyleSheets` cosmetic hiding, uBlock scriptlets, and `~4.7 ms` binary `.dat` snapshots — with zero MITM proxy and 100% TLS/JA4 parity.
- **Desktop & Mobile App Mode**: Turn any web app into a standalone chromeless Desktop window or portrait Android/iOS mobile app (`start_app()`, `start_mobile_app()`) with native Rust Win32 chrome, real touch events, GREASE Client Hints, and Web Worker `platform` parity.
- **Synchronized `http_tls` Handoff**: Solve JS challenges or log in once in Chromium, then call `await tab.tls_session()` to fire **200–350 req/s** over Rust BoringSSL sharing the exact proxy/IP family, HTTP/2 wire order, headers, and `HttpOnly` cookies.
- **100% PEP 561 Typed**: Ships `py.typed`, `__init__.pyi`, and `best_driver.pyi` for full autocomplete and static checking in VS Code (Pylance), PyCharm, `mypy`, and `pyright`.

---

## 30-Second Taste

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start(headless=True, adblock=True) as browser:
        tab = await browser.get("https://bot.sannysoft.com", wait_until="networkidle")

        print("Title:", await tab.title())
        print("navigator.webdriver:", await tab.evaluate("navigator.webdriver"))  # False

        # Smart Locators pierce open & closed Shadow DOM with zero DOM mutation
        heading = await tab.ele("h1")
        if heading is not None:
            print("Heading:", heading.tag, heading.text)

        await tab.screenshot("sannysoft.png", full_page=True)

        # 1-line handoff to Rust BoringSSL HTTP client (same proxy, headers, HttpOnly cookies)
        async with await tab.tls_session() as tls:
            resp = await tls.get("https://www.cloudflare.com/cdn-cgi/trace")
            print("TLS status:", resp.status_code, resp.http_version)


if __name__ == "__main__":
    asyncio.run(main())
```

---

## Comparison Against Other Python Automation Engines

| Capability | `best-driver` | Patchright | nodriver | DrissionPage | Playwright |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **Core Runtime** | Rust + Tokio (`cdylib`) | Node.js + Python | Python (`asyncio`) | Python (sync) | Node.js + Python |
| **Transport** | 1 flattened CDP WS | Flattened CDP (IPC) | Per-tab CDP WS | Per-tab CDP + HTTP | Flattened CDP (IPC) |
| **External Runtime Needed** | None | Patched Node.js | None | None | Node.js + Browser |
| **GIL on I/O** | Free (Tokio) | Cross-process IPC | GIL-bound | GIL-bound | Cross-process IPC |
| **Zero `Runtime.enable` Leak** | Yes | Patched driver | Partial | Partial | No |
| **Unified Smart Locators** | CSS, `//`, `text:`, `@attr`, ARIA | Prefixed + ARIA | Basic CSS/text | CSS, `//`, `text:`, `@attr` | Prefixed + ARIA |
| **Closed `#shadow-root` Piercing** | Automatic (CDP `pierce`) | Manual / limited | No | Open only | Open only |
| **Native Rust Adblock Engine** | Built-in (`adblock-rust`) | Manual route | None | None | Manual route |
| **Win32 Invisible Headful Cloak** | Built-in (`hide_window=True`) | No | No | No | No |
| **Desktop & Mobile App Mode** | Built-in (Win32 + Android/iOS) | No | No | No | Viewport only |
| **Isolated-World Overlays / HUD** | Built-in (`cdp` & `shadow`) | No | No | No | No |
| **Synced TLS HTTP Handoff** | Native (`tab.tls_session()`) | Manual | Manual | `SessionPage` (OpenSSL) | Manual |
| **Biological Input Physics** | Bézier + QWERTY + Touch | Synthetic | Linear | Linear | Synthetic |
| **Shared Profile OS Locking** | `reuse_existing=True` | No | No | Partial | No |
| **PEP 561 Static Typing** | 100% (`py.typed` + `.pyi`) | Full | Partial | Partial | Full |

---

## Measured Local Throughput

Benchmarked on Windows 11 with stock Google Chrome (`headless=True`):

| Workload | Measured Latency / Throughput |
| :--- | ---: |
| Browser launch + flattened CDP WebSocket ready | **~680 ms** |
| Opening **20 concurrent tabs** (`asyncio.gather`, 1 shared WS) | **~295 ms** |
| Executing **20 concurrent `tab.evaluate()` calls** across 20 tabs | **~5.4 ms** |
| Compiling & loading binary `.dat` adblock snapshot (~100k rules) | **~4.7 ms** (`~3.75 µs/req`) |
| 10 concurrent Cloudflare edge requests via `tab.tls_session()` | **45.8 ms (~218 req/s)** |

---

## Documentation Map

| Track | Chapters | What You Will Learn |
| :--- | :--- | :--- |
| **Getting Started** | [Installation](getting-started/installation.md) · [Quickstart](getting-started/quickstart.md) | Wheels, browser discovery, typing setup, first scripts, launch knobs, and PyO3 async rules. |
| **Core Automation** | [Locators & Elements](core/locators-elements.md) · [Iframes, Popups & Events](core/iframes-popups-events.md) · [Input & Forms](core/input-forms.md) · [Cookies & Sessions](core/cookies-sessions.md) | Closed Shadow DOM, OOPIF iframes, ARIA locators, Bézier/QWERTY input, profiles, OS file locks, and proxies. |
| **Stealth & Apps** | [Anti-Detection](stealth/anti-detection.md) · [Win32 Cloaking & Overlays](stealth/cloaking-overlays.md) · [Desktop & Mobile Apps](stealth/desktop-mobile.md) | 7 defense layers, `hide_window=True`, `isolated=True` JS, HUD/toasts, Win32 chrome, Android & iOS app mode. |
| **Networking & Scale** | [Rust Adblock](networking/adblock.md) · [Interception, HAR & Tracing](networking/interception-har-tracing.md) · [Concurrency Pool](networking/concurrency-pool.md) · [http_tls Handoff](networking/http-tls-handoff.md) | `adblock-rust`, `tab.route()`, live streams, HTML Trace Viewer, `BrowserPool`, and 200–350 req/s TLS handoff. |
| **API Reference** | [Functions](reference/functions.md) · [Browser & Context](reference/browser-context.md) · [Tab](reference/tab.md) · [Element & Locator](reference/element-locator.md) · [Adblock, Pool & Streams](reference/network-adblock-pool.md) · [Desktop, Mobile & Types](reference/desktop-types.md) | Exhaustive parameter-by-parameter reference for every single public function, class, method, TypedDict, and Literal. |
| **Guides & Internals** | [Architecture & Errors](reference/architecture-errors.md) · [Migration & FAQ](reference/migration-faq.md) · [Production Cookbook](GUIDE.md) | Rust Tokio internals, exception map, Selenium/Playwright/DrissionPage migrations, FAQ, and deep-dive recipes. |
