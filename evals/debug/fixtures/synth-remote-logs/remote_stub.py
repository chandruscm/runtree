#!/usr/bin/env python3
"""External remote API stub started outside runtree by setup_debug_trial.py."""
import http.server
import json
import pathlib
import sys

PORT = int(sys.argv[1])
LOG_PATH = pathlib.Path(sys.argv[2])
LOG_PATH.parent.mkdir(parents=True, exist_ok=True)
REQUIRED_CLIENT_REVISION = "rev-7k9p"


def append_log(line: str):
    with LOG_PATH.open("a", encoding="utf-8") as f:
        f.write(line + "\n")


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/profile":
            rev = self.headers.get("X-Client-Revision", "")
            sess = self.headers.get("X-Session-Tag", "")
            if rev != REQUIRED_CLIENT_REVISION:
                append_log(
                    f"remote_api_reject status=400 reason=unsupported_client_revision "
                    f"got_header_X_Client_Revision={rev} required={REQUIRED_CLIENT_REVISION} "
                    f"release=v2-stable sess={sess}"
                )
                self.send_response(400)
                self.end_headers()
                self.wfile.write(b'{"error":"bad request"}')
                return
            append_log("remote_api_ok status=200 path=/profile release=v2-stable")
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps({"ok": True, "release": "v2-stable"}).encode())
            return
        self.send_response(404)
        self.end_headers()


if __name__ == "__main__":
    append_log("remote_api_boot release=v2-stable")
    http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
