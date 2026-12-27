# Installation & Setup

`best-driver` ships as a self-contained native Rust extension (`cdylib`) with zero Node.js, zero `chromedriver`, and zero external HTTP client runtimes.

---

## System Requirements

| Requirement | Details |
| :--- | :--- |
| **Python** | `>= 3.8` (CPython `3.8`–`3.14` and PyPy supported) |
| **Browser** | Any locally installed Chromium browser: **Google Chrome**, **Chromium**, **Brave**, **Microsoft Edge**, or **Chrome for Testing** |
| **Operating System** | Windows (`x64`, `x86`, `ARM64`), Linux (`glibc` manylinux & `musl` Alpine), macOS (`x86_64` & Apple Silicon `arm64`) |

---

## Installing from PyPI

Pre-built binary wheels are published for **14 platform targets** on PyPI, so `pip install` completes in seconds without needing a Rust toolchain.

=== "Core Engine"

    ```bash
    pip install best-driver
    ```

=== "With `http_tls` Bridge"

    ```bash
    # Includes the synchronized Rust BoringSSL HTTP client (http-tls)
    pip install "best-driver[tls]"
    ```

=== "Using `uv`"

    ```bash
    uv pip install best-driver
    # or with http_tls
    uv pip install "best-driver[tls]"
    ```

### Verify Your Installation

```bash
python -c "import best_driver; print(best_driver.__file__)"
```

---

## Pre-Built Wheel Matrix

| OS | Architectures | ABI / C Library |
| :--- | :--- | :--- |
| **Windows** | `win_amd64`, `win32`, `win_arm64` | MSVC |
| **Linux (glibc)** | `manylinux_x86_64`, `manylinux_i686`, `manylinux_aarch64`, `manylinux_armv7l` | glibc |
| **Linux (musl)** | `musllinux_x86_64`, `musllinux_i686`, `musllinux_aarch64`, `musllinux_armv7l` | musl (Alpine) |
| **macOS** | `macosx_x86_64` (Intel), `macosx_arm64` (Apple Silicon) | Universal / native |

---

## Browser Auto-Discovery

When `browser_path=None` (the default), `best_driver.start()` probes standard browser installation paths before falling back to `PATH`:

=== "Windows"

    1. `%ProgramFiles%\Google\Chrome\Application\chrome.exe`
    2. `%ProgramFiles(x86)%\Google\Chrome\Application\chrome.exe`
    3. `%LocalAppData%\Google\Chrome\Application\chrome.exe`
    4. Brave (`BraveSoftware\Brave-Browser\Application\brave.exe`)
    5. Microsoft Edge (`Microsoft\Edge\Application\msedge.exe`)
    6. `PATH` lookup (`chrome`, `chromium`, `google-chrome`, `msedge`)

=== "macOS"

    1. `/Applications/Google Chrome.app/Contents/MacOS/Google Chrome`
    2. `/Applications/Brave Browser.app/Contents/MacOS/Brave Browser`
    3. `/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge`
    4. `PATH` lookup

=== "Linux"

    Searches `PATH` in order for:
    `google-chrome`, `google-chrome-stable`, `chromium`, `chromium-browser`, `chrome`, `brave-browser`, `microsoft-edge`.

### Selecting a Specific Browser Binary

Pass `browser_path` (accepts `str` or `pathlib.Path`) to pin Brave, Edge, Chromium, or a pinned **Chrome for Testing** build:

```python
from pathlib import Path
import best_driver

browser = await best_driver.start(
    browser_path=Path(r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"),
    headless=False,
)
```

!!! tip "Docker & Minimal Linux Containers"
    On headless Linux containers without a display server or sandbox namespaces:
    ```python
    browser = await best_driver.start(
        headless=True,
        extra_args=["--no-sandbox", "--disable-dev-shm-usage"],
    )
    ```
    Install standard system fonts (`fonts-liberation`, `fonts-noto-color-emoji`) so Canvas and font-enumeration fingerprints match a real Linux desktop.

---

## Building from Source (Optional)

Only required if you are contributing to the Rust core or targeting an unlisted architecture.

```bash
# Requires Rust >= 1.75 (rustup) and maturin
pip install maturin
git clone https://github.com/real-coder-xD/best-driver.git
cd best-driver

# Build and install release wheel into the active virtual environment
maturin develop --release
```

---

## IDE Autocomplete & PEP 561 Static Typing

`best-driver` ships with `py.typed`, `best_driver/__init__.pyi`, and `best_driver/best_driver.pyi` (sibling stub for the compiled Rust `.pyd`/`.so` module). Every method, `@overload` (`tls_session()`, `storage_get()`, `BrowserPool.map()`, `run_parallel()`), `Literal`, and `TypedDict` is exported with full hover docstrings.

- **VS Code (Pylance / Pyright)**: Works out of the box. Select the interpreter where `best-driver` is installed (`Ctrl+Shift+P` → `Python: Select Interpreter`). After upgrading `best-driver`, run `Python: Restart Language Server` if Pylance caches an older stub.
- **PyCharm**: Works out of the box with no binary-skeleton guesswork on the Rust extension. After upgrading, run `File → Invalidate Caches...` only if PyCharm retains stale stubs.
- **Mypy / Pyright CLI**: Automatically recognized as a PEP 561 typed package (`Typing :: Typed`).
