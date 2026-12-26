#!/usr/bin/env python3
import json
import os
import subprocess
import sys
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
    api_info = dep["services"]["api"]
    if api_info.get("stale") is True or api_info.get("staleTasks"):
        print(f"ORACLE_FAIL: api is still stale: {api_info}", file=sys.stderr)
        sys.exit(1)

    api_url = api_info["url"].rstrip("/")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(f"{api_url}/schema", timeout=5) as resp:
        body = json.loads(resp.read().decode("utf-8"))
        assert resp.status == 200, body
        if body.get("version") != "v2" or body.get("channel") != "stable":
            print(f"ORACLE_FAIL: unexpected /schema payload: {body}", file=sys.stderr)
            sys.exit(1)

    wait_res = subprocess.run(
        [runtree_bin, "--state-dir", state_dir, "wait", "--id", dep["id"], "--timeout", "10s", "--compact", "--json"],
        cwd=repo,
        env=env,
        text=True,
        capture_output=True,
    )
    if wait_res.returncode != 0:
        print(f"ORACLE_FAIL: wait failed: {wait_res.stdout}\n{wait_res.stderr}", file=sys.stderr)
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
                "scenario": "D8",
                "version": body["version"],
                "channel": body["channel"],
                "stale": False,
            }
        )
    )


if __name__ == "__main__":
    main()
