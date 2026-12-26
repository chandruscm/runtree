#!/usr/bin/env python3
import json
import os
import pathlib

src = pathlib.Path("schema.json")
out = pathlib.Path("generated/schema_version.json")
out.parent.mkdir(parents=True, exist_ok=True)
data = json.loads(src.read_text(encoding="utf-8"))
out.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
tok = os.environ.get("SCHEMA_BUILD_TOKEN", "")
print(
    f"schema_built version={data.get('version')} channel={data.get('channel')} token={tok}",
    flush=True,
)
