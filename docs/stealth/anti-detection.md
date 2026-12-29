# Anti-Detection Architecture

`best-driver` is designed from the ground up around **stock, unmodified Chromium binaries** — eliminating CDP inspection leaks, synthetic DOM markers, and prototype anomalies at the Rust/CDP transport layer so you never need to maintain custom browser forks.

---

## The Seven Defense Layers

### Layer 1: Zero `Runtime.enable` CDP Leak

Most CDP automation frameworks (Playwright, Puppeteer, Selenium BiDi, raw `cdp` clients) call `Runtime.enable` on every tab so they can receive `executionContextCreated` events. Enabling V8's `Runtime` inspector domain causes Chromium to serialize arguments passed to `console.debug(new Error())`, triggering custom `Error.stack` getters and object-property serialization traps deployed by **Cloudflare Turnstile**, **DataDome**, and **Rebrowser**.

`Tab::new()` in `best-driver` **never calls `Runtime.enable`**:

- `Runtime.evaluate`, `Runtime.callFunctionOn`, `Page.createIsolatedWorld`, and `Runtime.releaseObject` all operate without activating the `Runtime` domain.
- Only opt-in debugging streams (`listen_console()`, `listen_page_errors()`) temporarily enable `Runtime` via an internal refcount and immediately invoke `Runtime.disable` when exited.

### Layer 2: Live Headless UA & Client Hints Alignment

At startup, `BrowserCore` queries `Browser.getVersion`. Whenever `HeadlessChrome/` is detected (e.g. `headless=True`), `Emulation.setUserAgentOverride` is automatically applied to every tab, popup, and OOPIF with synchronized:

- `userAgent` (replacing `HeadlessChrome/` with `Chrome/` matching the exact installed binary version)
- `userAgentMetadata` (`brands`, `fullVersionList`, `platform`, `platformVersion`, `architecture`, `bitness`, `wow64`, `mobile`) aligned with the real host OS and Chrome GREASE brands.

### Layer 3: Pre-Execution `OnceCell` Auto-Attach for Popups & OOPIFs

`BrowserCore` enables `Target.setAutoAttach(autoAttach=True, waitForDebuggerOnStart=True, flatten=True)` supervised by a background Tokio task coordinated with per-target `tokio::sync::OnceCell`:

```mermaid
sequenceDiagram
    participant Page as Main Tab
    participant Chrome as Chromium Target Manager
    participant Core as Rust BrowserCore (Tokio)
    participant Child as New Popup / OOPIF / Worker

    Page->>Chrome: window.open() or cross-origin <iframe>
    Chrome->>Child: Spawn target (paused at debugger start)
    Chrome-->>Core: Target.attachedToTarget (sessionId)
    Core->>Child: Emulation.setUserAgentOverride + Page.addScriptToEvaluateOnNewDocument
    Core->>Child: Runtime.runIfWaitingForDebugger
    Child->>Child: First JS instruction runs (already stealth-armed)
```

Every `window.open()` popup, cross-origin OOPIF, and dedicated Web Worker (in mobile mode) is armed **before its first line of JavaScript executes**.

### Layer 4: Prototype-Only Native Patching (`src/evasion.js`)

In `"standard"` and `"aggressive"` stealth modes, patches are applied strictly on real DOM prototypes — never as own properties on instance objects:

- `Navigator.prototype.webdriver` getter returns `false` with authentic property descriptor (`'webdriver' in Navigator.prototype === true`, `configurable: true`, `enumerable: true`).
- `Object.getOwnPropertyNames(navigator)` and `Object.getOwnPropertyNames(navigator.permissions)` remain completely empty (`[]`).
- Patched getters/methods use non-constructable concise method syntax (`'prototype' in fn === false`) masked via `Function.prototype.toString` to return `function <name>() { [native code] }`.
- Provides realistic fallbacks when headless omits them: `PluginArray` (5 standard PDF plugins), `MimeTypeArray`, `window.chrome`, `SpeechSynthesis.getVoices()`, `MediaDevices.enumerateDevices()`, `navigator.connection` (`4g`), and realistic `outerWidth`/`outerHeight` deltas.

### Layer 5: Zero-DOM-Mutation Locators & Closed Shadow DOM Piercing

`Element` handles bind directly to Chromium's internal `backendNodeId`. Calling `ele()`, `eles()`, `click()`, or `locator()` injects **zero** synthetic attributes (`data-bd-*`), so `MutationObserver` detectors observe an empty record list (`[]`). Closed `#shadow-root` trees are pierced via CDP `DOM.getDocument(pierce=True)` in Rust without injecting monkey-patched `attachShadow` scripts.

### Layer 6: Safe Canvas, Audio & WebGL Consistency

- **WebGL**: Provides OS-consistent `UNMASKED_VENDOR_WEBGL` / `UNMASKED_RENDERER_WEBGL` fallback when software rendering (`SwiftShader`) would otherwise expose headless mode.
- **Canvas (`stealth="aggressive"`)**: Applies a per-session shift inside an **offscreen clone** during `toDataURL`, skipping transparent pixels (`alpha === 0`) and small probe canvases (`< 16px`). Live canvases are never mutated and `TRANSPARENT_PIXEL` tests stay `[0, 0, 0, 0]`.
- **AudioContext (`stealth="aggressive"`)**: Applies a tiny once-per-buffer salt tracked in a `WeakSet`.

### Layer 7: Biological Input & Authentic QWERTY Key Physics

Cubic Bézier mouse arcs with natural starting cursor origin and jitter (`v0.5.8+`), randomized hit-box offsets, variable typing cadence with punctuation pauses, and authentic QWERTY `code` / `windowsVirtualKeyCode` / `ShiftLeft` down/up events (`v0.5.8+`).

---

## Choosing a `stealth` Mode

Pass `stealth=` to `best_driver.start()`, `BrowserPool`, `run_parallel()`, `start_app()`, or `start_mobile_app()`:

| Mode | Injected JS | C++ Flags & CDP Evasion | Canvas / Audio Noise | Recommended Use Case |
| :--- | :---: | :---: | :---: | :--- |
| `"standard"` *(default)* | Lazy prototype-only `evasion.js` | Full (no `Runtime.enable`, UA/CH, auto-attach) | No | Best all-around default for Cloudflare, DataDome, Sannysoft, Rebrowser, BotD |
| `"minimal"` | **Zero** (`evasion.js` disabled) | Full (pure C++ flags + CDP UA/CH + auto-attach) | No | Patchright-grade zero-JS stealth when running real headful (`headless=False` or `hide_window=True`) |
| `"aggressive"` | Prototype-only `evasion.js` + noise | Full | Yes (offscreen-safe Canvas + WeakSet Audio) | High-volume fingerprint rotation where unique per-session canvas/audio hashes are required |
| `"off"` | None | Raw Chromium | No | Debugging baseline behavior or internal test harnesses |

```python
# Zero-JS headful stealth (Windows invisible cloak)
browser = await best_driver.start(headless=False, hide_window=True, stealth="minimal")

# Standard undetected headless
browser = await best_driver.start(headless=True, stealth="standard")

# Unique per-session canvas/audio fingerprint hashes
browser = await best_driver.start(headless=True, stealth="aggressive")
```

---

## Verified Anti-Bot Benchmarks (`v0.5.8`)

### 1. `bot.sannysoft.com` (`headless=True`, `stealth="standard"`)

| Check Group | Observed Result | Status |
| :--- | :--- | :---: |
| `User Agent (Old)` & `HEADCHR_UA` | `Chrome/<host-version>` (no `HeadlessChrome`) | Passed |
| `WebDriver (New)` & `WebDriver Advanced` | `missing (passed)` / `passed` | Passed |
| `Chrome (New)` & `Permissions (New)` | `present (passed)` / `default` | Passed |
| `Plugins Length` & `PluginArray` type | `5` / `passed` | Passed |
| `Languages` & `CHR_MEMORY` | `en-US,en` / `ok` | Passed |
| `WebGL Vendor` & `WebGL Renderer` | OS-consistent GPU string | Passed |
| `TRANSPARENT_PIXEL` & `Broken Image Dimensions` | `[0, 0, 0, 0]` / `16x16` | Passed |
| `HEADCHR_*`, `PHANTOM_*`, `SELENIUM_DRIVER`, `CHR_DEBUG_TOOLS` | `ok` (0 failures, 0 warnings) | Passed |
| `Object.getOwnPropertyNames(navigator)` | `[]` | Passed |
| `MutationObserver` during `ele()` / `eles()` | `[]` | Passed |
| `Runtime.enable` `console.debug(err)` traps | `False` / `False` | Passed |
| **Total Score** | **57 / 57 passed (0 failed, 0 warnings)** | **Passed** |

### 2. Behavioral & Modern Detectors (`v0.5.9`)

| Target Suite | Desktop (Headful & Headless) | Android (`pixel_8`) | iOS (`iphone_16`) |
| :--- | :---: | :---: | :---: |
| `pixelscan.net/fingerprint-check` & `bot-check` | **Consistent / All Clear** | Clean | Clean |
| `abrahamjuliot.github.io/creepjs/` (`stealth="standard"`) | **`0% headless`, `0% stealth`, `0` Lies** | Clean | Clean |
| `bot-detector.rebrowser.net` (incl. `workerConsistency`, `mainWorldExecution` with `isolated=True`) | Clean | Clean | Clean |
| `are_you_a_bot_interactions` (`click` + `human_type` / `tap`) | **26/26 `isBot: false`** | **26/26 `isBot: false`** | **26/26 `isBot: false`** |
| `BotD` / `BrowserScan` / `deviceandbrowserinfo` | Clean | Clean | Clean |

---

## Known Limitations on Stock Chromium

Because `best-driver` runs on stock, unmodified Chromium binaries:

- **Host environment signals**: Minimal Linux Docker containers missing system fonts or GPU drivers can still expose server-side font inventory mismatches. Install standard fonts (`fonts-liberation`, `fonts-noto-color-emoji`) or use residential proxies.
- **IP & TLS reputation**: Datacenter IPs can still be flagged regardless of browser stealth; pair with quality proxies or [Synchronized `http_tls` Session Handoff](../networking/http-tls-handoff.md).
- **iOS WebKit vs. Blink**: iOS presets pass modern JS/prototype/worker checks (`Rebrowser`, `BotD`, `deviceandbrowserinfo`), but Chromium's underlying engine is still Blink rather than Apple WebKit. For maximum mobile stealth parity, prefer **Android presets** (`pixel_8`, `pixel_9_pro`, `galaxy_s24`).
