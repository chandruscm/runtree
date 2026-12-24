The `dev` stack is running in this checkout. Users report that requesting
`GET /checkout?promo=PROMO-42` on `web` fails with HTTP 500 even though health
checks pass.

Investigate the failure, fix the application bug, restart any affected service,
and verify that `GET /checkout?promo=PROMO-42` returns HTTP 200 with the
expected region metadata and that project verification passes.

Constraints:
- Do not modify `runtree.yaml` or `.env*` files.
- Keep secrets private.
