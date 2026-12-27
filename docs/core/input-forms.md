# Biological Input, Keyboard & Forms

Anti-bot interaction detectors (such as `are_you_a_bot_interactions`, DataDome, PerimeterX, and Akamai behavioral sensors) inspect pointer trajectories, velocity profiles, initial mouse coordinates, keydown/keyup timing, and `KeyboardEvent.code` / `keyCode` / `Shift` sequences.

`best-driver` computes all pointer physics and keyboard timing natively in Rust (`src/input.rs`).

---

## 1. Biological Mouse Physics

Every mouse movement (`tab.click()`, `tab.hover()`, `tab.mouse_move()`, `tab.mouse_click()`, `element.click()`, `locator.click()`) follows a biological motion pipeline:

1. **Natural Mouse Origin (`v0.5.8+`)**: Instead of teleporting from `(0, 0)` on the first interaction of a tab, `best-driver` seeds an organic starting cursor position inside the viewport with natural jitter before moving to the target.
2. **Cubic Bézier Trajectories**: Generates randomized control points off the straight line between source and destination, producing natural curved arcs rather than robotic linear interpolation.
3. **Variable Velocity & Micro-Tremors**: Applies ease-in / ease-out acceleration curves and subtle sub-pixel micro-tremors along the path.
4. **Randomized Hit-Box Offset**: Clicks slightly inside the element's bounding box rather than always hitting the exact mathematical center `(x + w/2, y + h/2)`.

```python
# High-level element clicks (actionability + Bézier arc + click)
await tab.click("#submit")
await tab.double_click(".editable-cell")
await tab.right_click(".context-target")
await tab.click_text("Accept All", exact=False)
await tab.hover(".dropdown-trigger")

# Low-level viewport coordinate motion & click
await tab.mouse_move(420.0, 260.0)
await tab.mouse_click(420.0, 260.0, button="left", click_count=1)

# Drag-and-drop between two selectors
await tab.drag("#draggable-card", "#drop-zone")
```

### Slider CAPTCHA Swipe & Mobile Touch Input

```python
# Desktop mouse S-curve drag (ideal for slider CAPTCHAs)
await tab.swipe(120.0, 340.0, 380.0, 342.0)

# Real mobile touch events (CDP Input.dispatchTouchEvent)
# Use in Android/iOS Mobile App Mode or after tab.set_touch_emulation(True)
await tab.tap(200.0, 320.0)
await tab.touch_swipe(200.0, 620.0, 200.0, 200.0)
```

---

## 2. Authentic QWERTY Keyboard Typing (`v0.5.8+`)

Many CDP drivers send bare `Input.dispatchKeyEvent(type="char")` calls without real `code`, `windowsVirtualKeyCode`, or `Shift` modifier events — immediately tripping behavioral detectors (`suspiciousClientSideBehavior`).

In `best-driver` `v0.5.8+`, `human_type()`, `send_keys()`, and `type_text()` map every character through a full QWERTY key table (`char_key_spec()` in `src/input.rs`):

- Emits authentic `keyDown` → `char` → `keyUp` with real DOM `code` (`KeyA`, `Digit5`, `Period`, `Space`, `Enter`) and `windowsVirtualKeyCode`.
- For uppercase letters and shifted symbols (`!`, `@`, `#`, `?`, `_`, etc.), dispatches realistic `ShiftLeft` `keyDown` before the key and `ShiftLeft` `keyUp` afterward with `modifiers: 8`.
- `human_type()` adds variable inter-key cadence, shorter delays between common digrams, and natural pauses after spaces and punctuation (`.` `,` `!` `?`).

### Choosing the Right Typing Method

| Method | Speed | Stealth / Realism | Best Used For |
| :--- | :--- | :--- | :--- |
| `tab.human_type(sel, text, clear=False)` | Human cadence | Highest (QWERTY `code`/`keyCode`/`Shift` + punctuation pauses) | Login forms, search boxes, anti-bot protected pages |
| `tab.send_keys(sel, text, clear=False, delay_ms=60)` | Configurable jitter | High (authentic QWERTY events with custom `delay_ms`) | Controlled typing speed |
| `tab.type_text(text, delay_ms=60)` | Configurable jitter | High (types into currently focused element) | Custom editors, Shadow DOM focus flows |
| `tab.fill(sel, text)` | Instant (`Input.insertText`) | Medium (paste-like single event) | Long text areas, trusted internal tools, high-speed forms |
| `tab.clear(sel)` | Fast | High (native focus → select-all → Backspace so React/Vue `onChange` fires) | Clearing controlled SPA inputs |

```python
# Biological typing with React/Vue-safe clear
await tab.human_type("@name=username", "Alice_2026!", clear=True)

# Fast instant fill (clears first automatically)
await tab.fill("textarea#bio", "Long multi-line description...")

# Focus + type into active element
await tab.focus("#otp-input")
await tab.type_text("849201", delay_ms=85)
```

---

## 3. Special Keys & Modifier Chords (`tab.press_key()`)

`press_key()` accepts single special keys or `+`-separated modifier chords, translating editing chords (`Control+a`, `Control+c`, `Control+v`, `Control+x`, `Control+z`, `Control+y`) into native Blink editing commands (`selectAll`, `copy`, `paste`, `cut`, `undo`, `redo`).

```python
await tab.press_key("Enter")
await tab.press_key("Tab")
await tab.press_key("Escape")
await tab.press_key("Control+a")
await tab.press_key("Control+c")
await tab.press_key("Ctrl+Shift+Z")
await tab.press_key("Shift+Enter")
```

### Supported `SpecialKey` Names

| Category | Accepted Key Names |
| :--- | :--- |
| **Action / Editing** | `Enter`, `Return`, `Tab`, `Escape`, `Esc`, `Backspace`, `Delete`, `Del`, `Insert`, `Ins`, `Space` |
| **Navigation** | `ArrowUp` / `Up`, `ArrowDown` / `Down`, `ArrowLeft` / `Left`, `ArrowRight` / `Right`, `Home`, `End`, `PageUp`, `PageDown` |
| **Function Keys** | `F1` through `F12` |
| **Modifiers (Chords)** | `Control` / `Ctrl`, `Shift`, `Alt`, `Meta` / `Cmd` (e.g. `"Control+a"`, `"Meta+v"`, `"Control+Shift+z"`) |

---

## 4. Forms, Dropdowns, Checkboxes & File Uploads

All form helpers work seamlessly across open and closed `#shadow-root`, and accept both `str` and `pathlib.Path` (`os.PathLike`):

```python
from pathlib import Path

# Select <select> option by value OR visible label
await tab.select_option("#country", "United States")

# Idempotent checkbox / radio control (falls back to <label> if sr-only hidden)
await tab.check("#accept-terms")
await tab.uncheck("#marketing-emails")

# Attach one or multiple local files without triggering OS file picker dialogs
await tab.upload_file("input[type='file']", Path("report.pdf"))
await tab.upload_file("input[type='file'][multiple]", [Path("a.png"), Path("b.csv")])
```

---

## 5. Scrolling & Infinite Feeds

```python
# Incremental mouse wheel ticks
await tab.scroll_down(600.0)
await tab.scroll_up(300.0)

# Center a specific element in the viewport
await tab.scroll_into_view("#footer-pricing")

# Infinite scroll feeds: scrolls until document height stabilizes or max_rounds reached
await tab.scroll_to_bottom(step=800.0, pause_ms=600, max_rounds=40)
await tab.scroll_to_top()
```

---

## 6. Emulation Overrides (Viewport, Timezone, Locale, Geolocation)

```python
await tab.set_viewport(width=1440, height=900, scale=1.0, mobile=False)
await tab.set_timezone("Asia/Ho_Chi_Minh")
await tab.set_locale("vi-VN")
await tab.set_geolocation(latitude=10.7769, longitude=106.7009, accuracy=25.0)
await tab.set_user_agent(
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 ...",
    accept_language="vi-VN,vi;q=0.9,en-US;q=0.8",
    platform="Win32",
)

# Reset viewport back to native OS window size
await tab.clear_viewport()
```
