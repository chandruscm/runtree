#!/usr/bin/env python3
import os
import time
import urllib.request

API_URL = os.environ["API_URL"].rstrip("/")
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))

while True:
    try:
        req = urllib.request.Request(f"{API_URL}/report", data=b"{}", method="POST")
        with OPENER.open(req, timeout=2) as resp:
            resp.read()
    except Exception:
        pass
    time.sleep(0.35)
