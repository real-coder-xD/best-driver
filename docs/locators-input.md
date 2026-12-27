# Locators, Shadow DOM & Biological Input

## Smart Locator Syntax

`tab.ele()`, `tab.eles()`, `tab.locator()`, `tab.click()`, and `tab.wait_for()` all accept unified **Smart Locator** queries that automatically pierce both **open** and **closed** Shadow DOM trees without mutating page DOM:

| Syntax | Example | Meaning |
| :--- | :--- | :--- |
| CSS Selector | `button.primary`, `div > input[type="email"]` | Standard CSS (pierces open & closed `#shadow-root`) |
| XPath | `//button[contains(., 'Sign in')]` | Evaluated via native DOM XPath |
| Text match | `text:Continue`, `text=Continue` | Substring (`text:`) or exact (`text=`) visible text match |
| Attribute match | `@data-testid=submit`, `@name=q` | Fast attribute selector |
| Mixed comma | `button.submit, text:Accept All, @aria-label=Close` | First matching branch across mixed locator syntaxes |

```python
# One-shot Element handle
btn = await tab.ele("text:Sign in", timeout_ms=5000)
if btn is not None:
    print(btn.tag, btn.text, btn.rect)
    await btn.click()

# Relative query inside an Element (works inside Shadow DOM)
card = await tab.ele(".product-card")
if card is not None:
    price = await card.ele(".price")
    buy = await card.ele("text:Add to cart")
```

---

## Lazy Auto-Retrying `Locator` & ARIA Queries

`tab.locator()` builds lazy, auto-retrying chains inspired by Playwright — re-resolving on DOM re-renders and SPA transitions:

```python
# Chainable filtering and indexing
row = (
    tab.locator("tr.order-row")
    .filter(has_text="Paid")
    .filter(has_not_text="Refunded")
    .first
)
await row.locator("button.download").click()

# Semantic ARIA & label locators (also pierce Closed Shadow DOM)
await tab.get_by_label("Email address").fill("alice@example.com")
await tab.get_by_placeholder("Search...").human_type("rust cdp")
await tab.get_by_role("button", name="Submit", exact=True).click()
await tab.get_by_test_id("checkout-cta").wait_for(state="visible")
```

---

## Closed Shadow DOM & Cross-Origin OOPIF Iframes

### Piercing `#shadow-root (closed)`

`best-driver` resolves nodes inside closed Shadow Roots natively via CDP `DOM.describeNode(depth=-1, pierce=True)` — no monkey-patching `Element.prototype.attachShadow` required:

```python
# Works even when the host used `el.attachShadow({ mode: "closed" })`
checkbox = await tab.ele("input[type='checkbox']")
if checkbox is not None:
    await checkbox.click()
```

### Surviving Reloading Cross-Origin Iframes (`frame_locator`)

Use `tab.frame_locator()` when automating embedded payment forms, OAuth widgets, or cross-origin OOPIF iframes that reload mid-flow:

```python
frame = tab.frame_locator("iframe#checkout-frame")
await frame.get_by_label("Cardholder name").human_type("Alice Tester")
await frame.locator("button[type='submit']").click()

# Nested iframes
inner = tab.frame_locator("iframe.outer").frame_locator("iframe.inner")
await inner.locator("text:Confirm").click()
```

For direct CDP access inside a specific iframe, use `iframe_tab = await tab.iframe("iframe#widget")`.

---

## Actionability Engine

Before clicking, `click()` and `Locator.click()` automatically verify:
1. Element is attached and visible (`display != none`, `visibility != hidden`, `opacity > 0`, non-zero rect).
2. Element is enabled (`!disabled`, `aria-disabled != "true"`).
3. Layout is stable across 2 animation frames (survives CSS transitions and layout shifts).
4. Target point is not obscured by a modal/overlay (hit-test check).
5. Re-verifies target position after the Bézier cursor finishes traveling.

Pass `force=True` to bypass hit-test / overlay checks (useful for hidden `sr-only` checkboxes styled by Tailwind/Bootstrap), or use `tab.check(selector)` / `el.check()` which automatically falls back to clicking the associated `<label>`.

---

## Biological Mouse, Keyboard & Mobile Touch Physics

`best-driver` generates realistic human input natively in Rust (`src/input.rs`):

- **Mouse (`click`, `mouse_move`, `hover`, `drag`, `swipe`):**
  - First move on a fresh tab picks a natural cursor entry point (`natural_mouse_origin`) — never starts robotically from `(0, 0)`.
  - Travels along a **Cubic Bézier curve** with S-curve ease-in/ease-out, micro-tremor jitter, and variable polling intervals.
  - Produces authentic OS `screenX`/`screenY` matching window position & chrome offset (`hasCDPMouseLeak: false`).
- **Keyboard (`human_type`, `type_text`, `press_key`):**
  - Dispatches full US-QWERTY `code` (`KeyA`, `Digit1`, `Period`, `Space`, ...), `windowsVirtualKeyCode` / `nativeVirtualKeyCode`, `unmodifiedText`, and paired `ShiftLeft` down/up events for uppercase letters and shifted symbols (`@`, `!`, `#`, ...).
  - Non-ASCII Unicode (Vietnamese, CJK, emoji) falls back cleanly to UTF-8 `dispatchKeyEvent`.
  - `human_type()` adds biological dwell time (`40–85ms`) and punctuation/word pauses.
  - `press_key()` supports chords like `"Control+a"`, `"Ctrl+Shift+Z"`, `"Shift+Enter"`, `"F5"`.
- **Mobile Touch (`tap`, `touch_swipe`, `set_touch_emulation`):**
  - Dispatches native CDP `Input.dispatchTouchEvent` (`touchStart` → S-curve `touchMove` → `touchEnd`) with touch radius and pressure.

```python
# Desktop mouse + biological typing (passes 26/26 behavioral checks)
await tab.click("#email")
await tab.human_type("#email", "alice.demo@example.com")
await tab.press_key("Tab")
await tab.human_type("#password", "MySecretPass!42")
await tab.click("button[type='submit']")

# Mobile native touch gestures
await tab.tap(200, 320)
await tab.touch_swipe(200, 620, 200, 200)
```
