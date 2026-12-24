# runtree debug evaluation reviews

Record cross-trial findings from `evals/debug/reports/` as `NNN-short-title.md`
(e.g. `001-logging-adoption-pilot.md`), focusing on:

1. Which observation primitives agents adopt organically in `guided` vs. `cold` mode.
2. Token-footprint and time-to-fix deltas in matched A/B comparisons (`main` vs. candidate).
3. Any canary redaction leaks, false positives, or `runtree` bypass behavior.
4. Actionable improvements to `SKILL.md`, `AGENTS.md`, `prompt debug`, CLI `--help`, or error hints.
