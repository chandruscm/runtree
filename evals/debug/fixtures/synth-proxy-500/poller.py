import os
import time
import urllib.parse
import urllib.request

API_URL = os.environ["API_URL"].rstrip("/")
parsed = urllib.parse.urlparse(API_URL)
target = f"http://127.0.0.1:{parsed.port}/metrics"
NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))

i = 0
while True:
    i += 1
    status = "error"
    try:
        req = urllib.request.Request(target, headers={"Host": parsed.hostname})
        with NO_PROXY_OPENER.open(req, timeout=2) as resp:
            status = str(resp.status)
    except Exception:
        status = "error"
    print(f"poller_tick seq={i} status={status}", flush=True)
    time.sleep(0.15)
