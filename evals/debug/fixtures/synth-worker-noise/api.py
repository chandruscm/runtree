import http.server
import json
import os
import pathlib

PORT = int(os.environ["PORT"])
QUEUE_FILE = pathlib.Path("tmp/jobs_queue.jsonl")
DONE_DIR = pathlib.Path("tmp/jobs_done")
QUEUE_FILE.parent.mkdir(parents=True, exist_ok=True)
DONE_DIR.mkdir(parents=True, exist_ok=True)


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/health":
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
            return
        if self.path.startswith("/jobs/"):
            job_id = self.path.split("/jobs/", 1)[1].strip("/")
            done_file = DONE_DIR / f"{job_id}.json"
            if done_file.is_file():
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(done_file.read_bytes())
                return
            self.send_response(404)
            self.end_headers()
            self.wfile.write(b'{"status":"pending_or_missing"}')
            return
        self.send_response(404)
        self.end_headers()

    def do_POST(self):
        if self.path == "/jobs":
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length)
            payload = json.loads(raw.decode("utf-8"))
            record = {
                "jobId": payload["jobId"],
                "account_id": payload["accountId"],
            }
            with QUEUE_FILE.open("a", encoding="utf-8") as f:
                f.write(json.dumps(record) + "\n")
            print(f"api_enqueued jobId={payload['jobId']}", flush=True)
            self.send_response(202)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps({"accepted": True, "jobId": payload["jobId"]}).encode())
            return
        self.send_response(404)
        self.end_headers()


if __name__ == "__main__":
    print(f"api listening on 127.0.0.1:{PORT}", flush=True)
    http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
