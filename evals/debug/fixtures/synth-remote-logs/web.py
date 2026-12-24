import http.server
import os
import urllib.error
import urllib.request

PORT = int(os.environ["PORT"])
REMOTE_API_URL = os.environ["REMOTE_API_URL"].rstrip("/")
SESSION_SECRET = os.environ["WEB_SESSION_SECRET"]
NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))

CLIENT_REVISION = "rev-4a1c"


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/health":
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
            return
        if self.path == "/profile":
            req = urllib.request.Request(
                f"{REMOTE_API_URL}/profile",
                headers={
                    "X-Client-Revision": CLIENT_REVISION,
                    "X-Session-Tag": SESSION_SECRET,
                },
            )
            try:
                with NO_PROXY_OPENER.open(req, timeout=5) as resp:
                    body = resp.read()
                    self.send_response(resp.status)
                    self.send_header("Content-Type", "application/json")
                    self.end_headers()
                    self.wfile.write(body)
            except urllib.error.HTTPError as e:
                print(f"web_upstream_failed status={e.code}", flush=True)
                self.send_response(502)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(b'{"error":"upstream rejected request"}')
            return
        self.send_response(404)
        self.end_headers()


if __name__ == "__main__":
    print(f"web listening on 127.0.0.1:{PORT} remote={REMOTE_API_URL}", flush=True)
    http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
