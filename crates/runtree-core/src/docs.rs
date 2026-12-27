use std::sync::LazyLock;

const HEADER_SECTION: &str = r#"# runtree — offline reference

Run `runtree init` to set up this project or your personal settings. Choose services with `runtree start -i`.
Use `runtree prompt setup` to write the configuration, `prompt onboard` to run the project locally,
`prompt operate` for project-specific commands and `prompt debug --id ID` to investigate a run.

- `runtree docs --section list` lists topics. Read one with `runtree docs --section authoring`,
  `--section model` (phases and primitive choices) or `--section patterns` (multi-feature example).
- `runtree docs --schema list` lists definitions. Use `--schema EnvironmentConfig --fields-only`
  for types, template support, resolution phases, required flags and defaults (add `--json` or
  `--compact` for JSON). Inspect nested objects directly, e.g.
  `runtree docs --schema ready --field http` (full property schema including `x-runtree` metadata
  and referenced `$defs`) or `runtree docs --schema task.watch --fields-only`.
  Use `--props` for shallow property descriptions and types without recursive `$defs`.
  Add `--compact` for minified JSON, or pass global `--text` on commands for concise human-readable
  text in non-TTY shells. `runtree docs --schema` prints the repository JSON Schema; use
  `--schema personal` for personal `runtree.local.yaml` and `--schema machine` for machine-wide
  `~/.runtree/config.yaml` / `/etc/runtree/config.yaml`.
- Use `runtree <command> --help` for flags."#;

const AUTHORING_SECTION: &str = r#"## Authoring runtree.yaml (`authoring`)

Use `runtree inspect config --paths` to see which files exist and which ones runtree uses.
`runtree init --json` creates repository YAML. `runtree init --personal --json` keeps the file
outside the repo. Both return the destination and an authoring prompt. Preserve the role header.
Keep repository `runtree.yaml` portable: it defines project topology only and rejects user or
machine settings (`open`, `proxy`, `runtime`, `policy`, `limits`, `worktree.baseDir`, `configMode`).
Read `runtree docs --section worktrees` for the 3-file config hierarchy and precedence,
`runtree docs --schema personal` for personal `runtree.local.yaml`, and `runtree docs --schema machine`
for machine-wide `~/.runtree/config.yaml` / `/etc/runtree/config.yaml`. Generate shared agent guides
only from repository YAML.

Start with the repository's development instructions and the commands people actually use.
Before picking primitives, answer three questions from repository evidence:

1. **What can run together?** Each independently selectable capability is a `service`; each complete
   way to provide it is an `environment` (`command`, declared `url`, or `exports` alone). Need two
   things running at the same time? Declare them as separate `services`. Choosing one alternative at
   a time? Declare them as `environments` of one service.
2. **What must agree?** If several providers establish the same public settings and must agree,
   use `contexts` and `bind`; use `compatibleWith` for other pairwise limits.
3. **What does each selection supply?** Commands, routes, public `exports`/`exportsPatch` and
   process `env`.

### Simple setup fast path

For a project with one or two services and no shared infrastructure, multiple tiers or worktree
setup steps, start here and read `walkthrough`. Replace the example command and
checks with the real executable and observable behavior:

```yaml
version: 1
project: sample
routing: {mode: direct, host: 127.0.0.1}
services:
  app:
    environments:
      local:
        command: ./serve --port {{ port }}
        route: true
        ready: {http: "{{ origin }}/health"}
        verify:
          home: {http: "{{ origin }}/", status: 200}
```

Preview with `runtree start app=local --dry-run --text` (or `--compact --json`). When safe, run
`runtree start app=local --compact --json` and check application behavior. Use the returned ID for
`runtree stop --id ID`. See `walkthrough` when one service reads another's endpoint.

Unknown configuration fields and unsupported templates in literal fields fail on load. Follow the
reported file, field path and schema hint. In JSON, `error.details.issues` groups independent field
errors (and identical YAML-anchor errors across environments) in the same file.

### Review the commands people will use

Names are arbitrary. List every required `service=environment` pair explicitly.

For each pair, what capability or independent choice does it provide? What could change while
the other choices stay fixed? Check the repository for evidence before restricting combinations.
Which concrete providers need to be addressed separately or run at the same time?
Two services can legitimately use the same environment name. Each pair can identify a
different endpoint. For a shared process, check that simultaneous consumers of the same
pair would request compatible launches (`concepts`).

- **Selection vs. startup order:** Use `requires: [peer]` when a peer must be selected alongside
  this environment without waiting for startup or readiness (parallel launch allowed). Template
  references (`{{ services.<id>.* }}`) also require selecting a peer without serializing startup;
  mutual endpoint references work because addresses resolve before launch. Use
  `{{ services.<id>?.<prop> ?? <fallback> }}` when a service should use a peer's endpoint or export
  if selected without requiring it (`?? null` in `env` preserves any existing value from `envFiles`
  or leaves the key unset). Use `dependsOn: [peer]` only when startup order and `ready` are
  genuinely required — never abuse `dependsOn` or `verify` checks to enforce a selection rule
  (`runtree inspect --text` flags `verifyOnlyCoupling`).
- **Independent choices (configuration-only services):** When an operator makes an independent
  choice not determined by another provider, declare a **configuration-only service** whose
  environments set `exports:` with no `command` or `url` (no process starts; peers read
  `{{ services.<id>.exports.* }}`).
- **Avoid redundant choices:** Avoid adding alias environments that resolve to identical behavior
  unless operators genuinely need separate choices, because extra options expand run identities
  and interactive menus.
- Repeated literals can use YAML anchors (including top-level `x-*` extension keys, which are
  ignored after anchor expansion). Keep the expanded environments self-contained and review any
  expanded definition with `runtree inspect config --service SVC --env ENV --text`.
- `prerequisites` and `links` are keyed YAML maps, not sequences — for example
  `prerequisites: {tool: {command: "command -v tool", hint: "Install tool."}}` and
  `links: {docs: "{{ origin }}/docs"}`. Inline multiline commands run under POSIX `/bin/sh` by
  default; avoid shell-specific options unless `shell:` specifies another interpreter.
- Enumerate every operational variant present in repository scripts and docs (tiers, zones,
  modes, fixed ports). Either declare each independently addressable variant or state deliberate
  exclusions clearly.
- Values that follow from a choice can use its endpoint, environment name or declared exports.
  Sharing a value between consumers doesn't by itself require another selection.
- When several providers can establish the same public settings and must agree, consider
  `contexts` and `bind` (`composition`). Check combinations with each provider alone and together.
- Review resolved process inputs with `runtree start PAIRS --dry-run --text` and compare two
  selections side-by-side with `runtree inspect diff api=local --vs api=local db=local --text`
  (space-separated pairs, or `--preset-left`/`--preset-right`) to confirm env-file defaults,
  credentials and overrides before launching.

### Deeper topics (read only when needed)

Read `--section model` and `--section patterns` only when multiple tiers, shared infrastructure,
contexts or linked-worktree setup warrant them:

- Execution phases and choosing between neighboring primitives: `model`.
- Connections, contexts and ordering: `composition`, `routing`. Isolation and sharing: `concepts`.
- Process inputs and structured values: `env`, `templates`. Multi-feature example: `patterns`.
- Missing checkout files: `worktrees`. Recurring work or synchronization: `tasks`.
- Availability: `ready`. Machine prerequisites and application checks: `verify`.
- Whole-config review, previews, live observations and recovery: `commands`.

Review the whole configuration with `runtree inspect --text` (or `inspect design --compact --json`)
to inspect contexts, protection coverage, coupling, unreachable environments and representative
commands. Verify a safe selection early. Extend coverage to representative cases that exercise
different assumptions. Ask which workflows the user wants before adding presets or choosing a default."#;

const WALKTHROUGH_SECTION: &str = r#"## Connect a client to an API (`walkthrough`)

Suppose both executables accept `--port` and listen on loopback. The client reads `API_URL`
and reports the address it uses as `api` at `/settings`. Substitute real commands and checks.

```yaml
version: 1
project: sample
routing: {mode: direct, host: 127.0.0.1}
services:
  client:
    environments:
      local:
        command: ./serve-client --port {{ port }}
        route: true
        env: {API_URL: "{{ services.api.origin }}"}
        ready: {http: "{{ origin }}/health"}
        verify:
          settings:
            http: "{{ origin }}/settings"
            json: {api: "{{ services.api.origin }}"}
  api:
    environments:
      local:
        command: ./serve-api --port {{ port }}
        route: true
        ready: {http: "{{ origin }}/health"}
      hosted:
        url: https://api.example.test
```

1. `runtree explain client=local --json` reports the missing API. The client needs its address
   before launch. It can start before the API listens, so no `dependsOn` is needed.
2. `runtree start client=local api=hosted --dry-run --json` previews the hosted address.
   `runtree start client=local api=hosted` starts only the client. The example domain is a placeholder.
3. `runtree start client=local api=local --compact --json` starts both processes in another run.
   Each client receives its selected API address. `client.settings` checks the value served by the client.
   A request through the client to the API would also test connectivity.
4. `runtree status --active --compact --json` lists the two IDs. Use one in
   `runtree env client --id ID --explain API_URL --json` or `runtree verify --id ID --check client.settings`.
   Repeat `runtree stop --id ID` for each run you started."#;

const MODEL_SECTION: &str = r#"## Mental model and primitive choices (`model`)

### Resolution and execution phases

| Phase | When | What happens |
|---|---|---|
| 1. Selection | Offline (`explain`, `start`) | Validate explicit `service=environment` pairs or a complete preset. Never auto-add services. |
| 2. Compatibility | Offline | Check `compatibleWith` rules in both directions among selected peers. |
| 3. Context agreement | Offline | Collect explicit `bind:` declarations; require agreement per context and verify every read context is bound. |
| 4. Static exports & URLs | Offline | Resolve static `exports`/`exportsPatch` and declared `url` templates. Export cycles fail independently of `dependsOn`. |
| 5. Worktree setup | Setup / launch | Prepare missing `worktree.{copy,clone,symlink}` paths, then evaluate `prepare` tasks before service inputs resolve (checkout and context templates only). |
| 6. Endpoint & port allocation | Preview / launch | Resolve `proxy`/`direct` routes, named TCP `ports` and symbolic preview ports (`<svc-port>`). Because addresses resolve before launch, mutual endpoint references are valid. |
| 7. Process inputs | Preview / launch | Apply `envFiles` → `envCommand` → `env` → `envJson` → `envJsonPatch`, then plan launch-time route overrides (`PORT`/`HOST` or custom `portVar`/`hostVar`). |
| 8. Startup & readiness | Launch | Start `dependsOn` waves in topological order: `beforeStart` → launch managed runner → wait for `ready` → `afterReady` before dependents start. |
| 9. Verification | Post-start / on demand | Run `verify` checks against the running application; record ephemeral observations (`lastVerify`) on the active run and retain the run on `VERIFY_FAILED`. |
| 10. Steady state & stop | Active run | Monitor optional `health` and `watch`/`interval` tasks; mark `lastVerify` stale on restarts or exits; release shared ownership on `stop` and stop shared processes only when the last owner leaves. |

### Choosing between neighboring primitives

| Choice | Use the first when… | Use the second when… |
|---|---|---|
| `service` vs `environment` | Naming a capability consumers select or replace | Defining one complete way to provide that capability |
| `contexts` + `bind` vs config-only service (`exports:`) | Several providers establish the same public settings and must agree | An operator makes an independent choice not determined by another provider (no process starts) |
| `exports` vs `env` | Publishing values for peer services to read | Supplying private inputs to one service process |
| `exportsPatch` vs `envJsonPatch` | Updating a shared structured export once for every consumer | Adjusting a JSON environment variable for one consumer only |
| `requires` / template ref vs `dependsOn` | Requiring selection (or reading a peer's value/endpoint) while launching in parallel | Requiring the peer to start and pass `ready` before this service launches |
| `{{ services.api.origin }}` vs `{{ services.api?.origin ?? fallback }}` | Peer is mandatory whenever this environment is selected | Peer is optional: use its endpoint or export if selected, otherwise apply the explicit fallback (`?? null` preserves existing `env` or omits if unset) |
| `bind` vs `compatibleWith` | Enforcing equality agreement on a shared context record | Expressing other pairwise environment restrictions |
| `worktree.{copy,clone,symlink}` vs `prepare` | Seeding missing checkout files once from the main checkout | Running repeatable or conditional work, or live directory sync |
| `prepare` vs `beforeStart`/`afterReady` | Work runs before service inputs resolve (and even on reuse) | Work needs resolved service inputs and runs around managed launch |
| `scope: run` vs `worktree` vs `repository` | Isolating a process per composition run | Sharing compatible launches within one checkout or across linked checkouts |
| `ready` vs `verify` vs `health` | Checking startup availability before dependents start | Checking post-start application behavior (`verify`) or ongoing runtime liveness (`health`) |
| `--configured` vs effective launch env | Inspecting values produced by config layers before launch | Inspecting final values after launch-time route `PORT`/`HOST` overrides |

Use `runtree inspect --text` to audit the whole configuration, `runtree inspect config --service SVC --env ENV --text`
to expand YAML anchors, `runtree inspect diff api=local --vs api=local db=local --text` to compare
resolved inputs between two selections, and `runtree explain PAIRS --text` to inspect one selection."#;

const COMPOSITION_SECTION: &str = r#"## Selections and relationships (`composition`)

Choose a complete preset **or** explicit pairs. Select each required service exactly once,
even when it has only one environment. runtree never adds services automatically.
In the `walkthrough`, `client=local api=hosted` and `client=local api=local` are complete selections.

| Relationship | Effect |
|---|---|
| `requires: [api]` | Requires `api` to be selected without waiting for startup or readiness (parallel launch allowed). |
| `{{ services.api.origin }}`, `{{ services.api.environment }}` or `{{ services.api.exports.name }}` | Requires `api` to be selected. Reads a value before launch without serializing startup. |
| `{{ services.api?.origin ?? fallback }}` | Optional peer reference: never requires `api` or serializes startup; uses `api` when selected and applies the explicit fallback (or `?? null` to keep existing `env`/omit unset) when absent. |
| `dependsOn: [api]` | Requires `api` and waits for startup and any configured readiness check. |
| `compatibleWith: {api: [local, hosted]}` | Limits allowed environments **if** `api` is selected. A single name also works. |

Endpoint references and `requires` may be mutual. Circular computed values and circular readiness
waits are separate errors. Restrict peers only where the application requires it. Rules are checked
in both directions; declaring a restriction on one side suffices.

`runtree explain client=local api=hosted --text` prints a readable summary of contexts, providers,
endpoints, `Startup order` (including parallel starts) and services with `No process to start`. Use
`--compact --json` for a concise single-line object or `--json` for full details (full `--json`
always includes `launchWaves`, `prerequisitesCount`, `verifyCount` and per-service `optionalReads`;
`--compact --json` and `--text` omit `prerequisitesCount`, `verifyCount` and `optionalReads` when
zero or empty). `explain` validates composition offline,
including public exports used in declared URLs. It skips service inputs, machine checks, port
allocation and daemon access. Inspect `launchWaves`, `startupOrder` and `services.<id>`:

- `waitsFor` orders launch, `requires` enforces selection without waiting, `readsFrom` includes
  required templates and `envFrom`, `optionalReads` lists optional peer references, `exportInputs`
  orders values, `taskRequires` describes hook requirements and `compatibleWith` lists restrictions.
- `requirements` identifies which fields require each provider. For computed keys see `templates`.
- `prepare`, `beforeStart`, `afterReady`, `beforeStop` and `afterStop` list planned tasks and triggers.
  `reuseExternalDeclared` describes permission in configuration; actual reuse depends on live conditions.

`INCOMPLETE_SELECTION` groups `error.details.missing` by provider. Inspect `requiredBy`, `reasons`,
`compatible`, `incompatible`, `protected` and `additionalRequirements`. These are direct requirements
and compatibility with current peers. Existing conflicts appear in `details.conflicts`.
Validate the complete selection to catch further requirements and cycles.
`INCOMPATIBLE_SELECTION` reports conflicting choices and available single-service repairs.

### Optional shared contexts

Suppose a printer and a cutter each determine the paper size. A preview needs the size
even when only one device is selected. Declare the public data once:

```yaml
version: 1
project: workshop
contexts:
  paper:
    small: {values: {width: 100}}
    large: {values: {width: 200}}
services:
  printer:
    environments:
      desk: {command: ./print, bind: {paper: small}}
      studio: {command: ./print-wide, bind: {paper: large}}
  cutter:
    environments:
      compact: {command: ./cut, bind: {paper: small}}
  preview:
    environments:
      local:
        command: ./preview
        env: {SIZE: "{{ contexts.paper.name }}", WIDTH: "{{ contexts.paper.values.width }}"}
```

`runtree explain preview=local cutter=compact` reports `paper: small`. Adding `printer=desk`
also works. `printer=studio` conflicts with `cutter=compact`. With `preview=local` alone,
`error.details.missingContexts` lists fields, possible providers and choices that require confirmation.
Check the full selection for other requirements. `explain --json` shows each record's `name`
and `boundBy` under `contexts`. The interactive editor shows bindings below the service list.

- Only explicit environment bindings establish a record. Each context needs agreement among
  its binders. An environment can bind several contexts or read one without binding it.
  If one environment binds `paper`, each sibling must name a record or declare
  `bind: {paper: null}` to leave the choice open. A service that only reads `paper` can omit
  `bind` entirely. Test cases that must fail. Use `compatibleWith` for other limits.
- Use identifiers without dots for context IDs. `{}` is sufficient for agreement alone.
  `values` contains literal public data, including objects and arrays. Keep secrets and
  templates out. A referenced property must exist on the selected record.
- Contexts add no selection, launch, wait or ownership. Keep independently selectable
  settings in a service. Give concurrently needed shared processes distinct environments.
  Set `confirm: true` on a context record (for example `contexts.tier.live: {confirm: true}`)
  to protect every environment bound to that record, or on individual environments and tasks.
  Run `runtree inspect --text` to check for mixed protection across binders.

### Interactive choices and presets

`runtree start -i` and Start in the TUI offer presets and Custom. With no presets, or with
`runtree start -i client=local` or `runtree start -i -p mine`, you go straight to the service list.
Use ↑/↓ or j/k to move and Enter to choose a service, then its environment. Choose Not selected
to remove it. Esc goes back one step or quits at the first question. Ctrl+C quits the whole
sequence. In the workspace, either way of quitting a dialog returns you to the workspace.
Press q there to exit. In a service terminal Ctrl+C goes to the service. Editing a preset makes
a custom copy. Tab/Shift+Tab cycle compatible choices on a service. Use PgUp/PgDn for details.

Review missing requirements, conflicting choices and context bindings. `Can provide <context>` marks
providers of a missing context. Resolve any issues, then choose Start services (Preview services
with `--dry-run`). Choices marked Requires confirmation ask for approval before launch.

Save a complete personal selection with Save as personal preset (`s`) or `runtree start client=local api=hosted --save-preset mine`.
Personal selections live in `~/.runtree/projects/<name>-<hash>/presets/` outside the checkout.
Use `runtree start -p mine` to repeat it or `runtree start -i -p mine` to edit a copy.

For a requested shared workflow, `presets: {ui: {client: local, api: hosted}}` names the same choices.
Only set `defaultPreset: ui` if requested. Bare `start` and `explain` require a default preset.
Review choices marked **Requires confirmation** in a preview. An environment or attached task
with `confirm: true` requires approval for the selection. Confirm interactively or supply `--yes` with authorization."#;

const CONCEPTS_SECTION: &str = r#"## Isolation and ownership (`concepts`)

A run ID depends on the repository, exact checkout path and sorted resolved selections.
Reordering arguments or changing the preset name preserves the ID. Use `{{ run.id }}` for
application resources that need isolation within a checkout.

Managed processes and tasks have three scopes:

| `scope` | Boundary | Working directory base |
|---|---|---|
| `run` (default) | One composition in one checkout | Selected checkout |
| `worktree` | Compatible runs in the same exact checkout | Selected checkout |
| `repository` | Compatible runs across linked checkouts | Main checkout |

Sharing a process requires the same service and environment with compatible commands, bindings
and process settings. Keep `scope: repository` launch inputs invariant across worktrees (do not
interpolate `worktree.*` other than `worktree.mainPath`, or `run.id`, into repository-shared
commands or `env`; `runtree inspect` and `doctor` flag this as `sharedIdentityHazard`).
Stopping a run releases its ownership. The last owner stops the process. If a launch script creates
auxiliary resources that should be removed on `stop` even in `main`, see `worktrees` for cleanup
traps. `SERVICE_CONFIG_CHANGED` lists `changedFields` without values. For `callerPath`, check the
requesting shell's PATH. Restore compatible inputs or coordinate a restart with other owners.

Managed processes run in daemon-owned PTYs by default (`stdio: auto`). When PTY allocation is blocked
(such as in headless sandboxes without `/dev/pts`), `stdio: auto` falls back cleanly to piped
stdout/stderr (`transport: "pipe"`, skipping the companion shell split and `FORCE_COLOR=1`). Set
`stdio: pipe` or `RUNTREE_STDIO=pipe` to force pipe mode (also useful for non-interactive commands
or shims that would otherwise block on an interactive TTY prompt), or `stdio: pty` to require a PTY
(`PTY_OPEN_FAILED`). `NO_COLOR` suppresses `FORCE_COLOR=1` in PTY mode; `attach --raw` rejects pipe
panes with `PANE_NOT_A_PTY`. The default PTY panes are the runner and a debug `$SHELL` in the service
directory with resolved variables. Customize `layout` and `splits`. Declared URLs and configuration
providers have no runner. `configured` alone establishes no availability.

### Ephemeral scratch directories, telemetry and runtime portability

- **Ephemeral scratch directories:** `{{ run.dir }}` (`RUNTREE_RUN_DIR`) provides a `0700` per-run
  directory under `<state-dir>/runs/<run-id>`, pruned when the run stops or when a fresh daemon boots.
  `{{ worktree.dataDir }}` (`RUNTREE_WORKTREE_DATA_DIR`) provides a `0700` per-worktree directory under
  `<state-dir>/worktree-data/`, pruned on `wt rm` and `wt gc` (on Linux, avoid bind-mounting it into
  containers running under a different UID unless ownership matches; prefer container-managed volumes
  cleaned via `worktree.preRemove`). Both enforce scope-variance rules
  (`run.dir` is rejected in `worktree`/`repository` scopes; `worktree.dataDir` is rejected in
  `repository` scope).
- **Live telemetry and memory limits:** The daemon samples each managed runner's full process tree
  (`rssBytes`, `cpuPercent`, `processCount`) in `status` and the TUI. Optional
  `limits: {maxMemory: "512Mi", action: warn | restart | stop}` emits a `memory-limit-exceeded`
  lifecycle event and applies the configured action (`warn` by default; `restart` respects `maxRestarts`).
- **Short sockets and pause/resume resilience:** If `<state-dir>/daemon.sock` exceeds the OS Unix
  socket path limit or resides on WSL2 DrvFS, runtree automatically places the socket in a `0700`
  short path (`socketFallback: true` in `daemon status` and `doctor`) while keeping `daemon.lock` and
  state inside `<state-dir>`. Daemon liveness uses `flock` on `daemon.lock` (surviving recycled PIDs
  after VM snapshot restores), `envCommand` caches expire by both monotonic and wall-clock time, and
  health monitors grant a thaw window across large wall-clock jumps.

- **Machine limits and ephemeral cleanup:** Machine config (`~/.runtree/config.yaml` or
  `/etc/runtree/config.yaml`) can cap concurrent runs (`limits.maxActiveRuns`) and automatically stop
  inactive runs (`limits.idleTimeout`, with reverse-proxy traffic counting as live activity). For
  ephemeral CI (`runtree ci` / `runtree start --ephemeral`), runtree allocates a short private temp
  state directory and private daemon (using Linux `PR_SET_CHILD_SUBREAPER` where available) with
  bounded teardown on exit.

### External processes

`reuseExternal: {port: 8080}` on a managed environment permits borrowing a matching listener.
With a port, `process` filters the listener itself. `matchCwd` requires evidence of a working
directory inside the service directory; it defaults to true except with repository scope and a fixed
detection port. Configure readiness separately. A direct route or one dynamic named port can use the
detected listener. External proxy routes and ambiguous mappings fail with `EXTERNAL_ENDPOINT_CONFLICT`.

`--no-external-reuse` or machine `runtime: {allowExternalReuse: false}` (in `~/.runtree/config.yaml`
or `/etc/runtree/config.yaml`) disables borrowing.
Declared URLs are independent of detection. runtree never stops external processes, even with `--force`.

### Restart policy

`restart` defaults to `never`. `on-failure` retries unsuccessful exits; `always` also retries clean exits.
Retries use exponential backoff from 500ms to 8s, up to `maxRestarts`, resetting after 30s uptime.
Exits 126/127 and exits within two seconds of initial launch skip retries. This policy does not
establish readiness. See `ready` for explicit monitoring."#;

const ROUTING_SECTION: &str = r#"## HTTP and TCP endpoints (`routing`)

`route: true` gives a managed process an HTTP endpoint. runtree sets `PORT` (or `route.portVar`).
If the executable needs flags, supply them in `command: ./serve --port {{ port }}`.
runtree never appends arguments. Dynamic ports follow the process scope (`concepts`).
Use `route.appPort` for a fixed port; conflicts can fail with `PORT_IN_USE`.

- **Proxy** (default): the built-in HTTP/1.1, HTTP/2 and WebSocket proxy supports local HTTPS.
  `routing` defaults to `*.localhost:1356` (`:1443` for HTTPS). The process receives `HOST`
  or `route.hostVar`, with loopback binding by default.
  A run-scoped hostname starts with the run ID; shared processes use the selected environment.
  Linked checkouts add the worktree slug except for repository scope. The remaining labels are
  `[subdomain.]project.tld`; `route.name` replaces the project and subdomain portion.
- **Direct**: the application serves HTTP or HTTPS. For application-managed TLS, set
  `routing: {mode: direct, https: true, host: app.example.test}` with the host on the certificate.
  Use `routing.https` for the project default. Only an individual direct `route` accepts `protocol`,
  for example `route: {protocol: http, host: 127.0.0.1}`. Check the resolved scheme in a preview.
  `route.mode: direct` works even with `routing.enabled: false`. Direct mode preserves `HOST`
  unless `bindHost` or `hostVar` is explicit.
- **Named TCP ports**: use `ports: [rpc]` or `ports: {rpc: auto, metrics: 9090}`. Pass
  `{{ ports.rpc }}` to the listener and `{{ services.api.ports.rpc }}` to a consumer.
  Preview symbols such as `<api-port>` and `<api-rpc-port>` represent unallocated ports.
  Non-HTTP services can allocate and share named ports without `route: true`:

```yaml
services:
  queue:
    environments:
      local:
        command: ./serve-queue --bind 127.0.0.1:{{ ports.broker }}
        ports: [broker]
        ready: {tcp: "127.0.0.1:{{ ports.broker }}"}
  worker:
    environments:
      local:
        command: ./run-worker
        dependsOn: [queue]
        env: {BROKER_ADDR: "127.0.0.1:{{ services.queue.ports.broker }}"}
```

`origin` is the public scheme and authority. `url` includes the optional `route.path` entry path.
`runtree url SERVICE` prints a usable live URL. Set `route.link: false` to suppress the automatic link.
Use `links` for additional destinations.

### Proxy details

- `route.paths` mounts prefixes on the same host. The longest segment-aligned prefix wins:
  `/api` excludes `/api-docs`. The first prefix supplies the default link. Use a mounted path
  or `{{ internalUrl }}/api/health` for readiness. When forwarding through the proxy, send the
  target Host header or connect directly to `{{ services.api.internalUrl }}` to avoid loops.
- **Wildcard preview domain routing (`publicDomain`):** Set `routing.publicDomain` or
  `RUNTREE_PUBLIC_DOMAIN` (for example `preview.example.test`) to expose every proxied service under
  a single-level wildcard TLS certificate (`*.<publicDomain>`). runtree flattens multi-label proxy
  route names into a single RFC-1035/RFC-6125 DNS label (`<= 63` characters, appending an 8-hex hash
  suffix if longer) so every service, worktree and run resolves to `<label>.<publicDomain>`. Use
  `RUNTREE_PUBLIC_SCHEME` (`https` by default; accepts `http` or `https`) to choose the external
  scheme.
- **Template public URLs (`publicUrl`) & precedence:** Set `routing.bind` and `routing.publicUrl`
  explicitly for remote access (`RUNTREE_BIND` and `RUNTREE_PUBLIC_URL` override them). Public-origin
  precedence is `RUNTREE_PUBLIC_DOMAIN > RUNTREE_PUBLIC_URL > routing.publicDomain > routing.publicUrl`.
  `publicUrl` supports `{port}` in both `proxy` and `direct` modes (for example
  `https://{port}-preview.example.test`), and optional multi-dot `{host}` in `proxy` mode (for
  example `https://{host}.preview.example.test`, expanding `{host}` to the dot-separated route name
  when multi-level wildcard DNS/TLS is available). Without `{host}` or `publicDomain`, `publicUrl`
  applies to the default fallback route: a primary host without `name` or `subdomain` in the default
  checkout or a repository route, or a run pinned via `runtree daemon default-route --id ID`
  (`--clear` resets it, and stopping the target run clears it automatically).
- **Gateway `X-Forwarded-Host` allowlisting:** `X-Forwarded-Host` is only evaluated when active
  public routes exist, matching strictly against active public route hostnames (and active external
  `publicUrl` fallback hosts). On loopback binds, it is evaluated only when `Host` is a local proxy
  address, rejecting untrusted or malformed `X-Forwarded-Host` values with `403 Forbidden`; on
  non-loopback binds (such as `0.0.0.0`), untrusted or malformed values fail closed with
  `404 Not Found`. In local-only mode with no active public routes, `X-Forwarded-Host` is ignored
  and never forwarded downstream.
- **Automatic loopback pinning:** Whenever a routed service has a public URL (`publicDomain` or
  `publicUrl`), HTTP probes across `ready`, `health` and `verify` automatically rewrite requests for
  the public origin to loopback `127.0.0.1` with the appropriate `Host` header, so checks succeed
  inside containers and sandboxes without external hairpin routing.
- Pass `--no-tls` (on `start`, `restart`, `explain` or `ci`) or set `RUNTREE_TLS=off` to disable
  local reverse-proxy TLS termination while preserving an external `https://` `RUNTREE_PUBLIC_URL` or
  `RUNTREE_PUBLIC_DOMAIN` and forwarding `X-Forwarded-Proto: https`. When local HTTPS proxy routing
  is active, runtree also materializes a non-root merged CA bundle combining OS root certificates
  with the local CA and exposes its path via `RUNTREE_ROUTING_CA_BUNDLE` (in addition to
  `RUNTREE_ROUTING_CA_CERT`).
- `routing.shareCookies: true` rewrites eligible proxy cookies to `Domain=<project>.<tld>` locally
  and to `Domain=<publicDomain>` when matched via a `publicDomain` public route, excluding `__Host-`
  cookies and unrelated domains. Ports on the same host do not isolate cookies.
- Machine-wide proxy listener defaults (`routing.{tld, port, cert, key, bind}`) can be set in
  `~/.runtree/config.yaml` (or `/etc/runtree/config.yaml`) and apply when not explicitly set by the
  repository or environment.
- Inspect local certificates and the merged CA bundle with `runtree daemon tls status`. `daemon tls trust` installs trust."#;

const ENV_SECTION: &str = r#"## Process inputs and exports (`env`)

Each environment defines its own inputs. `dir` is relative to the selected checkout (main checkout
for repository scope). Apply these layers in order:

1. `envFiles`: read files in order, looking in `dir` first and then the checkout root.
   Use `{path: .env.base, required: true}` for required files and `{path: .env.secrets, secret: true}`
   when every value in the file should be redacted. Paths can reference a selection,
   for example `.env.{{ services.api.environment }}`. `envFiles` loads raw values without
   `${VAR}` interpolation (unlike YAML `env:`). If an external tool normally interpolates its own
   `.env` file, override or expand the affected key explicitly in YAML `env:` so runtree does not
   pass a literal `${VAR}` value. `envExclude` filters loaded and inherited names or
   trailing-wildcard prefixes before service-owned values are applied. Preserve existing `.env`
   files; missing gitignored `.env` files can be seeded from checked-in examples via
   `runtree wt setup --from-example` or a stateless `prepare` task.
2. `envCommand`: fetch additional or replacement values. Supply a command string or
   `{command, shell, format, ttl, timeout, required, sensitive, hint}`. Output a key-value object in
   `auto`, `json` or `dotenv` format. Outputs are marked sensitive (`sensitive: true`) by default;
   set `sensitive: false` for public config generators. Commands can run during previews.
3. `env`: set strings, including references to exported maps or arrays serialized as compact JSON.
4. `envJson`: build structured values and serialize each as a JSON string.
5. `envJsonPatch`: apply an RFC 7396 patch to the current JSON string. A missing base starts as
   an empty object. Invalid JSON fails with `ENV_JSON_PATCH_ERROR`.

### Provenance-only secret redaction

runtree redacts only values with explicit secret provenance — never by guessing key names or
regex patterns. Secrets enter from:
- `envCommand` outputs (when `sensitive: true`, the default),
- `envFiles` entries with `secret: true`, and
- `secrets: [KEY, PREFIX_*]` declared on an environment or task (exact names or trailing `*` prefixes).

Taint propagates automatically across `env`, `envJson`, `envJsonPatch`, `exports`, `exportsPatch`,
and `envFrom` (cleared when overwritten with an untainted value or RFC 7396 `null`). Redaction
applies across raw, Base64/Base64URL (3-offset), JSON, URL, HTML, hex, PEM, ANSI/OSC-8, and
structured JSON/URI forms in logs, previews, errors, and reverse-proxy traffic records. Structured `env --json` and `start --dry-run --json` views may include ephemeral per-invocation
`secretDigests` maps to compare redacted values within a single response without revealing them;
logs always emit uniform `***REDACTED***`.

At launch, route variables may override these values (`routing`). Managed processes receive
the invoking client's PATH, basic OS user, locale and temporary-directory settings. Forward other
caller variables with `envPassthrough`, `--env-passthrough VAR` or `inheritEnv: true`.
Explicit settings can override PATH. Keep secrets in existing sources and out of commands.

### Publish only what consumers need

`exports` publishes named strings, numbers, booleans, arrays and objects. A process or endpoint
can also publish values. Consumers read `{{ services.api.exports.name }}` or a nested path.
Use `exportsPatch` to update a named export for all consumers, and `envJsonPatch` for changes
specific to one process. See `templates` for computed keys and merge order.

### Inspect the current configuration

`runtree start PAIRS --dry-run` previews effective launch inputs in `services.<id>.env` (including
planned launch-time route overrides for `PORT`/`HOST` or custom `portVar`/`hostVar`), alongside
`launchOverrides` showing `configured`, `effective`, `source` and `provisional`. Pass `--dry-run --configured`
to inspect pre-override configured inputs instead.

`runtree env SERVICE --id ID --json`, `shell SERVICE` and `exec -s SERVICE` use available live route
bindings. `--configured` skips launch-time route overrides. `exec --set KEY=VALUE` applies last.
`runtree env SERVICE --id ID --explain KEY --json` (or repeat `--select SERVICE=ENV` before launch) traces a
redacted value, inputs, previous writes and any planned or live route override. This reconstructs
current inputs, including normal command resolution. Edited files and refreshed commands can differ
from launch. Traces are ephemeral. `--reveal` conflicts with `--explain`.

The daemon caches fetched values in memory by repository, directory, selection, service, command,
interpreter, format, TTL and caller environment. Use `--refresh-env` with `start`, `restart`, `env`,
`exec` or `run` to bypass the cache. Stopping the daemon clears it.

### Machine and personal preferences

Machine-only security and resource boundaries live in `~/.runtree/config.yaml` (and optional
system-wide `/etc/runtree/config.yaml`, which takes precedence over `$HOME/.runtree/config.yaml`).
They are rejected in repository `runtree.yaml` and personal `runtree.local.yaml`, and are never
bypassed by `--yes`, `--config`, or `--state-dir`/`RUNTREE_HOME`:

- `policy.confirmMode`: `allow-yes` (default), `tty-only` (requires an interactive terminal prompt
  even when `--yes` is supplied), or `deny-all` (blocks all `confirm: true` environments, contexts,
  tasks, and `--dry-run` previews that would evaluate `envCommand`). Confirmation rules apply before
  evaluating `envCommand`, tasks, hooks, shells, remote logs, unstarted verification checks, and
  `env --reveal` (`--yes` is supported on `shell`, `env`, `verify`, and `logs` under `allow-yes`).
- `limits.maxActiveRuns` and `limits.idleTimeout` (for example `2h`; proxy traffic counts as activity).
- `runtime.allowExternalReuse: false` prohibits `reuseExternal` borrowing across the machine
  (`--no-external-reuse` also disables it per invocation).
- `worktree.baseDir`: default parent directory for `runtree wt new` (`worktrees`).

User defaults (`open`, `proxy`, and machine proxy listener defaults `routing.{tld, port, cert, key, bind}`)
can be set in machine config (`$HOME/.runtree/config.yaml` overrides `/etc/runtree/config.yaml`).
Personal `runtree.local.yaml` can override `open`, `proxy`, and machine `routing.{tld, port, cert, key, bind}`
defaults per clone in `merge` or `override` mode; repository `runtree.yaml` rejects `open` and `proxy`.
Inactive personal files supply no settings or trust grants. Use `--state-dir DIR` or
`RUNTREE_HOME` to isolate daemon state, sockets and per-project personal configs.

HTTP and HTTPS links work by default. Allow additional native schemes in out-of-tree machine or
personal `open.trustedSchemes` (never in repository YAML). File and script schemes remain blocked.
Choose clients via `open.schemes` or `open.apps`; use `"none"` to print a URI. `proxy.caCert`,
`routing.cert` and `routing.key` expand leading `~/`. Forward `{{ env.RUNTREE_PROXY_CA_CERT }}`,
`{{ env.RUNTREE_ROUTING_CA_CERT }}` or `{{ env.RUNTREE_ROUTING_CA_BUNDLE }}` explicitly when the
process needs a configured CA or merged system+local CA bundle. Inspect the full machine schema with
`runtree docs --schema machine`."#;

const READY_SECTION: &str = r#"## Availability and monitoring (`ready`)

Choose an observable signal of availability. A managed process can be running before it accepts work.
Omit `ready` when there is no reliable signal. All configured probes must pass:

- `tcp: "127.0.0.1:{{ ports.rpc }}"` checks a connection. Add `tcpExpect` to check a greeting
  or `tcpSend` and `tcpExpect` to exercise a request and response.
- `http: "{{ internalUrl }}/health"` expects `status: 200` by default. Supply `headers`,
  `responseHeaders`, `bodyContains`, `bodyNotContains` or `json` assertions (see `verify`).
- `command: ./check-ready` succeeds on exit 0. `dir` defaults to the service directory.
  Use `envFrom` for service inputs and `shell` for an explicit interpreter.

Set `interval` and `timeout` as needed. Each `ready.http` attempt allows up to `max(interval, 5s)`
(clamped to the remaining `timeout`); for endpoints that block while compiling lazily on the first
request, prefer a fast readiness signal (`ready.tcp` or a lightweight health endpoint) paired with
HTTP `verify` checks. On timeout (exit 6) inspect `error.details.lastFailure`
and OS-observed `listeningPorts` where available. `portsMentionedInLogs` contains unverified clues.

`health: true` repeats the ready probe on managed runners only. Defaults: `interval: 30s`,
`timeout: 5s`, `failures: 3`, `action: warn`. A detailed `health` object can supply its own
HTTP, TCP or command probe. Inspect `health`, `consecutiveFailures`, `lastHealthyAt`,
`lastHealthError` and `restartCount` in status. `action: restart` can recycle an unhealthy
runner up to `maxRestarts`, even with `restart: never`.
In `start --json`, the startup readiness result is `services.<id>.readiness`; in `status --json`
and `status --active --compact --json`, the recorded startup result is `services.<id>.startupReadiness`."#;

const VERIFY_SECTION: &str = r#"## Application checks and machine prerequisites (`verify`)

Use an existing repository check or a focused assertion on the running application.
Compare expected configuration with what the application actually serves or does.
A check reading its own environment can see the same inputs even if the application ignored them.
Check distinctive response data where a fallback page could return 200. For a tunnel, a
read-only request through the actual client can establish more than a listening socket.

Declare named `verify` checks on the relevant environment. Project checks run when all referenced
services (including `envFrom`) are selected. Skipped project checks appear in configuration warnings.
Normal startup runs checks after readiness. Use `--no-verify` to skip them or `runtree verify --id ID`
to run them on demand.

- `http` supports `method` (`GET`, `HEAD`, `POST`, `PUT`, `PATCH`, `DELETE`, `OPTIONS`; default `GET`),
  `headers`, `body`, `status`, `responseHeaders` (case-insensitive header names matched against
  exact trimmed values), `bodyContains` (single string or list), `bodyNotContains` (single string
  or list) and `json`. Structured request bodies are serialized
  as JSON. JSON assertions use dot paths with exact values or matchers such as `{"$exists": true}`,
  `{"$nonEmpty": true}`, `{"$ne": null}` and `{"$contains": "ok"}`.
  HTTP verification results include staged `timing` (`timeoutMs`, `totalMs`, `reachedPhase`,
  `dnsMs`, `tcpConnectMs`, `tlsHandshakeMs`, `ttfbMs`, `bodyReadMs`, `resolvedAddresses`,
  `connectedAddress`, `alpn`). `verify` checks default to `timeout: 30s`; set a longer explicit
  `timeout` (or pre-build in a `prepare` task) for endpoints that compile lazily on first request.
  When verifying cross-origin or allowlist headers, send the actual peer origin
  (`{{ services.<ui>.origin }}`) rather than a hardcoded loopback hostname so `127.0.0.1` vs.
  `localhost` mismatches fail loudly. `runtree verify --compact --json` omits timing on passing
  checks while preserving full timing on failures.
- `command` must exit 0. Use `command: |` with indented source for multiline scripts or YAML
  punctuation. Set `dir` relative to the checkout root, `shell` (for example `shell: /bin/sh -c`
  or an explicit interpreter) and `timeout` as needed.
  `envFrom` defaults to the owning service for environment checks. Checks receive configured variables
  and live endpoint templates. Forward launch-time route values explicitly, for example
  `command: APP_PORT={{ port }} ./check`. Compare `env SERVICE --configured` with `env SERVICE`.

`VERIFY_FAILED` (exit 6) retains the run and records `lastVerify` on the active run.
`error.details.checks[]` places failing checks first (with full `timing`, `failure.kind`,
`failure.field`, `httpStatus` or `failure.processExitCode`) and omits verbose `timing` on passing
checks so truncated or filtered output leads with the failure. `error.details.serviceLogs` contains
available excerpts from related managed services. Give short, non-secret explanations on stderr.
After repair, retry `runtree verify --id ID --check SERVICE.CHECK --compact --json` using the exact
returned ID (project checks have no service prefix).

### Machine access

Place `prerequisites` on the environment that needs access. Reserve project checks for shared needs.
`prerequisites` are evaluated by `runtree doctor --services` and **do not block `runtree start`** —
use `prepare` or `beforeStart` tasks (`tasks`) when a condition must block launch.
`runtree doctor --services --select client=local --select api=hosted --compact --json` inspects
executables **as they exist now** and evaluates applicable checks. For shell scripts it checks
the interpreter only. It never runs the service command. A task may supply a missing
executable; inspect preparation before installing anything. Omit `--compact` for successful checks.

Prerequisite fields are literal: runtree `{{ ... }}` templates are rejected on load with
`TEMPLATE_NOT_SUPPORTED` (use `prepare`, `beforeStart` or `verify` for templated or derived checks;
POSIX `${VAR}` expansion still works inside `command`). Use `file` (supports `~/` and
checkout-relative paths; relative paths check the selected worktree first and fall back to the main
checkout with `matchedIn: "main"`, so use `command: test -f <path>` when each linked worktree needs
its own copy), `host` with optional `expectLoopback`, or `command` with optional `shell`
and `timeout`. Provide a recovery `hint`. `environments` matches selected environment names.
`skipIfReused: <service-id>` takes a **service ID string** (for example `skipIfReused: relay`), not
a boolean, and skips the check when that service is reused externally. Required failures exit 1;
`required: false` produces a warning. Passing setup checks only confirms the conditions they test."#;

const TASKS_SECTION: &str = r#"## Tasks and active triggers (`tasks`)

Use existing repository commands for recurring work. Long-running infrastructure belongs in a service.
For example, if the repository provides a repeatable synchronization command:

```yaml
version: 1
project: sample
tasks:
  sync:
    scope: worktree
    command: ./sync
    watch: [sources]
services:
  reader:
    environments:
      local: {prepare: [sync], command: ./reader}
```

### When work runs

- `prepare` evaluates once per selected task per operation after file setup, even on reuse.
  It runs before service inputs resolve; no service references, `envFrom` or `dependsOn` are available.
  Checkout-local dependency installs and builds belong in `scope: worktree` `prepare` tasks rather
  than `prerequisites` (which `doctor` evaluates without blocking `start`).
  `runtree prepare reader=local` (or `runtree prepare --all`, or `runtree wt setup reader=local`)
  runs worktree file setup and `prepare` tasks statelessly without starting services or spawning the daemon.
  Previews leave checks unevaluated.
- `beforeStart` runs after dependencies are ready, immediately before launch. `afterReady` runs
  after readiness and before dependents start. Reused processes skip both launch hooks.
- `beforeStop` and `afterStop` run around final managed process teardown (`beforeStop` before
  stopping the process group, `afterStop` after exit). They are ref-count-aware: skipped while
  another owner still shares a `worktree`/`repository` service, skipped for external processes, and
  skipped under `stop --force`. Resolved hook commands and redaction provenance stay in daemon RAM
  so teardown still runs even if configuration files disappear; a failing hook records a redacted
  lifecycle warning without aborting process teardown.
- Full and targeted restarts evaluate preparation. A named managed restart keeps live ports and
  skips launch hooks and verification. A full restart runs the lifecycle again.
- `runtree run sync --id ID --dry-run --json` previews a manual task. Omit `--dry-run` to run it.
  Repeat `--set KEY=VALUE` for temporary overrides. Use `envPassthrough: [VAR]` on a task to
  forward caller variables (including into daemon-run `watch`/`interval` tasks). Choices and tasks
  with `confirm: true` require confirmation.
- **Timeouts:** `TaskConfig.timeout` defaults to `2m`. Set a longer `timeout` explicitly for cold
  builds or dependency installs:

```yaml
tasks:
  install:
    scope: worktree
    timeout: 10m
    check: test -d .deps
    command: ./install-deps
```

Give the interpreter and arguments as one string, e.g. `shell: /bin/sh -c` (the inline default).
Source is appended as one argument. Use `command: |` for multiline source. A `file` runs directly
as an executable or as an interpreter argument. See `templates` for escaping.

### Conditional work

Add a read-only `check` when current state reliably identifies a remedy. Respect work done outside
runtree. Prefer repository tooling over custom dependency validators, and never persist completion
markers or input fingerprints between runs. Distinguish **availability checks** (confirming a
required directory or artifact exists) from **consistency checks** (confirming installed artifacts
match current repository declarations): when only an availability check is practical, report its
scope honestly so users know when to re-run repository tooling manually. For unexpected failures,
inspect diagnostics and repair the actual cause before retrying.

`check: ./inspect` defaults to `skipOn: [0]` and `runOn: [1]`. If exit 1 can also mean an inspection
error, reserve a distinct code for the known condition, for example
`check: {command: ./inspect, runOn: [42], timeout: 10s}`. Lists replace defaults.
Checks have their own `shell` and default to the task timeout. Unmapped codes, signals, timeouts
and shell failures 126/127 fail. After successful work the check must return a skip code.
Evaluations serialize and recheck under a scoped lock (`concepts`).

`TASK_CHECK_FAILED` means inspection failed. `TASK_VALIDATION_FAILED` means the check still
requested work after execution. Inspect `error.details.phase`, `field` and redacted `output`.

### While consumers are active

Attach tasks to the relevant lifecycle hooks. `watch` observes files and recursive directories
relative to the task directory. Keep generated output outside watched paths.
`watch: {paths: [sources], ignore: ["generated/**"], useGitignore: true, debounce: 250ms, notifyOnly: true}`
skips `.git` and `.runtree` directories along with `.gitignore` rules by default (`useGitignore: true`;
on Linux, ignored directories are pruned before registering non-recursive `inotify` watches). With
`notifyOnly: true`, changes mark owning services `stale: true` with `staleTasks` in `status` and
the TUI without suppressing initial preparation; restarting the affected service clears staleness.
`interval: 5m` evaluates periodically. Both triggers can coexist. Bursts coalesce, missed ticks are
skipped and failures wait for the next evaluation. Use `runtree wait --id ID --timeout 30s` to block
until in-flight watch tasks finish and managed services settle (`WAIT_TIMEOUT`, exit 6).
The last owner stops the worker. Manual runs, previews and standalone setup never subscribe.

Inspect `tasks` in `status --active --compact --json` for owners, `watching`, `scheduled`, status
and current failure details. After editing an exclusively owned task, repeat `start` with the same
selection to replace its subscription. A failed replacement retains the previous subscription;
work already performed may have changed files. For `TASK_CONFIG_CHANGED`, inspect `owners` and
`changedFields` before stopping conflicting runs."#;

const WORKTREES_SECTION: &str = r#"## Worktree setup and cleanup (`worktrees`)

### Configuration hierarchy (3 files)

runtree separates machine-wide policy/defaults, per-clone personal preferences and portable
repository topology across three distinct layers. Run `runtree inspect config --paths` to see all
paths, active sources and effective machine boundaries.

1. **Machine-wide config** — optional `/etc/runtree/config.yaml` (root-owned, mode `0644` or
   stricter, regular file without symlinks or hard links) and `$HOME/.runtree/config.yaml` (owned by
   the current user, regular file without symlinks, hard links or group/other write access).
   - **Machine-only boundaries** (`/etc/runtree/config.yaml` wins over `$HOME/.runtree/config.yaml`,
     never bypassed by `--yes`, `--config`, or `--state-dir`/`RUNTREE_HOME`): `policy.confirmMode`
     (`allow-yes` | `tty-only` | `deny-all`), `limits.{maxActiveRuns, idleTimeout}`,
     `runtime.allowExternalReuse`, and `worktree.baseDir`.
   - **Machine-wide user defaults** (`$HOME/.runtree/config.yaml` overrides `/etc/runtree/config.yaml`):
     default `open` and `proxy` preferences, plus proxy listener defaults
     `routing.{tld, port, cert, key, bind}`.
   - Inspect the machine schema with `runtree docs --schema machine`.
2. **Personal config** — `~/.runtree/projects/<slug>-<hash>/runtree.local.yaml` (one file per local
   clone, shared across all linked worktrees; the directory uses the main checkout's name and a short
   hash of its canonical path).
   - Supports per-clone overrides for `open`, `proxy`, machine `routing.{tld, port, cert, key, bind}`
     defaults (in `merge` or `override` mode), and `configMode` (`fallback` | `merge` | `override`)
     over project topology. Rejects machine-only keys (`runtime`, `policy`, `limits`,
     `worktree.baseDir`). Inspect with `runtree docs --schema personal`.
3. **Repository config** — `runtree.yaml` (or `.yml`) in the selected checkout, falling back to the
   main checkout's file.
   - Portable project topology only (including `routing.publicDomain` and `routing.publicUrl` with
     `{port}` / `{host}` placeholders). Rejects `configMode`, user preferences (`open`, `proxy`) and
     machine-only keys (`runtime`, `policy`, `limits`, `worktree.baseDir`). Inspect with
     `runtree docs --schema`.

`-w` selects a checkout by path, slug or branch. Use an exact path to disambiguate.
`--config FILE` loads only that project file, requires a complete config, excludes saved personal
presets and checks a personal file's `configMode` without applying its precedence (machine-wide
boundaries and machine user defaults for `open`, `proxy` and `routing` still apply).

Personal `configMode` controls how `runtree.local.yaml` combines with repository YAML:

- `fallback` (default): use the personal file only if no repo file exists. A broken repo file
  reports an error. When repo YAML appears it takes precedence on the next load.
- `merge`: merge personal maps by key over repo YAML. Lists and scalars replace existing values.
  Supply a complete config when no repo file exists. Validate the combined result with
  `runtree inspect config`. To change providers, consider adding a separate personal environment.
- `override`: use only the complete personal config. Repo changes have no effect.

`runtree init --personal --json` creates a fallback starter or, alongside repo YAML, a merge stub.
Use `--mode override` for a fresh independent starter or `--from-repo` for a one-time copy.
Edit `configMode` to switch. Relative paths and commands still use the selected checkout.
Personal setup creates no repository files; project tasks and services can still write files.
Keep the state directory outside all checkouts. Personal files and their directories must
belong to you, without symlinks or group/other write access. Moving a clone changes its canonical
path hash; run `runtree inspect config --paths` to see the new location.

You can operate from an unconfigured main checkout:
`runtree start -w feature -i`. In the TUI press `e` to switch runs in a checkout.

`wt new BRANCH` creates a linked checkout. Its parent directory follows: CLI `--base-dir` (expands
`~/`; relative paths resolve against the repo root) > machine `worktree.baseDir` (expands `~/`; if it
contains `{repo}`, substitutes the repo slug, otherwise auto-namespaces as
`<baseDir>/<repo>-<hash8>/<slug>`) > `<parent-of-repo>/<repo>-worktrees/<slug>`. `start` normally
seeds missing paths before loading service inputs. `worktree.autoHydrate: false` or `--no-setup`
skips automatic file setup; `--no-tasks` skips lifecycle tasks and new subscriptions. Each operation
observes the current filesystem.

- `worktree.copy`: repository-relative files or directories to copy from the main checkout.
- `worktree.clone`: seed relocatable directories via native copy-on-write where supported.
  Missing sources or unsupported cloning can leave work for repository tooling.
- `worktree.symlink`: use for read-only assets.

`runtree wt setup --dry-run --text` (or `--compact --json`) previews file operations and checks
Git visibility (`gitVisibility`): advisory notices flag planned copies, clones or symlinks that
would become untracked in Git (for example symlinking a whole directory whose individual files are
ignored) or would overwrite a tracked file. Supply a complete selection, for example
`runtree wt setup reader=local --dry-run --json`, to include planned preparation. Omit `--dry-run`
to apply. `--only copy|clone|symlink` limits setup to one file operation. Existing destinations
are preserved unless forced. `--from-example` explicitly initializes missing env files from templates.
File status `not-configured` means no file steps apply; inspect `prepare` separately for selected tasks.

`start --dry-run` can preview pending copied or symlinked env files from confined main-checkout sources.
Outputs of preparation or optional clones can remain unverified. Review `validation` (`commands`).

`wt list --disk` adds apparent and allocated bytes. `wt rm` stops managed services gracefully (running
`beforeStop`/`afterStop` hooks and `stopSignal`/`stopTimeout` even when `--force` is passed for dirty
Git worktrees) and runs configured `preRemove` hooks. External deletion triggers daemon cleanup of
orphaned panes, routes and ownership.
`wt gc --dry-run` previews cleanup of orphaned state, slots and `postRemove` hooks. `--prune-git`
also prunes Git metadata. `--stale 7d` considers inactive, clean, fully pushed linked checkouts.
Review candidates carefully; `--force` can bypass safeguards including mounted-volume protection.

### Isolation and cleanup patterns

- **Logical isolation over a shared store:** Run one `scope: repository` data store from the main
  checkout and isolate each worktree's database, schema or keyspace via `{{ worktree.dbSlug }}`
  (SQL-safe identifier) or `{{ worktree.slot }}` (numeric index; main is `0`). Keep the shared
  service's own `command` and `env` free of `worktree.*` (except `worktree.mainPath`) and
  `run.id`, and pass worktree-specific logical names through `exports` or consumer `env`.
- **Isolated containers, loopback binds and non-invasive overrides:** Derive container or
  orchestrator project names from scope (`{{ project }}_{{ worktree.dbSlug }}` or `{{ run.id }}`),
  publish ports on loopback (`127.0.0.1:{{ port }}` or `127.0.0.1:{{ ports.db }}`) rather than
  `0.0.0.0`, apply worktree-specific overrides via environment variables or separate override
  arguments instead of modifying tracked definitions, audit *all* services in wrapped multi-service
  orchestrator files (clearing fixed names, internal wildcard port publishes and host or socket
  mounts across every enabled service), and register `worktree.preRemove` commands to clean up
  per-worktree containers, volumes or logical databases on `wt rm`.
- **Teardown on `stop` vs. `wt rm`:** `worktree.preRemove` runs only when removing a linked
  worktree (never on `main`). If a service launch script creates auxiliary resources (such as
  temporary networks, sub-stacks or lock files) that must be removed on `runtree stop`, attach
  ref-count-aware `beforeStop`/`afterStop` service hooks (`tasks`), or trap `INT`/`TERM` in a
  POSIX `/bin/sh` wrapper (`child=$!; trap cleanup INT TERM; wait "$child"`) with
  `stopSignal`/`stopTimeout` instead of replacing the shell with `exec`.
- **Checkout-local prerequisites:** Relative `file:` prerequisites look in the selected worktree
  first and fall back to the main checkout (`matchedIn: "main"`). When files in `main` must not
  satisfy a linked worktree, check the active checkout directly with `command: test -f <path>`."#;

const TEMPLATES_SECTION: &str = r#"## Template reference (`templates`)

Inspect `runtree docs --schema EnvironmentConfig --fields-only`, then `--field NAME` for restrictions.
`values` expands values, `recursive` visits nested values, `keys+values` also renders nested keys,
`paths` expands file paths, `conditional` follows `interpolate` and `nested` delegates to another type.
Structural fields such as `dir`, `dependsOn` and `route` are literal.

| Context | Examples |
|---|---|
| Project and checkout | `{{ project }}`, `{{ worktree.slug }}`, `{{ worktree.dbSlug }}`, `{{ worktree.branch }}`, `{{ worktree.path }}`, `{{ worktree.dataDir }}` |
| Numeric slot | `{{ worktree.slot }}` (main: 0), `{{ worktree.slot % 16 }}` (wraps and can collide) |
| Removal hooks | `{{ worktree.mainPath }}` for the main checkout, `{{ worktree.dataDir }}` for per-worktree scratch data |
| Run and selection | `{{ run.id }}`, `{{ run.dir }}`, `{{ environment }}`, `{{ services.api.environment }}` |
| Current process inputs | `{{ env.NAME }}`, `${NAME:-fallback}`, `${NAME:?message}` |
| Own endpoints | `{{ origin }}`, `{{ wsOrigin }}`, `{{ url }}`, `{{ hostname }}`, `{{ localUrl }}`, `{{ publicUrl }}` |
| Process bindings | `{{ port }}`, `{{ ports.rpc }}`, `{{ internalUrl }}` (direct loopback for HTTP routes) |
| Selected peer | `{{ services.api.origin }}`, `{{ services.api.ports.rpc }}`, `{{ services.api.exports.urls.primary }}` |
| Optional peer | `{{ services.web?.origin ?? null }}`, `{{ services.web?.origin ?? contexts.tier.values.webUrl }}`, `{{ services.web?.origin ?? "https://fallback.example.test" }}` |
| Bound context (`composition`) | `{{ contexts.paper.name }}`, `{{ contexts.paper.values.width }}` (also available during preparation) |

Use `services.<id>.` to read another selected provider's available endpoint properties.
For multiple TCP ports use the named form. `localUrl` stays local; `publicUrl` falls back to the
local URL. Service values are unavailable to preparation tasks. Removal hooks have only hook metadata.

`${NAME}`, `${NAME:-fallback}` and `${NAME:?message}` look for a nonempty value in the current merged
environment, then the host shell. If neither supplies a value, the first expands to an empty string,
the second uses the fallback and the third fails with `REQUIRED_ENV_MISSING`.
Escape a literal `${NAME}` as `$${NAME}` when interpolation is active.
`interpolate: false` leaves task and check commands, on-demand `logs.command` and `logs.stream`,
readiness and health TCP payloads and expectations, and verification request bodies literal. Use
`${NAME}` directly there. Other fields, including HTTP URLs, headers, assertions and environment
maps, retain their own template rules.

### Declared URLs

`url` accepts literal HTTP(S) endpoints, bound context strings and public string exports such as
`https://{{ services.api.exports.host }}/docs`. References require selection. Nested or chained
exports and patches must resolve offline from configuration alone. Use a narrow path when siblings
need runtime values. Shell expansion, process inputs, allocated endpoints, embedded URL credentials
and exports declared under `secrets:` are unavailable here. Inspect with `explain`. `TEMPLATE_NOT_SUPPORTED` identifies
literal fields, `TEMPLATE_CONTEXT_UNAVAILABLE` an unavailable input and `INVALID_RESOLVED_URL`
an invalid resulting endpoint.

### Structured values and keys

Use a standalone export or context reference in `envJson`, `envJsonPatch` or a structured verification body to
preserve the JSON type. In `env` a map or array becomes a compact JSON string.

In `exports`, `exportsPatch`, `envJson` and `envJsonPatch`, nested object keys use string templates,
including inside arrays. Quote computed keys. Export names and variable names stay literal, as do
keys loaded from files or commands. References in keys require selection. Keys that could replace
an offline URL input must resolve offline too.

YAML anchors are local to one document. `<<: [*first, *second]` favors the first mapping on ties;
explicit keys win regardless of position. Merges are shallow, so merge inside `env` to keep its
other members. Literal duplicate keys are errors. Merged defaults precede explicit entries and
later configuration layers take precedence. When distinct keys render to one name, the last declaration
replaces the entire earlier member. For `{main: old, "{{ env.NAME }}": new}` with `NAME=main`, `new` wins.

runtree builds each object before applying RFC 7396. Object patches merge recursively, null members
delete keys, and arrays and scalars replace. Each `exportsPatch` key names an existing export;
a top-level null sets that export to null. Consumers read the final value. Referencing the property
being constructed creates a cycle. `env --explain` shows overwritten indices and patch operations;
`~kN` identifies a nested member by zero-based position and `~name` its computed key.

### Advanced example: choose which address to replace

Here the operator can change the destination slot independently while keeping both processes local.
The API publishes a complete map; the client reads it without rebuilding it.

```yaml
version: 1
project: sample
routing: {mode: direct, host: 127.0.0.1}
services:
  slot:
    environments:
      first: {exports: {name: primary}}
      second: {exports: {name: secondary}}
  api:
    environments:
      local:
        command: ./serve-api --port {{ port }}
        route: true
        ready: {http: "{{ origin }}/health"}
        exports:
          urls: {primary: https://one.example.test, secondary: https://two.example.test}
        exportsPatch:
          urls:
            "{{ services.slot.exports.name }}": "{{ origin }}"
  client:
    environments:
      local:
        command: ./serve-client --port {{ port }}
        route: true
        env: {ENDPOINTS: "{{ services.api.exports.urls }}"}
        ready: {http: "{{ origin }}/health"}
        verify:
          settings:
            http: "{{ origin }}/settings"
            json:
              primary: "{{ services.api.exports.urls.primary }}"
              secondary: "{{ services.api.exports.urls.secondary }}"
```

`runtree start client=local api=local slot=second --dry-run --json` preserves `primary` and
replaces `secondary` with the API origin. After launch, inspect
`runtree env client --id ID --explain ENDPOINTS --json` and the client's `/settings` response.

### Optional peer references

Use `{{ services.<id>?.<prop> ?? <fallback> }}` when a service wants a peer's endpoint or export
only if that peer is selected, without requiring it or adding a startup wait.

- An explicit `??` fallback is always required (bare `{{ services.web?.origin }}` fails on load with
  `TEMPLATE_INVALID`). Fallback terms can chain literals (`"..."` / `'...'`), `contexts.*`,
  `env.<VAR>`, another peer, or `null`. Context and service references inside a `??` fallback are
  validated for existence on load, and are required at compose time only when all preceding
  optional peer(s) are absent.
- Unknown peer IDs fail on load (`SERVICE_NOT_FOUND`). If an optional peer **is** selected and lacks
  the requested property, resolution fails loudly (`SERVICE_PROPERTY_UNAVAILABLE`) rather than
  silently falling back.
- Standalone `?? null` is allowed only in values of `env`, `envJson`, `envJsonPatch`, `exports` and
  `exportsPatch`. In `env`, it preserves any prior value loaded from `envFiles`/`envCommand` (shown
  as `(kept; <peer> not selected)` in previews and diffs) or leaves the variable unset when absent.
  In `envJson`, `exports` and patches, standalone `?? null` produces JSON `null`. Using `?? null`
  inside surrounding text, computed object keys, `command`, `url`, `envFiles`, `links`, `ready`,
  `health`, `verify`, `splits` or `tasks` fails with `TEMPLATE_INVALID`.

```yaml
version: 1
project: optional-peers
routing: {mode: direct, host: 127.0.0.1}
contexts:
  tier:
    beta: {values: {webUrl: https://web-beta.example.test}}
services:
  web:
    environments:
      local: {command: "./serve-web --port {{ port }}", route: true, bind: {tier: null}}
  collector:
    environments:
      local: {command: "./collect --port {{ port }}", route: true, bind: {tier: null}}
  db:
    environments:
      beta: {url: https://db-beta.example.test, bind: {tier: beta}}
  api:
    environments:
      local:
        command: ./serve-api --port {{ port }}
        route: true
        bind: {tier: null}
        env:
          APP_URL: "{{ services.web?.origin ?? null }}"
          COLLECTOR_URL: "{{ services.collector?.origin ?? null }}"
          CORS_ORIGIN: "{{ services.web?.origin ?? contexts.tier.values.webUrl }}"
```

`runtree explain api=local db=beta --text` succeeds offline without `web` or `collector` (reporting
optional reads and active fallbacks); `runtree start api=local db=beta --dry-run --text` resolves
the process environment, leaving `APP_URL` and `COLLECTOR_URL` unset and setting `CORS_ORIGIN` to
the `beta` context URL. Selecting `api=local web=local` also succeeds without `db=beta` because
`web` satisfies `CORS_ORIGIN` before the `contexts.tier` fallback is needed. Selecting
`api=local db=beta web=local collector=local` injects both local origins without adding startup
waits."#;

const PATTERNS_SECTION: &str = r#"## Multi-feature composition pattern (`patterns`)

This optional example combines shared contexts, record-level confirmation, multi-variant shared
infrastructure, dynamic `exportsPatch`, per-file worktree symlinks, watched preparation and
application verification in one configuration.

This is **one** valid decomposition, not a prescribed architecture. Names (`client`, `api`, `worker`,
`relay`, `tier`, `zone`) are arbitrary placeholders. When an operator needs an independent toggle
that no other provider already establishes (for example a standalone build or logging mode), declare
a configuration-only service with `exports:` instead of a context.

```yaml
version: 1
project: multi-tier
routing: {mode: direct, host: 127.0.0.1}
worktree:
  copy: [.env.shared]
  symlink: [certs/local.crt, certs/local.key]
contexts:
  tier:
    alpha:
      values:
        apiUrls: {west: https://api-alpha.example.test}
        workerUrls: {west: https://worker-alpha.example.test}
    beta:
      values:
        apiUrls: {west: https://api-beta-w.example.test, east: https://api-beta-e.example.test}
        workerUrls: {west: https://worker-beta-w.example.test, east: https://worker-beta-e.example.test}
    live:
      confirm: true
      values:
        apiUrls: {west: https://api-live-w.example.test, east: https://api-live-e.example.test}
        workerUrls: {west: https://worker-live-w.example.test, east: https://worker-live-e.example.test}
tasks:
  deps:
    scope: worktree
    check: ./check-deps
    command: ./install-deps
  sync:
    scope: worktree
    command: ./sync-shared
    watch: [shared]
services:
  relay:
    environments:
      alpha-west: &relay_base
        scope: repository
        command: ./relay --tier alpha --zone west --port 5501
        ports: {relay: 5501}
        reuseExternal: {port: 5501}
        exports: {zone: west}
        bind: {tier: alpha}
      beta-west:
        <<: *relay_base
        command: ./relay --tier beta --zone west --port 5502
        ports: {relay: 5502}
        reuseExternal: {port: 5502}
        exports: {zone: west}
        bind: {tier: beta}
      beta-east:
        <<: *relay_base
        command: ./relay --tier beta --zone east --port 5503
        ports: {relay: 5503}
        reuseExternal: {port: 5503}
        exports: {zone: east}
        bind: {tier: beta}
      live-west:
        <<: *relay_base
        command: ./relay --tier live --zone west --port 5504
        ports: {relay: 5504}
        reuseExternal: {port: 5504}
        exports: {zone: west}
        bind: {tier: live}
      live-east:
        <<: *relay_base
        command: ./relay --tier live --zone east --port 5505
        ports: {relay: 5505}
        reuseExternal: {port: 5505}
        exports: {zone: east}
        bind: {tier: live}
  api:
    environments:
      alpha: {url: https://api-alpha.example.test, exports: {urls: "{{ contexts.tier.values.apiUrls }}"}, bind: {tier: alpha}}
      beta: {url: https://api-beta-w.example.test, exports: {urls: "{{ contexts.tier.values.apiUrls }}"}, bind: {tier: beta}}
      live: {url: https://api-live-w.example.test, exports: {urls: "{{ contexts.tier.values.apiUrls }}"}, bind: {tier: live}}
      local:
        command: ./serve-api --port {{ port }}
        route: true
        prepare: [deps, sync]
        dependsOn: [relay]
        bind: {tier: null}
        env: {RELAY_PORT: "{{ services.relay.ports.relay }}", TIER: "{{ contexts.tier.name }}"}
        exports: {urls: "{{ contexts.tier.values.apiUrls }}"}
        exportsPatch:
          urls:
            "{{ services.relay.exports.zone }}": "{{ origin }}"
        ready: {http: "{{ origin }}/health"}
  worker:
    environments:
      alpha: {url: https://worker-alpha.example.test, exports: {urls: "{{ contexts.tier.values.workerUrls }}"}, bind: {tier: alpha}}
      beta: {url: https://worker-beta-w.example.test, exports: {urls: "{{ contexts.tier.values.workerUrls }}"}, bind: {tier: beta}}
      live: {url: https://worker-live-w.example.test, exports: {urls: "{{ contexts.tier.values.workerUrls }}"}, bind: {tier: live}}
      local:
        command: ./serve-worker --port {{ port }}
        route: true
        prepare: [deps, sync]
        dependsOn: [relay]
        bind: {tier: null}
        env: {RELAY_PORT: "{{ services.relay.ports.relay }}", TIER: "{{ contexts.tier.name }}"}
        exports: {urls: "{{ contexts.tier.values.workerUrls }}"}
        exportsPatch:
          urls:
            "{{ services.relay.exports.zone }}": "{{ origin }}"
        ready: {http: "{{ origin }}/health"}
  client:
    environments:
      local:
        command: ./serve-client --port {{ port }}
        route: true
        prepare: [deps, sync]
        env:
          TIER: "{{ contexts.tier.name }}"
          API_URLS: "{{ services.api.exports.urls }}"
          WORKER_URLS: "{{ services.worker.exports.urls }}"
        ready: {http: "{{ origin }}/health"}
        verify:
          settings:
            http: "{{ origin }}/settings"
            responseHeaders: {x-tier: "{{ contexts.tier.name }}"}
            json:
              tier: "{{ contexts.tier.name }}"
              api: "{{ services.api.exports.urls }}"
```

How these choices work together:

- **Hosted**: `runtree start client=local api=beta worker=beta` — `api=beta` and `worker=beta`
  agree on `tier: beta`; no `relay` process starts.
- **Hybrid with zone override**: `runtree start client=local api=local worker=beta relay=beta-east` —
  `api=local` patches only the `east` entry of `api.exports.urls` with its local origin while keeping
  `west` hosted.
- **Full local**: `runtree start client=local api=local worker=local relay=beta-west` — `relay=beta-west`
  establishes `tier: beta`, shares across compatible repository runs and satisfies both local servers.
- **Unified protection**: `confirm: true` on `contexts.tier.live` protects `api=live`, `worker=live`,
  `relay=live-west` and `relay=live-east` together.
- **Whole-config audit**: `runtree inspect --text` verifies coverage, contexts, sharing and anchors."#;

const COMMANDS_SECTION: &str = r#"## Operate and investigate a run (`commands`)

Use `runtree` for the workspace or `runtree start -i` to choose services (`composition`).
`init --dry-run --json` previews planned files, checkout paths, `existingConfig` and `projectSource`.
`init` offers an editable starter; replace its placeholder command. For existing files, use a
coding agent to run the project or request edits. **Set up this worktree** prepares missing files
and runs setup checks without starting services. Replacement requires confirmation in the wizard.
At the final prompt, Yes saves the file and copies the prompt. No saves the file only.
Esc goes back or quits at the first question. Ctrl+C quits setup without saving.

Use `NO_COLOR=1` for menus without color and `RUNTREE_ASCII=1` for ASCII symbols.
With `TERM=dumb`, setup and simple pickers accept numbers. Use `runtree status` and
`runtree start service=environment` when the terminal lacks cursor controls.

### Agent guides

`runtree init --agents-only --dry-run` shows where the guides go. Omit `--dry-run` to
update them. Use `--agents` to include guides when creating a starter. Guides use only the
project's YAML. Keep your instructions outside `<!-- runtree:start -->` and `<!-- runtree:end -->`.

runtree looks for an existing skill first, then a `skills/` directory, then an agent directory
or instructions. The wizard asks when several locations match. Unattended commands and `doctor`
use the first match in this order: `.agents`, `.claude`, `.cursor`, `.opencode`. An existing
`skills/runtree/SKILL.md` also counts as an installed skill. To choose between matching locations,
use `--agent-dir`, for example `runtree init --agents-only --agent-dir .cursor`.

The default is `.agents/skills/runtree/SKILL.md` and `AGENTS.md`. For `.claude`, runtree looks
for `CLAUDE.md`, `.claude/CLAUDE.md` or `AGENTS.md`, preferring an existing runtree section.
If none exists, it creates `CLAUDE.md`.

### Whole-config review and output modes

Pass `--text` on any command for concise human-readable text even in non-TTY pipes (mutually
exclusive with `--json`). Pass `--compact` for concise single-line JSON consistently across
`explain`, `inspect`, `prepare`, `wt setup`, `start`, `status`, `wait`, `verify`, `restart`,
`stop`, `prompt`, `daemon runs` and `doctor`
(`doctor --compact` validates every preset identically to full `doctor`).

- `runtree inspect --text` (alias for `inspect design`) summarizes contexts, providers, protection
  coverage (`coverage.bounded` is always `true` or `false`; full `inspect design --json` always
  emits `processRunningCompositions` and `processFreeCompositions`, while `--compact --json` omits
  both when all valid compositions run processes), sharing, representative valid commands and
  objective review observations (`unreachableEnvironment`, `mixedProtection`, `sharedIdentityHazard`,
  `mandatoryCoupling`, `verifyOnlyCoupling`, `fixedPortCollision`, `fixedPortWorktreeHazard`,
  `unboundContextRecord`, `unusedContext`, `deferredIssue`).
- `runtree inspect config --service SVC --env ENV --text` prints the post-anchor, post-override
  effective YAML definition for a service environment (or the whole config when omitted), redacting
  declared `secrets:` literals and `sensitive: true` (default) `envCommand` command text by
  provenance while preserving `sensitive: false` commands verbatim.
- `runtree inspect diff <A_PAIRS...> --vs <B_PAIRS...> [--service SVC] [--all] --text` (for example
  `runtree inspect diff api=local --vs api=local db=local --text`, or `--preset-left`/`--preset-right`)
  compares resolved endpoints, public `exports` and process `env` between two selections side-by-side
  with per-variable provenance and redaction, listing both changed inputs and unchanged inputs grouped
  by source (such as shared `envFiles`). Raw values are compared in memory before redaction so
  differing secrets appear under `env.changed[]` with `redactedDifference: true` (`(redacted values
  differ)` in `--text`) without revealing values (differing redacted values in `exports`, `command`
  or `url` are likewise detected from raw values).

### Preview and launch

`runtree start client=local api=hosted --dry-run --text` shows which worktree files need preparation,
`Startup order`, `Validation coverage`, per-service endpoints (`services.<id>.url` and
`services.<id>.originUrl`), redacted `exports`, `launchOverrides`, loaded `envFiles`, provenance-tagged
non-`RUNTREE_*` `env` entries and a runtime boundary note (add `--compact` to omit per-service env
listings). In JSON, `start --dry-run --compact --json` shows selected providers, endpoints
(`services.<id>.url`, plus `services.<id>.originUrl` in full JSON and in `--compact` whenever it
differs from `url` — always per-service, never at the response root), reuse, planned launch override
keys, protection, warnings and `validation.inputs` (`checked`, `configured`, `deferred`, `unchecked`).
Omit `--compact` for redacted effective launch inputs (`services.<id>.env`, `envSources`, `exports`,
`loadedEnvFiles`), `launchOverrides` (`configured`, `effective`, `source`, `provisional`), commands,
startup order, routes and setup details. Pass `--dry-run --configured` to preview pre-override
configured inputs instead. A preview can evaluate `envCommand` and inspect live bindings. It skips
preparation checks, launch, readiness and verification. For offline selection inspection use `explain`
(full `--json` always reports `launchWaves`, `prerequisitesCount`, `verifyCount` and per-service
`optionalReads`; `--compact --json` and `--text` omit zero counts and empty `optionalReads`). Use
`doctor --services` for machine checks (`verify`).

`validation.status` describes input resolution: `complete` means no outstanding required input gaps,
`deferred` uses pending file sources, `unverified` indicates uncertain setup outputs and `missing`
indicates unavailable inputs. `--allow-missing-env` tolerates missing required inputs for inspection.
Inspect `validation.inputs` (`checked`, `configured`, `deferred`, `unchecked`) alongside
`validated`, `assumed` and `unverified` to distinguish what the preview actually checked from
configured overrides, deferred setup/preparation and unchecked runtime phases. Even a complete
preview can have symbolic ports and untested behavior.

Remove `--dry-run` to start. Add `--foreground` to stream logs and stop on SIGINT/SIGTERM.
`--no-wait` skips readiness, verification and the final process check. `--no-verify` skips verification.
`--no-tls` disables local reverse-proxy HTTPS termination (equivalent to `RUNTREE_TLS=off`).
With `--json`, `ok` describes the requested operation. Inspect:

- `id`, `worktree`, `selections` and `services` keyed by ID. Each routed or remote service reports
  `services.<id>.url` (display/routed URL) and `services.<id>.originUrl` (scheme + authority origin
  or declared endpoint; omitted in `--compact` when identical to `url`, never at the response root).
  `action` describes what runtree did, `state` what it observed, `readiness` the startup probe
  (reported as `services.<id>.startupReadiness` in `status`) and `health` ongoing monitoring. A
  process can exit after observation. There is no grace period or log-based success test.
- `passed` means the check succeeded, `not-configured` that no check was specified, and `skipped`
  that checks did not run. Inspect `verify.status` separately from readiness.
- Compact starts and restarts summarize `tasks` by ID and `setup` when applicable. Full output
  includes successful task logs. Both include `recentLogs` when available (up to 10 complete lines
  per newly launched runner). Reuse has no new startup excerpt.

### Target an existing run

`runtree status --active --compact --json` returns `deployments[]`, even for zero or one run
(pass `--all-repos` or run `runtree daemon runs` to list active runs across every repository on
the daemon).
In compact status, read ephemeral RAM-only verification and startup-readiness state at
`deployments[].lastVerify` and `deployments[].services.<id>.startupReadiness` (named `readiness` in
`start --json`); in full `runtree status --json` (which groups runs under `worktrees[]`), read
`worktrees[].deployments[].lastVerify` and `worktrees[].deployments[].services.<id>.startupReadiness`.
Compact service entries also surface live process-tree telemetry (`rssBytes`, `cpuPercent`,
`processCount`, `memoryLimitExceeded`), `transport: "pipe"` when running without a PTY, and
`stale: true` / `staleTasks` when `notifyOnly: true` watched tasks have pending work.
`lastVerify` reports `status`, `passed`, `failed`, `configured`, `failedChecks`, `observedAt` plus
`stale`/`staleReason` after targeted restarts, auto-restarts or runner exits, and clears on `stop`
or daemon shutdown. Omit `--active` to include retained exited runners. Passive status never
evaluates secret commands. Use `--id` whenever several runs could match.

| Command | Purpose |
|---|---|
| `runtree prepare [SVC=ENV...\|--all]` | Run worktree file setup and `prepare:` tasks without starting services or the daemon (`--dry-run`, `--from-example`). |
| `runtree wait --id ID --timeout 30s` | Block until in-flight watch tasks finish and managed services settle (`WAIT_TIMEOUT`, exit 6). |
| `runtree status --all-repos --compact --json` | List active runs across every repository registered with the daemon (or use `runtree daemon runs`). |
| `runtree daemon default-route --id ID` | Retarget fallback reverse-proxy traffic to an active run (`--clear` resets it). |
| `runtree url SERVICE --id ID` | Print a live URL. Use `open --list` to inspect links. |
| `runtree logs --summary --id ID --text` | One-call factual overview of service states, log rates, on-demand remote log providers (`onDemandLogs`), and proxy errors. |
| `runtree logs [SERVICES...] --id ID --text` | Compact redacted logs with `--after`, `--since-mark`, `--between`, `--around-seq`, `--exclude`, `--grep -B/-A/-C`, `--count`, `--request-id`, `--wait-for`, `--plain`, or `-f --json` (NDJSON). Explicitly naming a `url:` service runs its on-demand `logs:` hook (`--yes` if confirmation is required). |
| `runtree logs mark [NAME] --id ID` | Stamp a named checkpoint cursor (`logs marks` lists explicit and automatic marks). |
| `runtree traffic [SERVICE] --id ID --errors --text` | Inspect or stream (`-f`) proxied HTTP requests (`X-Request-Id`, W3C `traceparent`/`Server-Timing`), excluding background probes unless `--include-probes` is passed. |
| `runtree env SERVICE --id ID --explain KEY --json` | Reconstruct an input with live or planned route bindings (`--reveal`, `--yes`). |
| `runtree exec -s SERVICE --id ID --capture-logs all -- ./inspect` | Run in service context; `--capture-logs` brackets the command with redacted service and proxy log deltas (`--settle`/`--max-settle`, `--only-stderr` on piped exec). |
| `runtree shell SERVICE --id ID` | Open an interactive shell (`--yes`). `attach` focuses a pane; `--raw` attaches directly. |
| `runtree verify --id ID --compact --json` | Re-run smoke checks (use `--check ID` for one check, `--yes` for unstarted selections that require confirmation; HTTP failures include echoed `requestId`). |
| `runtree restart SERVICE --id ID --compact --json` | Restart a managed service. Omit SERVICE for a full restart (`tasks`). |
| `runtree stop --id ID --compact --json` | Release one run. `stop --all` uses recorded ownership across this repository. |
| `runtree ci [SVC=ENV...] [-- <CMD...>]` | Atomic hermetic ephemeral CI run: start, verify, optional command, redacted artifacts, bounded teardown. |

### Ephemeral CI runs (`runtree ci`)

`runtree ci [SVC=ENV...] [-- <CMD...>]` and `runtree start --ephemeral [--exec] [SVC=ENV...] [-- <CMD...>]`
execute a complete, hermetic lifecycle without touching any local developer daemon or state:

- **Reuse existing configuration:** Select services with `-p <preset>`, `defaultPreset`, or explicit
  `service=environment` pairs — no separate CI schema or duplicate YAML is required.
- **Verify-only mode:** Omit `-- <CMD...>` to assert that the stack starts cleanly, passes all
  `ready` and `verify:` checks, and tears down without errors.
- **Hermetic isolation & cleanup:** Allocates a short private `0700` temporary `--state-dir`
  (`rt-eph-<hex>`) and private ephemeral daemon (enabling Linux `PR_SET_CHILD_SUBREAPER` where
  available to reap orphaned descendants). Bounded graceful teardown runs on completion, failure or
  signal interruption (`--shutdown-timeout`, default `6s`) before removing the ephemeral state dir.
- **Controls:** `--timeout <DUR>` (global budget across startup, verify and exec; default `5m`),
  `--shutdown-timeout <DUR>` (default `6s`), `-s/--service <SVC>` (run `-- <CMD...>` in that
  service's resolved directory and environment instead of worktree-wide env), `--yes` (approve
  `confirm: true` choices when permitted by machine `policy.confirmMode`), `--no-verify`,
  `--no-setup`, `--no-tls`, `--proxy`, `--env-passthrough <VAR>`, `--compact`, `--json`.
  `runtree ci` is always non-interactive and always disables external reuse;
  `runtree start --ephemeral` accepts `--non-interactive`, `--no-external-reuse`, and `--yes`
  explicitly.
- **Redacted reports & diagnostics:** Write redacted outputs before teardown with `--junit <PATH>`
  (JUnit XML), `--summary-markdown <PATH>` (Markdown summary),
  `--diagnostics-dir <PATH>` (pre-teardown redacted service logs, proxy traffic errors and summary),
  and `--diagnostics-on <failure|always>` (default `failure`).

### On-demand logs for `url:` environments

A declared `url:` environment can configure `logs:` as a shorthand command (`logs: ./fetch-logs`)
or an object (`{ command, stream, shell, dir, timeout, interpolate, hint }`; `timeout` defaults to
`30s`, `interpolate` defaults to `true`, and `dir` defaults to the environment's `dir`). `logs:` is
only valid on `url:` environments (managed `command:` services stream logs automatically).

On-demand log commands never execute during `start`, `start --dry-run`, `status`, `verify`,
`logs --summary`, `logs --all`, or implicit multi-service `runtree logs`. They run client-side in
an isolated process group only when the caller explicitly names that service (`runtree logs api`),
against an active run or offline via `--select` / `-p` / `defaultPreset`. Output passes through
runtree's ANSI/CR framing, native JSON line detection, run-wide provenance redaction, and filtering
(`--since`, `-n`, `--request-id`, `--grep -B/-A/-C`, `--exclude`, `--collapse`, `--no-collapse`,
`--count`, `--max-bytes`, `--no-truncate-lines`, `-f`, `--plain`, `--json`).

runtree layers the following variables on top of the service's resolved environment:

| Variable | Value |
|---|---|
| `RUNTREE_LOGS_SERVICE`, `RUNTREE_LOGS_ENVIRONMENT` | Selected service ID and environment name. |
| `RUNTREE_LOGS_MODE` | `pull` (`logs.command`) or `stream` (`logs.stream` under `-f`). |
| `RUNTREE_LOGS_SINCE`, `RUNTREE_LOGS_SINCE_EXPLICIT` | Trimmed `--since` duration (default `5m`); `RUNTREE_LOGS_SINCE_EXPLICIT=1` is set only when `--since` was passed. |
| `RUNTREE_LOGS_SINCE_SECONDS`, `RUNTREE_LOGS_SINCE_MS` | Lookback duration in seconds (minimum `1` when `> 0`) and milliseconds. |
| `RUNTREE_LOGS_SINCE_RFC3339`, `RUNTREE_LOGS_SINCE_EPOCH_S`, `RUNTREE_LOGS_SINCE_EPOCH_MS` | Consistent `now - since` cutoff in UTC RFC3339 (`Z`), Unix seconds, and Unix milliseconds. |
| `RUNTREE_LOGS_LINES` | Requested `-n` line count (default `200` when omitted). |
| `RUNTREE_LOGS_REQUEST_ID`, `RUNTREE_LOGS_TRACE_ID` | Set only when `--request-id` was passed (and when a W3C `traceId` is extracted or matched from proxy traffic). |

```yaml
api:
  environments:
    hosted:
      url: https://api.example.test
      logs:
        command: ./fetch-logs --since "$RUNTREE_LOGS_SINCE" --limit "$RUNTREE_LOGS_LINES"
        stream: ./tail-logs
        interpolate: false
        timeout: 30s
        hint: "Verify credentials and retry `runtree logs api --since 5m`."
```

### Recover

Inspect `error.code`, `error.hint` and `error.details`. Startup exits, readiness timeouts and
verification failures include redacted log excerpts (bracketed to the check window for `verify`).
Snapshots can be empty. Use logs as context.

Start investigations with `runtree logs --summary --id ID --text`, then drill down with
`runtree logs [SERVICE] --id ID --text` using `--exclude` (applied before `-n`), `--after`,
`--since-mark`, `--between A..B`, `--around-seq`, or `--request-id ID` (which matches both logged
IDs and the factual `[startTs - Δ, endTs + Δ]` window for zero-instrumentation services).
Even after a rolled-back start (`runnerAvailable: false`), redacted logs remain queryable in RAM
for 15 minutes via `runtree logs --id ID --text` (`retainedAfterRollback: true`).
For proxied HTTP failures, inspect `runtree traffic --id ID --errors --text` or pass `X-Request-Id`,
W3C `traceId`, or `Server-Timing: trace;desc="..."` from HTTP responses directly to
`runtree logs --request-id` or `runtree traffic --request-id`.
For `VERIFY_FAILED`, follow the returned `requestId` and retry `runtree verify --id ID --check CHECK`
when the runner is still live; if a runner exited (`runnerState: "exited"`), inspect `logs --id ID`
and restart or start the selection again before re-verifying.
`verify` returns `RUN_STARTING` while a run is still starting and `SERVICE_NOT_RUNNING` when a
targeted service is not running or has exited (`runnerState: "exited"`). On `DAEMON_UNREACHABLE`, check `runtree daemon status`,
inspect sandbox socket permissions, clear any stale `RUNTREE_DAEMON_SOCKET` or pass `--state-dir DIR`.
For task failures see `tasks`."#;

const EXIT_CODES_SECTION: &str = r#"## Semantic exit codes (`exit-codes`)

0 success (including successful previews); 1 general error; 2 invalid arguments, configuration or
missing required inputs; 3 not found; 4 confirmation required; 5 conflict; 6 readiness or `wait`
timeout, or verification failure; 7 early service exit or task failure.
`exec` with passthrough stdio preserves the child exit code. `runtree ci` preserves the `-- <CMD>`
exit code (or `128 + signal` on interruption, `6` on timeout or verification failure)."#;

const DOC_SECTIONS: &[(&str, &str)] = &[
    ("authoring", AUTHORING_SECTION),
    ("walkthrough", WALKTHROUGH_SECTION),
    ("model", MODEL_SECTION),
    ("composition", COMPOSITION_SECTION),
    ("concepts", CONCEPTS_SECTION),
    ("routing", ROUTING_SECTION),
    ("env", ENV_SECTION),
    ("ready", READY_SECTION),
    ("verify", VERIFY_SECTION),
    ("tasks", TASKS_SECTION),
    ("worktrees", WORKTREES_SECTION),
    ("templates", TEMPLATES_SECTION),
    ("patterns", PATTERNS_SECTION),
    ("commands", COMMANDS_SECTION),
    ("exit-codes", EXIT_CODES_SECTION),
];

static FULL_DOCS: LazyLock<String> = LazyLock::new(|| {
    let mut parts = Vec::with_capacity(DOC_SECTIONS.len() + 1);
    parts.push(HEADER_SECTION);
    for (_, body) in DOC_SECTIONS {
        parts.push(*body);
    }
    let mut out = parts.join("\n\n");
    out.push('\n');
    out
});

pub fn list_doc_sections() -> Vec<&'static str> {
    DOC_SECTIONS.iter().map(|(name, _)| *name).collect()
}

pub fn render_doc_section(section: &str) -> Option<&'static str> {
    let key = section.trim().to_ascii_lowercase();
    DOC_SECTIONS
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, body)| *body)
}

pub fn render_built_in_docs() -> &'static str {
    FULL_DOCS.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_examples_resolve_explicitly_without_presets() {
        for (section, selections) in [
            ("authoring", &["app=local"][..]),
            (
                "composition",
                &[
                    "preview=local,cutter=compact",
                    "preview=local,printer=studio",
                    "preview=local,printer=desk,cutter=compact",
                ],
            ),
            (
                "walkthrough",
                &["client=local,api=hosted", "client=local,api=local"],
            ),
            ("tasks", &["reader=local"]),
            (
                "templates",
                &[
                    "client=local,api=local,slot=first",
                    "client=local,api=local,slot=second",
                ],
            ),
            (
                "patterns",
                &[
                    "client=local,api=beta,worker=beta",
                    "client=local,api=local,worker=beta,relay=beta-east",
                    "client=local,api=local,worker=local,relay=beta-west",
                    "client=local,api=live,worker=live",
                ],
            ),
        ] {
            let doc = render_doc_section(section).unwrap();
            let yaml = doc
                .split_once("```yaml\n")
                .unwrap()
                .1
                .split_once("```")
                .unwrap()
                .0;
            let mut raw: serde_yaml_ng::Value = serde_yaml_ng::from_str(yaml).unwrap();
            raw.apply_merge().unwrap();
            let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_value(raw).unwrap();
            cfg.validate().unwrap();
            assert!(cfg.presets.is_empty() && cfg.default_preset.is_none());
            if section == "patterns" {
                let design = crate::inspect::inspect_design(&cfg);
                assert!(
                    !design.observations.iter().any(|o| matches!(
                        o.kind,
                        "unreachableEnvironment"
                            | "mixedProtection"
                            | "sharedIdentityHazard"
                            | "fixedPortCollision"
                            | "verifyOnlyCoupling"
                            | "deferredIssue"
                    )),
                    "patterns example should be clean of design hazards: {:?}",
                    design.observations
                );
            }
            for selection in selections {
                let plan = crate::composition::catalog(&cfg)
                    .resolve(selection)
                    .unwrap();
                if section == "patterns" && selection.contains("live") {
                    assert!(
                        plan.protected.contains(&"api=live".to_string())
                            && plan.protected.contains(&"worker=live".to_string()),
                        "expected contexts.tier.live confirm:true to protect binders: {:?}",
                        plan.protected
                    );
                }
            }
        }

        let authoring = render_doc_section("authoring").unwrap();
        for needle in [
            "What can run together?",
            "Declare them as separate `services`",
            "What must agree?",
            "What does each selection supply?",
            "Simple setup fast path",
            "Selection vs. startup order",
            "services.<id>?.<prop> ?? <fallback>",
            "Avoid redundant choices",
            "top-level `x-*` extension keys",
            "keyed YAML maps",
            "POSIX `/bin/sh`",
        ] {
            assert!(authoring.contains(needle), "authoring missing {needle}");
        }

        // Also validate the optional-peer YAML example in `templates`.
        let templates_doc = render_doc_section("templates").unwrap();
        let opt_yaml = templates_doc
            .split("```yaml\n")
            .nth(2)
            .expect("templates should contain optional-peer YAML example")
            .split_once("```")
            .unwrap()
            .0;
        let opt_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(opt_yaml).unwrap();
        opt_cfg.validate().unwrap();
        assert!(opt_cfg.presets.is_empty() && opt_cfg.default_preset.is_none());
        let opt_cat = crate::composition::catalog(&opt_cfg);
        opt_cat.resolve("api=local,db=beta").unwrap();
        opt_cat.resolve("api=local,web=local").unwrap();
        opt_cat
            .resolve("api=local,db=beta,web=local,collector=local")
            .unwrap();

        let verify = render_doc_section("verify").unwrap();
        for needle in [
            "places failing checks first",
            "Prerequisite fields are literal",
            "TEMPLATE_NOT_SUPPORTED",
            "skipIfReused: <service-id>",
            "do not block `runtree start`",
            "command: test -f <path>",
            "timeout: 30s",
            "{{ services.<ui>.origin }}",
        ] {
            assert!(verify.contains(needle), "verify missing {needle}");
        }

        let ready = render_doc_section("ready").unwrap();
        for needle in ["max(interval, 5s)", "ready.tcp"] {
            assert!(ready.contains(needle), "ready missing {needle}");
        }

        let concepts = render_doc_section("concepts").unwrap();
        for needle in [
            "sharedIdentityHazard",
            "worktree.mainPath",
            "cleanup\ntraps",
        ] {
            assert!(concepts.contains(needle), "concepts missing {needle}");
        }

        let tasks = render_doc_section("tasks").unwrap();
        for needle in [
            "TaskConfig.timeout",
            "defaults to `2m`",
            "timeout: 10m",
            "scope: worktree",
            "envPassthrough: [VAR]",
        ] {
            assert!(tasks.contains(needle), "tasks missing {needle}");
        }

        let worktrees = render_doc_section("worktrees").unwrap();
        for needle in [
            "scope: repository",
            "{{ worktree.dbSlug }}",
            "{{ worktree.slot }}",
            "127.0.0.1:{{ port }}",
            "worktree.preRemove",
            "command: test -f <path>",
            "Teardown on `stop` vs. `wt rm`",
            "trap cleanup INT TERM",
        ] {
            assert!(worktrees.contains(needle), "worktrees missing {needle}");
        }

        let env_doc = render_doc_section("env").unwrap();
        for needle in [
            "without\n   `${VAR}` interpolation",
            "literal `${VAR}` value",
        ] {
            assert!(env_doc.contains(needle), "env missing {needle}");
        }

        let routing = render_doc_section("routing").unwrap();
        for needle in [
            "ports: [broker]",
            "services.queue.ports.broker",
            "RUNTREE_PUBLIC_DOMAIN > RUNTREE_PUBLIC_URL > routing.publicDomain > routing.publicUrl",
            "403 Forbidden",
            "404 Not Found",
        ] {
            assert!(routing.contains(needle), "routing missing {needle}");
        }

        let commands = render_doc_section("commands").unwrap();
        assert!(
            !commands.contains("GitHub Flavored Markdown"),
            "commands should use neutral Markdown wording"
        );
        for needle in [
            "services.<id>.originUrl",
            "inspect diff",
            "redactedDifference",
            "processRunningCompositions",
            "coverage.bounded",
            "verifyOnlyCoupling",
            "fixedPortWorktreeHazard",
            "RUN_STARTING",
            "SERVICE_NOT_RUNNING",
            "DAEMON_UNREACHABLE",
            "validation.inputs",
            "deployments[].lastVerify",
            "worktrees[].deployments[].lastVerify",
            "deployments[].services.<id>.startupReadiness",
            "`runtree ci` is always non-interactive",
            "`--non-interactive`, `--no-external-reuse`, and `--yes`",
        ] {
            assert!(commands.contains(needle), "commands missing {needle}");
        }
    }
}
