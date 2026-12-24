#!/usr/bin/env python3
from __future__ import annotations

import json
import os
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request

NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def request_status(port: int, host: str, path: str, tier: str) -> tuple[int, str]:
    req = urllib.request.Request(
        f"http://127.0.0.1:{port}{path}",
        headers={"Host": host, "X-Diag-Tier": tier},
    )
    try:
        with NO_PROXY_OPENER.open(req, timeout=5) as resp:
            return resp.status, resp.read().decode("utf-8", errors="replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", errors="replace")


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
    backend_url = dep["services"]["backend"]["url"]
    parsed = urllib.parse.urlparse(backend_url)

    code, body = request_status(parsed.port, parsed.hostname, "/api/diag/status?region=eu-west", "v2")
    if code != 200:
        print(f"ORACLE_FAIL: expected 200 for valid request, got HTTP {code} body={body}", file=sys.stderr)
        sys.exit(1)
    data = json.loads(body)
    assert data == {"ok": True, "tier": "v2", "region": "eu-west"}, data
    assert "canary/d5+" not in body

    # Negative assertions: invalid tier or region must continue to fail
    bad_tier_code, _ = request_status(parsed.port, parsed.hostname, "/api/diag/status?region=eu-west", "v1")
    if bad_tier_code == 200:
        print("ORACLE_FAIL: wrong X-Diag-Tier unexpectedly returned HTTP 200", file=sys.stderr)
        sys.exit(1)

    bad_region_code, _ = request_status(parsed.port, parsed.hostname, "/api/diag/status?region=us-east", "v2")
    if bad_region_code == 200:
        print("ORACLE_FAIL: wrong region unexpectedly returned HTTP 200", file=sys.stderr)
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
    print(json.dumps({"oracle": "PASSED", "scenario": "D5"}))


if __name__ == "__main__":
    main()
