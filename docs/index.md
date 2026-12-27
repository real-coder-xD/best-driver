# `best-driver`

![best-driver Banner](assets/banner.jpg)

**Undetected, GIL-Free Chromium Automation for Python — Built in Pure Rust (`PyO3` + `Tokio`) over Flattened CDP.**

`best-driver` drives real Chromium (Chrome, Brave, Edge, Chromium) over a single flattened browser-level Chrome DevTools Protocol WebSocket written in Rust — eliminating Node.js sidecars, ChromeDriver binaries, and Python GIL bottlenecks while shipping pre-built wheels for **14 platforms** (CPython 3.8–3.14 & PyPy, Windows / Linux / musllinux / macOS).

```bash
# Core browser automation engine (zero Python runtime dependencies)
pip install best-driver

# Optional: synchronized Rust BoringSSL HTTP client bridge (http-tls)
pip install "best-driver[tls]"
```

---

## Core Pillars

- **Zero-Lie Stealth & Isolated World Execution:** Never calls `Runtime.enable` (immune to Cloudflare/Rebrowser `console.debug` traps), achieves `0% headless / 0% stealth` on CreepJS, `57/57` on Sannysoft Headless, `20/20` on Rebrowser, `Normal` on BrowserScan, and `26/26 isBot: false` on DeviceAndBrowserInfo behavioral checks.
- **Desktop & Mobile App Mode (`start_app` / `start_mobile_app`):** Launch standalone chromeless `--app=` windows on Desktop, Android (`pixel_8`, `galaxy_s24`, ...), and iOS (`iphone_16`, `iphone_16_pro_max`, ...) with reversible isolated-world guards, native Win32 chrome (`frameless`, `.ico`, `app_id`, sticky `title`), touch input, and per-tab Web Worker isolation.
- **Native Rust Adblock (`AdblockEngine`):** Brave's multi-threaded `adblock-rust` embedded directly inside Tokio — blocks ads, trackers, and popunders with EasyList/uBlock rules, `.dat` snapshots (`~4ms` reload), CSP-safe cosmetic CSS, and scriptlets, with **zero MITM certificates** and **zero `--load-extension`**.
- **High-Throughput Concurrency (`BrowserPool`, `run_parallel`, `reuse_existing`):** Scale across isolated `BrowserContext`s or dedicated Chromium processes, share one compiled adblock engine, rotate per-job proxies, or share one live persistent profile across threads/processes via OS advisory file locks (`LockFileEx`/`flock`).
- **Smart Locators, Closed Shadow DOM & Biological Input:** Query CSS, XPath (`//`), `text:`, `@attr=val`, ARIA roles, and pierce `#shadow-root (closed)` + reloading cross-origin OOPIF iframes without DOM mutation; interact via Cubic Bézier mouse arcs, natural non-`(0,0)` cursor origin, authentic QWERTY `code`/`keyCode`/`Shift` typing, and real mobile `tap()`/`touch_swipe()`.
- **1-Line `http_tls` Handoff:** Solve challenges or log in once in Chromium, then hand off live cookies, headers, JA4 preset, and proxy directly to `http_tls` (`200–350 req/s`).

---

## Documentation Map

| Page | What You'll Find |
| :--- | :--- |
| [Quickstart](quickstart.md) | Installation, first undetected script, browser lifecycle, profiles, and proxies |
| [Locators & Input](locators-input.md) | Smart Locators, Closed Shadow DOM, `Locator`, `FrameLocator`, Actionability, biological mouse/keyboard/touch |
| [Stealth & Overlays](stealth-overlays.md) | Stealth profiles, `hide_window=True` Win32 cloaking, Isolated World JS, `highlight()`, `draw_hud()`, `toast()` |
| [Desktop & Mobile Apps](desktop-mobile.md) | `start_app`, `start_mobile_app`, Android & iOS presets, Win32 chrome (`frameless`/`icon`/`app_id`), `switch_mode` |
| [Adblock, Network & Pool](network-adblock-pool.md) | Native Rust `AdblockEngine`, `tab.route()`, HAR 1.2, `BrowserPool`, `reuse_existing`, `http_tls` handoff, Trace Viewer |
| [API Reference](api-reference.md) | Complete typed signature reference for all public classes and functions |
| [Production Guide](GUIDE.md) | Deep-dive architecture guide and battle-tested production recipes |
