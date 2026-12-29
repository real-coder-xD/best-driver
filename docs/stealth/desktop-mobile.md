# Desktop & Mobile App Mode

`best-driver` lets you turn any web application into a standalone **Desktop App** (`start_app()`) or portrait **Android / iOS Mobile App** (`start_mobile_app()`), or dynamically convert an open browser tab (`apply_desktop_mode()`) and switch live back and forth between app mode and full browser mode without losing cookies or login state.

---

## 1. Standalone Desktop App Mode (`start_app()`)

`start_app()` launches Chromium with `--app=<url>` (zero tab bar, zero address bar, thin native titlebar) and applies `DesktopOptions`:

- **Reversible Isolated-World UX Guards** (`world_name="__bd_app"`, zero Main World pollution):
  - Blocks browser context menus (`context_menu="block"`) while preserving native Cut/Copy/Paste inside `<input>`, `<textarea>`, `contentEditable`, and selected text (`allow_edit_menu=True`).
  - Blocks browser dev/refresh shortcuts (`F5`, `F12`, `Ctrl+R/P/S/U`, `Ctrl+Shift+I/J/C`) when `block_shortcuts=True`.
  - Routes `alert()` / `confirm()` / `prompt()` into clean Closed Shadow toasts (`dialogs="toast"`), or `"accept"`, `"dismiss"`, `"native"`.
  - **Consistent New Windows (`new_window_mode="inherit" | "block" | "native"`, default `"inherit"`)**: pressing `Ctrl+N` or opening a popup (`window.open` / `target="_blank"`) automatically matches Window 1's exact mode (`app → app` opens a chromeless `--app=`-style window sharing the live session, mobile emulation, guards, and Win32 chrome; `browser → browser` keeps a regular browser window inheriting active options). Use `new_window_mode="block"` for single-window kiosk apps, or call `await handle.new_window(url)` programmatically.
- **Native Rust Win32 Window Chrome** (Windows; safe no-op on macOS/Linux):
  - Custom taskbar icon (`icon="assets/app.ico"`, validated atomically via `LoadImageW`, sets both small + large `WM_SETICON`, frees owned `HICON`s on `restore()`/`stop()`/`Drop`).
  - Custom taskbar identity (`app_id="com.yourorg.myapp"` via `PKEY_AppUserModel_ID`) so Windows Explorer groups your app separately from Chrome.
  - Sticky window title (`title="My Desktop App"`) and optional borderless `frameless=True`.

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start_app(
        "https://example.com",
        title="My Desktop App",
        app_id="com.example.myapp",    # separates Windows taskbar grouping from Chrome
        # icon="assets/my_app.ico",    # optional user-provided Windows .ico file
        size=(1100, 720),
        position=(120, 80),
        context_menu="block",          # "block" | "native"
        allow_edit_menu=True,          # keeps right-click copy/paste inside inputs
        block_shortcuts=True,          # blocks F5, F12, Ctrl+R/P/S/U, Ctrl+Shift+I/J/C
        dialogs="toast",               # "toast" | "native" | "dismiss" | "accept"
        notifications="keep",          # "keep" | "grant"
        adblock=True,
    ) as app:
        await app.notify("App Ready", "Standalone desktop mode active", level="success")

        # Full best-driver Tab API works identically inside app mode!
        await app.tab.click("a")
        await app.browser.wait_until_closed()


if __name__ == "__main__":
    asyncio.run(main())
```

!!! warning "`frameless=True` Anti-Bot Note"
    Stripping `WS_CAPTION | WS_THICKFRAME` with `frameless=True` makes `window.outerHeight - window.innerHeight == 0`. Keep `frameless=False` (default `--app=` chrome with realistic `39px` window delta) when visiting strict anti-bot sites; reserve `frameless=True` for internal tools or custom Electron-like dashboards.

---

## 2. Live Mode Switching (`apply_desktop_mode` & `switch_mode`)

Every desktop/mobile handle is 100% **reversible** and supports switching live between standalone app mode and a regular multi-tab browser window while preserving the exact same session, cookies, and login state:

```python
# Option A: attach desktop-app UX to an already-open Browser/Tab, then restore
async with await best_driver.start(headless=False) as browser:
    tab = await browser.get("https://example.com")
    handle = await best_driver.apply_desktop_mode(
        tab,
        browser=browser,
        title="Focused Workspace",
        context_menu="block",
        dialogs="toast",
    )
    await handle.notify("Locked", "Browser shortcuts disabled")
    # Later: completely remove init script, listeners, and restore Win32 chrome
    await handle.restore()

# Option B: start as a standalone app, then switch live to a normal browser window
async with await best_driver.start_app("https://example.com", title="My App") as app:
    # Opens a regular tabbed browser window sharing the live profile/cookies
    browser_handle = await app.switch_mode(
        "browser",
        open_browser_window=True,
        close_previous=True,
    )
    # Switch back to app mode anytime
    app = await browser_handle.switch_mode("app")
```

---

## 3. Standalone Mobile App Mode (`start_mobile_app()` — Android & iOS)

`start_mobile_app()` boots Chromium in a portrait `--app=` window using a blank `data:text/html` boot URL so **desktop UA and desktop Client Hints never leak on the first network request**, arms mobile device metrics, touch emulation, GREASE Client Hints, and Web Worker `platform` overrides, and only then navigates to your target URL.

### Built-In Device Presets (`ANDROID_DEVICES`, `IOS_DEVICES`, `MOBILE_DEVICES`)

| Preset Key | OS | Viewport (`W × H`) | DPR (`scale`) | Model / OS Version |
| :--- | :---: | :---: | :---: | :--- |
| `"pixel_8"` *(default)* | Android | `412 × 915` | `2.625` | `Pixel 8` (Android `14`) |
| `"pixel_9_pro"` | Android | `412 × 924` | `3.0` | `Pixel 9 Pro` (Android `15`) |
| `"galaxy_s24"` | Android | `384 × 832` | `2.8125` | `SM-S921B` (Android `14`) |
| `"galaxy_s24_ultra"` | Android | `412 × 915` | `3.5` | `SM-S928B` (Android `14`) |
| `"android_compact"` | Android | `360 × 800` | `3.0` | `Pixel 7a` (Android `14`) |
| `"iphone_16"` | iOS | `393 × 852` | `3.0` | `iPhone 16` (iOS `18.3`) |
| `"iphone_16_pro_max"` | iOS | `440 × 956` | `3.0` | `iPhone 16 Pro Max` (iOS `18.3`) |
| `"iphone_15_pro"` | iOS | `393 × 852` | `3.0` | `iPhone 15 Pro` (iOS `18.2`) |
| `"iphone_14"` | iOS | `390 × 844` | `3.0` | `iPhone 14` (iOS `17.6`) |
| `"iphone_se"` | iOS | `375 × 667` | `2.0` | `iPhone SE` (iOS `17.6`) |

Shorthand aliases `"android"` (resolves to `"pixel_8"`) and `"ios"` (resolves to `"iphone_16"`) are also accepted, or you can construct a custom `best_driver.MobileDevice(...)`.

### Running Android & iOS Mobile Apps

```python
import asyncio
import best_driver


async def main() -> None:
    # Android Pixel 8 portrait app (highest stealth parity on Chromium)
    async with await best_driver.start_mobile_app(
        "https://bot-detector.rebrowser.net/",
        device="pixel_8",
        title="Android Pixel 8",
        adblock=True,
    ) as mobile:
        # Click by web selector (works identically!) OR real touch coordinates
        await mobile.tab.click("#start-btn")
        await mobile.tab.human_type("@name=email", "mobile@example.com")
        await mobile.tab.tap(200, 320)
        await mobile.tab.touch_swipe(200, 620, 200, 200)

    # iPhone 16 iOS Safari portrait app
    async with await best_driver.start_mobile_app(
        "https://bot-detector.rebrowser.net/",
        device="iphone_16",
        title="iPhone 16",
    ) as ios_app:
        print("Platform:", await ios_app.tab.evaluate("navigator.platform"))  # "iPhone"
        await ios_app.tab.tap(196, 400)


if __name__ == "__main__":
    asyncio.run(main())
```

### Click & Element Interaction in Mobile Mode

Every normal web locator and action works **identically** in Desktop, Android, and iOS modes (`mobile.tab.click("#btn")`, `mobile.tab.locator(...)`, `mobile.tab.get_by_role(...)`, `mobile.tab.human_type(...)`, `mobile.tab.ele(...)`). Because `emit_touch_for_mouse=True` is enabled automatically in mobile presets, Chromium translates pointer clicks cleanly into mobile touch events, while `mobile.tab.tap(x, y)` and `mobile.tab.touch_swipe(x1, y1, x2, y2)` dispatch raw multi-touch `Input.dispatchTouchEvent` gestures directly.

### Low-Level `Tab` Mobile Emulation Methods

If you want mobile emulation inside a regular `Browser` tab without `--app=` mode:

```python
tab = await browser.main_tab()

# Emulate Android Chrome directly on any tab
await tab.emulate_android(width=412, height=915, scale=2.625, model="Pixel 8", android_version="14")

# Or emulate iOS Safari directly on any tab
await tab.emulate_ios(width=393, height=852, scale=3.0, ios_version="18.3")

# Reversibly clear mobile emulation back to desktop
await tab.clear_mobile_emulation()
```

### Android vs. iOS Stealth Parity Notes

- **Android (`pixel_8`, `galaxy_s24`, ...)** — **Highest anti-bot stealth parity** on Chromium: genuine Blink/V8 engine match, reduced UA (`Linux; Android 10; K`), live-matched Chrome version & GREASE Client Hints (`Sec-CH-UA-Mobile: ?1`, `Sec-CH-UA-Model`, `Sec-CH-UA-Platform: "Android"`), `navigator.maxTouchPoints == 5`, and Web Worker `WorkerNavigator.platform = "Linux armv81"` sync (`workerConsistency` green).
- **iOS (`iphone_16`, `iphone_16_pro_max`, ...)** — Sets iOS Safari UA, `navigator.platform = "iPhone"` (including inside Web Workers), touch events, and cleanly deletes `Navigator.prototype.deviceMemory` and `window.chrome` so modern detectors (`Rebrowser`, `BotD`, `BrowserScan`, `deviceandbrowserinfo`, `CreepJS`, `are_you_a_bot_interactions`) pass cleanly. Note that Chromium's Blink engine still differs from native Apple WebKit at deep CSS/hardware levels, so prefer Android presets when targeting the strictest mobile anti-bot checks.
