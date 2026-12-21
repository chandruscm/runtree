# Review 003 · Full-stack development workflows

Two findings warrant priority fixes. Verification can report success for a
failed deployment by contacting another checkout. A dry run can print an
application key. Both reproduced with small, disposable fixtures.

## Reports processed

- [ko01](../reports/2026-12-20_koel_codex-cli-gpt-6-1-terra-ko01.md) — Koel, fresh, partial at Gate 3
- [pn01](../reports/2026-12-20_paperless-ngx_codex-cli-gpt-6-1-terra-pn01.md) — Paperless-ngx, fresh, fail at Gate 2
- [gh01](../reports/2026-12-20_ghost_codex-cli-gpt-6-1-terra-gh01.md) — Ghost, fresh, fail at Gate 2
- [kf01](../reports/2026-12-20_kafbat_codex-cli-gpt-6-1-terra-kf01.md) — Kafbat, fresh, fail at Gate 2

## Evidence and limits

Four pinned standard trials used a clean local `234ca06` release, Codex
CLI 0.165.0 and `gpt-6.1-terra` at default thinking. Each used a fresh
conversation, clone, home and state directory. I audited both turns,
usage, command history, configuration digests, source changes, live probes
and cleanup. I stopped each setup daemon before timing the unchanged
default configuration. Prepared data and installed dependencies remained.

All four passed source and configuration review and teardown. Only Koel
passed the primary workflow. None demonstrated two working checkouts.
Ghost never started; Kafbat retained two of three runners, so its linked
attempt tested contention against a degraded main. The scores reflect
the delivered setups, including application-specific failures. There is
one observation per project and no matched baseline. The independent
fixtures below do not add trials.

## Findings and proposed priorities

### P0 · Check endpoint ownership before verification

In `pn01`, `start -w eval-wt-2` correctly rejected a fixed port owned by
main. The full linked verification failed only on the unresolved frontend.
The backend check passed. Run by itself, it returned exit 0 with the failed
linked deployment's ID and the address of main's sole listener.

I reproduced this with a disposable HTTP server and a single fixed port.
After the linked conflict, only main was active. `verify -w` returned 1/1
for the linked ID. The request appeared in main's file with main's PID.
`verify --id` for that same linked ID returned `RUN_NOT_FOUND`. After main
stopped, `verify -w` failed.

[Review 002](002-first-tier-batch.md) found invalid placeholder URLs. Here
the URL was valid and the wrong process answered. Before the
[verify dispatch](../../crates/runtree-cli/src/main.rs#L3616), require
evidence that a managed endpoint belongs to the target, including legitimate
shared owners. Preserve checks for declared external endpoints and retained
runs. Test both unresolved ports and ports owned solely by another run.
Neither case should issue a request or suggest an unusable retry ID.

### P0 · Keep generated keys out of previews

`ko01` printed a newly generated disposable `APP_KEY` in the effective
environment of `start --dry-run --text`. The agent moved the file read
into the launch command and rotated the key. Neither value appears in the
report. The first value did reach the setup session. No production keys
were used.

A separate fixture returned five distinct inert markers from one dotenv
`envCommand`. Both text and JSON dry runs displayed `APP_KEY` and
`PUBLIC_LABEL`. Neither displayed the `API_KEY`, `SIGNING_KEY` or
`APP_SECRET` markers. [Redaction](../../crates/runtree-protocol/src/redact.rs)
classifies names before tracking values. Cover the missing name and test
direct and renamed values in previews, diagnostics and logs. Document the
limits of automatic detection. Decide how authors can reliably protect
opaque names while retaining useful diagnostics for public settings.

### P1 · Show which checkout satisfied a prerequisite

In `ko01`, `doctor --services -w eval-wt-2` reported a healthy dependency
file. The same file was missing where PHP required it. An independent
fixture used `file: required` and `command: test -f required` in one
environment. Both failed when neither checkout had the file and passed
when the linked checkout had it. With the file in main alone, only the file
check passed. Invoking doctor inside the linked tree gave the same result.
A linked process requiring the file exited during startup.

[The relative file check](../../crates/runtree-cli/src/main.rs#L6104)
accepts either location. The schema mentions both bases. Report which
location matched and teach the command form when the target needs its own
copy. Preserve support for repository-wide inputs. Koel still needs a way
to prepare the dependencies in each new checkout.

### P1 · Explain what can stop a launch

In `gh01`, the agent relied on a prerequisite whose command was `false`
to stop a launcher using fixed Compose names. The preview called out
unchecked prerequisites. Live start still executed the launcher. No
containers were observed, and the final YAML exits unconditionally before
reaching that launcher. A separate config-only overlay resolved prefixed
names. A working Ghost deployment remains unproven.

In an independent fixture, doctor returned `PREREQUISITE_FAILED` and
start still created a marker and reached readiness. Adding a failing
`beforeStart` task to that service produced `TASK_FAILED` before the
marker was created. Both previews succeeded. Document this distinction in
authoring, verify and preview output. `beforeStart` runs after dependencies;
put safety checks before the first side effect they must prevent.

### P1 · Test the requested workflow through the browser

In [Review 001](001-initial-pilots.md), Memos returned a placeholder.
`pn01` went further: Angular rendered and authenticated PDF indexing worked.
Chrome could not read settings from the API because the frontend's actual
origin was missing from the allowlist. Check a representative request in
a browser, or test the same origin and response headers directly. The
separate text thumbnail failure depended on a missing Linux font. Two
successful PDF probes establish that ingestion worked for that format.
They do not measure OCR accuracy.

In `kf01`, the frontend passed readiness, then exited. Kafka and the API
agreed on the advertised listener and delivered an independently published
marker. Those checks isolated the failure to the dashboard workflow.
Keep checking process state after readiness and require an actual browser
interaction when the requested capability is visual.

### Recurring issues

- `ko01`, `gh01` and `kf01` extend Review 002's pending-start finding.
  Logs, stop and even `status --id` rejected IDs visible in active status.
  Keep early log access and safe cancellation a priority.
- All three repeated failed searches for preset guidance. Ghost also tried
  `prerequisites` and top-level `--schema`. Route these lookups to the
  machine access section of `verify`, composition and `RuntreeConfig`.
  Both `pn01` and `kf01` recovered from comma-separated `inspect diff`
  choices after checking help. Show whitespace-separated pairs in the error.
- Fixed names and ports remain a problem across checkouts. Unlike LibreChat
  in Review 002, `kf01` hit a conflict before replacing main. The
  [port hint](../../crates/runtree-daemon/src/pty_manager.rs#L478)
  recommended removing `route.appPort` on a broker that only declared
  `ports.kafka`. Identify the actual named port and show how to derive its
  publication and advertised address from the same allocation.

## Decisions and follow-up

- Keep all four outcomes and approve no replay fixtures. Ghost's explicit
  exit and Kafbat's broken dashboard are measured setup failures. No host
  restriction was demonstrated that prevented a valid trial.
- Prioritize regression tests for wrong-owner requests and key disclosure.
  Include controls for shared owners, external endpoints and public values.
  Keep runtime changes separate from this evidence.
- Repeat fresh trials after guidance changes. Check whether agents distinguish
  doctor checks from launch controls and verify browser access and new
  checkout preparation without coordinator repairs.
