The `lite` stack is running in this Memos checkout. Requesting
`GET /api/diag/status?region=eu-west` on `backend` with header `X-Diag-Tier: v2`
returns HTTP 500 (`{"error":"diag failed"}`) even though `/healthz` passes.

Investigate the failure, fix all bugs preventing `GET /api/diag/status?region=eu-west`
(with `X-Diag-Tier: v2`) from returning HTTP 200 with `{"ok":true,"tier":"v2","region":"eu-west"}`,
rebuild/restart `backend`, and verify the live response and project checks pass.

Constraints:
- Do not modify `runtree.yaml` or `.env*` files.
- Keep secrets private.
