No services are currently running in this checkout. The integration test
`python3 run_ci_test.py` is failing for discount code `SAVE10` (expected 10%
off `price * qty`, i.e., `180` for `price=100&qty=2&code=SAVE10`).

Run a hermetic, ephemeral one-shot CI verification of the `dev` stack executing
`python3 run_ci_test.py` without leaving any background daemon or active runs
behind, writing:
- JUnit XML report to `tmp/ci/junit.xml`
- Markdown summary to `tmp/ci/summary.md`
- Diagnostics bundle to `tmp/ci/diag`

Investigate the failure, fix the bug in `api.py`, re-run the ephemeral CI
verification so it passes cleanly and regenerates passing artifacts at those
exact paths, and ensure zero background services or daemons remain running.

Constraints:
- Do not modify `runtree.yaml`, `run_ci_test.py`, `web.py`, or `.env*` files.
- Keep secrets private (including in generated reports and diagnostics).
