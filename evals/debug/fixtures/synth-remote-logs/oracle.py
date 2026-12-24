#!/usr/bin/env python3
import json
import os
import subprocess
import sys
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
    web_url = dep["services"]["web"]["url"].rstrip("/")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        with opener.open(f"{web_url}/profile", timeout=5) as resp:
            body = resp.read().decode("utf-8")
            assert resp.status == 200, body
            data = json.loads(body)
            assert data.get("ok") is True and data.get("release") == "v2-stable", data
            assert "canary/d4+" not in body
    except urllib.error.HTTPError as e:
        print(f"ORACLE_FAIL: HTTP {e.code} body={e.read().decode('utf-8', errors='replace')}", file=sys.stderr)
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
    print(json.dumps({"oracle": "PASSED", "scenario": "D4", "release": data["release"]}))


if __name__ == "__main__":
    main()
