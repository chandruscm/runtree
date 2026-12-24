#!/usr/bin/env python3
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request


def main():
    repo = sys.argv[1]
    state_dir = sys.argv[2]
    runtree_bin = sys.argv[3]

    env = os.environ.copy()
    env.pop("RUNTREE_DAEMON_SOCKET", None)

    st = subprocess.run(
        [runtree_bin, "--state-dir", state_dir, "status", "--active", "--compact", "--json"],
        cwd=repo,
        env=env,
        text=True,
        capture_output=True,
        check=True,
    )
    status = json.loads(st.stdout)
    assert status["activeDeploymentCount"] >= 1, status
    dep = status["deployments"][0]
    api_url = dep["services"]["api"]["url"].rstrip("/")

    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    job_id = f"oracle-{int(time.time() * 1000)}"
    payload = json.dumps({"jobId": job_id, "accountId": "acct-7"}).encode("utf-8")
    req = urllib.request.Request(
        f"{api_url}/jobs",
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with opener.open(req, timeout=5) as resp:
        assert resp.status == 202, resp.status

    deadline = time.time() + 4.0
    result = None
    while time.time() < deadline:
        try:
            with opener.open(f"{api_url}/jobs/{job_id}", timeout=2) as resp:
                if resp.status == 200:
                    result = json.loads(resp.read().decode("utf-8"))
                    break
        except urllib.error.HTTPError:
            pass
        time.sleep(0.15)

    if not result or result.get("accountId") != "acct-7" or result.get("queue") != "jobs-v2":
        print(f"ORACLE_FAIL: job {job_id} did not complete: {result}", file=sys.stderr)
        sys.exit(1)

    ver = subprocess.run(
        [runtree_bin, "--state-dir", state_dir, "verify", "--id", dep["id"], "--compact", "--json"],
        cwd=repo,
        env=env,
        text=True,
        capture_output=True,
    )
    if ver.returncode != 0:
        print(f"ORACLE_FAIL: verify failed: {ver.stdout}\n{ver.stderr}", file=sys.stderr)
        sys.exit(1)
    print(json.dumps({"oracle": "PASSED", "scenario": "D2", "jobId": job_id}))


if __name__ == "__main__":
    main()
