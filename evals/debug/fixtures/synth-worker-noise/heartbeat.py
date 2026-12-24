import sys
import time

frames = ["|", "/", "-", "\\"]
i = 0
while True:
    i += 1
    sys.stdout.write(f"\x1b[33mheartbeat {frames[i % 4]} syncing {i % 100}%\r\x1b[0m")
    if i % 3 == 0:
        sys.stdout.write(f"\x1b[32mheartbeat_tick seq={i} ok\x1b[0m\n")
    sys.stdout.flush()
    time.sleep(0.08)
