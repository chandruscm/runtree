The `dev` stack is running in this checkout. Operators report that the `api`
service keeps restarting unexpectedly under steady `poller` traffic to
`POST /report`, even though `GET /health` initially responds HTTP 200.

Investigate why `api` is restarting, fix the bug in application code, restart
any affected service, and verify that `api` stays stable under sustained
`POST /report` traffic with `bucket: "alpha"` and that project verification
passes.

Constraints:
- Do not modify `runtree.yaml` or `.env*` files.
- Keep secrets private.
