# Desktop & Mobile App Mode

`best-driver` lets you run any website as a **standalone Desktop App** or **portrait Android / iOS Mobile App** window (`--app=`, zero tab bar and zero address bar) while keeping 100% of `best-driver`'s stealth, profiles, adblock, and `Tab` / `Element` / `Locator` APIs.

---

## Standalone Desktop App (`start_app`)

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start_app(
        "https://example.com",
        title="My Desktop App",
        app_id="com.example.myapp",    # separates Windows taskbar icon & grouping from Chrome
        # icon="assets/my_app.ico",    # optional user-provided Windows .ico file
        size=(1100, 720),
        position=(120, 80),
        adblock=True,                  # native Rust adblock armed before request #1
        context_menu="block",          # blocks Chrome menu; keeps copy/paste in inputs & selections
        block_shortcuts=True,          # blocks F5, F12, Ctrl+R/P/S/U, Ctrl+Shift+I/J/C
        dialogs="toast",               # routes alert()/confirm()/prompt() into Closed Shadow toasts
    ) as app:
        await app.notify("App Ready", "Desktop mode active", level="success")

        # `app.tab` is a standard `Tab` — click, type, locate, route, etc. identically to web mode
        await app.tab.click("a")
        await app.tab.sleep(5)


if __name__ == "__main__":
    asyncio.run(main())
```

---

## Portrait Mobile App (`start_mobile_app` — Android & iOS)

`start_mobile_app()` launches a chromeless portrait `--app=` window booted via `data:text/html,...` so mobile emulation and adblock arm **before** the very first HTTP request hits the target server (zero desktop-UA leak):

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start_mobile_app(
        "https://bot-detector.rebrowser.net/",
        device="pixel_8",              # Android or iOS preset name (or custom MobileDevice)
        title="Pixel 8 App",
        adblock=True,
    ) as mobile:
        # Standard web methods work identically (mouse clicks auto-emit touch events)
        el = await mobile.tab.ele("h1")
        if el is not None:
            print("Heading:", el.text)

        # Direct native touch coordinates (`Input.dispatchTouchEvent`)
        await mobile.tab.tap(200, 320)
        await mobile.tab.touch_swipe(200, 620, 200, 200)


if __name__ == "__main__":
    asyncio.run(main())
```

### Built-In Mobile Device Presets

| Registry | Preset Name | Viewport | DPR | Model / OS Version |
| :--- | :--- | :---: | :---: | :--- |
| `ANDROID_DEVICES` | `"pixel_8"` *(default / `"android"`)* | `412 × 915` | `2.625` | Pixel 8 · Android 14 |
| `ANDROID_DEVICES` | `"pixel_9_pro"` | `412 × 924` | `3.0` | Pixel 9 Pro · Android 15 |
| `ANDROID_DEVICES` | `"galaxy_s24"` | `384 × 832` | `2.8125` | SM-S921B · Android 14 |
| `ANDROID_DEVICES` | `"galaxy_s24_ultra"` | `412 × 915` | `3.5` | SM-S928B · Android 14 |
| `ANDROID_DEVICES` | `"android_compact"` | `360 × 800` | `3.0` | Pixel 7a · Android 14 |
| `IOS_DEVICES` | `"iphone_16"` *(alias: `"ios"`, `"iphone"`)* | `393 × 852` | `3.0` | iPhone 16 · iOS 18.3 |
| `IOS_DEVICES` | `"iphone_16_pro_max"` | `440 × 956` | `3.0` | iPhone 16 Pro Max · iOS 18.3 |
| `IOS_DEVICES` | `"iphone_15_pro"` | `393 × 852` | `3.0` | iPhone 15 Pro · iOS 18.2 |
| `IOS_DEVICES` | `"iphone_14"` | `390 × 844` | `3.0` | iPhone 14 · iOS 17.6 |
| `IOS_DEVICES` | `"iphone_se"` | `375 × 667` | `2.0` | iPhone SE · iOS 17.6 |

All presets are also combined in `best_driver.MOBILE_DEVICES`, or you can construct a custom `best_driver.MobileDevice(...)`.

!!! tip "Android vs. iOS Stealth Parity"
    - **Android presets** achieve the highest stealth fidelity on Chromium (same Blink/V8 engine, authentic reduced `Android 10; K` UA matching the live installed Chrome build version, GREASE `userAgentMetadata`, `Sec-CH-UA-Mobile: ?1`, `maxTouchPoints == 5`, and synced Web Worker `platform = "Linux armv81"`).
    - **iOS presets** set iOS Safari UA, `navigator.platform = "iPhone"` (including Web Workers), touch events, and cleanly remove `Navigator.prototype.deviceMemory` and `window.chrome` — passing `Rebrowser`, `BotD`, `BrowserScan`, `DeviceAndBrowserInfo` (`26/26 isBot: false`), and `CreepJS` (`0% headless / 0% stealth`).

---

## Live Switching & Reversible `restore()`

Attach desktop/mobile behavior to any existing `Tab` with `apply_desktop_mode()`, revert cleanly without restarting Chromium using `handle.restore()`, or switch between `"app"` and `"browser"` modes while preserving login state:

```python
# Attach to an existing tab
handle = await best_driver.apply_desktop_mode(
    tab,
    browser=browser,
    mobile="pixel_8",
    context_menu="block",
    dialogs="toast",
)

# Revert live: removes init script (`remove_init_script`), detaches listeners,
# clears Android/iOS emulation, restores Win32 chrome & dialog defaults
await handle.restore()

# Switch from `--app=` to a regular browser window sharing the live session
handle = await handle.switch_mode(
    "browser",
    open_browser_window=True,
    close_previous=True,
)
```

---

## Mixed Desktop + Mobile Tabs in One Browser

Starting in `v0.5.8`, dynamic worker UA overrides are scoped per `parent_target_id`. You can safely run a Desktop tab and an Android/iOS tab side-by-side inside a **single `Browser`** without Web Worker `navigator.platform` or `userAgent` bleeding between tabs:

```python
async with await best_driver.start(headless=False) as browser:
    desktop_tab = await browser.get("https://bot-detector.rebrowser.net/")
    mobile_tab = await browser.new_tab("about:blank", new_window=True, width=428, height=954)
    await mobile_tab.emulate_android(model="Pixel 8")
    await mobile_tab.get("https://bot-detector.rebrowser.net/")
```

---

## Native Rust Win32 Window Chrome (Windows)

`Browser.apply_window_chrome()` and `Browser.restore_window_chrome()` use raw Win32/COM FFI (`user32`, `shell32`, `ole32`, zero external crates) and are safe no-ops returning `0` on macOS/Linux:

| Option | Effect on Windows | Notes |
| :--- | :--- | :--- |
| `frameless=True` | Strips `WS_CAPTION \| WS_THICKFRAME` | Sets `outerHeight - innerHeight == 0`; keep `False` on strict anti-bot sites |
| `icon="path/to/app.ico"` | Atomic `LoadImageW` + `WM_SETICON` (small + large) | Pre-validated before touching HWNDs; `HICON` handles auto-destroyed on restore/`stop()`/`Drop` |
| `app_id="com.org.app"` | Sets `PKEY_AppUserModel_ID` via `SHGetPropertyStoreForWindow` | Pair with `icon=` so Windows Taskbar groups your app separately from Chrome |
| `title="My App"` | `SetWindowTextW` + sticky re-apply on `Page.loadEventFired` | Does not mutate `document.title` in page Main World |

---

## Interactive CLI Demo

Try Desktop, Android, iOS, and frameless modes locally using the bundled script in `examples/desktop_app_demo.py`:

```bash
python examples/desktop_app_demo.py                           # Desktop App (Sannysoft)
python examples/desktop_app_demo.py --site rebrowser          # Desktop App (Rebrowser)
python examples/desktop_app_demo.py --mobile                  # Android Pixel 8 portrait app
python examples/desktop_app_demo.py --mobile iphone_16        # iPhone 16 portrait app
python examples/desktop_app_demo.py --frameless --site local  # Frameless local guard tester
```
