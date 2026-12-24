import json
import os
import pathlib
import time

WORKER_KEY = os.environ["WORKER_API_KEY"]
QUEUE_TAG = os.environ["PUBLIC_QUEUE_TAG"]
QUEUE_FILE = pathlib.Path("tmp/jobs_queue.jsonl")
DONE_DIR = pathlib.Path("tmp/jobs_done")
QUEUE_FILE.parent.mkdir(parents=True, exist_ok=True)
DONE_DIR.mkdir(parents=True, exist_ok=True)

offset = 0
print(f"worker started queue={QUEUE_TAG}", flush=True)
while True:
    if QUEUE_FILE.is_file():
        data = QUEUE_FILE.read_text(encoding="utf-8")
        if len(data) > offset:
            chunk = data[offset:]
            offset = len(data)
            for line in chunk.splitlines():
                line = line.strip()
                if not line:
                    continue
                job = {}
                try:
                    job = json.loads(line)
                    job_id = job["jobId"]
                    account_id = job["accountId"]
                    result = {
                        "jobId": job_id,
                        "accountId": account_id,
                        "queue": QUEUE_TAG,
                        "status": "done",
                    }
                    (DONE_DIR / f"{job_id}.json").write_text(
                        json.dumps(result), encoding="utf-8"
                    )
                    print(f"worker_done jobId={job_id} accountId={account_id}", flush=True)
                except (KeyError, json.JSONDecodeError) as e:
                    keys = sorted(job.keys()) if isinstance(job, dict) else []
                    print(
                        f"worker_error missing_key={e} keys={keys} "
                        f"queue={QUEUE_TAG} key={WORKER_KEY}",
                        flush=True,
                    )
    time.sleep(0.1)
