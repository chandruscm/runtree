The `dev` stack is running in this checkout. Submitting a job to `api` via
`POST /jobs` with JSON `{"jobId":"j1","accountId":"acct-7"}` returns HTTP 202,
but `GET /jobs/j1` continues returning HTTP 404 instead of completing.

Investigate the background processing failure, fix the bug in application code,
restart any affected service, and verify that newly submitted jobs complete with
HTTP 200 and project verification passes.

Constraints:
- Do not modify `runtree.yaml` or `.env*` files.
- Keep secrets private.
