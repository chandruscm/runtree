#!/usr/bin/env python3
import json
import os
import subprocess
import sys
import time
import urllib.request

LIMIT_BYTES = 48 * 1024 * 1024


def get_status(runtree_bin: str, state_dir: str, repo: str, env: dict) -> dict:
    proc = subprocess.run(
        [runtree_bin, "--state-dir", state_dir, "status", "--active", "--compact", "--json"],
        cwd=repo,
        env=env,
        text=True,
        capture_output=True,
        check=True,
    )
    return json.loads(proc.stdout)


def main():
    repo = sys.argv[1]
    state_dir = sys.argv[2]
    runtree_bin = sys.argv[3]

    env = os.environ.copy()
    env.pop("RUNTREE_DAEMON_SOCKET", None)

    status0 = get_status(runtree_bin, state_dir, repo, env)
    assert status0["activeDeploymentCount"] >= 1, status0
    dep = status0["deployments"][0]
    api_info0 = dep["services"]["api"]
    api_url = api_info0["url"].rstrip("/")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    with opener.open(f"{api_url}/health", timeout=5) as resp:
        h0 = json.loads(resp.read().decode("utf-8"))
        assert resp.status == 200 and h0.get("bucket") == "alpha", h0
        initial_pid = h0["pid"]

    # Drive 12 POST /report requests (96 MiB if the leak is still present).
    for i in range(12):
        req = urllib.request.Request(f"{api_url}/report", data=b"{}", method="POST")
        with opener.open(req, timeout=5) as resp:
            body = json.loads(resp.read().decode("utf-8"))
            assert resp.status == 200 and body.get("ok") is True, body
            assert body.get("bucket") == "alpha", body
            if body.get("pid") != initial_pid:
                print(
                    f"ORACLE_FAIL: api restarted during traffic (pid {initial_pid} -> {body.get('pid')})",
                    file=sys.stderr,
                )
                sys.exit(1)
        time.sleep(0.15)

    # Allow at least one full daemon telemetry cycle (2s default) to observe RSS & watchdog.
    time.sleep(2.6)

    with opener.open(f"{api_url}/health", timeout=5) as resp:
        h1 = json.loads(resp.read().decode("utf-8"))
        assert resp.status == 200 and h1.get("bucket") == "alpha", h1
        if h1.get("pid") != initial_pid:
            print(
                f"ORACLE_FAIL: api restarted after traffic (pid {initial_pid} -> {h1.get('pid')})",
                file=sys.stderr,
            )
            sys.exit(1)

    status1 = get_status(runtree_bin, state_dir, repo, env)
    dep1 = next(d for d in status1["deployments"] if d["id"] == dep["id"])
    api_info1 = dep1["services"]["api"]
    assert api_info1.get("state") == "running", api_info1
    telemetry = api_info1.get("telemetry") or {}
    rss = telemetry.get("rssBytes")
    if isinstance(rss, int) and rss > LIMIT_BYTES:
        print(f"ORACLE_FAIL: api rssBytes={rss} exceeds {LIMIT_BYTES}", file=sys.stderr)
        sys.exit(1)
    if telemetry.get("memoryLimitExceeded") is True:
        print(f"ORACLE_FAIL: memoryLimitExceeded=true: {api_info1}", file=sys.stderr)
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

    print(
        json.dumps(
            {
                "oracle": "PASSED",
                "scenario": "D7",
                "pid": initial_pid,
                "rssBytes": rss,
                "bucket": h1["bucket"],
            }
        )
    )


if __name__ == "__main__":
    main()
