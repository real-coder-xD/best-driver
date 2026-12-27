# Iframes, Popups & Live Events

`best-driver` handles same-origin frames, nested iframes, `srcdoc` frames, closed-shadow-hosted iframes, and cross-origin **Out-Of-Process Iframes (OOPIFs)** using the exact same `Tab` and `Locator` APIs — with zero `Runtime.enable` leaks.

---

## 1. Working with Iframes (`tab.iframe()` & `tab.frame_locator()`)

### Inspect the Frame Tree

```python
for frame in await tab.frames():
    print(frame["id"], frame["parent_id"], frame["name"], frame["url"])
```

### Direct `tab.iframe()` Controller

`await tab.iframe(selector)` resolves an `<iframe>` using any Smart Locator (including inside a closed `#shadow-root`) and returns a scoped `Tab` controller. For cross-origin OOPIFs, `best-driver` seamlessly binds to the OOPIF's flattened CDP `sessionId` (which was already stealth-armed by `Target.setAutoAttach` before its first JS line ran).

```python
# Works for same-origin, srcdoc, closed-shadow-hosted, and cross-origin OOPIF iframes
frame = await tab.iframe("iframe#checkout-widget", timeout_ms=10000)

# Use the exact same Tab API inside the iframe
await frame.human_type("@name=card_number", "4242424242424242")
await frame.click("text:Pay now")

# Nested iframe-in-iframe works recursively
inner = await frame.iframe("iframe.three-ds-challenge")
await inner.click("#approve-btn")
```

### Lazy, Reload-Resilient `tab.frame_locator()`

If an `<iframe>` reloads mid-flow or gets re-mounted by an SPA (such as payment widgets or CAPTCHA challenges), use `tab.frame_locator(selector)`. Like `Locator`, it re-resolves the iframe handle automatically on every action:

```python
checkout = tab.frame_locator("iframe[title='Payment']")
await checkout.get_by_label("Cardholder name").fill("Ada Lovelace")
await checkout.get_by_role("button", name="Confirm").click()

# Chain nested frames lazily
nested_btn = (
    tab.frame_locator("#outer-frame")
    .frame_locator("#inner-frame")
    .get_by_role("button", name="Verify")
)
await nested_btn.click()
```

---

## 2. Race-Free Popup Capture (`expect_popup` & `listen_popups`)

When clicking a link with `target="_blank"` or a button that calls `window.open(...)`, Chromium spawns a new target asynchronously. `best-driver`'s `Target.setAutoAttach` supervisor arms stealth on the popup **before its first script executes**, and delivers the new `Tab` inheriting the parent's `BrowserContext` and adblock rules.

### Single Popup: `tab.expect_popup()`

=== "Context Manager (Recommended)"

    ```python
    async with tab.expect_popup(timeout_ms=15000) as popup_info:
        await tab.click("a[target='_blank']")

    popup = await popup_info.value
    await popup.wait_for_load("domcontentloaded")
    print("Popup URL:", await popup.url())
    await popup.close()
    ```

=== "Direct Await (with `create_task`)"

    ```python
    popup_task = asyncio.create_task(tab.expect_popup(timeout_ms=15000))
    await asyncio.sleep(0)
    await tab.click("#oauth-login")
    popup = await popup_task
    ```

### Continuous Popup Stream: `tab.listen_popups()`

```python
async with tab.listen_popups() as popups:
    await tab.click("#open-batch")
    popup = await popups.next(timeout_ms=10000)
    if popup is not None:
        print("Captured popup:", await popup.title())
```

---

## 3. Opt-In Console, Page Errors & Renderer Crash Monitoring

!!! info "Stealth-Preserving Refcounted `Runtime.enable`"
    By default, `best-driver` **never** calls `Runtime.enable`.
    `tab.listen_console()` and `tab.listen_page_errors()` are **opt-in**: they enable `Runtime` only while at least one stream is active (tracked via an internal refcount) and automatically call `Runtime.disable` when you exit `async with` (or `await stream.aclose()`), restoring full stealth.

### Console Messages (`listen_console`)

```python
# Filter by one or more types: "log", "warning", "error", "info", "debug"
async with tab.listen_console(types=["warning", "error"]) as console:
    await tab.get("https://example.com")
    while True:
        msg = await console.next(timeout_ms=1500)
        if msg is None:
            break
        print(f"[{msg.type}] {msg.text} ({msg.url}:{msg.line})")
```

### Uncaught JS Exceptions (`listen_page_errors`)

```python
async with tab.listen_page_errors() as errors:
    await tab.click("#trigger-bug")
    err = await errors.next(timeout_ms=3000)
    if err is not None:
        print(f"{err.name}: {err.message}\n{err.stack}")
```

### Renderer Crash Detection (`listen_crashes` & `is_alive`)

Completely stealth-safe (`Inspector.targetCrashed` does **not** use `Runtime.enable`) — ideal for 24/7 production workers:

```python
async with tab.listen_crashes() as crashes:
    crash = await crashes.next(timeout_ms=5000)
    if crash is not None:
        print("Renderer crashed:", crash.target_id, crash.timestamp)

if not await tab.is_alive():
    tab = await browser.new_tab("https://example.com")
```

---

## 4. JavaScript Dialogs (`alert` / `confirm` / `prompt`)

By default, un-handled JS dialogs can block page execution. Handle them automatically or one-shot:

```python
# Auto-accept all dialogs (with optional prompt text)
tab.auto_dialog(accept=True, prompt_text="confirmed")

# Auto-dismiss all dialogs
tab.auto_dialog(accept=False)

# Disable auto-dialog handling
tab.auto_dialog(None)

# Handle a single currently open dialog manually
await tab.handle_dialog(accept=True, prompt_text="42")
```

---

## 5. Permissions, OS Window Geometry & Capture

### Grant Browser Permissions

```python
await tab.grant_permissions(
    ["notifications", "clipboard-read", "clipboard-write", "geolocation"],
    origin="https://example.com",  # omit to apply to the current origin
)
```

Supported `PermissionName` values: `"geolocation"`, `"notifications"`, `"clipboard-read"`, `"clipboard-write"`, `"camera"`, `"microphone"`, `"midi"`, `"midi-sysex"`, `"background-sync"`.

### OS Window Bounds & State (Headful Mode)

```python
bounds = await tab.get_window_bounds()
print(bounds)  # {"window_id": 1, "left": 100, "top": 50, "width": 1280, "height": 800, "state": "normal"}

# Tile or reposition OS windows side-by-side
await tab.set_window_bounds(left=0, top=0, width=960, height=1040, state="normal")
# WindowState: "normal" | "minimized" | "maximized" | "fullscreen"
```

### Screenshots & Vector PDF Export

```python
from pathlib import Path

# Viewport PNG
png_bytes = await tab.screenshot(Path("viewport.png"))

# Full scrollable document as WebP/JPEG
await tab.screenshot("full.webp", full_page=True, format="webp", quality=85)

# Element-clipped screenshot (pierces Closed Shadow DOM)
await tab.screenshot("card.png", selector=".pricing-card")

# Vector PDF with background graphics
pdf_bytes = await tab.pdf("invoice.pdf", landscape=False)
```

### Raw CDP Escape Hatch (`tab.send`)

Need an exotic CDP domain not wrapped yet? Call `tab.send()` directly over the tab's flattened `sessionId`:

```python
metrics = await tab.send("Performance.getMetrics")
await tab.send("Emulation.setEmulatedMedia", {"media": "print"})
```
