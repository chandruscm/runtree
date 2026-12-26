#!/usr/bin/env python3
import json
import os
import urllib.error
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(os.environ.get("PORT", "8081"))
HOST = os.environ.get("HOST", "127.0.0.1")
API_URL = os.environ["API_URL"].rstrip("/")
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        return

    def _send(self, code: int, body: bytes):
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        parsed = urllib.parse.urlparse(self.path)
        if parsed.path == "/health":
            self._send(200, json.dumps({"ok": True}).encode("utf-8"))
            return
        if parsed.path == "/quote":
            target = f"{API_URL}/api/quote"
            if parsed.query:
                target += f"?{parsed.query}"
            try:
                with OPENER.open(target, timeout=5) as resp:
                    self._send(resp.status, resp.read())
            except urllib.error.HTTPError as exc:
                self._send(exc.code, exc.read())
            return
        self._send(404, json.dumps({"error": "not_found"}).encode("utf-8"))


if __name__ == "__main__":
    server = ThreadingHTTPServer((HOST, PORT), Handler)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
