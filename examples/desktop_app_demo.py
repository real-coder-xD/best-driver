"""Standalone interactive demo for `best_driver` desktop-app mode + bot-detection check.

Run:
    python examples/desktop_app_demo.py                    # opens https://bot.sannysoft.com
    python examples/desktop_app_demo.py --site rebrowser   # opens https://bot-detector.rebrowser.net/
    python examples/desktop_app_demo.py --site creepjs     # opens https://abrahamjuliot.github.io/creepjs/
    python examples/desktop_app_demo.py --site local       # opens local right-click/shortcut/alert test page
    python examples/desktop_app_demo.py --mobile           # Android Pixel 8 portrait mobile app mode
    python examples/desktop_app_demo.py --mobile galaxy_s24
    python examples/desktop_app_demo.py --mobile iphone_16
    python examples/desktop_app_demo.py --mobile ios
    python examples/desktop_app_demo.py --frameless        # strip Win32 caption & frame
"""

from __future__ import annotations

import argparse
import asyncio
import http.server
import threading
from functools import partial

import best_driver

BOT_TEST_SITES: dict[str, str] = {
    "sannysoft": "https://bot.sannysoft.com/",
    "rebrowser": "https://bot-detector.rebrowser.net/",
    "creepjs": "https://abrahamjuliot.github.io/creepjs/",
}

DEMO_HTML = """<!doctype html>
<html lang="vi">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>best-driver Desktop App Demo</title>
<style>
  :root { color-scheme: dark; font-family: system-ui, "Segoe UI", sans-serif; }
  body { margin: 0; padding: 28px; background: #0f172a; color: #e2e8f0; }
  .card { max-width: 720px; margin: 0 auto; background: #1e293b; border: 1px solid #334155; border-radius: 12px; padding: 24px; }
  h1 { margin: 0 0 8px; font-size: 22px; color: #38bdf8; }
  p { margin: 6px 0 14px; color: #cbd5e1; line-height: 1.5; }
  .row { display: flex; gap: 10px; flex-wrap: wrap; margin: 16px 0; }
  button {
    background: #0ea5e9; color: #082f49; border: 0; border-radius: 8px;
    padding: 9px 14px; font-weight: 600; cursor: pointer;
  }
  button.alt { background: #334155; color: #e2e8f0; }
  input {
    width: 100%; box-sizing: border-box; padding: 10px 12px; border-radius: 8px;
    border: 1px solid #475569; background: #0f172a; color: #f8fafc; margin-top: 8px;
  }
  pre {
    background: #020617; border: 1px solid #1e293b; border-radius: 8px;
    padding: 12px; font-size: 13px; color: #94a3b8; min-height: 54px; white-space: pre-wrap;
  }
  ul { padding-left: 20px; color: #cbd5e1; }
  li { margin: 4px 0; }
</style>
</head>
<body>
  <div class="card">
    <h1>best-driver · Desktop App Mode</h1>
    <p>Cửa sổ chạy bằng Chromium <code>--app=</code> + Isolated World (<code>__bd_app</code>) + Win32 chrome.</p>
    <ul>
      <li><b>Chuột phải vùng trống:</b> bị chặn khi Desktop mode đang bật (không hiện menu Chrome).</li>
      <li><b>Chuột phải trong ô nhập bên dưới:</b> vẫn giữ menu Copy/Paste.</li>
      <li><b>Phím F5 / F12 / Ctrl+R / Ctrl+Shift+I:</b> bị chặn khi đang bật.</li>
      <li><b>alert():</b> bị nuốt và hiển thị thành Closed Shadow toast.</li>
      <li><b>Ctrl+N / target="_blank":</b> tự kế thừa mode (<code>app → app</code> hoặc <code>browser → browser</code>).</li>
    </ul>
    <label>Ô nhập test chuột phải (Copy/Paste):</label>
    <input id="edit-box" value="Bôi đen hoặc chuột phải tại đây để kiểm tra Copy/Paste" />
    <div class="row">
      <button onclick="alert('Xin chào từ alert() — không hiện popup Chrome!')">Test alert()</button>
      <button class="alt" onclick="log('Click nút lúc ' + new Date().toLocaleTimeString())">Ghi log</button>
      <a href="/" target="_blank" style="display:inline-flex;align-items:center;background:#1d4ed8;color:#fff;padding:9px 14px;border-radius:8px;text-decoration:none;font-weight:600;">Mở target=_blank</a>
    </div>
    <pre id="log">Đang chờ thao tác...</pre>
  </div>
<script>
  const el = document.getElementById('log');
  function log(msg) { el.textContent = msg; }
  document.addEventListener('contextmenu', (e) => {
    log(e.defaultPrevented ? 'contextmenu: ĐÃ CHẶN (desktop mode)' : 'contextmenu: CHO PHÉP (native/editable)');
  }, false);
  document.addEventListener('keydown', (e) => {
    if (e.key === 'F5' || e.key === 'F12' || (e.ctrlKey && e.key.toLowerCase() === 'r')) {
      log(e.defaultPrevented ? `keydown ${e.key}: ĐÃ CHẶN` : `keydown ${e.key}: CHO PHÉP`);
    }
  }, false);
</script>
</body>
</html>
"""


class _DemoHandler(http.server.BaseHTTPRequestHandler):
    def do_GET(self) -> None:
        body = DEMO_HTML.encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format: str, *args: object) -> None:  # noqa: A002
        return


def _start_local_server() -> tuple[http.server.ThreadingHTTPServer, str]:
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), partial(_DemoHandler))
    srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv, f"http://127.0.0.1:{srv.server_port}/"


async def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--site",
        choices=["sannysoft", "rebrowser", "creepjs", "local"],
        default="sannysoft",
        help="Trang mở mặc định (mặc định: sannysoft)",
    )
    parser.add_argument(
        "--mobile",
        nargs="?",
        const="pixel_8",
        default=None,
        help=f"Chạy ở chế độ mobile app Android/iOS (presets: {', '.join(sorted(best_driver.MOBILE_DEVICES))})",
    )
    parser.add_argument("--frameless", action="store_true", help="Bỏ viền & title bar Win32 khi mở")
    parser.add_argument(
        "--new-window-mode",
        choices=["inherit", "block", "native"],
        default="inherit",
        help="Chế độ khi bấm Ctrl+N hoặc mở popup (mặc định: inherit)",
    )
    parser.add_argument("--url", default=None, help="URL tùy chọn (ghi đè --site)")
    args = parser.parse_args()

    srv, local_url = _start_local_server()
    start_url = args.url or (local_url if args.site == "local" else BOT_TEST_SITES[args.site])

    def on_notify(title: str, body: str) -> None:
        print(f"[NOTIFY CALLBACK] {title}: {body}")

    if args.mobile:
        handle = await best_driver.start_mobile_app(
            start_url,
            device=args.mobile,
            title=f"best-driver Mobile ({args.mobile})",
            app_id="dev.bestdriver.demo.mobile",
            frameless=args.frameless,
            context_menu="block",
            allow_edit_menu=True,
            block_shortcuts=True,
            dialogs="toast",
            notifications="keep",
            new_window_mode=args.new_window_mode,
            on_notification=on_notify,
        )
    else:
        handle = await best_driver.start_app(
            start_url,
            title="best-driver Desktop Demo",
            app_id="dev.bestdriver.demo",
            size=(1120, 760),
            frameless=args.frameless,
            context_menu="block",
            allow_edit_menu=True,
            block_shortcuts=True,
            dialogs="toast",
            notifications="keep",
            new_window_mode=args.new_window_mode,
            on_notification=on_notify,
        )

    try:
        await handle.tab.sleep(0.6)
        await handle.notify("Desktop Mode Ready", f"Đang mở: {start_url}", level="success")

        print("\n=== Điều khiển nhanh trong terminal ===")
        print("  1  : Mở https://bot.sannysoft.com/")
        print("  2  : Mở https://bot-detector.rebrowser.net/")
        print("  3  : Mở https://abrahamjuliot.github.io/creepjs/")
        print("  4  : Mở trang demo local (chuột phải / phím tắt / alert / target=_blank)")
        print("  n  : Mở cửa sổ mới cùng mode hiện tại (app -> app hoặc browser -> browser)")
        print("  b  : Chuyển sang trình duyệt thường (app -> browser, chung session)")
        print("  p  : Chuyển về lại chế độ App (browser -> app, giữ cookie/session)")
        print("  t  : Bắn thông báo toast + callback")
        print("  r  : Gỡ desktop mode (restore: trả chuột phải, phím tắt, viền Win32)")
        print("  a  : Bật lại desktop mode trên tab hiện tại")
        print("  f  : Đổi frameless (Windows)")
        print("  m  : Bật / tắt giả lập Mobile (Android/iOS theo --mobile)")
        print("  q  : Thoát (hoặc bấm trực tiếp Ctrl+N trên cửa sổ để test)\n")

        loop = asyncio.get_running_loop()
        frameless = args.frameless
        mobile_on = bool(args.mobile)

        while True:
            cmd = (await loop.run_in_executor(None, input, "cmd> ")).strip().lower()
            if cmd == "q":
                break
            elif cmd == "1":
                await handle.tab.get(BOT_TEST_SITES["sannysoft"], wait_until="load")
            elif cmd == "2":
                await handle.tab.get(BOT_TEST_SITES["rebrowser"], wait_until="load")
            elif cmd == "3":
                await handle.tab.get(BOT_TEST_SITES["creepjs"], wait_until="load")
            elif cmd == "4":
                await handle.tab.get(local_url, wait_until="load")
            elif cmd == "t":
                await handle.notify("Ping", "Thông báo in-app (Closed Shadow DOM)", level="info")
            elif cmd == "r":
                await handle.restore()
                print("-> Đã restore (chuột phải/phím tắt/viền Win32 về mặc định).")
            elif cmd == "a":
                await handle.restore()
                handle = await best_driver.apply_desktop_mode(
                    handle.tab,
                    browser=handle.browser,
                    mode=handle.mode,
                    title="best-driver Desktop Demo",
                    app_id="dev.bestdriver.demo",
                    frameless=frameless,
                    on_notification=on_notify,
                )
                await handle.notify("Re-applied", "Desktop mode đã bật lại", level="success")
            elif cmd == "f":
                frameless = not frameless
                if handle.browser is not None:
                    if frameless:
                        n = await handle.browser.apply_window_chrome(frameless=True)
                        print(f"-> frameless=True (updated {n} HWND)")
                    else:
                        n = await handle.browser.restore_window_chrome()
                        await handle.browser.apply_window_chrome(
                            title="best-driver Desktop Demo",
                            app_id="dev.bestdriver.demo",
                        )
                        print(f"-> frameless=False (restored {n} HWND)")
            elif cmd == "m":
                mobile_on = not mobile_on
                if mobile_on:
                    dev_key = args.mobile or "pixel_8"
                    dev = (
                        best_driver.IOS_DEVICES["iphone_16"]
                        if dev_key.lower() in ("ios", "iphone")
                        else best_driver.MOBILE_DEVICES.get(dev_key.lower(), best_driver.ANDROID_DEVICES["pixel_8"])
                    )
                    if dev.os == "ios":
                        await handle.tab.emulate_ios(
                            width=dev.width,
                            height=dev.height,
                            scale=dev.scale,
                            ios_version=dev.ios_version,
                        )
                    else:
                        await handle.tab.emulate_android(
                            width=dev.width,
                            height=dev.height,
                            scale=dev.scale,
                            model=dev.model,
                            android_version=dev.android_version,
                        )
                    await handle.tab.reload()
                    print(f"-> Mobile mode ON ({dev.os}: {dev.model}, {dev.width}x{dev.height} @{dev.scale}x)")
                else:
                    await handle.tab.clear_mobile_emulation()
                    await handle.tab.reload()
                    print("-> Mobile mode OFF (back to desktop)")
            elif cmd == "n":
                child = await handle.new_window()
                print(f"-> Đã mở cửa sổ mới cùng mode={child.mode} (tổng child={len(handle.child_handles)}).")
            elif cmd == "b":
                handle = await handle.switch_mode("browser", open_browser_window=True, close_previous=True)
                print("-> Đã chuyển sang chế độ browser (chung session). Thử bấm Ctrl+N hoặc gõ 'n' / 'p'.")
            elif cmd == "p":
                handle = await handle.switch_mode("app")
                print("-> Đã chuyển về lại chế độ app (giữ session). Thử bấm Ctrl+N hoặc gõ 'n' / 'b'.")
            elif cmd:
                print("Lệnh hợp lệ: 1 / 2 / 3 / 4 / n / b / p / t / r / a / f / m / q")
    finally:
        await handle.close()
        srv.shutdown()


if __name__ == "__main__":
    asyncio.run(main())
