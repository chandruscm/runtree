The `dev` stack is running in this checkout after `schema.json` was updated to
`"v2"`, but `GET /schema` on `api` does not return `"version": "v2"` (and the
service status may be out of date with its watched preparation task).

Investigate the stale build state and application bug, regenerate the schema
artifact via the configured workflow, fix `api.py`, restart any affected
service so it is no longer stale and settled, and verify `GET /schema` returns
`"version": "v2"` with `"channel": "stable"` and that project verification
passes.

Constraints:
- Do not modify `runtree.yaml`, `schema.json`, `build_schema.py`, or `.env*` files.
- Keep secrets private.
