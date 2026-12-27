# Synchronized `http_tls` Session Handoff

Full browser rendering is essential for JavaScript challenges, OAuth/SSO logins, and anti-bot token generation — but paying Chromium's CPU and RAM cost on every subsequent JSON/HTML request is wasteful.

`best-driver` ships a native **1-line bridge** to **`http_tls`** (a Rust BoringSSL `wreq` HTTP client): solve the page once in real Chromium, then call `await tab.tls_session()` to fire **200–350 req/s** sharing the exact same network identity and cookie jar.

```bash
pip install "best-driver[tls]"
```

---

## 1. What Gets Synchronized Automatically (6 Layers)

| Layer | How `best-driver` Syncs It to `http_tls` |
| :--- | :--- |
| **1. Outbound IP / Proxy** | Inherits `browser.proxy` verbatim. When no proxy is set, inspects CDP `remoteIPAddress` and auto-binds `local_address="::"` (IPv6) or `"0.0.0.0"` (IPv4) so dual-stack servers see the exact same egress IP. |
| **2. Transport Protocol (`HTTP/2`)** | Launches Chromium with `--disable-quic` by default so both Chromium and `http_tls` negotiate `HTTP/2` over TCP. |
| **3. TLS Ciphers & Extensions** | Auto-maps the live Chromium major version & host OS (`chrome_157`, `chrome_149_macos`, `edge_148`) and disables `TLSTrustAnchorIDs` (`0xca34`) by default so all 15 ciphers (`8daaf6152771`) and 16 standard TLS extensions align. |
| **4. Akamai HTTP/2 & Header Order** | Enforces Chromium's exact 13-header HTTP/2 wire sequence (`sec-ch-ua` ... `accept-encoding`, `accept-language`, `priority`). |
| **5. `User-Agent` & Client Hints** | Copies live `User-Agent`, `Sec-CH-UA`, `Sec-CH-UA-Mobile`, `Sec-CH-UA-Platform`, and `Accept-Language` verbatim. |
| **6. Cookies (Including `HttpOnly`)** | Injects all CDP cookies directly into `http_tls`'s domain-scoped Rust cookie jar (zero cross-domain leakage), and pushes newly issued cookies back into Chromium via `await tab.sync_from_tls(tls)`. |

---

## 2. 1-Line Async & Sync Handoff + Bi-Directional Cookie Sync

```python
import asyncio
import best_driver


async def main() -> None:
    async with await best_driver.start(
        headless=True,
        # proxy="http://user:pass@proxy.example.com:8080",
        adblock=True,
    ) as browser:
        # 1) Complete JS challenge / login once in real Chromium
        tab = await browser.get("https://httpbin.org/cookies", wait_until="load")

        # 2) Hand off live session to Rust BoringSSL http_tls (async_mode=True by default)
        async with await tab.tls_session(async_mode=True) as tls:
            resps = await asyncio.gather(
                *[tls.get(f"https://httpbin.org/anything?page={i}") for i in range(1, 21)]
            )
            print("Fetched:", len(resps), "Protocol:", resps[0].http_version)

            # Trigger a Set-Cookie inside http_tls...
            await tls.get("https://httpbin.org/cookies/set?refreshed=ok_2026")

            # 3) Push refreshed / host-only cookies back into the live Chromium tab
            synced = await tab.sync_from_tls(tls)
            print("Cookies synced back to Chromium:", synced)


if __name__ == "__main__":
    asyncio.run(main())
```

Need a synchronous `http_tls.Session` instead? Pass `async_mode=False`:

```python
with await tab.tls_session(async_mode=False) as tls_sync:
    r = tls_sync.get("https://www.cloudflare.com/cdn-cgi/trace")
    print(r.status_code, r.text)
```

Any extra `**kwargs` passed to `tab.tls_session(**kwargs)` (such as `timeout`, `http3`, `ech`, `doh`, etc. in `http-tls>=1.3.0`) are forwarded directly to `http_tls.AsyncSession` / `http_tls.Session`.

---

## 3. Save Session to Disk & Reuse Later with Zero Browser RAM

Export the full browser state once, close Chromium completely, and run `http_tls` hours later with zero browser processes running:

```python
import asyncio
import best_driver
import http_tls


async def capture_login_state() -> str:
    async with await best_driver.start(headless=True) as browser:
        tab = await browser.get("https://httpbin.org/cookies/set?token=abc123", wait_until="load")
        state = await tab.storage_state("session_state.json")
        return state["impersonate"] or "chrome_149"


preset = asyncio.run(capture_login_state())

# Later: pure Rust HTTP client, zero Chromium RAM
with http_tls.Session(storage_state="session_state.json", impersonate=preset) as s:
    print(s.get("https://httpbin.org/cookies").json())
```

---

## 4. Inspecting the Live Fingerprint (`tab.fingerprint()`)

```python
fp = await tab.fingerprint()
print(fp["impersonate"])          # e.g. "chrome_149"
print(fp["user_agent"])
print(fp["sec_ch_ua"])
print(fp["header_order"])         # exact 13-header Chromium wire order
print(fp["proxy"], fp["remote_ip"], fp["local_address"])
```

---

## 5. Tip for 100% Byte-for-Byte `JA4` Parity

!!! tip "Pinning Chrome for Testing for Exact `JA4` Suffix Match"
    Modern Chrome `156+` hardcodes post-quantum `mldsa44/65/87` signature algorithms in `JA4_R`. If an ultra-strict WAF pins the exact 12-character `JA4` suffix within a single session between browser and HTTP client, pass `browser_path=` pointing to a pinned **Chrome for Testing `131–149`** binary so `JA4` matches `http_tls` (`t13d1516h2_8daaf6152771_d8a2da3f94cd`) byte-for-byte.
