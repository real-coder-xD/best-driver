# Hướng dẫn sử dụng Native Rust Adblock & Đa luồng (`BrowserPool` / `run_parallel`)

Tài liệu hướng dẫn thực chiến cho 2 tính năng lõi trên `best-driver`:
1. **Chặn quảng cáo thuần Rust (`AdblockEngine`)** — chạy ngoài GIL trong Tokio CDP, không MITM (giữ nguyên 100% TLS/JA4), không cần `--load-extension`.
2. **Chạy song song hiệu năng cao (`BrowserPool` & `run_parallel`)** — quản lý đa luồng bằng `BrowserContext` nhẹ RAM hoặc nhiều `Browser` độc lập, tự chia sẻ engine adblock, xoay proxy, retry/timeout, và tự phục hồi khi Chrome crash.

---

## Mục lục

- [1. Chặn quảng cáo Native Rust (`AdblockEngine`)](#1-chặn-quảng-cáo-native-rust-adblockengine)
  - [1.1 Bật nhanh 1 dòng (`adblock=True`)](#11-bật-nhanh-1-dòng-adblocktrue)
  - [1.2 Nạp bộ lọc lớn (EasyList / EasyPrivacy / uBlock) & Snapshot `.dat`](#12-nạp-bộ-lọc-lớn-easylist--easyprivacy--ublock--snapshot-dat)
  - [1.3 Cấu hình chi tiết (`dict` config, `allow_domains`, `intercept_xhr`)](#13-cấu-hình-chi-tiết-dict-config-allow_domains-intercept_xhr)
  - [1.4 Bật/tắt động theo từng `BrowserContext` hoặc từng `Tab`](#14-bậttắt-động-theo-từng-browsercontext-hoặc-từng-tab)
  - [1.5 Lưu ý khi chặn quảng cáo trên YouTube / Facebook / kết hợp `tab.route()`](#15-lưu-ý-khi-chặn-quảng-cáo-trên-youtube--facebook--kết-hợp-tabroute)
- [2. Chạy song song với `BrowserPool` & `run_parallel`](#2-chạy-song-song-với-browserpool--run_parallel)
  - [2.1 Chọn chế độ: `mode="context"` vs `mode="browser"`](#21-chọn-chế-độ-modecontext-vs-modebrowser)
  - [2.2 Chạy nhanh 1 dòng với `run_parallel()`](#22-chạy-nhanh-1-dòng-với-run_parallel)
  - [2.3 Dùng `BrowserPool` tái sử dụng (nhiều Chrome + xoay Proxy + Adblock dùng chung)](#23-dùng-browserpool-tái-sử-dụng-nhiều-chrome--xoay-proxy--adblock-dùng-chung)
  - [2.4 Chạy nhiều profile cố định (`mode="browser"` + `user_data_dirs`)](#24-chạy-nhiều-profile-cố-định-modebrowser--user_data_dirs)
  - [2.5 Xử lý lô lớn dạng streaming (`iter_completed`) & dừng sớm an toàn](#25-xử-lý-lô-lớn-dạng-streaming-iter_completed--dừng-sớm-an-toàn)
  - [2.6 Retry, Timeout, `return_exceptions` và Tự phục hồi khi Crash](#26-retry-timeout-return_exceptions-và-tự-phục-hồi-khi-crash)
- [3. Dùng với `threading` / `multiprocessing` thực sự](#3-dùng-với-threading--multiprocessing-thực-sự)
- [4. Bảng tham số nhanh](#4-bảng-tham-số-nhanh)

---

## 1. Chặn quảng cáo Native Rust (`AdblockEngine`)

### 1.1 Bật nhanh 1 dòng (`adblock=True`)

Chỉ cần truyền `adblock=True` vào `best_driver.start(...)` hoặc `best_driver.connect(...)`:

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start(headless=False, adblock=True) as browser:
        tab = await browser.get("https://www.speedtest.net/", wait_until="domcontentloaded")
        await tab.sleep(2.0)

        print("Thống kê Tab:", tab.adblock_stats())
        # {'checked': ..., 'blocked': ..., 'redirected': ..., 'rewritten': ..., 'cosmetic_injected': ...}
        print("Thống kê Browser:", browser.adblock_stats())


if __name__ == "__main__":
    asyncio.run(main())
```

Mặc định (`adblock=True`) đã tích hợp sẵn:
- Chặn mạng các mạng quảng cáo & tracker phổ biến (DoubleClick, Google Ads, Taboola, Outbrain, PopAds, PopCash, ExoClick, TrafficJunky, MGID, PropellerAds, v.v.).
- **Surrogate Redirects (`$redirect`)**: trả về stub `200 OK` cho `adsbygoogle.js`, `analytics.js`, `ga.js`, `gtm.js`, `gpt.js`, `1x1.gif`, `noopjs`,... để không làm gãy site có kiểm tra anti-adblock.
- **Cosmetic Hiding (`##`, `#@#`, `:style()`)**: ẩn banner qua `document.adoptedStyleSheets` (vượt strict CSP `style-src 'none'`, không sửa DOM `<body>`, không bật `Runtime.enable`).
- **uBlock Scriptlets (`##+js(...)`)**: hỗ trợ sẵn `set-constant`, `json-prune`, `json-prune-objects`, `no-window-open-if`, `no-setTimeout-if`, `abort-on-property-read/write`,... bao gồm rule cho YouTube & Facebook Sponsored.

---

### 1.2 Nạp bộ lọc lớn (EasyList / EasyPrivacy / uBlock) & Snapshot `.dat`

Nếu muốn chặn cực mạnh với bộ lọc đầy đủ (~100k–150k rules), hãy compile 1 lần ra file nhị phân `.dat`. Các lần chạy sau chỉ mất **~4–5 ms** để nạp lại, và tốc độ so khớp chỉ **~3.7 µs/request**:

```python
import asyncio
from pathlib import Path
import best_driver

SNAPSHOT = Path("filters.dat")


def load_engine() -> best_driver.AdblockEngine:
    if SNAPSHOT.exists():
        # Nạp lại siêu nhanh (~4-5 ms)
        return best_driver.AdblockEngine.from_snapshot(SNAPSHOT)

    # Compile 1 lần từ các file filter chuẩn ABP / uBlock
    engine = best_driver.AdblockEngine(
        lists=[
            "easylist.txt",
            "easyprivacy.txt",
            "ublock-filters.txt",
            "abpvn.txt",  # bộ lọc Việt Nam (nếu cần)
        ],
        rules=[
            "||custom-ads.example^",
            "example.com##.promo-banner",
        ],
        include_defaults=True,
    )
    engine.save_snapshot(SNAPSHOT)  # Ghi nguyên tử (an toàn đa tiến trình)
    return engine


async def main() -> None:
    engine = load_engine()
    async with await best_driver.start(headless=True, adblock=engine) as browser:
        tab = await browser.get("https://example.com", wait_until="load")
        print(browser.adblock_stats())


if __name__ == "__main__":
    asyncio.run(main())
```

---

### 1.3 Cấu hình chi tiết (`dict` config, `allow_domains`, `intercept_xhr`)

```python
async with await best_driver.start(
    headless=True,
    adblock={
        "enabled": True,
        "rules": [
            "||ads.example.com^",
            "||example.com^$removeparam=utm_source",
            "example.com##.sponsored-box",
        ],
        "lists": ["easylist.txt"],       # tùy chọn: file text hoặc .dat
        "include_defaults": True,
        "cosmetic": True,                # bật ẩn CSS + scriptlet
        "surrogates": True,              # trả stub 200 OK thay vì hard-block khi gặp $redirect
        "intercept_xhr": False,          # mặc định False để không làm khựng API streaming (YouTube Shorts)
        "allow_domains": [               # bỏ qua adblock cho các domain (và subdomain) này
            "checkout.myshop.com",
            "payment.example.com",
        ],
    },
) as browser:
    tab = await browser.get("https://example.com")
```

> **Khi nào bật `intercept_xhr=True`?**
> Mặc định `intercept_xhr=False` sẽ chặn các loại tài nguyên `Document`, `Script`, `Image`, `Stylesheet`, `Media`, `Font`, `Ping`, `Other` và bỏ qua `XHR`/`Fetch` để tránh `DevToolsURLLoaderInterceptor` của Chromium làm khựng các request streaming POST (như YouTube Shorts). Chỉ bật `intercept_xhr=True` khi bạn thực sự cần áp dụng rule `$xhr` hoặc `$removeparam` cho các lệnh `fetch()` / `XMLHttpRequest` chạy bên trong trang.

---

### 1.4 Bật/tắt động theo từng `BrowserContext` hoặc từng `Tab`

```python
async with await best_driver.start(headless=True, adblock=True) as browser:
    # Context A thừa hưởng adblock từ Browser; Context B tắt hẳn adblock
    async with (
        await browser.new_context() as ctx_clean,
        await browser.new_context(adblock=False) as ctx_raw,
    ):
        tab_a = await ctx_clean.get("https://example.com")
        tab_b = await ctx_raw.get("https://example.com")

    # Bật/tắt trực tiếp trên 1 tab đang mở
    tab = await browser.main_tab()
    await tab.set_adblock(False)
    await tab.reload()
    await tab.set_adblock(True, rules=["||tracker.example^"], intercept_xhr=False)
```

---

### 1.5 Lưu ý khi chặn quảng cáo trên YouTube / Facebook / kết hợp `tab.route()`

- **YouTube / Facebook**: `adblock=True` mặc định đã xử lý sẵn `ytInitialPlayerResponse` (pruning `adPlacements` / `playerAds` + bảo vệ `Shorts`) và lọc bài Sponsored GraphQL/DOM trên Facebook mà không làm hỏng player.
- **Kết hợp `tab.route()`**: khi bạn gắn `await tab.route(...)` trong Python, Rust vẫn tự động chạy **cosmetic hiding** ở nền và phối hợp kiểm tra mạng trước khi giao request cho handler `route`. Khi gọi `await tab.unroute()`, vòng lặp Rust `Fetch` tự động được khôi phục nguyên trạng.
- **Kết hợp Proxy có user/pass (`http://user:pass@host:port`)**: vòng lặp Tokio xử lý đồng thời cả `Fetch.authRequired` (proxy auth) lẫn lọc quảng cáo trên cùng một đường ống, không xung đột.

---

## 2. Chạy song song với `BrowserPool` & `run_parallel`

### 2.1 Chọn chế độ: `mode="context"` vs `mode="browser"`

| Chế độ | Kiến trúc | RAM tiêu thụ | Khi nào nên chọn |
| :--- | :--- | :--- | :--- |
| **`mode="context"`** *(mặc định)* | `1..K` Chrome (`browsers=1` mặc định), mỗi job chạy trong 1 `BrowserContext` cô lập (cookie, `localStorage`, proxy riêng) rồi tự `close()`. | **Rất nhẹ** (nhẹ hơn 5–10× so với mở nhiều Chrome). | Crawl/scrape hàng trăm–nghìn URL, check link, xoay proxy theo từng job, không cần lưu profile dài hạn ra ổ cứng. |
| **`mode="browser"`** | `N` tiến trình Chrome độc lập (`concurrency=N`), mỗi worker sở hữu 1 Chrome + `user_data_dir` riêng. | Cao hơn (~150–300 MB / Chrome). | Chạy nhiều tài khoản với `user_data_dir` lưu cookie dài hạn, cần cách ly tiến trình OS tuyệt đối. |

---

### 2.2 Chạy nhanh 1 dòng với `run_parallel()`

Phù hợp cho tác vụ chạy 1 lần, tự mở pool, tự giữ đúng thứ tự kết quả theo danh sách đầu vào, và tự đóng toàn bộ Chrome khi xong:

```python
import asyncio
import best_driver


async def scrape_title(tab: best_driver.Tab, url: str) -> dict:
    await tab.get(url, wait_until="domcontentloaded")
    return {
        "url": url,
        "title": await tab.title(),
    }


async def main() -> None:
    urls = [f"https://example.com/?page={i}" for i in range(1, 21)]

    results = await best_driver.run_parallel(
        urls,
        scrape_title,
        concurrency=5,         # tối đa 5 worker chạy cùng lúc
        mode="context",        # nhẹ RAM, mỗi URL 1 context sạch
        headless=True,
        adblock=True,          # chia sẻ 1 engine adblock Rust cho toàn pool
        retries=1,             # lỗi mạng thì thử lại 1 lần
        timeout=20.0,          # mỗi job tối đa 20 giây
    )
    for row in results:
        print(row)


if __name__ == "__main__":
    asyncio.run(main())
```

---

### 2.3 Dùng `BrowserPool` tái sử dụng (nhiều Chrome + xoay Proxy + Adblock dùng chung)

Khi cần chạy nhiều batch liên tiếp trên cùng một pool trình duyệt (không tốn thời gian khởi động lại Chrome):

```python
import asyncio
import best_driver


async def fetch_page(tab: best_driver.Tab, url: str) -> str:
    await tab.get(url, wait_until="domcontentloaded")
    return await tab.title()


async def main() -> None:
    urls = [f"https://example.com/?p={i}" for i in range(30)]

    async with best_driver.BrowserPool(
        concurrency=6,
        mode="context",
        browsers=2,                                   # dàn 6 context qua 2 tiến trình Chrome
        headless=True,
        adblock={"lists": ["filters.dat"]},           # nạp/compile 1 lần, dùng chung cả 2 Chrome
        proxies=[                                     # tự xoay proxy cho từng job
            "http://user1:pass1@proxy1:8080",
            "http://user2:pass2@proxy2:8080",
        ],
        context_kwargs={"viewport": {"width": 1280, "height": 720}},
        retries=1,
        retry_delay=0.5,
        timeout=25.0,
    ) as pool:
        # Chạy cả batch theo đúng thứ tự input
        titles = await pool.map(urls, fetch_page, return_exceptions=True)

        # Hoặc chạy lẻ 1 job bất kỳ trên pool đang mở
        single = await pool.run(lambda tab: tab.evaluate("navigator.userAgent"))

        print("Pool stats:", pool.stats())
        print("Adblock stats:", pool.adblock_stats())


if __name__ == "__main__":
    asyncio.run(main())
```

---

### 2.4 Chạy nhiều profile cố định (`mode="browser"` + `user_data_dirs`)

Mỗi worker gắn cố định với một thư mục `user_data_dir` và một proxy riêng. Sau mỗi job, pool tự đóng worker tab + dọn mọi popup `target="_blank"` phát sinh nhưng vẫn giữ anchor tab và cookie/storage trong profile disk:

```python
import asyncio
import best_driver


async def check_account(tab: best_driver.Tab, task: str) -> str:
    await tab.get(task, wait_until="load")
    return await tab.title()


async def main() -> None:
    async with best_driver.BrowserPool(
        concurrency=3,
        mode="browser",
        headless=False,
        user_data_dirs=[
            "./profiles/acc_01",
            "./profiles/acc_02",
            "./profiles/acc_03",
        ],
        proxies=[
            "http://u1:p1@proxy1:8080",
            "http://u2:p2@proxy2:8080",
            "http://u3:p3@proxy3:8080",
        ],
        adblock=True,
    ) as pool:
        results = await pool.map(
            ["https://example.com/a", "https://example.com/b", "https://example.com/c"],
            check_account,
        )
        print(results)


if __name__ == "__main__":
    asyncio.run(main())
```

> Lưu ý: trong `mode="browser"`, mỗi thư mục trong `user_data_dirs` phải khác nhau (tránh 2 Chrome khóa chung 1 profile), và số lượng thư mục phải `>= concurrency`. Tham số `context_kwargs` chỉ áp dụng cho `mode="context"`.

---

### 2.5 Xử lý lô lớn dạng streaming (`iter_completed`) & dừng sớm an toàn

Với danh sách hàng nghìn URL (hoặc generator), dùng `pool.iter_completed(...)` để nhận `(index, item, result)` ngay khi từng job xong mà không phải chờ job chậm nhất, tốn bộ nhớ chỉ `O(concurrency)`:

```python
async with best_driver.BrowserPool(concurrency=5, adblock=True) as pool:
    # Dùng `async with` khi có khả năng `break` sớm để huỷ ngay worker còn lại
    async with pool.iter_completed(huge_url_generator(), fetch_page, return_exceptions=True) as stream:
        async for idx, url, result in stream:
            if isinstance(result, Exception):
                print(f"[{idx}] Lỗi {url}: {result}")
                continue
            print(f"[{idx}] Xong {url} -> {result}")
            if "từ-khóa-cần-tìm" in result:
                break  # Huỷ ngay các tab/context đang chạy dở, zero leak
```

---

### 2.6 Retry, Timeout, `return_exceptions` và Tự phục hồi khi Crash

- **`retries=N, retry_delay=0.5`**: tự động chạy lại job tối đa `N` lần nếu gặp lỗi mạng, timeout, hoặc trang crash.
- **`timeout=20.0`**: giới hạn thời gian tối đa cho mỗi lần thử của job (`asyncio.TimeoutError`).
- **`return_exceptions=False` (mặc định)**: fail-fast — job đầu tiên lỗi hẳn (sau khi hết retry) sẽ huỷ sạch các worker đang chạy cùng batch và raise exception đó.
- **`return_exceptions=True`**: không dừng các job khác; trả object `Exception` ngay tại đúng vị trí của job lỗi trong danh sách kết quả.
- **`restart_on_crash=True` (mặc định)**: nếu tiến trình Chrome bị crash/ngắt kết nối giữa chừng, pool tự động khởi động lại đúng slot Chrome đó (giữ nguyên `user_data_dir`, `proxy`, `adblock`) và cộng dồn lại `adblock_stats()` không bị mất số liệu.

---

## 3. Dùng với `threading` / `multiprocessing` thực sự

Ngoài `BrowserPool` (khuyến nghị cho đa số tác vụ), nhân Rust của `best-driver` đã đảm bảo an toàn khi bạn vẫn muốn tự dùng `ThreadPoolExecutor` hoặc `multiprocessing`:

- **Chia sẻ `AdblockEngine` giữa nhiều Python thread**: `AdblockEngine` là `Send + Sync` thuần Rust — tạo 1 lần ở thread chính rồi truyền vào `start(adblock=engine)` ở mọi thread khác mà không cần `Lock`.
- **Chia sẻ file `.dat` giữa nhiều OS process (`multiprocessing`)**: `save_snapshot()` dùng ghi tạm + `rename` nguyên tử có retry, không bị corrupt file trên Windows/Linux.
- **Khởi chạy song song nhiều Chrome từ nhiều process**: dùng `--remote-debugging-port=0` cấp port nguyên tử từ OS nên không bị đụng port hay đụng thư mục profile tạm.
- **Quy tắc quan trọng**:
  - Mỗi `Browser` / `Tab` phải được `await` trên **đúng `asyncio` event loop** đã tạo ra nó (mỗi thread tự gọi `asyncio.run(...)` + `start()` riêng; không truyền `Tab` sang thread khác).
  - Nếu trong worker của `BrowserPool` có đoạn xử lý CPU/I/O sync nặng (OpenCV, OCR, ghi DB sync), chỉ cần đẩy đoạn đó qua `await asyncio.to_thread(ham_nang, ...)` là không bao giờ chặn event loop.

---

## 4. Bảng tham số nhanh

### `BrowserPool(...)` / `run_parallel(items, fn, ...)`

| Tham số | Mặc định | Ý nghĩa |
| :--- | :--- | :--- |
| `concurrency` | `4` | Số worker chạy song song tối đa. |
| `mode` | `"context"` | `"context"` (nhẹ RAM, cách ly cookie/proxy) hoặc `"browser"` (tách riêng từng Chrome). |
| `browsers` | `None` | Số Chrome dùng trong `mode="context"` (mặc định `1`, hoặc bằng số `user_data_dirs`). |
| `headless` | `True` | Chạy ẩn (`--headless=new`) hay mở cửa sổ (`False`). |
| `stealth` | `"standard"` | `"standard"`, `"minimal"`, `"aggressive"`, hoặc `"off"`. |
| `adblock` | `None` | `True`, `AdblockEngine`, `dict` config, đường dẫn `.txt`/`.dat`, rule `str`, hoặc `list[str]`. |
| `proxy` / `proxies` | `None` | 1 proxy dùng chung hoặc danh sách proxy xoay vòng theo job (`context`) / theo slot (`browser`). |
| `user_data_dirs` | `None` | Danh sách thư mục profile cố định (phải khác nhau và `>=` số Chrome). |
| `context_kwargs` | `None` | Tuỳ chọn truyền vào `browser.new_context(...)` (chỉ dùng ở `mode="context"`). |
| `retries` / `retry_delay` | `0` / `0.5` | Số lần thử lại khi lỗi và thời gian chờ giữa các lần thử (giây). |
| `timeout` | `None` | Giới hạn thời gian mỗi lần chạy job (giây). |
| `restart_on_crash` | `True` | Tự khởi động lại Chrome nếu tiến trình bị crash giữa chừng. |
| `return_exceptions` | `False` | *(Chỉ có ở `map`, `iter_completed`, `run_parallel`)* Trả exception trong kết quả thay vì huỷ cả batch. |
