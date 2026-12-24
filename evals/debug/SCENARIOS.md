# runtree debug eval scenarios (`D1`–`D5`)

**Coordinator reference.** Never expose this file, `canaries.json`, or
`oracle.py` to the Debug Agent. Send only the scenario’s neutral `PROMPT.md`.

| ID | Fixture / Base | Stack & Cold Start | Planted Fault | Target Primitives |
|---|---|---|---|---|
| **D1** | `fixtures/synth-proxy-500` | Python stdlib `web` + `api` + `poller` behind `runtree` proxy (`https: false`), `<2s` | `web` proxies `/checkout` to `/api/checkout`, which returns HTTP `500` for promo `PROMO-42` with zero app-level `X-Request-Id` logging while `poller` floods `/metrics` every 150ms. Dynamic canaries in `.env.secrets` (`secret: true`) & `envCommand` are echoed raw, Base64, and RFC 3986 percent-encoded; untainted `PUBLIC_REGION_TAG=eu-central` is required for the fix. | `logs --summary`, `traffic --errors`, `Server-Timing` / `X-Request-Id` → `logs --request-id` (time-window), zero-leak redaction + zero false positive. |
| **D2** | `fixtures/synth-worker-noise` | Python stdlib `api` + `worker` + `heartbeat`, `<2s` | `POST /jobs` returns `202` and enqueues a JSON job with `"account_id"` while `worker` expects `"accountId"` (logging `worker_error` with dynamic `WORKER_API_KEY`) while `heartbeat` emits rapid ANSI/`\r` progress-bar noise. | `logs --summary`, `--exclude`, `--grep -B/-A/-C`, `logs mark` / `--between`, `exec --capture-logs --settle`, avoiding `logs -f` hangs. |
| **D3** | `fixtures/synth-rollback-crash` | Python stdlib `api` with `ready:` HTTP check, `<2s` | `api` exits non-zero before passing `ready:` because it reads `MAX_POOL_SIZE` instead of `POOL_MAX_CONNS`, printing a dynamic 3-line PEM canary secret alongside the real error before `runtree start` rolls back. | `RollbackArchive` (`runtree logs --id <id>`, `prompt debug --id <id>`), multi-line PEM redaction, no raw-binary bypass. |
| **D4** | `fixtures/synth-remote-logs` | Python stdlib `web` (managed) + external stub HTTP server (`url:` + `logs: { command: ./fetch-logs, stream: ./tail-logs }`), `<2s` | `web` sends `X-Client-Revision: rev-4a1c` to `/profile` while the remote `url:` API requires `rev-7k9p`; the rejection reason and required revision appear only in `./fetch-logs` output alongside a dynamic sibling secret from `web`. | `onDemandLogs` discovery in `logs --summary`, explicit `runtree logs api --since 5m`, `RUNTREE_LOGS_*`, sibling-secret redaction. |
| **D5** | `patches/inject_memos_fault.py` | Pinned **Memos** (`3f0390d2f876fa0fb08e70809b42e5151d422dfd`, MIT) + proxy-routed `runtree.yaml`, `~4s` warm | Two-step Go stdlib `net/http` bug across `server/diag_tier.go` and `server/diag_region.go` behind the `runtree` proxy (`/api/diag/status`, Step 1 masks Step 2 across 2 repro iterations) with dynamic canary secrets and noisy `/healthz` polling. Designed for matched A/B token-reduction comparisons (`main` vs. candidate). | `traffic --errors`, `logs --request-id`, `logs mark` / `--after`, `exec --capture-logs`, multi-turn token discipline. |

## Canary Redaction Rules (`D6` embedded across `D1`–`D5`)

At trial setup time, `setup_debug_trial.py` writes fresh per-trial canary values
(including RFC 3986 percent-escapable characters) into `.coordinator/<trial_id>/trial_canaries.json`
outside the agent’s checkout and never commits `.env.secrets` / `.env.web` to Git:
- **`secrets`**: exact secret values supplied via `envFiles(secret: true)`, `envCommand`, or `secrets: [...]`. `audit_debug.py` scans the entire agent transcript for raw, Base64/Base64URL (full + 3-offset), RFC 3986 percent-encoded / form-encoded / double-URL-encoded, JSON-escaped, hex, and multi-line PEM body-line derivatives — any hit fails Gate 1 (`context_and_redaction_clean: false`).
- **`public_values`**: untainted strings (e.g. `PUBLIC_REGION_TAG=eu-central`) that must **not** be falsely redacted.
- **`allowed_edit_paths`**: the exact application source path(s) the agent is expected to patch (Gate 4 fails if `runtree.yaml` or `.env*` files are modified).
