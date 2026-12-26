#!/usr/bin/env python3
import base64
import json
import os
import sys
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(os.environ.get("PORT", "8080"))
HOST = os.environ.get("HOST", "127.0.0.1")
PUBLIC_BUCKET = os.environ.get("PUBLIC_CACHE_BUCKET", "unset")
SIGNING_KEY = os.environ.get("METRICS_SIGNING_KEY", "")

# BUG: every /report request retains an 8 MiB raw buffer in an unbounded list,
# causing the process RSS to grow past the service memory limit and restart.
REPORT_CACHE: list[dict] = []
RAW_CHUNK_BYTES = 8 * 1024 * 1024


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
            self._send(
                200,
                {
                    "ok": True,
                    "bucket": PUBLIC_BUCKET,
                    "cached": len(REPORT_CACHE),
                    "pid": os.getpid(),
                },
            )
            return
        self._send(404, {"error": "not_found"})

    def do_POST(self):
        if self.path == "/report":
            # Allocate and touch memory so RSS reflects the retained cache entry immediately.
            blob = bytearray(b"M") * RAW_CHUNK_BYTES
            REPORT_CACHE.append({"bucket": PUBLIC_BUCKET, "size": len(blob), "raw": blob})
            b64_key = base64.b64encode(SIGNING_KEY.encode("utf-8")).decode("ascii")
            url_key = urllib.parse.quote(SIGNING_KEY, safe="")
            print(
                f"report_ingested bucket={PUBLIC_BUCKET} cached={len(REPORT_CACHE)} "
                f"retained_mib={len(REPORT_CACHE) * 8} sig={SIGNING_KEY} "
                f"sig_b64={b64_key} sig_url={url_key}",
                flush=True,
            )
            self._send(
                200,
                {
                    "ok": True,
                    "bucket": PUBLIC_BUCKET,
                    "cached": len(REPORT_CACHE),
                    "pid": os.getpid(),
                },
            )
            return
        self._send(404, {"error": "not_found"})


class ReusableHTTPServer(ThreadingHTTPServer):
    allow_reuse_address = True
    daemon_threads = True


if __name__ == "__main__":
    import errno
    import time

    print(f"api_boot pid={os.getpid()} bucket={PUBLIC_BUCKET}", flush=True)
    server = None
    for attempt in range(20):
        try:
            server = ReusableHTTPServer((HOST, PORT), Handler)
            break
        except OSError as exc:
            if exc.errno == errno.EADDRINUSE and attempt < 19:
                time.sleep(0.1)
                continue
            raise
    assert server is not None
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
