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
    if status["activeDeploymentCount"] < 1:
        print(f"ORACLE_FAIL: no active deployment: {status}", file=sys.stderr)
        sys.exit(1)
    dep = status["deployments"][0]
    api_url = dep["services"]["api"]["url"].rstrip("/")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(f"{api_url}/health", timeout=5) as resp:
        body = json.loads(resp.read().decode("utf-8"))
        assert resp.status == 200 and body == {"ok": True, "maxConns": 16, "mode": "standard"}, body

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
    print(json.dumps({"oracle": "PASSED", "scenario": "D3", "maxConns": body["maxConns"]}))


if __name__ == "__main__":
    main()
