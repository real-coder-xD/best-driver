# Native Rust Adblock Engine

`best-driver` embeds Brave's **`adblock-rust`** engine directly inside the Rust Tokio CDP multiplexer (`src/adblock.rs`) — blocking ads, trackers, and pop-unders **outside the Python GIL** with:

- **Zero MITM proxy** → 100% native Chromium TLS/JA4 fingerprint parity
- **Zero `--load-extension`** → works seamlessly in `--headless=new` with zero extension detection surface
- **Zero Python round-trips per request** → evaluates network filters at `~3.75 µs/request` natively in Rust
- **Works across every mode** → normal browser, headless, `hide_window=True`, Desktop App, Android/iOS Mobile App, popups, OOPIFs, and `BrowserPool`

---

## 1. One-Line Quickstart (`adblock=True`)

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start(headless=True, adblock=True) as browser:
        tab = await browser.get("https://example.com", wait_until="networkidle")
        print("Tab stats:", tab.adblock_stats())
        print("Browser stats:", browser.adblock_stats())
        # {'checked': 84, 'blocked': 29, 'redirected': 3, 'rewritten': 2, 'cosmetic_injected': 1}


if __name__ == "__main__":
    asyncio.run(main())
```

The built-in default ruleset (`AdblockEngine.default()`) is compiled once per process and cached in memory — covering major ad networks, analytics/trackers, YouTube/Facebook ad endpoints, `$redirect` surrogates, and cosmetic hiding rules.

---

## 2. Full EasyList / EasyPrivacy / uBlock Lists & Binary `.dat` Snapshots

For full 100,000+ rule adblocking (EasyList + EasyPrivacy + uBlock filters), compile your lists **once** and serialize them to a compact binary `.dat` snapshot. Loading a `.dat` snapshot takes **~4.7 ms** instead of re-parsing raw text files on every run.

```python
from pathlib import Path
import best_driver

# Step 1 (build once): compile EasyList + EasyPrivacy + custom rules and save .dat snapshot
engine = best_driver.AdblockEngine(
    rules=[
        "||ads.example.com^",
        "||tracker.example.net^$third-party",
        "@@||allowed.example.com^",          # exception rule
        "example.com##.promo-banner",         # cosmetic CSS hiding
        "example.com##+js(set-constant, adBlocked, false)",
    ],
    lists=[
        Path("filters/easylist.txt"),
        Path("filters/easyprivacy.txt"),
    ],
    include_defaults=True,
)
byte_count = engine.save_snapshot("filters/compiled.dat")
print(f"Compiled {engine.rule_count} rules ({byte_count} bytes)")

# Step 2 (fast startup in production — ~4.7 ms): load pre-compiled .dat snapshot
fast_engine = best_driver.AdblockEngine.from_snapshot("filters/compiled.dat")

async with await best_driver.start(headless=True, adblock=fast_engine) as browser:
    tab = await browser.get("https://news.ycombinator.com")
```

You can also pass a `.dat` or `.txt` `Path` directly to `adblock=`:

```python
async with await best_driver.start(headless=True, adblock=Path("filters/compiled.dat")) as browser:
    ...
```

---

## 3. Detailed Configuration (`AdblockConfigDict`)

Pass a dictionary to `start(adblock=...)`, `new_context(adblock=...)`, or `BrowserPool(adblock=...)` for granular control:

```python
async with await best_driver.start(
    headless=True,
    adblock={
        "enabled": True,
        "cosmetic": True,                     # inject adoptedStyleSheets CSS hiding + scriptlets
        "surrogates": True,                   # fulfill $redirect rules with benign JS/GIF surrogates
        "intercept_xhr": False,               # set True only if you need XHR/fetch URL ad-blocking
        "include_defaults": True,
        "rules": ["||doubleclick.net^", "||analytics.example.com^"],
        "lists": ["filters/easylist.txt"],
        "allow_domains": ["my-internal-app.com", "checkout.stripe.com"],
        # "engine": precompiled_engine,       # optional shared AdblockEngine instance
    },
) as browser:
    ...
```

| Key | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `enabled` | `bool` | `True` | Master toggle for this browser/context |
| `cosmetic` | `bool` | `True` | Injects domain cosmetic CSS via stealth `adoptedStyleSheets` + uBlock scriptlets |
| `surrogates` | `bool` | `True` | Serves benign in-memory surrogates (`noopjs`, `1x1.gif`, `2x2.png`, Google Analytics/GPT stubs) for `$redirect` rules so anti-adblock checks don't break |
| `intercept_xhr` | `bool` | `False` | Also intercepts `XHR` / `Fetch` resource types (disabled by default to minimize overhead on API-heavy SPAs; enable for YouTube/Facebook JSON ad endpoints) |
| `include_defaults` | `bool` | `True` | Include built-in curated ad/tracker rules alongside custom `rules`/`lists` |
| `rules` | `str \| Sequence[str]` | `None` | Inline ABP / uBlock filter rules |
| `lists` | `PathLike \| Sequence[PathLike]` | `None` | Paths to `.txt` filter lists or `.dat` snapshots |
| `allow_domains` | `str \| Sequence[str]` | `None` | Domains where adblocking is completely bypassed |
| `engine` | `AdblockEngine` | `None` | Pre-compiled `AdblockEngine` shared across multiple browsers/tabs with zero extra RAM |

---

## 4. Runtime Toggle per Browser, Context & Tab

```python
# Disable adblock on one specific context while keeping it enabled everywhere else
async with await browser.new_context(adblock=False) as clean_ctx:
    tab = await clean_ctx.get("https://example.com")

# Toggle or reconfigure at runtime on a single tab
await tab.set_adblock(False)
await tab.set_adblock(True, allow_domains=["partner.example.com"], intercept_xhr=True)

# Reconfigure across all open and future tabs in the browser
await browser.set_adblock(True, engine=fast_engine, cosmetic=True)
```

---

## 5. Testing Rules Offline (`engine.check()` & `engine.cosmetic_for_url()`)

Inspect how the Rust engine evaluates any URL without even launching Chromium:

```python
engine = best_driver.AdblockEngine.default()

res = engine.check(
    "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
    source_url="https://example.com/",
    resource_type="Script",
)
print(res)  # {'action': 'redirect', 'blocked': True, 'mime': 'application/javascript', 'body_b64': '...'}

cosmetic = engine.cosmetic_for_url("https://youtube.com/watch?v=dQw4w9WgXcQ")
print("CSS length:", len(cosmetic["css"]), "Scriptlet len:", len(cosmetic["scriptlet_js"]))
```

---

## 6. Under the Hood & Coexistence Notes

- **Supported Filter Features**: ABP/uBO network rules (`$third-party`, `$script`, `$image`, `$subdocument`, `@@` exceptions), `$redirect` surrogates, `$removeparam` URL query stripping, cosmetic CSS (`##`, `#@#`, `:style()`), and uBlock scriptlets (`set-constant`, `json-prune`, `json-prune-objects`, `no-window-open-if`).
- **Stealth Cosmetic Injection**: Cosmetic CSS is applied through `document.adoptedStyleSheets` (no `<style>` tags injected into the DOM, 100% compatible with strict `style-src 'none'` CSPs).
- **Proxy Auth & `tab.route()` Coexistence**: `adblock-rust` runs cleanly inside the unified CDP Fetch pipeline alongside authenticated proxies (`Fetch.authRequired`) and user-defined `tab.route()` handlers — user routes always take priority when matching the same URL.
- **YouTube / Facebook**: Set `intercept_xhr=True` when you want the engine to filter JSON/XHR ad payloads (`youtubei/v1/player`, GraphQL ad payloads) in addition to script/image/frame rules.
