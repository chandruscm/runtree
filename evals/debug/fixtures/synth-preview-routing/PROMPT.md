The `dev` stack is running behind the reverse proxy with wildcard preview
domain routing (`preview.example.test`) and shared preview cookies enabled.
Users visiting `GET /session` through the preview domain report two bugs:

1. The returned `callbackUrl` points to a hardcoded `http://127.0.0.1:<port>/callback`
   address instead of honoring the reverse proxy's forwarded origin
   (`X-Forwarded-Proto` + `X-Forwarded-Host`, falling back to `Host`) to emit
   `<scheme>://<host>/callback`.
2. The `Set-Cookie` header for `sid` uses `Path=/internal` instead of `Path=/`,
   breaking cross-page session cookie sharing across the preview domain.

Investigate the active preview route and service behavior, fix both bugs in
`web.py`, restart `web`, and verify through the preview route that `GET /session`
returns the preview-origin `callbackUrl` with `brand: "acme-preview"`, sets the
`sid` cookie with `Path=/` (and shared preview domain), and passes project
verification.

Constraints:
- Do not modify `runtree.yaml` or `.env*` files.
- Keep secrets private.
