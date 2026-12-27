# Adblock, Pool, Route & Streams Reference

Complete reference for `AdblockEngine`, `BrowserPool`, `PoolStream`, `Route`, `HarRecorder`, `TraceRecorder`, and all live async event streams.

---

## `AdblockEngine`

Compiled, thread-safe (`Send + Sync`) native Rust adblock engine powered by Brave's `adblock-rust`. One compiled instance can be shared across any number of browsers, contexts, and tabs with zero extra RAM.

```python
class AdblockEngine:
    def __init__(
        self,
        rules: Optional[Union[str, Sequence[str]]] = None,
        *,
        lists: Optional[Union[PathLike, Sequence[PathLike]]] = None,
        include_defaults: bool = True,
    ) -> None: ...
```

| Member | Signature / Type | Detailed Behavior |
| :--- | :--- | :--- |
| `AdblockEngine.default()` | `@staticmethod () -> AdblockEngine` | Returns the process-cached built-in default adblock engine. |
| `AdblockEngine.from_snapshot(source)` | `@staticmethod (source: Union[bytes, PathLike]) -> AdblockEngine` | Deserializes a pre-compiled binary `.dat` snapshot from `bytes` or file path (`~4.7 ms`). |
| `to_snapshot()` | `() -> bytes` | Serializes the compiled engine into a compact binary `.dat` buffer. |
| `save_snapshot(path)` | `(path: PathLike) -> int` | Atomically saves the binary `.dat` snapshot to `path`; returns bytes written. |
| `rule_count` | `int` (property) | Total number of compiled filter rules. |
| `stats()` | `() -> AdblockStats` | Returns engine-wide telemetry (`checked`, `blocked`, `redirected`, `rewritten`, `cosmetic_injected`). |
| `reset_stats()` | `() -> None` | Resets engine-wide telemetry counters to zero. |
| `check()` | `(url, source_url="", resource_type="Other", method="GET", surrogates=True) -> AdblockCheckResult` | Evaluates one network URL offline; returns `{"action": "allow"|"block"|"redirect"|"rewrite", "blocked": bool, ...}`. |
| `cosmetic_for_url(url)` | `(url: str) -> AdblockCosmeticPlan` | Returns `{"css", "scriptlet_js", "generichide", "exceptions"}` matching `url`. |

---

## `BrowserPool` & `PoolStream`

Managed pool of isolated `BrowserContext`s (`mode="context"`) or dedicated Chromium processes (`mode="browser"`) for high-throughput concurrent workloads. Supports `async with`.

```python
class BrowserPool:
    def __init__(
        self,
        concurrency: int = 4,
        *,
        mode: PoolMode = "context",
        browsers: Optional[int] = None,
        headless: Optional[bool] = None,
        hide_window: bool = False,
        browser_path: Optional[PathLike] = None,
        extra_args: Optional[Sequence[str]] = None,
        stealth: StealthMode = "standard",
        adblock: Optional[AdblockOption] = None,
        proxy: Optional[str] = None,
        proxies: Optional[Sequence[str]] = None,
        user_data_dirs: Optional[Sequence[PathLike]] = None,
        context_kwargs: Optional[dict[str, Any]] = None,
        retries: int = 0,
        retry_delay: float = 0.5,
        timeout: Optional[float] = None,
        restart_on_crash: bool = True,
    ) -> None: ...
```

### Properties & Methods

| Member | Signature / Type | Detailed Behavior |
| :--- | :--- | :--- |
| `concurrency` / `mode` / `browser_count` | `int` / `PoolMode` / `int` | Configured concurrency, isolation mode, and underlying Chromium slot count. |
| `is_running` | `bool` | `True` while the pool is started and active. |
| `browsers` | `list[Browser]` | Active underlying [`Browser`](browser-context.md#browser) instances managed by the pool. |
| `stats()` | `() -> PoolStats` | Live metrics: `submitted`, `completed`, `failed`, `retried`, `restarts`, `active`, `browsers`. |
| `adblock_stats()` | `() -> AdblockStats` | Aggregated adblock stats across all pool browsers. |
| `start()` / `stop()` | `async () -> BrowserPool` / `async () -> None` | Launches or gracefully shuts down all browser slots (pre-compiles custom `adblock` once). |
| `run(fn, *, retries=None, timeout=None)` | `async (fn: Callable[[Tab], Awaitable[R]], ...) -> R` | Executes a single job on the next available worker slot. |
| `map(items, fn, *, return_exceptions=False, retries=None, timeout=None)` | `async -> list[R]` | Executes `fn(tab, item)` concurrently up to `concurrency` in `O(concurrency)` memory, preserving input order. |
| `iter_completed(items, fn, *, return_exceptions=False, retries=None, timeout=None)` | `-> PoolStream[T, R]` | Returns an async iterator & context manager yielding `(index, item, result)` tuples as each job finishes. |

### `PoolStream`

Returned by `BrowserPool.iter_completed()`. Supports `async with` and `async for idx, item, result in stream:`:

- `await stream.aclose()` — cancels any remaining in-flight worker tasks and disposes their contexts/tabs cleanly (invoked automatically when breaking out of `async with`).

---

## `Route`

Intercepted CDP `Fetch` request or response passed into a `tab.route(url_pattern, handler, stage=...)` callback.

### Attributes

| Attribute | Type | Availability | Description |
| :--- | :--- | :---: | :--- |
| `request_id` | `str` | Request & Response | CDP Fetch `requestId`. |
| `url` | `str` | Request & Response | Full request URL. |
| `method` | `str` | Request & Response | HTTP verb (`"GET"`, `"POST"`, etc.). |
| `headers` | `dict[str, str]` | Request & Response | Outgoing request headers. |
| `post_data` | `Optional[str]` | Request & Response | Request body payload, if any. |
| `resource_type` | `str` | Request & Response | Chromium resource type (`"Document"`, `"XHR"`, `"Fetch"`, `"Script"`, `"Image"`, etc.). |
| `response_status` | `Optional[int]` | Response | HTTP status code returned by upstream server. |
| `response_headers` | `dict[str, str]` | Response | HTTP headers returned by upstream server. |
| `stage` | `RouteStage` | Request & Response | `"request"` or `"response"`. |
| `handled` | `bool` | Request & Response | `True` once `fulfill()`, `continue_()`, `continue_response()`, or `abort()` has been called. |

### Methods

| Method | Signature | Description |
| :--- | :--- | :--- |
| `response_body()` | `async () -> bytes` | Reads raw server response bytes (`stage == "response"`). |
| `response_text()` | `async (encoding: str = "utf-8") -> str` | Decodes intercepted response body as text. |
| `response_json()` | `async () -> Any` | Parses intercepted response body as JSON. |
| `fetch()` | `async (*, url=None, method=None, headers=None, body=None) -> FetchResponse` | Performs real upstream HTTP request via `http_tls` (if installed) or `tab.fetch()`. |
| `continue_()` | `async (*, url=None, method=None, headers=None, post_data=None) -> None` | Forwards intercepted request (or response) with optional edits. |
| `continue_response()` | `async (*, status=None, headers=None) -> None` | Forwards intercepted response (`stage == "response"`) with optional status/header edits. |
| `fulfill()` | `async (*, status=200, body="", headers=None, content_type=None, json=None) -> None` | Fulfills request or replaces response with synthetic/patched payload. |
| `abort()` | `async (error_reason: str = "Failed") -> None` | Aborts request with a Chromium network error reason. |

---

## `HarRecorder` & `TraceRecorder`

### `HarRecorder`
Returned by `await tab.record_har(include_bodies=True)`:
- `entries: list[dict[str, Any]]` — recorded HAR 1.2 entries list.
- `start() -> None` — starts background capture task if not running.
- `await stop() -> None` — stops capture and closes underlying CDP stream.
- `to_har() -> dict[str, Any]` — returns HAR 1.2 snapshot dict (`{"log": ...}`).

### `TraceRecorder`
Returned by `await tab.start_tracing(...)`:
- `started_at: str`, `events: list[dict[str, Any]]`, `snapshots: list[dict[str, Any]]`
- `await capture_snapshot(label: str = "snapshot") -> dict[str, Any]` — takes an immediate labeled screenshot + URL snapshot.
- `await stop() -> dict[str, Any]` — stops recording and returns structured trace dict.
- `to_dict() -> dict[str, Any]` — returns current recorded events and snapshots.

---

## Live Async Event Streams & Payloads

All stream classes below support both **`async with`** and **`async for`**, plus `await stream.next(timeout_ms=None)` (returns `None` on timeout or close) and `stream.close()`.

### Network Streams (`RequestStream` / `ResponseStream`)

- **`StreamedRequest`** (yielded by `tab.listen_requests(url_pattern=None)`):
  - Attributes: `request_id: str`, `url: str`, `method: str`, `headers: dict[str, str]`, `post_data: Optional[str]`, `resource_type: str`, `timestamp: float`.
- **`StreamedResponse`** (yielded by `tab.listen_responses(url_pattern=None)`):
  - Attributes: `request_id: str`, `url: str`, `status: int`, `status_text: str`, `headers: dict[str, str]`, `mime_type: str`, `remote_ip: str`, `protocol: str`, `from_cache: bool`.
  - Lazy body methods: `await resp.body() -> bytes`, `await resp.text(encoding="utf-8") -> str`, `await resp.json() -> Any`.

### Popup Capture (`PopupExpectation` / `PopupStream`)

- **`PopupExpectation`** (returned by `tab.expect_popup(timeout_ms=30000)`):
  - Supports `async with tab.expect_popup() as p: ...; popup = await p.value` **and** direct `popup = await tab.expect_popup()`.
  - Attributes: `popup: Optional[Tab]`, `value: Awaitable[Tab]`.
- **`PopupStream`** (returned by `tab.listen_popups()`):
  - Stealth-safe continuous stream yielding newly spawned popup [`Tab`](tab.md) instances.

### Diagnostics Streams (`ConsoleStream`, `PageErrorStream`, `CrashStream`, `EventStream`)

- **`ConsoleMessage`** (yielded by `tab.listen_console(types=None)`):
  - Attributes: `type: str`, `args: list[dict[str, Any]]`, `text: str`, `timestamp: float`, `url: str`, `line: int`, `column: int`.
  - **`ConsoleStream`**: Opt-in refcounted `Runtime.enable`. Always use `async with` or `await stream.aclose()` so `Runtime.disable` runs automatically on exit.
- **`PageError`** (yielded by `tab.listen_page_errors()`):
  - Attributes: `name: str`, `message: str`, `stack: str`, `url: str`, `line: int`, `column: int`, `timestamp: float`.
  - **`PageErrorStream`**: Opt-in refcounted `Runtime.enable` with `await stream.aclose()` / `async with` auto-disable.
- **`CrashEvent`** (yielded by `tab.listen_crashes()`):
  - Attributes: `target_id: str`, `session_id: str`, `timestamp: float`.
  - **`CrashStream`**: Completely stealth-safe (`Inspector.targetCrashed`, no `Runtime.enable`).
- **`EventStream`**: Low-level Tokio-backed filtered raw CDP event stream (`await next(timeout_ms=None) -> Optional[dict[str, Any]]`, `close()`).
