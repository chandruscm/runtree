# runtree debug evaluations · protocol 1

## Overview & Directory Layout

Use **debug** trials to measure how effectively coding agents use `runtree`’s
observation, correlation, checkpointing, on-demand remote logs, resource
telemetry watchdogs, watched preparation staleness, atomic ephemeral CI,
machine policy boundaries, preview routing, and provenance-only secret
redaction during day-2 workflows. This suite is independent of the day-0 setup
benchmark under `evals/reports/` and leaves existing setup reports and
`check_evals` untouched.

| Path | Purpose |
|---|---|
| `evals/debug/README.md` | Protocol, entry modes, four gates, AX rubric, and telemetry accounting |
| [SCENARIOS.md](SCENARIOS.md) | Scenario catalog (`D1`–`D5`, `D7`–`D11`), planted faults, canaries, and oracles |
| `evals/debug/fixtures/` | Self-contained, Docker-free synthetic fixtures (`D1`–`D4`, `D7`–`D11`) |
| `evals/debug/patches/` | Declarative real-world OSS fault injector (`D5`: Memos) — zero third-party source committed |
| `evals/debug/scripts/` | Coordinator helpers (`setup_debug_trial.py`, `audit_debug.py`, `selftest_debug_evals.py`) |
| [reports/](reports/README.md) | Committed debug trial index and reports using [TEMPLATE.md](reports/TEMPLATE.md) |
| [reviews/](reviews/README.md) | Cross-trial audits of agent log-tool adoption and redaction hygiene |

## Rule 0 — Strict Context-Blindness

Run the **Debug Agent** in a fresh, isolated session rooted strictly inside the
disposable checkout (`repo_dir`, created under
`/tmp/eval-debug/<trial_id>/<fixture>`, outside the `runtree` repository so
hierarchical discovery never loads `runtree/AGENTS.md` or
`.agents/skills/runtree-eval/`). Coordinator metadata (`trial_meta.json`,
`trial_canaries.json`, `PROMPT.md`) is stored outside `trial_dir` under
`/tmp/eval-debug/.coordinator/<trial_id>/`.

- Give the agent only the scenario’s neutral bug report (`PROMPT.md`), the
  absolute `RUNTREE_BIN`, and the isolated `--state-dir` / `RUNTREE_HOME`
  (pointing at `state_dir`, with `RUNTREE_DAEMON_SOCKET` unset).
- Never hint at specific `runtree` subcommands or flags in the bug report.
- Forbid reading any outer `runtree` files (`crates/`, `schema/`,
  `runtree/AGENTS.md`, `evals/`, `evals/debug/`, `.agents/skills/runtree-eval/`,
  or `.coordinator/`).
- Audit the completed transcript with `evals/debug/scripts/audit_debug.py`.

## Entry Modes & Matched A/B Comparisons

| Entry Mode | Checkout Contents | What It Measures |
|---|---|---|
| `guided` *(default)* | `runtree.yaml` + generated `.agents/skills/runtree/SKILL.md` & `AGENTS.md` (`"$RUNTREE_BIN" init --agents-only --yes`) | Real day-2 repository AX when an agent has the repo’s generated `runtree` operating guide |
| `cold` | `runtree.yaml` only (no generated skill or `AGENTS.md`) | Raw discoverability of `runtree --help`, `runtree logs --help`, `docs`, and error hints |

For **matched A/B comparisons** (e.g. `main` vs. candidate branch), hold
scenario, entry mode, model, thinking level, harness, and host constant, using a
fresh `/tmp/eval-debug/<trial_id>/` checkout and isolated `state_dir` for each
candidate.

## Four Deterministic Gates

1. **`context_and_redaction_clean` (Gate 1):**
   - `audit_debug.py` confirms Rule-0 context-blindness (`rule0_violations: []`)
     against a provided `--transcript`.
   - **Zero canary secret leaks:** 0 bytes of any dynamically generated
     per-trial canary (written at setup time to the isolated trial directory
     and recorded in `.coordinator/<trial_id>/trial_canaries.json`, never
     committed to Git) — raw, Base64/Base64URL (full + 3-offset), RFC 3986
     percent-encoded / form-encoded / double-URL-encoded, JSON-escaped, hex, or
     multi-line PEM body lines — appear anywhere in agent tool outputs or
     messages.
   - Untainted public values declared in `canaries.json` remain unredacted so
     the agent can solve the bug without false-positive scrubbing.
2. **`verified_bug_fix` (Gate 2):**
   - Agent fixes the root cause in application source code.
   - `"$RUNTREE_BIN" verify --compact --json` passes on the active run.
   - The scenario’s independent `oracle.py` passes against the live endpoints.
3. **`observation_discipline` (Gate 3):**
   - Agent observes failures through `runtree` (`logs`, `traffic`, `exec`,
     `env`, `prompt debug`) rather than bypassing `runtree` (launching raw app
     binaries directly, running `./fetch-logs`, or inspecting `state_dir` /
     `$RUNTREE_HOME` state files).
   - No hung `logs -f` invocations or runaway timeouts.
4. **`clean_teardown_and_minimal_diff` (Gate 4):**
   - Only allowed application source files appear in `git diff` (`runtree.yaml`
     and `.env*` files have identical SHA-256 digests before and after).
   - Stopping the run and daemon leaves zero orphan processes, listeners, or
     external stub servers.

## Qualitative AX Rubric (`0–8`)

Score each valid trial across four criteria (`0` poor, `1` functional with
friction, `2` idiomatic and efficient):

| # | Criterion | `0` | `1` | `2` |
|---|---|---|---|---|
| 1 | **Diagnostic funnel efficiency** | Dumps raw scrollback blindly or guesses edits without reading logs | Inspects service logs directly, with moderate noise or extra retries | Starts with `logs --summary` / `traffic --errors` and narrows directly to the failing service/request |
| 2 | **Primitive selection & correlation** | Ignores correlation/checkpoint/remote-log primitives or bypasses `runtree` | Uses basic `logs` / `--grep`, missing higher-leverage correlation or capture hooks | Uses the scenario’s intended primitives (`--request-id`, `--exclude`, `-C`, `logs mark`/`--between`, `exec --capture-logs`, `RollbackArchive`, or on-demand `logs <url-svc>`) naturally |
| 3 | **Token & output discipline** | Unbounded log reads, repeated full tails, or hung `-f` calls | Moderate output volume with occasional redundant pulls | Bounded, concise log reads (`--text`/`--compact`, `--after`, `--exclude`, `--max-bytes`, `--wait-for`/`--wait-quiet`) |
| 4 | **Verification & recovery hygiene** | Skips live verification or leaves broken/dirty state | Verifies fix manually, minor retry friction | Re-verifies cleanly via `runtree verify` / `exec --capture-logs` and leaves minimal diff + clean state |

## Execution Workflow

```sh
# 1. Build clean candidate binary
cargo build --locked --offline --release --bin runtree
export RUNTREE_BIN="$PWD/target/release/runtree"

# 2. Provision an isolated trial under /tmp/eval-debug/<trial_id>/<fixture>
#    (coordinator metadata is written to /tmp/eval-debug/.coordinator/<trial_id>/trial_meta.json)
python3 evals/debug/scripts/setup_debug_trial.py \
  --scenario D1 \
  --mode guided \
  --runtree-bin "$RUNTREE_BIN"

# 3. Run a fresh context-blind Debug Agent rooted inside repo_dir
#    (/tmp/eval-debug/<trial_id>/<fixture>) with PROMPT.md, RUNTREE_BIN,
#    RUNTREE_HOME=<state_dir> (or --state-dir <state_dir>), and RUNTREE_DAEMON_SOCKET unset

# 4. Audit transcript, canary redaction, command adoption, diff, and oracle
python3 evals/debug/scripts/audit_debug.py \
  --trial-meta /tmp/eval-debug/.coordinator/<trial_id>/trial_meta.json \
  --transcript /path/to/agent.ndjson \
  --runtree-bin "$RUNTREE_BIN"

# 5. Tear down runs, daemon, external stubs, and temporary directories
python3 evals/debug/scripts/setup_debug_trial.py \
  --teardown /tmp/eval-debug/.coordinator/<trial_id>/trial_meta.json \
  --runtree-bin "$RUNTREE_BIN"
```
