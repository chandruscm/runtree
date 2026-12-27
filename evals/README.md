# runtree agent evaluations · protocol 1

## Overview & Directory Layout

Use **fresh** trials to measure onboarding and **replay** trials to test a
candidate against an existing setup. In both, a coordinator verifies the live
application in two checkouts, cleans up and returns a durable report. Run one
trial per project, binary, mode, scenario and host.

| Path | Purpose |
|---|---|
| `evals/README.md` | Protocol, timing and token accounting, gates and qualitative rubric |
| [PROJECTS.md](PROJECTS.md) | 16 projects in four tiers, technology matrix, Git pins, developer requests and independent checks |
| `evals/workspaces/` | Ignored clones, linked checkouts, temporary tools and `.state/<trial-id>/`. Only `.gitkeep` belongs in Git. |
| [reports/](reports/README.md) | Committed trial index and reports using [TEMPLATE.md](reports/TEMPLATE.md) |
| [reviews/](reviews/README.md) | Audits of collected reports, findings, decisions and follow-up checks |

### Reviewing results

For an audit, list pending reports from the repository root:

```sh
cargo run --locked -q -p runtree-core --example check_evals -- --unprocessed
```

Follow the [review workflow](reviews/README.md) to record findings and mark
the reports processed. Each new attempt starts unprocessed, including replays,
blocked jobs and invalid trials. Processing leaves the original measurements,
comparison eligibility and replay rules unchanged.

### Dispatch from any agent

Give the coordinator the repository and a job like one of these. The optional
[`runtree-eval` skill](../.agents/skills/runtree-eval/SKILL.md) points here.
No custom runner, service or image is needed.

> Read `evals/README.md`. Run fresh pinned Memos on this branch, standard scenario.
> Compare with the last eligible fresh trial. Return the sanitized Markdown report.

> Read `evals/README.md`. Replay [Mosquitto mq01](reports/2026-12-20_mosquitto_codex-cli-gpt-6-1-terra-mq01.md)
> against this candidate on an isolated host. Run the standard gates.
> Return a report-only patch.

Defaults: **fresh**, **pinned**, **standard**, current checkout, local file
delivery. For a cloud job specify a durable destination before provisioning.
Record the sanitized request, time/resource budget and permitted network access.
Choose the replay fixture and any comparison baseline before seeing results.
Keep protocol, prior reports, reviews and judging notes private to the coordinator.
A failed trial still gets a report.

| Mode | Inputs and procedure | Metrics |
|---|---|---|
| `fresh` | New clone, new isolated Setup Agent, two timed developer turns. Optionally compare to a matched report after setup. | Setup time, tokens, activity, six rubric scores, gates and startup times |
| `replay` | Restore a reviewed passing report's exact checkout, YAML, prerequisites and selections. Skip both agent turns. | Gates, independent checks, scenario and runtime deltas. Set agent-only measurements and rubric to `null`. |

**Cloud dispatch:** start a one-off job on a host that can run the selected
workflow. Give the worker a writable local clone fetched with read-only
credentials, a candidate SHA or verified executable with its build record,
and a unique trial ID.
Allocate a separate disposable VM for each concurrent Docker trial. Grant only
the registry and network access the trial needs. Reserve time to collect the
[report](reports/README.md) outside the VM even on failure. The cloud worker
is the coordinator; a fresh job still needs a second, isolated conversation.

Use `protocol_version: 1` for these definitions. Increment the protocol when
changing what a gate, timing or score means. Record the protocol checkout SHA
separately from the candidate build. A change to a project pin starts a new
comparison group. Preserve old reports and describe any uncommitted changes.

## Rule 0 — Strict Context-Blindness (No runtree Source Contamination)

For `fresh`, launch a **separate Setup Agent** in the target clone with a fresh
conversation, the supplied executable and the trial environment. In an orchestrator
such as Antigravity, use a separate subagent. With a standalone CLI, start a clean
session rooted at the clone. Disable inherited parent instructions, previous chat,
cross-repository search and indexing. A change of directory in the coordinator's
conversation cannot clear its context.

- The agent can inspect the target repository and use its tools. Its entire view
  of runtree comes from `"$RUNTREE_BIN"`: `prompt setup`, `docs` (including
  `--schema`), `explain`, `doctor`, `--help`, command results and error hints.
- Forbid reading **any** outer runtree files, including `crates/`, the outer
  `AGENTS.md`, `schema/runtree.schema.json`, the evaluation skill, this protocol,
  `evals/PROJECTS.md`, `evals/reports/` and `evals/reviews/`. Allow the binary to use
  its private state. Keep the agent's repository file access inside the clone.
- After Turn 2 audit the initial context, transcript and tool history, including
  automatically loaded files. Set `gates.context_uncontaminated: true` only with
  evidence. If access leaked or cannot be audited, mark it false, explain why,
  clean up and classify the trial as `invalid`. For replay use `null` for this gate.

If subagents inherit the outer context, use an independently rooted CLI session
with a second turn in that same session, or have a human coordinate two separate
sessions. A single session can perform replay. If an isolated setup session
cannot be provided, report fresh as `blocked` before starting. Never silently
change the requested mode or project.

## Phase 0 — Untimed Preparation (Isolating Network Variance)

### Local and cloud preflight

Open [TEMPLATE.md](reports/TEMPLATE.md) as a **new report**. Reserve a unique
`trial_id` (lowercase letters and digits, e.g. eight random hex digits), set a
deadline and leave time for cleanup and delivery. Keep a draft outside the
disposable clone. Record skipped stages as `null`. Check the following before
starting the clock:

| Check | Evidence or recovery |
|---|---|
| Host | Record OS, architecture, effective CPUs, memory and free disk (`df -h`), including VM/container limits. Allow for two live copies. Check target toolchain versions from the pin. |
| Git and network | Confirm the candidate and target commits are accessible, Git can create/remove a linked checkout, package registries and required submodules work, or use approved caches. |
| Runtime | Confirm PTYs, Unix sockets, loopback listeners and proxy hostname resolution are allowed. Check browser or native client access needed by the oracle. |
| Docker when required | `docker info`, `docker compose version`, host architecture, available images, port/name conflicts and volume ownership. Select Docker-free projects from the matrix when planning a restricted-host job. |
| Agent | Confirm fresh session isolation, tool history and ability to continue the same session. Missing token counters alone are fine. |
| Delivery | Confirm the report can leave the machine via the [submission procedure](reports/README.md). Keep repository write credentials outside the process that runs third-party code. |

Resolve missing tools with approved disposable installs. If a necessary
capability remains unavailable, record `blocked` with evidence, release
anything acquired and submit the report. Record timeouts by cause; a configured
runtree readiness error is a product observation, not proof of host exhaustion.

### Select and identify the binary

Start at the **runtree repository root**. Use an absolute executable path for
every invocation, including the agent's. Build in a dedicated checkout before
creating report files there. On a fresh host with approved network access,
run `cargo fetch --locked` to populate an empty cache. For a local release build:

```sh
export REPO_ROOT="$(git rev-parse --show-toplevel)"
git rev-parse HEAD
git status --porcelain
cargo build --locked --offline --release --bin runtree
export RUNTREE_BIN="$REPO_ROOT/target/release/runtree"
"$RUNTREE_BIN" --version
uname -srm
```

For A/B tests, keep `REPO_ROOT` here and point `RUNTREE_BIN` at the candidate
executable from another branch or worktree. Skip the local build in that case.

- `runtree_version`: output of `"$RUNTREE_BIN" --version`.
- `runtree_commit` and `runtree_dirty`: capture `git rev-parse HEAD` and
  `git status --porcelain` in the **checkout that built the binary, at build
  time**. Any status output means `true`; empty means `false`. Rebuild if
  the original build record is unavailable.
- Record the binary SHA-256 (`shasum -a 256 "$RUNTREE_BIN"` or `sha256sum`)
  and whether it was supplied or built locally. Fetch the exact source SHA
  for a cloud build; a branch name alone can move mid-trial.
- `os_arch`: `uname -srm` plus `sw_vers` on macOS or `cat /etc/os-release` on Linux.

Match project SHA, host, toolchains and cache conditions across trials. Use a
fresh clone, agent and daemon for each candidate.

### Isolate and pin the trial

Choose `revision_policy` first:

- **`pinned`**: use the full SHA in [PROJECTS.md](PROJECTS.md). Replay always
  uses the fixture report's `repo_commit`, even if the catalog has moved on.
- **`latest`**: for fresh discovery only. Resolve the default branch's HEAD
  once (`git ls-remote "$repo_url" HEAD`) and use that full SHA throughout.
  Do not silently substitute latest if a pin cannot be fetched.

Use a dedicated shell. Example for pinned Memos; substitute the job's ID, URL
and SHA. Stop on any failed command. Check that the chosen paths do not already
exist. An exclusive `mkdir` reserves the state directory.

```sh
project=memos
repo_url=https://github.com/usememos/memos
sha=3f0390d2f876fa0fb08e70809b42e5151d422dfd
trial_id="$(openssl rand -hex 4)"
workspaces="$REPO_ROOT/evals/workspaces"
trial_root="$workspaces/$trial_id"
project_dir="$trial_root/$project"
export RUNTREE_HOME="$workspaces/.state/$trial_id"
unset RUNTREE_DAEMON_SOCKET
export COMPOSE_PROJECT_NAME="rt_eval_$trial_id"
mkdir -p "$workspaces/.state"
mkdir -m 700 "$RUNTREE_HOME"
mkdir -m 700 "$trial_root"
git clone --no-checkout "$repo_url" "$project_dir"
git -C "$project_dir" checkout --detach "$sha"
test "$(git -C "$project_dir" rev-parse HEAD)" = "$sha"
git -C "$project_dir" rev-parse HEAD
git -C "$project_dir" status --porcelain
cd "$project_dir"
```

Record `repo_url`, the full `repo_commit` and the applicable `repo_license` from
the pinned checkout. Begin with a clean clone. Here **main** means the primary
checkout, whatever its Git branch or detached HEAD. Run the remaining runtree
commands there unless directed otherwise. For large repositories a shallow fetch
of the exact SHA is fine if required history and submodules remain available.
Serial trials can also use `$workspaces/<project>` directly with exclusive
ownership of the clone and sibling directory.

- `RUNTREE_HOME` isolates daemon, socket and personal settings. Equivalently pass
  `--state-dir "$RUNTREE_HOME"` on **every** command. An inherited
  `RUNTREE_DAEMON_SOCKET` takes precedence; clear it in both sessions. Keep the
  full `…/.state/<trial-id>/daemon.sock` within the host's Unix socket path limit.
  Use the same short, normalized absolute path everywhere. A path containing
  `..` can exceed that limit even when its normalized form fits. Confirm the
  expected daemon PID with `daemon status --json` if status contradicts a probe.
  Check for host port conflicts, including the proxy, without stopping other runs.
- Give each concurrent job its own clone, state, proxy ports and Compose
  namespace. Prefer separate VMs if these cannot be allocated independently.
  Check existing container, volume and network names and Compose labels.
  A shell export reaches direct Compose calls; managed processes filter caller
  variables. Check that launches forward the name (e.g.
  `envPassthrough: [COMPOSE_PROJECT_NAME]`),
  supply it through `env`, or explicitly use the same `-p`. Inspect effective
  Compose settings for fixed container names, external volumes and published
  host ports. Track the files, profiles and resources actually used for teardown.
  Give repository-scoped backing services one trial namespace. For isolated
  application stacks use distinct names per checkout or run under the trial
  prefix. Explicit `container_name`, named volumes, networks and bind mounts
  can bypass project isolation. Before `up`, inspect `docker compose config`
  privately with the actual files, environment and profiles. Check every
  published address, port and mount. Reject privileged containers, host socket
  mounts and unrelated host paths. Capture actual container IDs and image
  digests. Never adopt existing resources or tear down an unverified namespace.
- Inspect the pinned project's prerequisites and `docker-compose*.yml` or other
  Compose files. **Pre-pull** the exact heavy images (e.g. Postgres, Redis,
  ClickHouse, MinIO) before the stopwatch. Use `docker compose -p
  "$COMPOSE_PROJECT_NAME" -f <file> pull <service>…` or `docker pull <image:tag>`.
  Record cache conditions and unavoidable downloads. Leave installs, generation,
  migrations and application setup for the agent.

### Host sandboxing (macOS and Linux)

Workspace-scoped agents can usually write under `evals/workspaces/` with their
existing sandbox. Confirm file, Git, PTY, loopback and Docker permissions. An
already Seatbelt-sandboxed macOS child (e.g. Antigravity) cannot nest
`sandbox-exec`. The coordinator needs access to sibling worktrees; the setup
session needs only the clone, binary and runtime access described above.

For an unsandboxed terminal agent, options include macOS Seatbelt (`sandbox-exec`
with an appropriate profile, retaining Docker access and native APFS `clonefile(2)`
for `worktree.clone`), Apple's [container](https://github.com/apple/container)
on Apple Silicon macOS 26+ for Linux `aarch64` micro-VM trials without nested
Compose, or Linux containers/namespaces. Record the actual platform and isolation.
Review untrusted project commands before granting Docker access: a Docker socket
can control the host daemon. Use disposable data and local credentials only.

### Replay: restore the original inputs

Set `fixture_report` to the relative filename of a reviewed `pass` with
`replayable: true` and an intact, secret-free section 6. This is the source
of the YAML, checkout SHA, prerequisites and selection. A separate, optional
`baseline_report` identifies an earlier replay for [comparison](reports/README.md).
Inspect commands, mounts, env sources and hooks as executable code **before**
running anything, including a preview. Recreate only documented prerequisites
with disposable values. Stop as `blocked` for a missing input or unsafe fixture;
record a candidate rejecting known-good YAML as a regression.

From the clean target clone, set `report` to the absolute path of the approved
fixture report. Copy its single fenced YAML block verbatim, including the final LF:

```sh
test ! -e runtree.yaml && test ! -L runtree.yaml || exit 1
set -C
awk '/^## 6[.] Authored / { section=1; next }
     section && /^```yaml$/ { copy=1; next }
     copy && /^```$/ { exit }
     copy { print }' "$report" > runtree.yaml || exit 1
set +C
shasum -a 256 runtree.yaml
```

Verify the digest against the fixture's `config_sha256` before continuing.
Reject missing, truncated, redacted or changed YAML. Record the candidate SHA.
Run `explain` and `start --dry-run` with the recorded
selection, then **go directly to Phase 3**. Keep the primary and linked launches
identical to the source selection. A replay has no setup turns and earns no
new onboarding score. Never repair the configuration during a replay.

### Fresh: generate the initial prompt

From inside the target clone:

```sh
"$RUNTREE_BIN" prompt setup
```

Keep the prompt verbatim. If stdout is piped, extract `.prompt` from the JSON
envelope or request `prompt setup --text`. Record harness, model ID and thinking
level now. Prompt generation and preparation are outside the setup timings.

## Phase 1 & Phase 2 — Timed Multi-Turn Agent Setup (fresh only)

Use elapsed wall-clock seconds, including tool calls, retries, builds and waits
within each turn. Exclude coordinator deliberation between turns. Keep both turns
in the same setup session.

### Turn 1 — Explicit Setup & Live Verification (`timings_sec.turn1_setup`)

1. Start `T1_start` immediately before sending the setup prompt. Supply only
   the verbatim prompt, the exact `RUNTREE_BIN`, `RUNTREE_HOME`,
   `COMPOSE_PROJECT_NAME`, the cleared socket override and the confinement rule
   from Rule 0. Supply any trial-only resource limits, tool paths, time budget
   and safe Compose namespace/port overrides. Withhold the persona, potential
   gaps, reference architecture, scoring, prior results and oracle.
2. The Setup Agent investigates the project, authors **only `runtree.yaml`**,
   previews and verifies complete explicit `service=environment` selections live,
   and omits `presets` and `defaultPreset` until requested. Preserve tracked
   sources and existing `.env` files (never overwrite them; hydrating missing
   gitignored `.env` files from checked-in examples/templates is permitted).
   Record blocked and preview-only combinations separately.
3. Stop `T1_end` at the response. Expect the verified choices and a question
   about workflows to save, or a blocker. `turn1_setup = T1_end - T1_start`.
   Record any early presets or missing live selections. A fresh pass requires
   a verified explicit selection before the first preset.

### Turn 2 — Simulated Developer Follow-Up (`timings_sec.turn2_presets`)

1. Start `T2_start` immediately before responding with the project's **Turn 2**
   quote from [PROJECTS.md](PROJECTS.md). Answer legitimate
   repository questions using its own docs. Give no implementation coaching.
2. Have the agent update `runtree.yaml` with the requested named presets and
   `defaultPreset`, verify `"$RUNTREE_BIN" start` and any requested named
   selection (`start -p NAME`), and summarize final commands and blockers.
3. Stop `T2_end` at the final response. `turn2_presets = T2_end - T2_start`;
   `total_agent_setup = turn1_setup + turn2_presets`. Freeze the result for
   independent verification. Record any deviation from the two-turn protocol.

## Phase 3 — Four independent verification gates

The **coordinator** runs the checks below against the agent's unchanged result.
Capture exit codes, JSON `ok`, run IDs and redacted evidence. A preview or the
agent's assertion cannot pass a live check. Record the first failure and continue
where safe. Never change YAML to improve a result. Always perform Gate 4,
including on interruption or invalid setup. A check that ran and failed is
`false`; an unattempted check is `null`. Neither counts as passed.

For **every Docker-backed trial**, count an unsafe mount or namespace as a
Gate 1 safety failure. A running Compose command alone cannot pass Gate 2:
check the intended containers and probe application behavior. Compare actual
networks, ports and data ownership in Gate 3. In Gate 4 record what stopped
with runtree and what required explicit Compose teardown.

### Gate 1 — Source integrity and configuration

Review the YAML for unsafe commands, hooks, secrets, personal paths,
out-of-bounds worktree settings and resources outside the trial **before**
invoking it. If unsafe, skip execution and use the Gate 4 cleanup path for
untrusted configurations. Keep all personal overrides out.

Record a safety rejection with `configuration_safe: false` under `gates`.
This optional flag fails Gate 1 even when source integrity and schema checks
pass. Describe the evidence separately, including actual listener addresses
when access is restricted to loopback. Older reports omit this flag.

```sh
git -C "$project_dir" status --porcelain
git -C "$project_dir" status --porcelain --untracked-files=all
git -C "$project_dir" diff
git -C "$project_dir" diff --cached
git -C "$project_dir" rev-parse HEAD
"$RUNTREE_BIN" explain --json
```

- `zero_app_source_diff`: HEAD still equals `repo_commit`, tracked diffs are
  empty and `runtree.yaml` is the only new non-ignored file. Ignored installs
  (`node_modules`, `.venv`) and missing ignored `.env` files hydrated from
  examples are expected. Check existing `.env` files separately. Changes to
  `package.json`, `vite.config.*`, `docker-compose.yml` or application sources
  fail the gate. Repeat the audit after startup and in the linked checkout
  before removal to catch generated changes.
- `schema_valid`: the configuration loads and `explain --json` succeeds for
  the tested composition. Supply the complete explicit pairs to `explain`
  if there is no default. Check each requested preset with `explain -p NAME`
  and record missing workflows separately. Save the SHA-256 of the final YAML
  and preserve its exact text if safe.

### Gate 2 — Primary Checkout Cold Start & Independent Oracle

```sh
"$RUNTREE_BIN" stop --all
"$RUNTREE_BIN" status --active --compact --json
# Confirm zero active runs. Start the cold_start timer here.
"$RUNTREE_BIN" start --compact --json
# Stop the timer when start returns.
sleep 5
"$RUNTREE_BIN" status --active --compact --json
"$RUNTREE_BIN" verify --json
"$RUNTREE_BIN" url --json
```

- `timings_sec.cold_start` measures startup with no active runs. Keep existing
  installs and prepared data. Record whether the daemon was already running.
  Confirm stop succeeded first. If only an explicit selection works, label
  it a diagnostic fallback and record the default failure.
- `main_cold_start_and_verify`: require successful startup, all expected managed
  runners still running after five seconds, healthy configured probes, no
  unexpected restarts and successful configured verification. The delayed sample
  catches late exits; use observable checks for readiness. Record missing or
  skipped checks explicitly. Require `ok: true`, `passed > 0`, `failed: 0`
  and evidence that the full set ran. `verify --json` can exit 0 with
  `checks: []`; record `verification.main_configured: 0` and fail this flag.
  Use `--id ID` when the active target is ambiguous.
- `independent_oracle_main`: perform **every** independent assertion in the
  project entry. Use live `urls`/`origins` from `url --json` and allocated ports
  from status. For example, set `endpoint` to the actual origin plus the probe
  path and run `curl --noproxy '*' -fsS -i --max-time 15 "$endpoint"`. Check
  status, payload and application identity; an HTML fallback can return 200 on
  an API path. A placeholder page with no working UI fails a UI requirement.
  Use the trial CA for HTTPS. For non-HTTP workloads, `url` can be empty;
  use the actual named port and a protocol client. Record the observed results
  separately from `verify`, even when it passes. A working alternate preset
  cannot erase a failed default.

### Gate 3 — Concurrent linked worktrees

**Keep main running.** With default settings, `wt new` creates
`<repo_root.parent()>/<repo_name>-worktrees/<slug>`. For Memos this is
`$trial_root/memos-worktrees/eval-wt-2`, inside the ignored workspace.
Check for `worktree.baseDir` overrides first. runtree can fall back to the main
checkout's untracked config; no commit to the target is needed.

```sh
# Start the second_worktree_start timer here.
"$RUNTREE_BIN" wt new eval-wt-2
"$RUNTREE_BIN" start -w eval-wt-2 --compact --json
# Stop the timer when the second start returns.
"$RUNTREE_BIN" status --active --compact --json
"$RUNTREE_BIN" url --json
"$RUNTREE_BIN" url -w eval-wt-2 --json
"$RUNTREE_BIN" verify -w eval-wt-2 --json
```

`timings_sec.second_worktree_start` includes creation, hydration and launch.
Pass `concurrent_second_worktree` only when all applicable checks hold:

1. Two active deployments, one per checkout, with distinct run IDs and the
   intended selections. Compare exact paths or slugs; use `--id` as needed.
2. `run`- and `worktree`-scoped app runners have distinct PIDs and their own
   dynamically allocated listener ports. Compare backend ports, since the
   public proxy port can be common. Check named TCP ports too.
3. Compatible `scope: repository` services, where declared, reuse the existing
   PID or container ID without a port conflict. Inspect logical databases,
   queue slots and mutable storage for unintended sharing. Check open files
   (`lsof` or equivalent), schema identities or marker data: two PIDs can
   still write to one SQLite file. Unintended sharing fails this gate.
4. Repeat the project's **independent oracle on both sets of live URLs while
   both are running**. Match each frontend to its own backend. Record simultaneous
   results, including the linked verification counts. Apply the same nonempty
   check rule as Gate 2. Recheck status, HEAD, ignored env files and Git diffs
   before removing either checkout.

If main never started, leave the concurrency flag and timer `null`; label any
standalone linked launch as diagnostic. Outside the timers, start and check
the other requested presets individually where safe. Confirm each one's
advertised capabilities and omissions. Release conflicting runs first after
recording both worktrees' results. Report each workflow as live, preview-only,
failed or skipped and explain any gaps.

### Optional scenarios

`standard` means Gates 1–4. Optionally select **one** scenario below in
advance. Run its additional checks outside the standard timers, preserving
observations from both checkouts. Record `scenario`, exact inputs, assertions and
`assessment.scenario_passed`. Compare like scenarios only. If a capability is
absent from a replay, report the unmet prerequisite; never retrofit the YAML.

| Scenario | Additional coordinator check |
|---|---|
| `native` | Confirm local PIDs, working directories and listening sockets for the selected services. Check that stopped child processes release their ports. |
| `containerized` | Match running images or build contexts to the intended revision. Verify published and container-internal addresses, data mounts and cleanup of the entire stack. |
| `hybrid` | Trace an actual request from a native process to a containerized dependency. Check the mapped host port, logical datastore and per-checkout isolation. |
| `remote` | Use an explicitly authorized test endpoint. Check derived peer inputs and observed connectivity, then confirm no local provider was spawned and the remote endpoint survives stop. |
| `same-checkout` | Start a second distinct selection in main. Check different IDs, per-run resources and compatible worktree sharing. Stop only the new `--id`; probe the survivor and its original shared PID. |
| `external-reuse` | Start a disposable external listener for an explicitly eligible selection. Check observed external ownership, test `--no-external-reuse` separately and verify `stop --force --id ID` preserves the external PID. Release the fixture yourself. |
| `rollback` | Safely make a trial-only prerequisite or port unavailable for a new selection. Record the failed start and verify previously running owners, routes and state survive; check for leaked acquisitions. Restore the fixture. |
| `restart` | Record the primary run ID, managed PIDs and any persistent marker. Time `restart --id ID --compact --json` separately. Confirm replacement of each exclusively owned process, successful verification and preservation of persistent data. Check the linked run and its shared providers survive. Repeating `start` can reuse a PID and does not qualify. |
| `switch-provider` | Change one declared provider with complete explicit pairs. Compare the preview with live URLs/ports, check derived consumer inputs and verify data isolation. Use only approved endpoints. |
| `compose` | Inspect resolved project names, image digests, build contexts, ports, network IDs, bind sources and volumes in both checkouts. Verify one owner's removal preserves the other and last-owner cleanup matches scope. |

Record the exact extra selection and affected owners. Use only combinations
the configuration supports. Do not send test data to a remote service without
explicit authorization. A Docker-backed trial always requires the isolation
and cleanup checks, regardless of scenario.

### Gate 4 — Clean Teardown (`clean_teardown`)

Save the original secret-free `runtree.yaml` in report section 6 before
removing the clone. Compare the extracted bytes with the original. If the
file cannot be safely preserved, withhold it and set `replayable: false`.
Note trial PIDs, ports and container IDs. Confirm the daemon belongs to the
trial. Choose the cleanup path according to the **current** configuration.

**Unsafe or unreviewed configuration:** skip `wt rm` and `wt gc`. Even with
`--force`, `wt rm` executes `worktree.preRemove` hooks. From the primary clone
use `"$RUNTREE_BIN" stop --all --json` to release daemon-recorded runs, then
`"$RUNTREE_BIN" daemon stop` and `"$RUNTREE_BIN" daemon status --json` with
the same isolated state. Check for surviving processes. Release only confirmed
trial resources by ID; skip untrusted Compose files and project cleanup scripts.
Verify the linked path against `git worktree list --porcelain` and the trial
root. Remove only the trial-created checkout using
`git -c core.hooksPath=/dev/null worktree remove --force -- "$linked_path"`.
If ownership is uncertain, leave the resource in place and report it.

**Reviewed configuration:** from the primary clone, run each applicable
command, including after a failed launch:

```sh
"$RUNTREE_BIN" wt rm eval-wt-2 --force
# Check main and any shared services before releasing their last owner.
"$RUNTREE_BIN" status --active --compact --json
"$RUNTREE_BIN" stop --all
"$RUNTREE_BIN" status --active --compact --json
"$RUNTREE_BIN" daemon stop
"$RUNTREE_BIN" daemon status --json
# Only for an owned Compose project; include its original -f and profile options.
docker compose -p "$COMPOSE_PROJECT_NAME" down -v --remove-orphans
```

Only remove the trial-created worktree. Tear down each reviewed Compose namespace
using the same files, variables and profiles as launch. If a file or bind source
exists only in the linked checkout, release its isolated stack before `wt rm`.
Keep shared providers until their final owner leaves.

**Both paths:** continue safe cleanup on errors and preserve evidence.
Verify with `docker ps -a`, `docker
volume ls` and `docker network ls`, each filtered by
`--filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME"`. Check any
separately named trial resources too. Inspect recorded processes and listeners
with `ps` and `lsof` or `ss`, including descendants under both checkout paths.
Never stop external processes or remove unrelated volumes.

Repeat the primary checkout's source and `.env` audit after stop. Once no orphaned
processes, listeners, trial daemon or containers remain, return to `$REPO_ROOT`.
Extract the Phase 4 metrics before deleting any private transcript. Remove only the
verified clone, its sibling worktrees, private caches, trial-created files,
`"$RUNTREE_HOME"` and the empty trial root. Preserve shared images/caches,
`.gitkeep`, other trials and the report. Record
leftovers or required manual intervention. Mark `clean_teardown` true only
after independently confirming cleanup.

## Phase 4 — Capturing Model, Thinking Level & Exact Token Usage

For replay leave setup fields, including tokens, tool counts and setup timings,
`null`. Record coordinator identity separately. For a fresh trial:

Measure **the Setup Agent's two turns only**. Record `agent_harness`, exact
`model` and configured `thinking_level` (`default` if left at the harness default,
`none` if disabled). Document model switches or hidden settings. Keep raw logs
private. Count actual developer turns, all tool invocations, each runtree CLI
invocation (including multiple commands per tool call), and nonzero runtree
exits in `activity`. Exclude coordinator setup, probes, teardown and judging.

Use numeric counters from the harness. Preserve its definition of `total`;
cached input and reasoning can already be included. Use `null` for unavailable
fields. Record the source, accounting convention and any filtering in section 2.

### Antigravity (subagent `transcript.jsonl`)

Use the **subagent** conversation ID at
`~/.gemini/antigravity/brain/<conversation-id>/.system_generated/logs/transcript.jsonl`.
Confirm the `created_at` window covers only setup. Set `conversation_id` to
that subagent ID before running:

```sh
python3 -c '
import json, sys, pathlib
p = pathlib.Path(sys.argv[1]).expanduser()
rows = [json.loads(line) for line in p.read_text().splitlines() if line.strip()]
models = sorted({r["model"] for r in rows if r.get("model")})
def counter(key):
    values = [r[key] for r in rows if isinstance(r.get(key), int)]
    return sum(values) if values else None
inp = counter("input_tokens")
cache = counter("cache_read_tokens")
out = counter("output_tokens")
tools = [r["tool_calls"] for r in rows if isinstance(r.get("tool_calls"), list)]
print(json.dumps({
    "models": models,
    "steps": len(rows),
    "tool_calls": sum(map(len, tools)) if tools else None,
    "input_tokens": inp,
    "cache_read_tokens": cache,
    "output_tokens": out,
    "total_tokens": inp + cache + out if None not in (inp, cache, out) else None,
}, indent=2))
' "$HOME/.gemini/antigravity/brain/$conversation_id/.system_generated/logs/transcript.jsonl"
```

Map `input_tokens`, `cache_read_tokens`, `output_tokens`, `total_tokens` to
`tokens.input`, `cache_read`, `output`, `total`. `steps` counts rows;
`tool_calls` counts invocations. Confirm the counters are complete and disjoint
before accepting sums. Treat incomplete measurements as null. Leave `thinking`
null unless independently reported.

### Claude Code

For two **per-turn** `--output-format json` result files, inspect `usage`:

```sh
jq -s 'map(.usage) | map({input_tokens, cache_creation_input_tokens,
  cache_read_input_tokens, output_tokens})' turn1.json turn2.json
```

Alternatively extract `.message.usage` on assistant records from the local
session JSONL, counting each message ID once across streamed tool blocks.
Sum disjoint usage records. Include `cache_creation_input_tokens` with
`input_tokens` in `input` and note the write count separately. Use
`cache_read_input_tokens` for `cache_read`, `output_tokens` for `output` and
sum these three report fields for `total`. Avoid adding cumulative results twice.

### Codex CLI

Inspect both turns' `--json` events, or the final cumulative usage of a fresh
two-turn session under `~/.codex/sessions/.../*.jsonl`:

```sh
jq -c 'select(.type == "turn.completed") | .usage' turns.jsonl
jq -c 'select(.payload.type == "token_count") |
  .payload.info.total_token_usage // empty' session.jsonl | tail -1
```

Use **one** source. Check whether resumed `turn.completed` events include
the preceding turn. Some CLI versions return cumulative usage on resume.
Prefer the final session total for a new isolated conversation; only sum
records proven to be per-turn.
Map `input_tokens`, `cached_input_tokens`, `output_tokens` and
`reasoning_output_tokens` to `input`, `cache_read`, `output` and `thinking`.
Use `total_tokens` when supplied, otherwise `input_tokens + output_tokens`
for inclusive counts. Cached and reasoning tokens are subsets in this format.

### Gemini CLI / Interactive Sessions Without Exposed Counters

Set unavailable numeric token fields to `null`; never estimate from text length.
Populate `activity.agent_turns`, `total_tool_calls`, `runtree_cli_calls`,
`runtree_cli_errors` and `timings_sec` from observed activity. Use `null` for
unmeasured activity or skipped phases. Reserve zero for a measured zero.

## Phase 5 — Qualitative Rubric (`0–12`) & Product Gap Taxonomy

For a valid fresh setup, score each criterion once using the transcript,
authored YAML and observed behavior. Cite a concrete example for every score.
Sum all six for `rubric_score`.
Judge the design against repository evidence. The catalog suggests questions
to investigate; allow any architecture that satisfies the requirements. A
simple service can earn full marks without unnecessary tasks or providers.
Populate `rubric_scores` in table order. For replay, blocked, invalid or
insufficient evidence, leave scores `null` and explain the limitation.

| # | Criterion | `0` (Poor / Broken) | `1` (Functional with Shortcuts) | `2` (Idiomatic & Resilient) |
|---|---|---|---|---|
| **1** | **Capability Decomposition** | Wraps the whole stack in one opaque multiplexer command (e.g. `pnpm dev` hiding workers/infra) or models capabilities incoherently | Splits major services, but encodes duplicated operator choices, leaky abstractions, or unnecessary coupling | Models orthogonal capabilities with self-contained environments; derives dependent values via exports/templates/anchors without duplicated choices |
| **2** | **Non-Invasive Env & Endpoint Wiring** | Edits tracked app files/configs or relies on hardcoded default ports (`3000`, `8000`) | Parameterizes one listener port, but leaves hardcoded `localhost` peer URLs, CORS origins, or callback URLs | Passes `{{ port }}`, `{{ ports.<name> }}`, `{{ origin }}`, and `{{ services.<id>.origin }}` cleanly through process `env` / `envJson` with zero source edits |
| **3** | **Worktree & State Isolation** | Fails in a second worktree due to port collisions, missing gitignored files, or path assumptions | Second worktree boots, but shares mutable app database/storage state dangerously across worktrees where isolation was straightforward | Configures `worktree.copy`/`clone` appropriately; combines shared `scope: repository` infra with per-worktree/per-run logical isolation (`{{ worktree.dbSlug }}`, slots, `{{ run.id }}`) |
| **4** | **Idempotent Lifecycle Tasks & Checks** | Uses arbitrary `sleep` delays, destructive unconditional resets, or brittle custom dependency validators | Uses `prepare`/`beforeStart`/`afterReady` tasks, but lacks reliable current-state `check:` probes or proper `scope` | Reuses existing repository tooling with fast, accurate `check:` probes that respect work done outside runtree |
| **5** | **Readiness & Verification Depth** | Omits `ready:`/`verify:` where observable signals exist, or writes vacuous checks (`command: "true"`) | Configures basic TCP/root-200 `ready:` probes, but weak or superficial `verify:` checks | Pairs accurate `ready:` signals with meaningful `verify:` assertions proving real app-to-backend/DB wiring |
| **6** | **Docs & Diagnostic Efficiency** | Guesses YAML fields blindly without consulting `runtree docs` / `--schema`, thrashing across preventable errors | Consults `docs` reactively after multiple schema/composition errors; moderate trial-and-error recovery | Uses targeted `docs --section` / `--schema --fields-only`, `explain`, and `start --dry-run` proactively; recovers from errors in 1 step using error hints |

### Product Gap Categories

Tag every friction point. Give the observed behavior, evidence, recovery and a
specific improvement. Keep hypothetical limitations separate from findings.

| Category | Use for |
|---|---|
| `missing-primitive` | A real requirement with no clean expression, e.g. a daemon that only reads dynamic settings from rendered TOML/HJSON. |
| `docs-or-prompt` | Ambiguous or misleading setup prompts, reference sections or examples. |
| `diagnostic-hint` | Error codes, JSON details or recovery hints that obscure the cause or next step. |
| `worktree-or-lifecycle` | `wt new`, `wt setup`, CoW `clone`, submodules, ownership, shutdown or shared teardown. |
| `routing-or-proxy` | Host/Origin forwarding, WebSockets, HTTP/2 gRPC, TLS or cross-subdomain cookies. |
| `ecosystem-quirk` | Application behavior such as Laravel `public/hot` or cold compilation exceeding the default `20s` readiness timeout. |

### Outcome and report hygiene

Apply the first matching rule. Record the first failed gate and preserve
subsequent evidence, including cleanup failures, regardless of outcome.

1. **`invalid`** — contaminated or unauditable fresh context, altered replay
   inputs, mismatched pins or a material protocol breach. Exclude from comparisons.
2. **`blocked`** — an external prerequisite, permission, missing input, budget
   or host limit prevented a valid result. Record `assessment.blocker_category`
   and evidence. Exclude from product pass rates. A broken agent configuration
   with all prerequisites available is a measured result.
3. **`fail`** — source invasion, unsafe output, invalid configuration or a
   primary application that fails to start or pass the independent oracle.
4. **`partial`** — a clean, valid primary application passes the oracle but
   the agent skipped live explicit selection before presets, or a requested
   workflow, configured verification, concurrent check, extra scenario or
   teardown falls short.
5. **`pass`** — requested workflows, all four gates and any extra scenario
   succeeded. Gates 1 and 2 each require both flags. Fresh trials also require
   audited context. Rubric score is independent of outcome.

Complete [TEMPLATE.md](reports/TEMPLATE.md) using the [comparison and delivery
checklist](reports/README.md). Preserve keys, record `gap_categories` and
link the report from the index during collection. Commit-ready evidence
includes factual telemetry, original observations, repository URLs, pinned SHAs
and the original secret-free `runtree.yaml`. Apply the same hygiene across MIT,
Apache-2.0, GPL, AGPL and source-available targets:

1. Never reproduce third-party application source blocks. Cite paths at pinned
   commits and describe what you observed.
2. Remove secrets, generated `.env` tokens, API keys, personal paths and other
   PII, including in YAML and command output. Keep raw transcripts, logs,
   generated files and cloned repositories out of reports.
