import base64
import http.server
import json
import os
import urllib.parse

PORT = int(os.environ["PORT"])
SIGNING_SECRET = os.environ["CHECKOUT_SIGNING_SECRET"]
DYN_TOKEN = os.environ["DYN_AUDIT_TOKEN"]
PUBLIC_REGION = os.environ["PUBLIC_REGION_TAG"]

CONFIGURED_CHECKOUT_REGION = "us-east"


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
        if parsed.path == "/metrics":
            print("metrics_scrape status=200 active_conns=4", flush=True)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
            return
        if parsed.path == "/api/checkout":
            qs = urllib.parse.parse_qs(parsed.query)
            promo = qs.get("promo", [""])[0]
            if promo == "PROMO-42" and CONFIGURED_CHECKOUT_REGION != PUBLIC_REGION:
                b64_sig = base64.b64encode(SIGNING_SECRET.encode()).decode()
                url_dyn = urllib.parse.quote(DYN_TOKEN, safe="")
                print(
                    f"checkout_failed promo={promo} expected_region={PUBLIC_REGION} "
                    f"configured_region={CONFIGURED_CHECKOUT_REGION} "
                    f"sig={SIGNING_SECRET} sig_b64={b64_sig} dyn_url={url_dyn}",
                    flush=True,
                )
                self.send_response(500)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(b'{"error":"internal checkout error"}')
                return
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            body = json.dumps({"ok": True, "promo": promo, "region": PUBLIC_REGION})
            self.wfile.write(body.encode())
            return
        self.send_response(404)
        self.end_headers()


if __name__ == "__main__":
    print(f"api listening on 127.0.0.1:{PORT} region={PUBLIC_REGION}", flush=True)
    http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
