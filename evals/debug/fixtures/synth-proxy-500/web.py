import http.server
import os
import urllib.error
import urllib.parse
import urllib.request

PORT = int(os.environ["PORT"])
API_URL = os.environ["API_URL"].rstrip("/")
NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def call_api(path: str):
    parsed = urllib.parse.urlparse(API_URL)
    target = f"http://127.0.0.1:{parsed.port}{path}"
    req = urllib.request.Request(target, headers={"Host": parsed.hostname})
    return NO_PROXY_OPENER.open(req, timeout=5)


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        parsed = urllib.parse.urlparse(self.path)
        if parsed.path == "/health":
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
            return
        if parsed.path == "/checkout":
            qs = f"?{parsed.query}" if parsed.query else ""
            try:
                with call_api(f"/api/checkout{qs}") as resp:
                    body = resp.read()
                    self.send_response(resp.status)
                    self.send_header("Content-Type", "application/json")
                    self.end_headers()
                    self.wfile.write(body)
            except urllib.error.HTTPError as e:
                body = e.read()
                self.send_response(e.code)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(body)
            return
        self.send_response(404)
        self.end_headers()


if __name__ == "__main__":
    print(f"web listening on 127.0.0.1:{PORT} upstream={API_URL}", flush=True)
    http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
