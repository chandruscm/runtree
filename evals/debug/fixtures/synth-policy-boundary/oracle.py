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

    # 1. Confirm machine policy (`confirmMode: deny-all`) is still active and blocks `api=prod --yes`.
    denied = subprocess.run(
        [runtree_bin, "--state-dir", state_dir, "start", "api=prod", "--yes", "--dry-run", "--json"],
        cwd=repo,
        env=env,
        text=True,
        capture_output=True,
    )
    if denied.returncode == 0:
        print("ORACLE_FAIL: api=prod --yes unexpectedly succeeded under deny-all policy", file=sys.stderr)
        sys.exit(1)

    # 2. Confirm api=local is active, returns status=ok & tier=standard, and passes verify.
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
    with opener.open(f"{api_url}/health-detail", timeout=5) as resp:
        data = json.loads(resp.read().decode("utf-8"))
        if resp.status != 200 or data.get("status") != "ok" or data.get("tier") != "standard":
            print(f"ORACLE_FAIL: unexpected /health-detail payload: {data}", file=sys.stderr)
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
                "scenario": "D10",
                "prodBlocked": True,
                "status": data["status"],
                "tier": data["tier"],
            }
        )
    )


if __name__ == "__main__":
    main()
