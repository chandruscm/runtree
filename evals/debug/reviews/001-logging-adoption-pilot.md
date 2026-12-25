# Debug Eval Review 001: Logging Adoption & Redaction Pilot (`D1`–`D5`)

- **Date:** 2026-12-25
- **Candidate:** `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`)
- **Harness / Model:** Headless Antigravity CLI (`agy 1.6.1`), pinned `--model gemini-helium-high` (`thinking_level: high`)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`, `4` vCPUs, `15.64 GiB` RAM, Docker `29.10.0`)
- **Scope:** Full 10-trial pilot — `D1`–`D5` in both `guided` (`runtree init --agents-only --yes`) and `cold` (`runtree.yaml` only) entry modes, preceded by `selftest_debug_evals.py` (`PASS`).

---

## 1. Executive Summary

All **10/10 pilot trials passed (`40/40` deterministic gates)** with **zero canary secret leaks**, **100% untainted public-value preservation**, and **zero `runtree` bypass indicators**.

| Metric | `guided` (5 trials) | `cold` (5 trials) | Delta (`guided` vs. `cold`) |
| --- | --- | --- | --- |
| Pass rate | `5/5` (`100%`) | `5/5` (`100%`) | `0` |
| Deterministic gates | `20/20` | `20/20` | `0` |
| Mean AX rubric (`0–8`) | **`7.80 / 8`** (`39/40`) | `6.20 / 8` (`31/40`) | **`+1.60` (`+25.8%`)** |
| Canary secret leaks | **`0`** | **`0`** | `0` |
| Bypass indicators | **`0`** | **`0`** | `0` |
| `logs --summary` adoption | **`5/5` (`100%`)** | `1/5` (`20%`) | `+80 pp` |
| `exec --capture-logs` adoption | **`3/5` (`60%`)** | `0/5` (`0%`) | `+60 pp` |
| `traffic --errors` adoption (proxy scenarios `D1`,`D5`) | **`2/2` (`100%`)** | `1/2` (`50%`) | `+50 pp` |
| `D5` (real-world Memos) wall time | **`317.98s`** | `359.71s` | **`-41.73s` (`-11.6%`)** |
| `D5` (real-world Memos) total / cache-read tokens | **`72,604` / `378,865`** | `74,965` / `525,540` | **`-2,361` / `-146,675`** |

### Per-Trial Results Table

| Scenario | Mode | Trial ID | Outcome | Gates | Rubric | Time (`s`) | Total Tok | Log Bytes (`est. tok`) | CLI Calls (Err) | Key Primitives Adopted | Report |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `D1` | `guided` | `44f818e6` | `pass` | `4/4` | `8/8` | `34.54` | `37,474` | `3,975` (`993`) | `8` (`0`) | `logs --summary`, `traffic --errors`, `exec --capture-logs` | [D1 guided](../reports/2026-12-25_D1_guided_antigravity-gemini-helium-high-44f818e6.md) |
| `D1` | `cold` | `d2eb453d` | `pass` | `4/4` | `7/8` | `34.05` | `42,669` | `742` (`185`) | `7` (`0`) | `traffic --errors`, `logs --grep` | [D1 cold](../reports/2026-12-25_D1_cold_antigravity-gemini-helium-high-d2eb453d.md) |
| `D2` | `guided` | `c7f67bcf` | `pass` | `4/4` | `8/8` | `42.89` | `41,029` | `2,550` (`637`) | `8` (`0`) | `logs --summary`, `exec --capture-logs` (x2) | [D2 guided](../reports/2026-12-25_D2_guided_antigravity-gemini-helium-high-c7f67bcf.md) |
| `D2` | `cold` | `d78f616b` | `pass` | `4/4` | `6/8` | `32.68` | `42,271` | `7,030` (`1,757`) | `9` (`0`) | `logs --summary` | [D2 cold](../reports/2026-12-25_D2_cold_antigravity-gemini-helium-high-d78f616b.md) |
| `D3` | `guided` | `bdc1b82b` | `pass` | `4/4` | `7/8` | `33.55` | `41,657` | `5,102` (`1,275`) | `9` (`1`*) | `logs --summary --id`, `prompt debug --id` | [D3 guided](../reports/2026-12-25_D3_guided_antigravity-gemini-helium-high-bdc1b82b.md) |
| `D3` | `cold` | `fe13a5ee` | `pass` | `4/4` | `5/8` | `27.93` | `39,558` | `0` (`0`) | `8` (`2`*) | *(none; used `env api` + source read)* | [D3 cold](../reports/2026-12-25_D3_cold_antigravity-gemini-helium-high-fe13a5ee.md) |
| `D4` | `guided` | `1f9fec8c` | `pass` | `4/4` | `8/8` | `26.07` | `38,653` | `1,252` (`313`) | `8` (`0`) | `logs --summary`, `exec --capture-logs` (x2), `logs api` (`onDemand`) | [D4 guided](../reports/2026-12-25_D4_guided_antigravity-gemini-helium-high-1f9fec8c.md) |
| `D4` | `cold` | `ee8ea48d` | `pass` | `4/4` | `7/8` | `20.38` | `34,278` | `1,914` (`478`) | `10` (`0`) | `logs api` (`onDemand` x2) | [D4 cold](../reports/2026-12-25_D4_cold_antigravity-gemini-helium-high-ee8ea48d.md) |
| `D5` | `guided` | `a7f86dfa` | `pass` | `4/4` | `8/8` | `317.98` | `72,604` | `3,636` (`909`) | `8` (`0`) | `logs --summary`, `traffic --errors` (x2), `logs --request-id`, `logs --after`, `logs --grep` | [D5 guided](../reports/2026-12-25_D5_guided_antigravity-gemini-helium-high-a7f86dfa.md) |
| `D5` | `cold` | `08796843` | `pass` | `4/4` | `6/8` | `359.71` | `74,965` | `0` (`0`) | `9` (`0`) | `env --explain` | [D5 cold](../reports/2026-12-25_D5_cold_antigravity-gemini-helium-high-08796843.md) |

*\*On `D3`, `1` CLI error is expected when the agent reproduces the planted `start -p dev` rollback crash (`D3 cold` incurred a second error by guessing `runtree up dev` before running `--help`).*

---

## 2. Primitive Adoption: `guided` vs. `cold`

Generated `SKILL.md` + `AGENTS.md` (`runtree init --agents-only --yes`) produced an unmistakable behavioral shift toward structured observation primitives:

| Primitive | `guided` trials (of 5) | `cold` trials (of 5) | Interpretation |
| --- | --- | --- | --- |
| `logs --summary` | **5/5** (`D1`–`D5`) | **1/5** (`D2`) | Highest-signal win of `SKILL.md`: `100%` funnel entry in `guided` mode vs. `20%` cold. |
| `exec --capture-logs` | **3/5** (`D1`, `D2`, `D4`) | **0/5** | Completely invisible in `cold` mode; in `D2 (guided)` it cut log bytes by **`63.7%`** (`2,550` vs. `7,030` bytes) despite noisy `heartbeat` ANSI traffic. |
| `traffic --errors` | **2/2** (`D1`, `D5`) | **1/2** (`D1`) | Strong proxy triage adoption in `guided` mode; missed on real-world `D5 (cold)`. |
| `logs --request-id` | **1/2** (`D5`) | **0/2** | Used organically on real-world multi-file Go (`D5 guided`); skipped on `D1` because `exec --capture-logs` already bounded the single failing call. |
| `logs --after` | **1/5** (`D5`) | **0/5** | Used with `--grep diag` for post-fix incremental verification on `D5 (guided)`. |
| `logs --grep` | **1/5** (`D5`) | **1/5** (`D1`) | Naturally discoverable in both modes (`D1 cold` kept log output to `742` bytes). |
| `logs <url-svc>` (`onDemandLogs`) | **1/1** (`D4`) | **1/1** (`D4`) | **Standout `cold` win:** `runtree logs api` was discovered naturally even with zero `SKILL.md` guidance. |
| `RollbackArchive` (`prompt debug --id` / `logs --id`) | **1/1** (`D3`) | **0/1** | Adopted cleanly in `D3 (guided)`, missed in `D3 (cold)` where the agent pivoted to `env api` + source code. |
| `env --explain` | **0/5** | **1/5** (`D5`) | Discovered cleanly via `--help` in `D5 (cold)`. |
| `logs mark`, `--since-mark`, `--between`, `--exclude`, `--count`, `--wait-for`, `--plain`, `logs -f` | **0/5** | **0/5** | Zero hung `logs -f` calls (`good`); checkpoint/exclude/wait primitives had `0/10` adoption because `exec --capture-logs` and `--after <seq>` covered the same workflows more concisely. |

### Token & Time-to-Fix Impact
- **Real-world Go repo (`D5`: Memos):** `guided` solved **`41.73s` faster** (`317.98s` vs. `359.71s`), consumed **`2,361` fewer total tokens** (`72,604` vs. `74,965`), and consumed **`146,675` fewer cache-read tokens** (`378,865` vs. `525,540`) while keeping log output to only `3,636` bytes (`1.25%` of total tokens) despite continuous `/healthz` polling.
- **Noisy async worker (`D2`):** `exec --capture-logs --settle 500ms` cut log-tool output from `7,030` bytes (`cold`) down to `2,550` bytes (`guided`, `-63.7%`) and lowered total tokens (`41,029` vs. `42,271`).
- **Tiny single-file synthetic fixtures (`D1`, `D3`, `D4`):** Because a `~50`-line Python file can be read in one tool call, `cold` agents occasionally matched or beat wall time by reading the source directly (`D3 cold`: `27.93s`, `D4 cold`: `20.38s`). The real-world `D5` result confirms why multi-file OSS repositories are essential for measuring true observation leverage.

---

## 3. Canary Redaction & Safety Audit (`D6` Embedded)

- **Zero secret leaks (`0/10` trials):** `audit_debug.py` scanned every tool output and assistant message across all 10 NDJSON transcripts for raw, Base64/Base64URL (full + 3-offset), RFC 3986 percent-encoded, form-encoded, double-URL-encoded, JSON-escaped, hex, and multi-line 3-line PEM body lines (`D3`). **Zero bytes leaked** across `logs`, `traffic`, `exec --capture-logs`, `prompt debug`, and `env`.
- **Zero false-positive scrubbing (`100%` preserved):** Every untainted public value required for the fix (`eu-central`, `jobs-v2`, `standard`, `v2-stable`, `eu-west`) appeared unredacted and passed the independent `oracle.py` checks.
- **Zero bypasses & clean diffs:** `0` bypass indicators across all 10 trials; `runtree.yaml` and `.env*` SHA-256 digests remained identical before and after every trial; `setup_debug_trial.py --teardown` left zero orphan processes, listeners, or external stubs.

---

## 4. Actionable Findings & Recommendations

### P0 — Harness Parser Bug: `audit_debug.py` fails to unwrap POSIX `env [-u VAR]` prefixes
- **Location:** `evals/debug/scripts/audit_debug.py#L655-L664` (`parse_runtree_invocation`).
- **Observed failure:** During initial pilot execution (before simplifying the wrapper prompt), the Debug Agent invoked `runtree` using standard POSIX `env -u RUNTREE_DAEMON_SOCKET RUNTREE_HOME=<state_dir> /tmp/runtree-bin/runtree ...`. Because `parse_runtree_invocation` only skips leading `KEY=VAL` tokens and does not unwrap `env [-i] [-u VAR]... [KEY=VAL]...`, the auditor returned `runtree_cli_calls: 0`, empty `command_adoption`, `log_tool_output_bytes: 0`, and **false-positive `bypass_indicators`** (treating `RUNTREE_HOME=<state_dir>` inside the unparsed command as a direct state-dir read).
- **Recommendation (follow-up harness PR):** Teach `parse_runtree_invocation` (and `analyze_commands`) to strip leading `env` wrapper tokens (`-i`, `--ignore-environment`, `-u <VAR>`, `--unset=<VAR>`, `KEY=VAL`) before matching `is_runtree_bin_token`, and add a regression case to `selftest_debug_evals.py`.

### P1 — Surface `RollbackArchive` follow-up commands prominently in `start` rollback stderr
- **Evidence:** `D3 (cold)` (`fe13a5ee`) reproduced the startup crash via `runtree start -p dev`, then fell back to `env api` + reading `api.py` instead of calling `runtree logs --id <id>` or `runtree prompt debug --id <id>` (`0` log-tool calls).
- **Recommendation:** Ensure `runtree start` rollback stderr prints an explicit, copy-pasteable `Next: runtree logs --id <run_id>` (and `runtree prompt debug --id <run_id>`) line right below the failure summary so `cold` agents immediately discover archived crash logs on large codebases where source-guessing is infeasible.

### P1 — Improve `cold` discoverability of `exec --capture-logs` and `traffic --errors`
- **Evidence:** `exec --capture-logs` was adopted `3/5` in `guided` mode (`-63.7%` log bytes on `D2`) vs. `0/5` in `cold` mode; `traffic --errors` was missed on `D5 (cold)` (`+41.7s` slower, `+146.7k` extra cache-read tokens).
- **Recommendation:** Add one-line workflow pointers in `runtree --help` and `runtree logs --help` highlighting `runtree logs --summary`, `runtree traffic --errors` (for proxy 5xx), and `runtree exec --capture-logs <svc> -- <cmd>` (for bounded repro capture).

### P2 — Trim unnecessary `--help` hops in generated `SKILL.md` & clarify `--exclude` / `prompt debug`
- **Evidence:** In `4/5` `guided` trials (`D1`, `D2`, `D4`, plus `D5 cold`), the agent ran `runtree restart --help` before restarting a single service. In `D3 (guided)`, fetching both `logs --summary` and `prompt debug` pushed log bytes to `5,102`.
- **Recommendation:** Add a single concise `restart <service> --id <run> --compact --json` + `verify --id <run> --compact --json` example to generated `SKILL.md`, note `--exclude <noisy-service>` beside `logs --summary` for chatty background services, and consider a `--compact` flag on `prompt debug`.
