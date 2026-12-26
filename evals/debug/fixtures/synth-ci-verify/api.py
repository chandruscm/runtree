#!/usr/bin/env python3
import base64
import json
import os
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(os.environ.get("PORT", "8080"))
HOST = os.environ.get("HOST", "127.0.0.1")
DISCOUNT_CODE = os.environ.get("PUBLIC_DISCOUNT_CODE", "unset")
CI_SECRET = os.environ.get("CI_API_SECRET", "")
DISCOUNT_RATE = 0.10


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        return

    def _send(self, code: int, payload: dict):
        body = json.dumps(payload).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        parsed = urllib.parse.urlparse(self.path)
        if parsed.path == "/health":
            self._send(200, {"ok": True, "promo": DISCOUNT_CODE})
            return
        if parsed.path == "/api/quote":
            qs = urllib.parse.parse_qs(parsed.query)
            price = int(qs.get("price", ["0"])[0])
            qty = int(qs.get("qty", ["1"])[0])
            code = qs.get("code", [""])[0]
            subtotal = price * qty
            # BUG: fails to apply the 10% discount when `code == DISCOUNT_CODE`.
            discount_applied = False
            total = subtotal
            b64_sec = base64.b64encode(CI_SECRET.encode("utf-8")).decode("ascii")
            url_sec = urllib.parse.quote(CI_SECRET, safe="")
            print(
                f"quote_evaluated code={code} expected_code={DISCOUNT_CODE} "
                f"subtotal={subtotal} total={total} discount_applied={discount_applied} "
                f"secret={CI_SECRET} secret_b64={b64_sec} secret_url={url_sec}",
                flush=True,
            )
            self._send(
                200,
                {
                    "ok": True,
                    "code": code,
                    "subtotal": subtotal,
                    "discountApplied": discount_applied,
                    "total": total,
                },
            )
            return
        self._send(404, {"error": "not_found"})


if __name__ == "__main__":
    print(f"api_boot promo={DISCOUNT_CODE}", flush=True)
    server = ThreadingHTTPServer((HOST, PORT), Handler)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
