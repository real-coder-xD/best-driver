# Interception, Streams, HAR & Tracing

`best-driver` gives you full programmatic control over browser networking: request/response interception (`tab.route()`), real in-browser `tab.fetch()`, live async request/response streams, single-response sniffing, automated downloads, HAR 1.2 recording, and standalone interactive HTML Trace Viewer exports.

---

## 1. Request & Response Interception (`tab.route()` & `Route`)

Use `await tab.route(url_pattern, handler, stage="request" | "response")` to mock APIs, rewrite JSON payloads, inject headers, or abort requests via CDP `Fetch`.

### Request-Stage Mocking, Rewriting & Aborting (`stage="request"`)

```python
async def handle_api(route: best_driver.Route) -> None:
    if route.method == "POST" and "track" in route.url:
        await route.abort("BlockedByClient")
        return

    if "/api/config" in route.url:
        await route.fulfill(
            status=200,
            json={"featureFlag": True, "tier": "pro"},
            headers={"x-mocked": "1"},
        )
        return

    # Modify outgoing headers and forward upstream
    new_headers = {**route.headers, "X-Custom-Token": "secret"}
    await route.continue_(headers=new_headers)


await tab.route("*/api/*", handle_api, stage="request")
await tab.get("https://example.com/app")

# Remove one pattern or all routes
await tab.unroute("*/api/*")
await tab.unroute()  # removes all active routes on this tab
```

### Response-Stage Body Inspection & Patching (`stage="response"`)

```python
async def patch_response(route: best_driver.Route) -> None:
    # Read real server JSON before the browser parses it
    data = await route.response_json()
    data["bannerEnabled"] = False
    await route.fulfill(
        status=route.response_status or 200,
        json=data,
        headers=route.response_headers,
    )

await tab.route("*/api/bootstrap*", patch_response, stage="response")
```

### `Route` Methods Summary

| Method | Stage | Purpose |
| :--- | :---: | :--- |
| `await route.fulfill(status=200, body="", headers=None, content_type=None, json=None)` | Request / Response | Return a synthetic or patched HTTP response to Chromium |
| `await route.continue_(url=None, method=None, headers=None, post_data=None)` | Request / Response | Let the request/response proceed with optional overrides |
| `await route.continue_response(status=None, headers=None)` | Response | Continue server response with optional status/header edits |
| `await route.abort(error_reason="Failed")` | Request | Abort with Chromium network error (`"Failed"`, `"Aborted"`, `"TimedOut"`, `"AccessDenied"`, `"BlockedByClient"`) |
| `await route.fetch(url=None, method=None, headers=None, body=None)` | Request | Perform real upstream fetch via `http_tls` (if installed) or `tab.fetch()` |
| `await route.response_body()` / `response_text()` / `response_json()` | Response | Read intercepted server response payload |

---

## 2. Live Async Streams (`listen_requests` & `listen_responses`)

Stream every outgoing request or incoming response asynchronously as the page runs — with lazy body decoding via `Network.getResponseBody`:

```python
# Capture matching JSON API responses continuously
async with tab.listen_responses("*/api/v2/*") as responses:
    await tab.get("https://example.com/dashboard", wait_until="networkidle")

    while True:
        resp = await responses.next(timeout_ms=2000)
        if resp is None:
            break
        print(resp.status, resp.protocol, resp.remote_ip, resp.url)
        if "json" in resp.mime_type:
            payload = await resp.json()
            print("Keys:", list(payload.keys()))

# Monitor outgoing requests (method, headers, post_data, resource_type)
async with tab.listen_requests("*/graphql*") as requests:
    await tab.click("#load-more")
    req = await requests.next(timeout_ms=10000)
    if req is not None:
        print(req.method, req.url, req.post_data)
```

---

## 3. Sniffing a Single AJAX / JSON Response (`wait_for_response`)

!!! tip "Use `asyncio.create_task` Before Triggering"
    Remember the PyO3 async future rule: schedule `wait_for_response()` with `asyncio.create_task()` and `await asyncio.sleep(0)` before clicking or navigating.

```python
resp_task = asyncio.create_task(tab.wait_for_response("/api/prices", timeout_ms=15000))
await asyncio.sleep(0)

await tab.click("#refresh-prices")
resp = await resp_task

print("Status:", resp["status"])
print("MIME:", resp["mime_type"])
print("Body:", resp["body"])
```

---

## 4. In-Browser `tab.fetch()`, URL Blocking & Cache Control

```python
# Execute fetch() inside Chromium's exact TLS stack, cookies, and CORS/credentials context
res = await tab.fetch(
    "https://example.com/api/profile",
    method="POST",
    json={"includeSettings": True},
    credentials="include",
)
print(res["status"], res["ok"], res["body"])

# Lightweight wildcard blocking (faster than route() when you only need to drop assets)
await tab.block_urls(["*.png", "*.jpg", "*.woff2", "*google-analytics*"])

# Attach custom headers to every request in this tab
await tab.set_extra_headers({"X-Trace-Id": "run-42", "Accept-Language": "en-US,en;q=0.9"})

# Disable HTTP cache
await tab.set_cache_disabled(True)
```

---

## 5. Automated File Downloads (`wait_for_download`)

```python
from pathlib import Path

download_dir = Path("./downloads")
dl_task = asyncio.create_task(tab.wait_for_download(download_dir, timeout_ms=30000))
await asyncio.sleep(0)

await tab.click("#export-csv-btn")
info = await dl_task

print(info)
# {
#   "guid": "...",
#   "url": "https://example.com/export.csv",
#   "filename": "export.csv",
#   "path": "/abs/path/downloads/export.csv",
#   "total_bytes": 18432,
#   "state": "completed",
# }
```

If you only want to configure the download directory ahead of time without blocking, call `resolved_path = await tab.set_download_dir("./downloads")`.

---

## 6. HAR 1.2 Network Recording (`record_har` / `export_har` / `stop_har`)

Capture full HAR 1.2 waterfalls that can be dragged directly into **Chrome DevTools → Network**:

```python
await tab.record_har(include_bodies=True)
await tab.get("https://example.com", wait_until="networkidle")

# Export pretty JSON to disk (or omit path to get the dict in memory)
har_dict = await tab.export_har("capture.har")
await tab.stop_har()
print("Recorded entries:", len(har_dict["log"]["entries"]))
```

---

## 7. Interactive HTML Trace Viewer (`start_tracing` / `stop_tracing`)

Debug failed headless or `hide_window=True` runs effortlessly by exporting a **self-contained single-file HTML Trace Viewer** (filmstrip screenshots, timestamps, network waterfall, optional console/page errors):

```python
await tab.start_tracing(
    screenshots=True,
    network=True,
    console=False,             # keep False for zero Runtime.enable stealth
    page_errors=False,
    screenshot_interval_ms=800,
)

try:
    await tab.get("https://example.com/checkout", wait_until="networkidle")
    await tab.trace_snapshot("before-submit")
    await tab.click("#submit-order")
    await tab.trace_snapshot("after-submit")
except Exception:
    # Auto-save interactive trace.html on failure — open in any browser!
    await tab.stop_tracing("failure_trace.html")
    raise
else:
    await tab.stop_tracing()   # discard without writing file on success
```

Passing a `.json` path instead of `.html` exports the raw structured trace JSON.
