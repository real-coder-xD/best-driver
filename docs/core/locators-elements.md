# Smart Locators, Shadow DOM & Elements

`best-driver` unifies **CSS**, **XPath**, **visible text**, **attribute shorthand**, and **Playwright-style ARIA semantic queries** into a single query engine — while transparently piercing both **open** and **closed** `#shadow-root` trees without injecting DOM attributes.

---

## 1. Unified Smart Locator Syntax

Every selector-accepting method on `Tab`, `Element`, `Locator`, and `FrameLocator` accepts the same unified syntax:

| Prefix / Syntax | Matches | Example |
| :--- | :--- | :--- |
| Standard CSS | CSS selectors (pierces open & closed `#shadow-root`) | `#submit`, `.card > a.primary`, `input[type='email']` |
| `//` or `(//` or `.//` | XPath expressions (absolute, grouped, or element-relative) | `//button[@type='submit']`, `(//li[@class='item'])[1]`, `.//span` |
| `text:` or `t:` | Deepest visible element containing substring text | `text:Sign in`, `t:Continue` |
| `@attr=val` or `@attr` | Attribute shorthand (auto-escapes quotes & special chars) | `@name=q`, `@placeholder=Search`, `@data-testid=checkout`, `@disabled` |
| Comma-separated mixed | Combine any locator types in one query (OR logic) | `#login-btn, text:Sign in, @data-testid=submit` |

```python
# Locate by visible text
await tab.click("text:Sign in")

# Locate by attribute shorthand (quotes optional; special chars auto-escaped)
await tab.human_type("@name=email", "user@example.com")
await tab.click("@data-testid=login-submit")

# Locate by XPath
price = await tab.text("(//span[@class='price'])[1]")

# Locate inside open OR closed #shadow-root transparently
secret_btn = await tab.ele("#inside-closed-shadow-btn")
if secret_btn is not None:
    await secret_btn.click()

# Multi-element extraction also pierces Shadow DOM
all_links = await tab.eles("a.product-link")
```

---

## 2. How Open & Closed Shadow DOM Piercing Works

Most browser drivers can only pierce `mode: 'open'` shadow roots (because `element.shadowRoot` returns `null` for `mode: 'closed'`). Anti-bot widgets (Cloudflare Turnstile, CAPTCHAs, modern web components) frequently host controls and `<iframe>`s inside `mode: 'closed'` shadow roots.

`best-driver` solves this natively in Rust (`src/locator.rs` & `src/tab.rs`) without injecting wrapper scripts into page JavaScript:

1. **Fast Path**: Queries the DOM + all open `#shadow-root` trees in one pass.
2. **Closed Shadow Fallback**: When no match is found in the light/open DOM, `best-driver` automatically falls back to CDP `DOM.getDocument(depth=-1, pierce=True)` / `DOM.describeNode(pierce=True)` and runs a pure-Rust tree walker (`find_pierced_backend_node_ids`) over the full Chromium node tree — including `#shadow-root (closed)` subtrees and iframes hosted inside closed shadow roots.
3. **Zero DOM Mutation**: Resolved nodes are addressed exclusively via Chromium's internal `backendNodeId`. `MutationObserver` detectors see **zero** synthetic attributes (`[]`).

The following operations all pierce closed `#shadow-root` automatically:
`ele()`, `eles()`, `click()`, `double_click()`, `right_click()`, `hover()`, `fill()`, `human_type()`, `clear()`, `select_option()`, `check()`, `uncheck()`, `upload_file()`, `wait_for()`, `attr()`, `value()`, `html()`, `screenshot(selector=...)`, `highlight()`, and `iframe()`.

---

## 3. Native `Element` Handles (`tab.ele` / `tab.eles`)

Calling `await tab.ele(query)` or `await tab.eles(query)` returns native `Element` handles backed by Chromium's `backendNodeId`.

```python
cards = await tab.eles(".product-card")
for card in cards:
    title = await card.ele(".title")
    price = await card.ele(".price")
    href = await card.attr("data-url")
    print(title.text if title else "", price.text if price else "", href)

# Dictionary-style access is also supported
first = cards[0]
print(first.tag, first.text, first.id, first.class_name, first.rect)
print(first["tag"], first.get("value"), first.to_dict())
```

### `Element` Properties & Methods

| Member | Type / Signature | Description |
| :--- | :--- | :--- |
| `backend_node_id` | `int` | Chromium's internal `backendNodeId` |
| `tag`, `text` | `str` | Lowercase tag name and trimmed text snapshot |
| `value`, `id`, `class_name` | `Optional[str]` | Form value, `id`, and SVG-safe `class` string |
| `rect` | `ElementRect` | `{"x", "y", "width", "height"}` viewport bounding box |
| `el[key]` / `el.get()` / `el.to_dict()` | Dict access | Metadata lookup (`tag`, `text`, `value`, `id`, `class`, `rect`) |
| `click(button="left", click_count=1, force=False)` | `async -> None` | Actionability check + Cubic Bézier click |
| `hover()` / `scroll_into_view()` | `async -> None` | Bézier hover or center in viewport |
| `human_type(text, clear=False)` / `fill(text)` / `clear()` | `async -> None` | Biological typing, fast CDP paste, or select-all + Backspace |
| `attr(name)` / `inner_html()` / `outer_html()` | `async -> Optional[str] \| str` | Live attribute or HTML inspection (Shadow DOM safe) |
| `is_visible()` / `is_enabled()` / `is_checked()` | `async -> bool` | Live state checks |
| `check()` / `uncheck()` / `select_option(value)` | `async -> None` | Form control actions |
| `screenshot(file_path=None)` | `async -> bytes` | PNG clipped strictly to this element |
| `ele(query)` / `eles(query)` | `async -> Optional[Element] \| list[Element]` | Scoped descendant queries |

---

## 4. Lazy, Auto-Retrying `Locator` Chains (`tab.locator()`)

On modern SPAs (React, Next.js, Vue, Svelte), DOM nodes are frequently unmounted and re-mounted during state updates — causing raw handles to become stale.

`tab.locator(query)` creates a **lazy, auto-retrying `Locator`** that stores the query chain rather than a single DOM reference. Every action re-resolves the full chain and retries automatically until `timeout_ms` expires.

```python
# Build reusable chains without hitting CDP until an action runs
rows = tab.locator("table.orders tbody tr").filter(has_text="Pending", has_not_text="Archived")

print("Pending count:", await rows.count())

# Target exact index (first, last, or negative indexing via nth)
await rows.first.locator("button.approve").click()
await rows.nth(-1).locator("input[type='checkbox']").check()

# Strict mode: raises RuntimeError if more than 1 element matches
unique_btn = tab.locator("button.submit").with_strict(True)
await unique_btn.click()
```

### Waiting on Locator States

```python
spinner = tab.locator(".loading-spinner")
await spinner.wait_for(state="visible", timeout_ms=5000)
await spinner.wait_for(state="hidden", timeout_ms=30000)   # or await spinner.wait_for_hidden()

# Supported states: "visible" | "attached" | "hidden" | "detached"
await tab.locator("#result-panel").wait_for(state="attached", timeout_ms=10000)
```

---

## 5. Playwright-Style Semantic ARIA Locators

Semantic locators target elements the way users and assistive technologies see them — resilient to CSS class renames (Tailwind/CSS Modules) and piercing both open and closed `#shadow-root`:

```python
# By ARIA role (explicit role="..." and implicit HTML semantics like <button>, <a href>, <input>)
await tab.get_by_role("button", name="Sign in", exact=True).click()
await tab.get_by_role("link", name="Documentation").click()
await tab.get_by_role("checkbox", name="Remember me").check()

# By visible text
await tab.get_by_text("Order confirmed").wait_for(state="visible")

# By associated <label> or aria-label
await tab.get_by_label("Email address").fill("dev@example.com")

# By placeholder
await tab.get_by_placeholder("Search packages...").human_type("best-driver")

# By data-testid (or custom attribute)
await tab.get_by_test_id("checkout-btn").click()
await tab.get_by_test_id("hero-cta", attribute="data-qa").click()
```

Semantic locators compose freely inside `.locator(...)` and `tab.frame_locator(...)`:

```python
modal = tab.get_by_role("dialog", name="Confirm deletion")
await modal.get_by_role("button", name="Delete").click()
```

---

## 6. Actionability Checks & `force=True`

Before clicking (`tab.click()`, `tab.double_click()`, `tab.right_click()`, `element.click()`, `locator.click()`), `best-driver` performs automatic **actionability checks**:

1. **Attached & Visible**: Non-zero bounding box, not `display: none` or `visibility: hidden`.
2. **Enabled**: Not `disabled` or `aria-disabled="true"`.
3. **Layout-Stable**: Bounding box stabilizes across consecutive frames (prevents mis-clicking animating modals or sticky headers).
4. **Unobscured (Hit-Test)**: Verifies the target point is not covered by a blocking overlay, cookie banner, or modal backdrop.

### When to Pass `force=True`

Some UI frameworks (Tailwind `sr-only` checkboxes, custom radio wrappers, invisible click overlays) intentionally cover an `<input>` with a styled `<label>` or overlay `<div>`.

- For checkboxes/radios: `tab.check()` / `tab.uncheck()` automatically fall back to clicking the associated `<label>` when the `<input>` is visually hidden.
- For custom obstructed targets: pass `force=True` to bypass the occlusion check and click directly at the element's coordinates.

```python
await tab.click("#sr-only-toggle", force=True)
await tab.locator(".custom-switch input").click(force=True)
```
