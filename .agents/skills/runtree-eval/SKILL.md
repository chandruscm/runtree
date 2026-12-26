---
name: runtree-eval
description: Use when running or reviewing runtree qualitative/quantitative agent setup and day-2 debug evaluations under evals/.
---

# runtree evaluation coordinator

Read `evals/README.md`, `evals/PROJECTS.md`, `evals/reports/TEMPLATE.md`
and `evals/reports/README.md`. These are coordinator-only materials.

## Reviewing collected reports

- Follow `evals/reviews/README.md`. From the repository root run
  `cargo run --locked -q -p runtree-core --example check_evals -- --unprocessed`.
  Unless the user requests a specific scope, audit only the listed files and
  stop if the queue is empty. Report validation errors separately.
- Check the evidence, frontmatter and redaction against the protocol. Compare
  findings with prior reviews. Cite recurrences and changes; count each trial
  once. Previously processed reports remain available for explicit comparisons.
- When recording a review, add the review document and its **Processed** links
  together. Leave trial files intact. Run
  `cargo run --locked -q -p runtree-core --example check_evals` and report
  outstanding trials. A discussion alone leaves the queue unchanged.

## 1. Define and prepare the job

- Select `fresh` or `replay`, candidate binary, project, revision policy,
  scenario, deadline and delivery channel. Defaults: fresh, pinned, standard.
  Choose any comparison baseline before observing results.
- Check host capacity, Git worktrees, PTYs, sockets, networking, pinned tools,
  Docker if needed, session isolation and durable report delivery.
- Record the building checkout's SHA and dirty status, absolute `RUNTREE_BIN`,
  version and digest. Pin the target in `evals/workspaces/` and record its SHA.
- Allocate a unique trial ID, isolated `RUNTREE_HOME` and `COMPOSE_PROJECT_NAME`.
  Unset `RUNTREE_DAEMON_SOCKET`. Confirm neither `/etc/runtree/config.yaml` nor
  `$HOME/.runtree/config.yaml` exists on the host during standard setup/debug
  runs (machine-policy scenarios like `D10` isolate `$HOME` per trial). Inspect
  explicit container names, ports, mounts, networks and volumes. Pre-pull
  images. Keep write credentials away from trials.
- Report unmet external prerequisites as `blocked`. Never silently change modes.

## 2. Choose one execution path

**Fresh:** launch a separate context-blind Setup Subagent or clean CLI session
rooted in the clone. Never perform setup inline after reading runtree's `AGENTS.md`,
source or evaluation material. Limit repository access to the target checkout.

1. Generate `"$RUNTREE_BIN" prompt setup` inside the clone. Send only the exact
   prompt, paths, isolation settings and confinement rule. Time through explicit
   live selections and the workflow question. Author only `runtree.yaml`.
2. Send the exact Turn 2 catalog quote as the simulated developer. Time through
   preset verification and handoff. Audit initial context and tool history.
   Classify contaminated or unauditable trials as `invalid`.

**Replay:** use `fixture_report` for the reviewed passing report's exact target
SHA, prerequisites, selection and secret-free YAML. Verify its digest. Reserve
`baseline_report` for an optional comparison to another replay. Skip setup
turns and rubric. Use null for setup-only metrics. Never edit the configuration.

## 3. Verify independently and preserve the result

1. Audit HEAD, Git diffs, new files, existing env files, safety and `explain`.
2. Time a stopped primary start. After five seconds check status, nonempty
   passing `verify` results and the independent catalog oracle.
3. Keep main running. Time `wt new eval-wt-2` plus `start -w eval-wt-2`.
   Compare IDs, PIDs, ports, mutable storage and sharing. Probe both checkouts.
   Run any requested scenario outside the standard timers.
4. Preserve safe YAML. Even on failure release owned processes, containers,
   daemon and worktrees. For untrusted configurations follow Gate 4's hook-free
   cleanup path; `wt rm --force` still runs hooks. Verify no leftovers and
   extract metrics before removing state.

Use the template for every attempt. Record evidence, gaps, exact counts or null,
and matched comparison results. Redact secrets and personal paths. Keep third-party
source out. Write the uniquely named file under `evals/reports/`. For parallel
jobs let one collector update the index. Start each row with `—` in **Processed**.
Return a durable file or patch from cloud jobs and confirm delivery.
Commit, push or open a PR only when authorized.

## Remote Linux environment setup

On an Ubuntu/Linux remote VM (such as Antigravity Remote Agents), bootstrap the
pinned catalog toolchains, oracle CLIs, non-interactive `PATH` guard and
Rule-0 helper scripts with the opt-in setup script:

```sh
bash scripts/eval-env-setup.sh --all   # or --tier 1 --tier 2, --base-only
bash scripts/eval-env-setup.sh --check
```

- Run `scripts/eval-env-setup.sh` only when executing evaluations; keep regular
  development sessions free of multi-ecosystem eval toolchains.
- The script installs Rule-0 helpers in `$HOME/.local/libexec/runtree-eval/`
  (`build_runtree.sh`, `run_agy_turn.sh`, `audit_agy.py`) and never writes
  `runtree` rules or skills into `$HOME/.gemini/`.
- For headless Antigravity CLI setup agents (`agy -p --model <model>
  --output-format stream-json`), verify `agy login --status` first (pausing
  once for `agy login --no-browser` if signed out), build the clean candidate
  binary via `$HOME/.local/libexec/runtree-eval/build_runtree.sh <sha>`, and
  clone targets under `/tmp/eval-work/<trial_id>/<project>` (outside the
  `runtree` checkout so hierarchical discovery never loads `runtree/AGENTS.md`
  or `.agents/skills/runtree-eval/`).
- Do not pre-pull all Docker images during environment bootstrap. Pre-pull per
  project during untimed Phase 0 and run `docker system prune -af --volumes`
  between heavy Tier 3/4 trials to keep disk space healthy.

## Branch and PR convention

- Name evaluation branches `eval/<short-name>` (for example,
  `eval/round-2-<short-sha>` for evaluation runs or `eval/remote-env-setup` for
  evaluation tooling).
- Keep evaluation archive PRs (`evals/reports/` and `evals/reviews/`) separate
  from `runtree` runtime source changes.
- On long sequential runs, write and validate each report with `check_evals`
  right after Gate 4 and push per-tier checkpoint commits on the `eval/<name>`
  branch before adding the final cross-report review.
- Follow `.github/PULL_REQUEST_TEMPLATE.md` when opening the PR, include a
  concise trial summary table and `check_evals` output, and confirm CI archive
  checks pass.

## Day-2 debug evaluations (`evals/debug/`)

To evaluate whether coding agents adopt `runtree`'s logging, correlation,
checkpointing, on-demand remote logs, and provenance-only redaction during
day-2 debugging, follow `evals/debug/README.md` and `evals/debug/SCENARIOS.md`.

- Provision isolated Rule-0 checkouts outside the `runtree` repository with
  `evals/debug/scripts/setup_debug_trial.py` (`--mode guided` or `--mode cold`).
- Audit completed transcripts, canary redaction, command adoption, minimal diff,
  and independent oracles with `evals/debug/scripts/audit_debug.py`.
- Verify the debug harness itself with
  `python3 evals/debug/scripts/selftest_debug_evals.py --runtree-bin "$RUNTREE_BIN"`.


