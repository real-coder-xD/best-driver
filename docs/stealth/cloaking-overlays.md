# Win32 Cloaking, Isolated World & Overlays

This chapter covers three stealth capabilities built directly into `best-driver`'s Rust core:

1. **Invisible Real Headful Chromium on Windows (`hide_window=True`)**
2. **Stealth Isolated World JavaScript (`isolated=True` & `world_name`)**
3. **Zero-DOM & Closed-Shadow Visual Overlays (`highlight`, `draw_hud`, `toast`, `clear_overlay`)**

---

## 1. Invisible Real Headful Mode on Windows (`hide_window=True`)

Some anti-bot stacks differentiate `--headless=new` from a desktop browser (or your workflow requires Chrome extensions, Widevine DRM, or real desktop GPU compositing) — yet you do not want browser windows flashing on your desktop or stealing focus while you work.

Passing `hide_window=True` (with `headless=False`) on Windows spawns **real headful Chromium** with native Rust Win32 cloaking:

- Launches Chromium with `STARTF_FORCEOFFFEEDBACK` (zero spinning Windows busy cursor).
- Immediately cloaks every browser HWND via raw Win32 FFI (`WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`, `SetLayeredWindowAttributes(alpha=0)`, `HWND_BOTTOM`, `ITaskbarList::DeleteTab`, and `--disable-features=CalculateNativeWinOcclusion`).
- **Zero screen flash, zero Taskbar icon, zero Alt-Tab entry, zero focus stealing.**
- Preserves **real GPU rendering**, `document.visibilityState === "visible"`, full 60fps `requestAnimationFrame`, realistic `screenX/Y` and `outerHeight - innerHeight` window deltas, Chrome extensions, DRM, screenshots, and popups.
- Safe no-op when `headless=True` or on macOS/Linux.

### `headless=True` vs. `hide_window=True` Decision Matrix

| Criteria | `headless=True` | `headless=False, hide_window=True` (Windows) |
| :--- | :--- | :--- |
| **OS Support** | Windows, Linux, macOS | Windows only (no-op on macOS/Linux) |
| **RAM / CPU Footprint** | Lowest | Slightly higher (real desktop compositor) |
| **Chrome Extensions & DRM** | Limited / disabled | Full native support |
| **GPU / WebGL Authenticity** | Spoofed fallback on software GPU | Real desktop GPU & window metrics |
| **Screen / Taskbar / Focus** | Invisible | Invisible (`alpha=0`, no Taskbar/Alt-Tab) |
| **Best Used For** | Linux servers, Docker, huge concurrency | Windows desktops, strict anti-bots, extensions |

```python
import asyncio
import best_driver


async def main() -> None:
    # Single invisible headful browser
    async with await best_driver.start(
        headless=False,
        hide_window=True,
        adblock=True,
    ) as browser:
        tab = await browser.get("https://bot.sannysoft.com", wait_until="networkidle")
        print("visibilityState:", await tab.evaluate("document.visibilityState"))  # "visible"
        await tab.screenshot("cloaked_headful.png", full_page=True)

    # Works identically with BrowserPool & run_parallel (hide_window=True auto-defaults headless=False)
    async def scrape(tab: best_driver.Tab, url: str) -> str:
        await tab.get(url, wait_until="domcontentloaded")
        return await tab.title()

    titles = await best_driver.run_parallel(
        ["https://example.com/?a=1", "https://example.com/?a=2"],
        scrape,
        concurrency=2,
        mode="browser",
        hide_window=True,
        adblock=True,
    )
    print(titles)


if __name__ == "__main__":
    asyncio.run(main())
```

---

## 2. Stealth Isolated World JS (`isolated=True` & `world_name`)

Modern anti-bot detectors (notably Rebrowser's `mainWorldExecution` test) monkey-patch main-world globals or DOM methods (such as `document.getElementsByClassName` or `Array.prototype`) to detect when external automation executes JavaScript inside the page's Main World.

Pass `isolated=True` (and optionally a custom `world_name`) to `tab.evaluate()`, `tab.add_init_script()`, or `context.add_init_script()`:

- Executes inside a dedicated **V8 Isolated World** created via `Page.createIsolatedWorld` (zero `Runtime.enable`).
- Shares the **exact same live DOM**, while having completely separate `window`, `globalThis`, and built-in prototypes (`Object`, `Array`, `Function`, `Document.prototype`).
- Invisible to Main World globals and immune to page-level monkey-patch traps.
- Scripts using the same `world_name` (defaults to `"__bd_iso"`) can share state across `add_init_script()` and subsequent `evaluate()` calls without ever leaking a single property onto the page's `window`.

```python
# Persist helper functions inside a private V8 world before every navigation
script_id = await tab.add_init_script(
    """
    globalThis.__extractLinks = () =>
        Array.from(document.querySelectorAll('a[href]')).map(a => ({
            text: a.textContent.trim(),
            href: a.href,
        }));
    """,
    isolated=True,
    world_name="__my_bot",
)

await tab.get("https://example.com", wait_until="load")

# Call the isolated helper — Main World never sees globalThis.__extractLinks
links = await tab.evaluate("globalThis.__extractLinks()", isolated=True, world_name="__my_bot")
print(links)

# Remove the persistent init script cleanly when no longer needed
await tab.remove_init_script(script_id)
```

---

## 3. Stealth Visual Overlays, HUD & Toasts

When debugging headful runs, recording demos, or building user-facing desktop tools, `Tab` provides two selectable stealth drawing layers — zero laggy external PyQt/Tkinter overlay windows required.

### Level 2 (`mode="cdp"`) vs. Level 1 (`mode="shadow"`)

| Feature | Level 2: `mode="cdp"` | Level 1: `mode="shadow"` |
| :--- | :--- | :--- |
| **Underlying Mechanism** | Chromium native CDP `Overlay.highlightNode` / `highlightRect` | Isolated World + Closed `#shadow-root` + `adoptedStyleSheets` |
| **DOM Footprint** | **Zero DOM nodes, zero JS** (zero `MutationObserver` hits) | Single opaque host (`shadowRoot === null`), zero Main World globals |
| **Strict CSP (`style-src 'none'`)** | Unaffected | 100% safe (uses `CSSStyleSheet` + `adoptedStyleSheets`, zero inline `style` attrs) |
| **Live Scroll/Resize Tracking** | Native compositor | 60fps live scroll/resize tracking for DOM selectors |
| **Labels, Stacking, HUD, Toasts** | Single native inspector highlight | Multi-box labels, `draw_hud()`, and stacked `toast()` notifications |
| **Click-Through** | Native | `pointer-events: none` (never blocks clicks) |

### Highlighting Elements or Coordinates (`tab.highlight()`)

```python
# Level 2: Zero-DOM CDP highlight on any Smart Locator (pierces Closed Shadow DOM)
await tab.highlight("h1", mode="cdp", duration_ms=1500)

# Level 2: Highlight an arbitrary viewport rect (x, y, width, height)
await tab.highlight((100, 120, 320, 64), mode="cdp", color="rgba(56,189,248,0.25)")

# Level 1: 60fps Closed Shadow box with floating label (can stack multiple boxes)
await tab.highlight(
    "#checkout-btn",
    mode="shadow",
    label="TARGET BUTTON",
    color="rgba(56, 189, 248, 0.14)",
    outline_color="#38bdf8",
    duration_ms=3000,
)
```

### Floating HUD Panel (`tab.draw_hud()`) & Stacked Toasts (`tab.toast()`)

Both `draw_hud()` and `toast()` support:
- **5 built-in themes**: `"dark"` *(default)*, `"light"`, `"glass"`, `"minimal"`, `"neon"`
- **4 corner positions**: `"top-right"` *(default)*, `"top-left"`, `"bottom-right"`, `"bottom-left"`
- **Custom styling**: `accent="#22d3ee"`, `icon="⚡"` (or `""` to hide), and `style` as either a CSS string or `dict[str, str]`
- **Toast severity levels**: `"info"`, `"success"`, `"warn"`, `"error"`

```python
# Persistent floating HUD panel (updates in place when called again)
await tab.draw_hud(
    "WORKER #1 · 142/500 DONE",
    position="top-right",
    theme="glass",
    accent="#38bdf8",
)

# Rich HTML HUD
await tab.draw_hud(
    "<b>Status:</b> <span style='color:#4ade80'>ACTIVE</span>",
    html=True,
    position="top-left",
    theme="dark",
)

# Auto-dismissing stacked toast notifications
await tab.toast("Login verified", level="success", duration_ms=2500, theme="neon")
await tab.toast("Rate limit approaching", level="warn", duration_ms=4000, position="bottom-right")
await tab.toast(
    "Custom styled toast",
    level="info",
    theme="minimal",
    accent="#a855f7",
    style={"font-size": "13px", "letter-spacing": "0.02em"},
)

# Remove overlays cleanly ("all" | "cdp" | "shadow")
await tab.clear_overlay("all")
```
