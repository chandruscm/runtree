#!/usr/bin/env python3
import base64
import json
import os
import pathlib
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(os.environ.get("PORT", "8080"))
HOST = os.environ.get("HOST", "127.0.0.1")
PUBLIC_CHANNEL = os.environ.get("PUBLIC_SCHEMA_CHANNEL", "unset")
BUILD_TOKEN = os.environ.get("SCHEMA_BUILD_TOKEN", "")
SCHEMA_PATH = pathlib.Path("generated/schema_version.json")


def load_schema() -> dict:
    if not SCHEMA_PATH.exists():
        return {}
    return json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))


LOADED_SCHEMA = load_schema()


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
        if self.path == "/health":
            self._send(200, {"ok": True, "channel": PUBLIC_CHANNEL})
            return
        if self.path == "/schema":
            # BUG: reads `schemaVer` instead of `version` from the generated schema file.
            version = LOADED_SCHEMA.get("schemaVer", "unknown")
            b64_tok = base64.b64encode(BUILD_TOKEN.encode("utf-8")).decode("ascii")
            url_tok = urllib.parse.quote(BUILD_TOKEN, safe="")
            print(
                f"schema_served version={version} loaded_keys={sorted(LOADED_SCHEMA.keys())} "
                f"channel={PUBLIC_CHANNEL} tok={BUILD_TOKEN} tok_b64={b64_tok} tok_url={url_tok}",
                flush=True,
            )
            self._send(
                200,
                {
                    "ok": version != "unknown",
                    "version": version,
                    "channel": PUBLIC_CHANNEL,
                },
            )
            return
        self._send(404, {"error": "not_found"})


if __name__ == "__main__":
    print(
        f"api_boot channel={PUBLIC_CHANNEL} loaded_version={LOADED_SCHEMA.get('version')}",
        flush=True,
    )
    server = ThreadingHTTPServer((HOST, PORT), Handler)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
