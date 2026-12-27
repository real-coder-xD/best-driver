# Stealth, Win32 Cloaking & Visual Overlays

## Zero-Lie Stealth Architecture

`best-driver` is designed to avoid both **CDP protocol leaks** and **JavaScript fingerprint lies**:

- **Zero `Runtime.enable`:** `Runtime.enable` is never called during normal browsing, evaluation, or overlays — preventing `console.debug(new Error())` stack-getter CDP detection traps.
- **Native Cross-Realm Prototypes:** `Object.getOwnPropertyNames(navigator)` stays `[]`, and cross-realm `Function.prototype.toString` checks return `[native code]`.
- **Pre-Armed Targets:** Popups, iframes, OOPIFs, and Web Workers are armed via flattened `Target.setAutoAttach(waitForDebuggerOnStart=true)` before their first JS statement executes.
- **Headless Parity:** `--headless=new` automatically injects an OS-matched `--user-agent=`, realistic `--screen-info={1920x1080 workAreaBottom=40}`, and full high-entropy GREASE `userAgentMetadata` across pages and ServiceWorkers.

### Stealth Profiles (`start(..., stealth=...)`)

| Profile | Behavior | Best For |
| :--- | :--- | :--- |
| `"standard"` *(default)* | C++ launch flags + minimal zero-lie prototype fixes + software-GPU-only WebGL fallback | General scraping & anti-bot sites |
| `"minimal"` | Pure C++ flags + zero injected JS (Patchright-grade) | Targets that reject any injected script |
| `"aggressive"` | `"standard"` + offscreen-isolated Canvas & Audio micro-noise | Anti-tracking / fingerprint rotation |
| `"off"` | Disables stealth flags and JS overrides | Local testing / vanilla Chromium |

---

## Verified Anti-Bot Benchmarks (`v0.5.8`)

Verified live across all 4 modes (`web`, `app`, `android`, `ios`):

| Detector | `web` (Headful) | `app` (`start_app`) | `android` (`pixel_8`) | `ios` (`iphone_16`) |
| :--- | :---: | :---: | :---: | :---: |
| **Sannysoft** (`bot.sannysoft.com`) | 31/31 pass | 30/30 pass | 31/31 pass | 30/31 *(1)* |
| **Rebrowser** (`bot-detector.rebrowser.net`) | 20/20 pass | 20/20 pass | 20/20 pass | 17/17 pass |
| **BotD** (`fingerprintjs/BotD`) | `bot: false` | `bot: false` | `bot: false` | `bot: false` |
| **BrowserScan** (`browserscan.net`) | `Normal` | `Normal` | `Normal` | `Normal` |
| **CreepJS** (`creepjs`) | `0% headless · 0% stealth` | `0% headless · 0% stealth` | `0% headless · 0% stealth` | `0% headless · 0% stealth` |
| **DeviceAndBrowserInfo** (Fingerprint + Behavioral `click`/`human_type`/`tap`) | `26/26 isBot: false` | `26/26 isBot: false` | `26/26 isBot: false` | `26/26 isBot: false` |

*(1) In iOS Safari mode, `window.chrome` is intentionally removed to match real iPhone Safari (`deviceandbrowserinfo` passes `hasInconsistentChromeObject: false`), while Sannysoft's Chrome-only Intoli row expects `window.chrome` to exist (real physical iPhone Safari also fails that single row).*

---

## Native Rust Win32 Cloaking (`hide_window=True`)

On Windows, passing `hide_window=True` launches **real headful Chromium** (`headless=False`) completely invisible to the user while preserving full desktop GPU rendering, `document.visibilityState === "visible"`, 60fps `requestAnimationFrame`, extensions, DRM, and full-page screenshots:

```python
async with await best_driver.start(
    headless=False,
    hide_window=True,  # Windows-only; safe no-op on macOS/Linux
) as browser:
    tab = await browser.get("https://bot.sannysoft.com", wait_until="networkidle")
    await tab.screenshot("cloaked_headful.png", full_page=True)
```

Under the hood (pure Rust Win32/COM FFI, zero external crates):
- Spawns via `CreateProcessW` with `STARTF_FORCEOFFFEEDBACK` (zero spinning busy cursor) and `--window-position=-32000,-32000` (zero screen flash).
- Applies `WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE` with `SetLayeredWindowAttributes(alpha=0)` + `ITaskbarList::DeleteTab` (absent from screen, Taskbar, and Alt-Tab; never calls `ShowWindow(SW_HIDE)`).
- Automatically cloaks popup windows and restores foreground focus if Chrome tries to steal it.

---

## Isolated World JS (`isolated=True`, `world_name`)

Execute scripts inside a private V8 isolated world (`Page.createIsolatedWorld` / `worldName`) that shares the live DOM while staying completely invisible to Main World globals and anti-bot monkey-patch traps:

```python
# Persists across navigations inside named isolated world "my_bot"
script_id = await tab.add_init_script(
    "globalThis.__state = { count: 0 };",
    isolated=True,
    world_name="my_bot",
)
await tab.get("https://example.com", wait_until="load")

# Read live DOM from the same isolated world
links = await tab.evaluate(
    "Array.from(document.querySelectorAll('a')).map(a => a.href)",
    isolated=True,
    world_name="my_bot",
)

# Remove persistent script cleanly when no longer needed
await tab.remove_init_script(script_id)
```

---

## Visual Overlays (`highlight`, `draw_hud`, `toast`, `clear_overlay`)

Draw visual debugging overlays directly on live pages without external windows or Main World mutation:

| Mode / Method | Mechanism | Best For |
| :--- | :--- | :--- |
| `tab.highlight(target, mode="cdp")` | Native Chromium CDP `Overlay.highlightNode` / `highlightRect` | **Zero DOM, zero JS, zero `MutationObserver` hits**; pierces Closed Shadow DOM |
| `tab.highlight(target, mode="shadow")` | Isolated World + Closed `#shadow-root` + `adoptedStyleSheets` | 60fps multi-box highlights with text labels and live scroll/resize tracking; strict-CSP `style-src 'none'` safe |
| `tab.draw_hud(content, ...)` | Isolated World + Closed `#shadow-root` (`adoptedStyleSheets`) | Click-through floating status panel (`theme`: `"dark"`, `"light"`, `"glass"`, `"minimal"`, `"neon"`, custom `accent` & `style`) |
| `tab.toast(message, ...)` | Isolated World + Closed `#shadow-root` (`adoptedStyleSheets`) | Stacked auto-dismissing notifications (`level`: `"info"`, `"success"`, `"warn"`, `"error"`) |
| `tab.clear_overlay(mode="all")` | Disables CDP Overlay and/or removes Closed Shadow host | Clean teardown |

```python
# Level 2: Zero-DOM native CDP highlight
await tab.highlight("h1", mode="cdp", duration_ms=1500)

# Level 1: 60fps Closed Shadow highlight + HUD + Toast (strict-CSP safe)
await tab.highlight("h1", mode="shadow", label="TARGET", outline_color="#38bdf8")
await tab.draw_hud("STATUS: RUNNING", position="top-right", theme="glass")
await tab.toast("Step complete", level="success", duration_ms=2500, position="bottom-right")
await tab.sleep(2.0)
await tab.clear_overlay()
```
