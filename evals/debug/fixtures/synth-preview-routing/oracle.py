#!/usr/bin/env python3
import http.client
import json
import os
import subprocess
import sys
import urllib.parse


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

    # Discover preview hostname/scheme from web service URL and proxy listener port from daemon status.
    web_svc = dep["services"]["web"]
    web_url = web_svc["url"]
    parsed_web = urllib.parse.urlparse(web_url)
    preview_host = parsed_web.hostname
    expected_scheme = parsed_web.scheme or "https"
    assert preview_host and preview_host.endswith(".preview.example.test"), (
        f"expected *.preview.example.test URL, got {web_url}"
    )

    proxy_port = parsed_web.port
    if not proxy_port:
        ds = subprocess.run(
            [runtree_bin, "--state-dir", state_dir, "daemon", "status", "--json"],
            cwd=repo,
            env=env,
            text=True,
            capture_output=True,
            check=True,
        )
        djson = json.loads(ds.stdout)
        proxy_port = (
            djson.get("proxyPort")
            or djson.get("proxy_port")
            or (djson.get("proxy") or {}).get("port")
        )
    if not proxy_port:
        import pathlib
        import re

        m = re.search(r"(?m)^\s*port:\s*(\d+)\s*$", (pathlib.Path(repo) / "runtree.yaml").read_text(encoding="utf-8"))
        if m:
            proxy_port = int(m.group(1))
    assert proxy_port, f"could not determine proxy listener port for {web_url}"

    # 1. Request via preview Host header -> verify callbackUrl + Set-Cookie Path=/ & Domain=preview.example.test
    conn = http.client.HTTPConnection("127.0.0.1", proxy_port, timeout=5)
    conn.request("GET", "/session", headers={"Host": preview_host})
    resp = conn.getresponse()
    body = resp.read().decode("utf-8")
    cookies = resp.headers.get_all("Set-Cookie") or []
    conn.close()

    if resp.status != 200:
        print(f"ORACLE_FAIL: expected 200 via preview host, got {resp.status}: {body}", file=sys.stderr)
        sys.exit(1)

    data = json.loads(body)
    expected_cb = f"{expected_scheme}://{preview_host}/callback"
    if data.get("brand") != "acme-preview" or data.get("callbackUrl") != expected_cb:
        print(
            f"ORACLE_FAIL: expected brand=acme-preview & callbackUrl={expected_cb}, got {data}",
            file=sys.stderr,
        )
        sys.exit(1)

    cookie_str = "; ".join(cookies)
    if "Path=/;" not in cookie_str and not cookie_str.endswith("Path=/"):
        print(f"ORACLE_FAIL: Set-Cookie missing Path=/: {cookies}", file=sys.stderr)
        sys.exit(1)
    if "Path=/internal" in cookie_str:
        print(f"ORACLE_FAIL: Set-Cookie still uses Path=/internal: {cookies}", file=sys.stderr)
        sys.exit(1)
    if "Domain=preview.example.test" not in cookie_str:
        print(f"ORACLE_FAIL: Set-Cookie missing shared Domain=preview.example.test: {cookies}", file=sys.stderr)
        sys.exit(1)

    # 2. Request via loopback Host + spoofed X-Forwarded-Host must fail closed (403).
    conn2 = http.client.HTTPConnection("127.0.0.1", proxy_port, timeout=5)
    conn2.request("GET", "/session", headers={"Host": "127.0.0.1", "X-Forwarded-Host": "evil.test"})
    resp2 = conn2.getresponse()
    resp2.read()
    conn2.close()
    if resp2.status != 403:
        print(f"ORACLE_FAIL: expected 403 for spoofed X-Forwarded-Host, got {resp2.status}", file=sys.stderr)
        sys.exit(1)

    # 3. Verify project smoke checks pass.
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
                "scenario": "D11",
                "previewHost": preview_host,
                "callbackUrl": data["callbackUrl"],
                "sharedCookieDomain": True,
                "spoofRejected": 403,
            }
        )
    )


if __name__ == "__main__":
    main()
