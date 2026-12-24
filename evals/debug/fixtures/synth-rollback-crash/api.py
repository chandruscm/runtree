import http.server
import json
import os
import sys

PORT = int(os.environ["PORT"])
BOOT_MODE = os.environ["PUBLIC_BOOT_MODE"]
SIGNING_PEM = os.environ["SIGNING_KEY_PEM"]

raw_conns = os.environ.get("MAX_POOL_SIZE")
if not raw_conns:
    print(
        f"fatal_startup_error mode={BOOT_MODE} missing_env=MAX_POOL_SIZE "
        f"(available pool var: POOL_MAX_CONNS) key=\n{SIGNING_PEM}",
        flush=True,
    )
    sys.exit(23)

MAX_CONNS = int(raw_conns)


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/health":
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(
                json.dumps({"ok": True, "maxConns": MAX_CONNS, "mode": BOOT_MODE}).encode()
            )
            return
        self.send_response(404)
        self.end_headers()


if __name__ == "__main__":
    print(f"api ready on 127.0.0.1:{PORT} mode={BOOT_MODE} maxConns={MAX_CONNS}", flush=True)
    http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
