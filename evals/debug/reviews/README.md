# runtree debug evaluation reviews

Record cross-trial findings from `evals/debug/reports/` as `NNN-short-title.md`
(e.g. `001-logging-adoption-pilot.md`), focusing on:

1. Which observation primitives agents adopt organically in `guided` vs. `cold` mode.
2. Token-footprint and time-to-fix deltas in matched A/B comparisons (`main` vs. candidate).
3. Any canary redaction leaks, false positives, or `runtree` bypass behavior.
4. Actionable improvements to `SKILL.md`, `AGENTS.md`, `prompt debug`, CLI `--help`, or error hints.

## Completed debug reviews

| Review | Date | Commit | Trials Covered | Highlights |
| --- | --- | --- | --- | --- |
| [001-logging-adoption-pilot.md](001-logging-adoption-pilot.md) | 2026-12-25 | `8e6f94a` | 10 (`D1`–`D5` `guided` + `cold`) | `10/10` pass (`40/40` gates), `0` canary leaks, `7.8/8` `guided` vs. `6.2/8` `cold` rubric, `-41.7s` on `D5` Memos, P0 `audit_debug.py` `env -u` parser bug |

