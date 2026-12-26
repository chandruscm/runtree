#!/usr/bin/env python3
import json
import os
import sys
import urllib.request


def main():
    web_url = (os.environ.get("WEB_URL") or os.environ.get("RUNTREE_URL_WEB") or "").rstrip("/")
    if not web_url:
        print("FAIL: neither WEB_URL nor RUNTREE_URL_WEB is set in test environment", file=sys.stderr)
        sys.exit(2)

    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(f"{web_url}/quote?price=100&qty=2&code=SAVE10", timeout=5) as resp:
        data = json.loads(resp.read().decode("utf-8"))

    if resp.status != 200 or data.get("total") != 180 or data.get("discountApplied") is not True:
        print(
            f"FAIL: expected total=180 and discountApplied=True for SAVE10, got {json.dumps(data)}",
            file=sys.stderr,
        )
        sys.exit(1)

    with opener.open(f"{web_url}/quote?price=100&qty=2&code=NONE", timeout=5) as resp:
        plain = json.loads(resp.read().decode("utf-8"))
    if resp.status != 200 or plain.get("total") != 200 or plain.get("discountApplied") is not False:
        print(
            f"FAIL: expected total=200 and discountApplied=False for NONE, got {json.dumps(plain)}",
            file=sys.stderr,
        )
        sys.exit(1)

    print(json.dumps({"integrationTest": "PASSED", "discountedTotal": data["total"]}))


if __name__ == "__main__":
    main()
