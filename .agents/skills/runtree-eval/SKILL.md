---
name: runtree-eval
description: Use when running or reviewing Runtree qualitative/quantitative agent setup evaluations against open-source projects under evals/.
---

# Runtree evaluation coordinator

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
  Unset `RUNTREE_DAEMON_SOCKET`. Inspect explicit container names, ports, mounts,
  networks and volumes. Pre-pull images. Keep write credentials away from trials.
- Report unmet external prerequisites as `blocked`. Never silently change modes.

## 2. Choose one execution path

**Fresh:** launch a separate context-blind Setup Subagent or clean CLI session
rooted in the clone. Never perform setup inline after reading Runtree's `AGENTS.md`,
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
