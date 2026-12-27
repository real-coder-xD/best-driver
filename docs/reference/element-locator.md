# `Element`, `Locator` & `FrameLocator` Reference

Complete documentation of all element handles and lazy auto-retrying locator chains.

---

## `Element`

Native CDP element handle backed by Chromium's internal `backendNodeId`. Returned by `tab.ele()`, `tab.eles()`, `element.ele()`, `element.eles()`, `locator.element()`, and `locator.all()`. Leaves **zero** synthetic attributes on the DOM (`MutationObserver` safe) and works seamlessly inside open and closed `#shadow-root` trees.

### Properties & Dict Compatibility

| Member | Type | Description |
| :--- | :--- | :--- |
| `el.backend_node_id` | `int` | Chromium's internal `backendNodeId` for this DOM node. |
| `el.tag` | `str` | Lowercase HTML tag name (e.g. `"button"`, `"input"`, `"a"`). |
| `el.text` | `str` | Trimmed visible text captured when the element was resolved. |
| `el.value` | `Optional[str]` | Captured `.value` for form controls (`input`, `textarea`, `select`), or `None`. |
| `el.id` | `Optional[str]` | Captured `id` attribute, or `None`. |
| `el.class_name` | `Optional[str]` | Captured CSS class string (SVG-safe), or `None`. |
| `el.rect` | `ElementRect` | Viewport bounding box dict `{"x": float, "y": float, "width": float, "height": float}`. |
| `el[key]` | `Any` | Dict-style lookup for `"tag"`, `"text"`, `"value"`, `"id"`, `"class"`, `"rect"`. |
| `el.get(key, default=None)` | `Any` | Safe dict-style lookup returning `default` if absent. |
| `el.to_dict()` | `ElementDict` | Returns captured metadata as a plain Python `dict`. |

### Async Interaction & Inspection Methods

| Method | Signature | Detailed Behavior |
| :--- | :--- | :--- |
| `click()` | `async (button: MouseButton = "left", click_count: int = 1, force: bool = False) -> None` | Verifies actionability (visible, enabled, stable, unobscured unless `force=True`), scrolls into view, moves cursor along a Cubic Bézier trajectory, and clicks. |
| `hover()` | `async () -> None` | Moves cursor over this element using biological Bézier physics. |
| `human_type()` | `async (text: str, clear: bool = False) -> None` | Focuses (optionally clears via select-all + Backspace) and types with authentic QWERTY `code`/`keyCode`/`Shift` and biological punctuation cadence. |
| `clear()` | `async () -> None` | Focuses, selects all, and presses Backspace so React/Vue/Angular input listeners fire cleanly. |
| `fill()` | `async (text: str) -> None` | Clears and inserts `text` instantaneously via CDP `Input.insertText`. |
| `attr()` | `async (name: str) -> Optional[str]` | Reads a live DOM attribute value from this node. |
| `inner_html()` | `async () -> Optional[str]` | Reads live `innerHTML` of this node. |
| `outer_html()` | `async () -> str` | Reads live `outerHTML` of this node (works inside closed `#shadow-root`). |
| `scroll_into_view()` | `async () -> None` | Scrolls the page so this node is centered in the viewport. |
| `is_visible()` | `async () -> bool` | Returns `True` if computed style is visible and layout box is non-zero. |
| `is_enabled()` | `async () -> bool` | Returns `True` if the control is not disabled. |
| `is_checked()` | `async () -> bool` | Returns `True` if checkbox/radio is currently checked. |
| `check()` / `uncheck()` | `async () -> None` | Idempotently sets checkbox/radio state (falls back to clicking `<label>` if hidden). |
| `select_option()` | `async (value: str) -> None` | Selects a `<select>` `<option>` by `value` attribute or visible label text. |
| `screenshot()` | `async (file_path: Optional[PathLike] = None) -> bytes` | Captures PNG bytes clipped strictly to this element's bounding box; saves to `file_path` if given. |
| `ele()` / `eles()` | `async (query: str) -> Optional[Element]` / `list[Element]` | Queries matching descendants scoped to this element (CSS, XPath `.//`, `text:`, `@attr`, and Shadow DOM). |

---

## `Locator`

Playwright-style **lazy, auto-retrying** Smart Locator chain created via `tab.locator()`, `tab.get_by_*()`, `frame_locator.locator()`, or chained from another `Locator`. Does not execute CDP calls until an async action/read method is awaited, and automatically re-resolves across SPA re-renders.

### Chaining & Filtering Methods (Synchronous, Return New `Locator`)

| Method / Property | Signature | Description |
| :--- | :--- | :--- |
| `locator(query)` | `(query: str) -> Locator` | Chains a descendant Smart Locator query (CSS, XPath, `text:`, `@attr`, open/closed Shadow DOM). |
| `get_by_role(role, *, name=None, exact=False)` | `-> Locator` | Chains an ARIA role query (explicit `role=` and implicit HTML semantics like `<button>`, `<a href>`, `<input>`). |
| `get_by_text(text, *, exact=False)` | `-> Locator` | Chains a visible-text query (substring match by default, exact when `exact=True`). |
| `get_by_label(label, *, exact=False)` | `-> Locator` | Chains a form-control query matched by `<label>` text or `aria-label`. |
| `get_by_placeholder(placeholder, *, exact=False)` | `-> Locator` | Chains an input/textarea query matched by `placeholder`. |
| `get_by_test_id(test_id, *, attribute="data-testid")` | `-> Locator` | Chains a query matched by `data-testid` (or custom attribute). |
| `filter(*, has_text=None, has_not_text=None)` | `-> Locator` | Filters matches at the current step by substring inclusion and/or exclusion. Chainable. |
| `first` / `last` | `Locator` (properties) | Shorthand for `nth(0)` and `nth(-1)`. |
| `nth(index)` | `(index: int) -> Locator` | Selects the `index`-th match (supports negative indexing, e.g. `-1` for last). |
| `with_strict(strict=True)` | `(strict: bool = True) -> Locator` | Returns a copy that raises `RuntimeError` if more than 1 element matches during resolution. |

### Resolution, State & Waiting Methods

| Method | Signature | Description |
| :--- | :--- | :--- |
| `element(timeout_ms=10000)` | `async -> Optional[Element]` | Polls up to `timeout_ms` and returns the first resolved `Element` handle, or `None` on timeout. |
| `all(timeout_ms=10000)` | `async -> list[Element]` | Waits up to `timeout_ms` for matches and returns all resolved `Element` handles. |
| `count()` | `async -> int` | Immediate count of currently matching elements (no wait). |
| `exists()` | `async -> bool` | Immediate `True` if at least one element currently matches. |
| `is_visible()` / `is_enabled()` / `is_checked()` | `async -> bool` | Immediate live state check on the first matched element. |
| `wait_for(timeout_ms=10000, state="visible")` | `async -> None` | Waits until the locator reaches `state` (`"visible"`, `"attached"`, `"hidden"`, or `"detached"`). Raises `TimeoutError` on expiry. |
| `wait_for_hidden(timeout_ms=10000)` | `async -> None` | Shorthand for `wait_for(timeout_ms=timeout_ms, state="hidden")`. |

### Auto-Retrying Action & Extraction Methods

Every method below re-resolves the full chain and retries cleanly until `timeout_ms` expires:

| Method | Signature | Description |
| :--- | :--- | :--- |
| `click()` | `async (button="left", click_count=1, timeout_ms=10000, force=False) -> None` | Actionability check (unless `force=True`) + Bézier click. |
| `double_click()` / `right_click()` | `async (timeout_ms=10000, force=False) -> None` | Double-click or right-click with actionability checks. |
| `hover()` | `async (timeout_ms=10000) -> None` | Biological Bézier hover. |
| `human_type()` | `async (text: str, clear: bool = False, timeout_ms: int = 10000) -> None` | Biological QWERTY typing. |
| `fill()` / `clear()` | `async (text: str, timeout_ms=10000)` / `async (timeout_ms=10000)` | Fast CDP `Input.insertText` fill, or native select-all + Backspace clear. |
| `check()` / `uncheck()` / `select_option()` | `async (..., timeout_ms=10000) -> None` | Form checkbox/radio/select actions. |
| `press_key()` | `async (key: Union[SpecialKey, str], timeout_ms=10000) -> None` | Focuses element via click and dispatches key or modifier chord (`"Enter"`, `"Control+a"`, etc.). |
| `text()` | `async (timeout_ms=10000) -> str` | Returns trimmed visible text of the matched element. |
| `attr()` | `async (name: str, timeout_ms=10000) -> Optional[str]` | Reads attribute `name`. |
| `value()` | `async (timeout_ms=10000) -> Optional[str]` | Reads form control `.value`. |
| `inner_html()` / `outer_html()` | `async (timeout_ms=10000) -> Optional[str] \| str` | Reads live inner or outer HTML. |
| `scroll_into_view()` | `async (timeout_ms=10000) -> None` | Centers matched element in the viewport. |
| `screenshot()` | `async (file_path: Optional[PathLike] = None, timeout_ms=10000) -> bytes` | Captures PNG clipped to the matched element. |

---

## `FrameLocator`

Lazy, auto-retrying iframe locator chain created via `tab.frame_locator(selector)`. Automatically re-resolves same-origin, nested, closed-shadow-hosted, and cross-origin OOPIF `<iframe>` handles even if the iframe reloads or re-mounts mid-workflow.

| Method | Signature | Description |
| :--- | :--- | :--- |
| `frame_locator(selector)` | `(selector: str) -> FrameLocator` | Chains a nested `<iframe>` inside this frame. |
| `locator(query, *, strict=False)` | `-> Locator` | Creates a lazy [`Locator`](#locator) scoped inside this iframe chain. |
| `get_by_role(role, *, name=None, exact=False, strict=False)` | `-> Locator` | ARIA role locator inside this iframe. |
| `get_by_text(text, *, exact=False, strict=False)` | `-> Locator` | Visible-text locator inside this iframe. |
| `get_by_label(label, *, exact=False, strict=False)` | `-> Locator` | Label/aria-label form locator inside this iframe. |
| `get_by_placeholder(placeholder, *, exact=False, strict=False)` | `-> Locator` | Placeholder input locator inside this iframe. |
| `get_by_test_id(test_id, *, attribute="data-testid", strict=False)` | `-> Locator` | `data-testid` (or custom attribute) locator inside this iframe. |

```python
card_input = (
    tab.frame_locator("iframe#payment-outer")
    .frame_locator("iframe[title='Card Number']")
    .get_by_placeholder("1234 5678 9012 3456")
)
await card_input.human_type("4242424242424242")
```
