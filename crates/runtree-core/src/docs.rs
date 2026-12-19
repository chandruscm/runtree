use std::sync::LazyLock;

const HEADER_SECTION: &str = r#"# Runtree — offline reference

Configure a repository once in `runtree.yaml`. Compose services from the CLI or TUI.
Use `runtree prompt setup` to author a configuration, `prompt onboard` to prepare a machine,
`prompt operate` for project-specific commands and `prompt debug --id ID` to investigate a run.

- `runtree docs --section list` lists topics. Read one with `runtree docs --section authoring`.
- `runtree docs --schema list` lists definitions. Use `--schema EnvironmentConfig --fields-only`
  for required fields, types and defaults. Inspect nested objects directly, e.g.
  `runtree docs --schema ready --field http` or `runtree docs --schema task.watch --fields-only`.
  Use `--props` for descriptions and template support.
  Add `--compact` for minified JSON. `runtree docs --schema` prints the full JSON Schema.
- Use `runtree <command> --help` for flags."#;

const AUTHORING_SECTION: &str = r#"## Authoring runtree.yaml (`authoring`)

Start with the repository's development instructions and the commands people actually use.
Find the required inputs, how the application consumes them, and how to observe it working.
Replace the example command with the real executable and arguments:

```yaml
version: 1
project: sample
services:
  app:
    environments:
      local:
        command: ./serve
```

Preview with `runtree start app=local --dry-run --json`. When safe, run
`runtree start app=local --compact --json` and check application behavior.
Use the returned ID for `runtree stop --id ID`. See `walkthrough` for a connected example.

Unknown configuration fields fail on load. Follow the reported file, field path and schema hint.
In JSON, `error.details.issues` groups independent field errors in the same file.

### Review the commands people will use

A service provides a capability. Each environment fully defines one way to provide it:
`command` manages a process, `url` declares an existing HTTP(S) endpoint, and `exports` alone
supplies values. Names are arbitrary. List every required `service=environment` pair explicitly.

For each pair, what capability or independent choice does it provide? What could change while
the other choices stay fixed? Check the repository for evidence before restricting combinations.
Which concrete providers need to be addressed separately or run at the same time?
Two services can legitimately use the same environment name. Each pair can identify a
different endpoint. For a shared process, check that simultaneous consumers of the same
pair would request compatible launches (`concepts`).

- Repeated literals can use YAML anchors. Keep the expanded environments self-contained.
- Values that follow from a choice can use its endpoint, environment name or declared exports.
  Sharing a value between consumers doesn't by itself require another selection.
- If an operator has to decide the same thing twice, try deriving the second value.
  Once the concrete providers are fixed, what can the operator still change independently?
  A separate configuration provider is useful for such a choice.
- When several providers can establish the same public settings and must agree, consider
  `contexts` and `bind` (`composition`). Check combinations with each provider alone and together.

### Follow the application's needs

- Connections and ordering: `composition`, `routing`. Isolation and sharing: `concepts`.
- Process inputs and structured values: `env`, `templates`. Leave application `.env` files intact.
- Missing checkout files: `worktrees`. Recurring work or synchronization: `tasks`.
- Availability: `ready`. Machine prerequisites and application checks: `verify`.
- Previews, live observations and recovery: `commands`.

Verify a safe selection early. Extend coverage to representative cases that exercise different
assumptions. Ask which workflows the user wants before adding presets or choosing a default."#;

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

const COMPOSITION_SECTION: &str = r#"## Selections and relationships (`composition`)

Choose a complete preset **or** explicit pairs. Select each required service exactly once,
even when it has only one environment. Runtree never adds services automatically.
In the `walkthrough`, `client=local api=hosted` and `client=local api=local` are complete selections.

| Relationship | Effect |
|---|---|
| `{{ services.api.origin }}`, `{{ services.api.environment }}` or `{{ services.api.exports.name }}` | Requires `api` to be selected. Reads a value before launch. |
| `dependsOn: [api]` | Requires `api` and waits for startup and any configured readiness check. |
| `compatibleWith: {api: [local, hosted]}` | Limits allowed environments **if** `api` is selected. A single name also works. |

Endpoint references may be mutual. Circular computed values and circular readiness waits are
separate errors. Restrict peers only where the application requires it. Rules are checked in both
directions; declaring a restriction on one side suffices.

`runtree explain client=local api=hosted --json` validates composition offline, including public
exports used in declared URLs. It skips service inputs, machine checks, port allocation and daemon access.
Inspect `startupOrder` and `services.<id>`:

- `waitsFor` orders launch, `readsFrom` includes templates and `envFrom`, `exportInputs` orders values,
  `taskRequires` describes hook requirements and `compatibleWith` lists restrictions.
- `requirements` identifies which fields require each provider. For computed keys see `templates`.
- `prepare`, `beforeStart` and `afterReady` list planned tasks and triggers.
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
`error.details.missingContexts` lists fields, possible providers and protected choices.
Check the full selection for other requirements. `explain --json` shows each record's `name`
and `boundBy` under `contexts`. The interactive editor shows bindings on the preset row.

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
  Put `confirm` on each environment or task that needs protection, including alternative providers.

### Interactive choices and presets

`runtree start -i client=local` and Start in the TUI use the same editor. Use ↑↓ to select a row,
←→ to change it, Enter to accept and Esc to cancel. Inspect startup order on the preset row or
relationships on each service. Editing a preset makes a custom copy.

Save a complete personal selection with `s` or `runtree start client=local api=hosted --save-preset mine`.
Personal selections live in `~/.runtree/projects/<hash>/presets/` outside the checkout.
Use `runtree start -p mine` to repeat it or `runtree start -i -p mine` to edit a copy.

For a requested shared workflow, `presets: {ui: {client: local, api: hosted}}` names the same choices.
Only set `defaultPreset: ui` if requested. Bare `start` and `explain` require a default preset.
Review protected choices in a preview. `confirm: true` on an environment or attached task protects
the selection. Confirm interactively or supply `--yes` with authorization."#;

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
and process settings. Stopping a run releases its ownership. The last owner stops the process.
`SERVICE_CONFIG_CHANGED` lists `changedFields` without values. For `callerPath`, check the
requesting shell's PATH. Restore compatible inputs or coordinate a restart with other owners.

Managed processes run in daemon-owned PTYs. The default panes are the runner and a debug
`$SHELL` in the service directory with resolved variables. Customize `layout` and `splits`.
Declared URLs and configuration providers have no runner. `configured` alone establishes no availability.

### External processes

`reuseExternal: {port: 8080}` on a managed environment permits borrowing a matching listener.
With a port, `process` filters the listener itself. `matchCwd` requires evidence of a working
directory inside the service directory; it defaults to true except with repository scope and a fixed
detection port. Configure readiness separately. A direct route or one dynamic named port can use the
detected listener. External proxy routes and ambiguous mappings fail with `EXTERNAL_ENDPOINT_CONFLICT`.

`--no-external-reuse` or personal `runtime: {allowExternalReuse: false}` disables borrowing.
Declared URLs are independent of detection. Runtree never stops external processes, even with `--force`.

### Restart policy

`restart` defaults to `never`. `on-failure` retries unsuccessful exits; `always` also retries clean exits.
Retries use exponential backoff from 500ms to 8s, up to `maxRestarts`, resetting after 30s uptime.
Exits 126/127 and exits within two seconds of initial launch skip retries. This policy does not
establish readiness. See `ready` for explicit monitoring."#;

const ROUTING_SECTION: &str = r#"## HTTP and TCP endpoints (`routing`)

`route: true` gives a managed process an HTTP endpoint. Runtree sets `PORT` (or `route.portVar`).
If the executable needs flags, supply them in `command: ./serve --port {{ port }}`.
Runtree never appends arguments. Dynamic ports follow the process scope (`concepts`).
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

`origin` is the public scheme and authority. `url` includes the optional `route.path` entry path.
`runtree url SERVICE` prints a usable live URL. Set `route.link: false` to suppress the automatic link.
Use `links` for additional destinations.

### Proxy details

- `route.paths` mounts prefixes on the same host. The longest segment-aligned prefix wins:
  `/api` excludes `/api-docs`. The first prefix supplies the default link. Use a mounted path
  or `{{ internalUrl }}/api/health` for readiness. When forwarding through the proxy, send the
  target Host header or connect directly to `{{ services.api.internalUrl }}` to avoid loops.
- Set `routing.bind` and `routing.publicUrl` explicitly for remote access. `RUNTREE_BIND` and
  `RUNTREE_PUBLIC_URL` override these. Public fallback uses a primary host without `name` or
  `subdomain` in the default checkout or a repository route. Use an explicit hostname if ambiguous.
- `routing.shareCookies: true` rewrites eligible proxy cookies to `Domain=<project>.<tld>`,
  excluding `__Host-` cookies and unrelated domains. Ports on the same host do not isolate cookies.
- Inspect local certificates with `runtree daemon tls status`. `daemon tls trust` installs trust."#;

const ENV_SECTION: &str = r#"## Process inputs and exports (`env`)

Each environment defines its own inputs. `dir` is relative to the selected checkout (main checkout
for repository scope). Apply these layers in order:

1. `envFiles`: read files in order, looking in `dir` first and then the checkout root.
   Use `{path: .env.base, required: true}` for required files. Paths can reference a selection,
   for example `.env.{{ services.api.environment }}`. `envExclude` filters loaded and inherited
   names or trailing-wildcard prefixes before service-owned values are applied.
2. `envCommand`: fetch additional or replacement values. Supply a command string or
   `{command, shell, format, ttl, timeout, required, hint}`. Output a key-value object in
   `auto`, `json` or `dotenv` format. Commands can run during previews.
3. `env`: set strings, including references to exported maps or arrays serialized as compact JSON.
4. `envJson`: build structured values and serialize each as a JSON string.
5. `envJsonPatch`: apply an RFC 7396 patch to the current JSON string. A missing base starts as
   an empty object. Invalid JSON fails with `ENV_JSON_PATCH_ERROR`.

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

`runtree env SERVICE --id ID --json`, `shell SERVICE` and `exec -s SERVICE` use available live route
bindings. `--configured` skips launch-time route overrides. `exec --set KEY=VALUE` applies last.
`runtree env SERVICE --id ID --explain KEY --json` traces a redacted value, inputs and previous
writes. This reconstructs current inputs, including normal command resolution. Edited files and
refreshed commands can differ from launch. Traces are ephemeral. `--reveal` conflicts with `--explain`.

The daemon caches fetched values in memory by repository, directory, selection, service, command,
interpreter, format, TTL and caller environment. Use `--refresh-env` with `start`, `restart`, `env`,
`exec` or `run` to bypass the cache. Stopping the daemon clears it.

### Personal preferences

Layers from lowest to highest priority: shared YAML, `~/.runtree/config.yaml` (personal `routing`,
`proxy`, `runtime`, `open`), `~/.runtree/projects/<hash>/config.yaml`, then checkout-local
`runtree.local.yaml`. A personal external reuse prohibition remains in effect across layers.
Use `--state-dir DIR` or `RUNTREE_HOME` to isolate state, socket and personal settings.

HTTP and HTTPS links work by default. Allow additional native schemes in personal `open.trustedSchemes`.
The project list replaces the global list. App mappings, committed configuration and checkout-local
overrides cannot grant permission. File and script schemes remain blocked. Choose clients via
`open.schemes` or `open.apps`; use `"none"` to print a URI. `proxy.caCert`, `routing.cert` and
`routing.key` expand leading `~/`. Forward `{{ env.RUNTREE_PROXY_CA_CERT }}` or
`{{ env.RUNTREE_ROUTING_CA_CERT }}` explicitly when the process needs a configured CA."#;

const READY_SECTION: &str = r#"## Availability and monitoring (`ready`)

Choose an observable signal of availability. A managed process can be running before it accepts work.
Omit `ready` when there is no reliable signal. All configured probes must pass:

- `tcp: "127.0.0.1:{{ ports.rpc }}"` checks a connection. Add `tcpExpect` to check a greeting
  or `tcpSend` and `tcpExpect` to exercise a request and response.
- `http: "{{ internalUrl }}/health"` expects `status: 200` by default. Supply `headers`,
  `bodyContains`, `bodyNotContains` or `json` assertions (see `verify`).
- `command: ./check-ready` succeeds on exit 0. `dir` defaults to the service directory.
  Use `envFrom` for service inputs and `shell` for an explicit interpreter.

Set `interval` and `timeout` as needed. On timeout (exit 6) inspect `error.details.lastFailure`
and OS-observed `listeningPorts` where available. `portsMentionedInLogs` contains unverified clues.

`health: true` repeats the ready probe on managed runners only. Defaults: `interval: 30s`,
`timeout: 5s`, `failures: 3`, `action: warn`. A detailed `health` object can supply its own
HTTP, TCP or command probe. Inspect `health`, `consecutiveFailures`, `lastHealthyAt`,
`lastHealthError` and `restartCount` in status. `action: restart` can recycle an unhealthy
runner up to `maxRestarts`, even with `restart: never`."#;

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

- `http` supports `method`, `headers`, `body`, `status`, `bodyContains`, `bodyNotContains` and `json`.
  Structured request bodies are serialized as JSON. JSON assertions use dot paths with exact values
  or matchers such as `{"$exists": true}`, `{"$nonEmpty": true}`, `{"$ne": null}` and `{"$contains": "ok"}`.
- `command` must exit 0. Use `command: |` with indented source for multiline scripts or YAML
  punctuation. Set `dir` relative to the checkout root, `shell` and `timeout` as needed.
  `envFrom` defaults to the owning service for environment checks. Checks receive configured variables
  and live endpoint templates. Forward launch-time route values explicitly, for example
  `command: APP_PORT={{ port }} ./check`. Compare `env SERVICE --configured` with `env SERVICE`.

`VERIFY_FAILED` (exit 6) retains the run. Inspect `error.details.checks[]` for the failing `id`,
`failure.kind`, `failure.field`, `httpStatus` or `failure.processExitCode`. `error.details.serviceLogs`
contains available excerpts from related managed services. Give short, non-secret explanations on
stderr. After repair, retry `runtree verify --id ID --check SERVICE.CHECK --json` using the exact
returned ID (project checks have no service prefix).

### Machine access

Place `prerequisites` on the environment that needs access. Reserve project checks for shared needs.
`runtree doctor --services --select client=local --select api=hosted --compact --json` inspects
executables **as they exist now** and evaluates applicable checks. For shell scripts it checks
the interpreter only. It never runs the service command. A task may supply a missing
executable; inspect preparation before installing anything. Omit `--compact` for successful checks.

Use `file` (supports `~/` and checkout-relative paths), `host` with optional `expectLoopback`, or
`command` with optional `shell` and `timeout`. Provide a recovery `hint`. `environments` matches
selected environment names. `skipIfReused` can skip a check for an externally reused service.
Required failures exit 1; `required: false` produces a warning. A successful preflight establishes
only the conditions checked."#;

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
  `runtree wt setup reader=local` prepares without launch. Previews leave checks unevaluated.
- `beforeStart` runs after dependencies are ready, immediately before launch. `afterReady` runs
  after readiness and before dependents start. Reused processes skip both launch hooks.
- Full and targeted restarts evaluate preparation. A named managed restart keeps live ports and
  skips launch hooks and verification. A full restart runs the lifecycle again.
- `runtree run sync --id ID --dry-run --json` previews a manual task. Omit `--dry-run` to run it.
  Repeat `--set KEY=VALUE` for temporary overrides. Protected selections and tasks require confirmation.

Give the interpreter and arguments as one string, e.g. `shell: /bin/sh -c` (the inline default).
Source is appended as one argument. Use `command: |` for multiline source. A `file` runs directly
as an executable or as an interpreter argument. See `templates` for escaping.

### Conditional work

Add a read-only `check` when current state reliably identifies a remedy. Respect work done outside
Runtree. Prefer repository tooling over custom dependency validators. For unexpected failures,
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
`watch: {paths: [sources], debounce: 250ms, notifyOnly: true}` reports pending work on changes
without suppressing initial preparation. `interval: 5m` evaluates periodically. Both triggers can
coexist. Bursts coalesce, missed ticks are skipped and failures wait for the next evaluation.
The last owner stops the worker. Manual runs, previews and standalone setup never subscribe.

Inspect `tasks` in `status --active --compact --json` for owners, `watching`, `scheduled`, status
and current failure details. After editing an exclusively owned task, repeat `start` with the same
selection to replace its subscription. A failed replacement retains the previous subscription;
work already performed may have changed files. For `TASK_CONFIG_CHANGED`, inspect `owners` and
`changedFields` before stopping conflicting runs."#;

const WORKTREES_SECTION: &str = r#"## Worktree setup and cleanup (`worktrees`)

`-w` selects a checkout by path, slug or branch. Use an exact path to disambiguate.
`--config` takes priority, followed by the selected checkout's configuration, then the main checkout's.
Local overrides also prefer the selected checkout. You can operate from an unconfigured main checkout:
`runtree start -w feature -i`. In the TUI press `e` to switch runs in a checkout.

`wt new BRANCH` creates a linked checkout. `start` normally seeds missing paths before loading service
inputs. `worktree.autoHydrate: false` or `--no-setup` skips automatic file setup; `--no-tasks` skips
lifecycle tasks and new subscriptions. Each operation observes the current filesystem.

- `worktree.copy`: repository-relative files or directories to copy from the main checkout.
- `worktree.clone`: seed relocatable directories via native copy-on-write where supported.
  Missing sources or unsupported cloning can leave work for repository tooling.
- `worktree.symlink`: use for read-only assets.

`runtree wt setup --dry-run --json` previews file operations. Supply a complete selection, for example
`runtree wt setup reader=local --dry-run --json`, to include planned preparation. Omit `--dry-run`
to apply. `--only copy|clone|symlink` limits setup to one file operation. Existing destinations
are preserved unless forced. `--from-example` explicitly initializes missing env files from templates.
File status `not-configured` means no file steps apply; inspect `prepare` separately for selected tasks.

`start --dry-run` can preview pending copied or symlinked env files from confined main-checkout sources.
Outputs of preparation or optional clones can remain unverified. Review `validation` (`commands`).

`wt list --disk` adds apparent and allocated bytes. `wt rm` stops managed services and runs configured
`preRemove` hooks. External deletion triggers daemon cleanup of orphaned panes, routes and ownership.
`wt gc --dry-run` previews cleanup of orphaned state, slots and `postRemove` hooks. `--prune-git`
also prunes Git metadata. `--stale 7d` considers inactive, clean, fully pushed linked checkouts.
Review candidates carefully; `--force` can bypass safeguards including mounted-volume protection."#;

const TEMPLATES_SECTION: &str = r#"## Template reference (`templates`)

Inspect `runtree docs --schema EnvironmentConfig --fields-only`, then `--field NAME` for restrictions.
`values` expands values, `recursive` visits nested values, `keys+values` also renders nested keys,
`paths` expands file paths, `conditional` follows `interpolate` and `nested` delegates to another type.
Structural fields such as `dir`, `dependsOn` and `route` are literal.

| Context | Examples |
|---|---|
| Project and checkout | `{{ project }}`, `{{ worktree.slug }}`, `{{ worktree.dbSlug }}`, `{{ worktree.branch }}`, `{{ worktree.path }}` |
| Numeric slot | `{{ worktree.slot }}` (main: 0), `{{ worktree.slot % 16 }}` (wraps and can collide) |
| Removal hooks | `{{ worktree.mainPath }}` for the main checkout |
| Run and selection | `{{ run.id }}`, `{{ environment }}`, `{{ services.api.environment }}` |
| Current process inputs | `{{ env.NAME }}`, `${NAME:-fallback}`, `${NAME:?message}` |
| Own endpoints | `{{ origin }}`, `{{ wsOrigin }}`, `{{ url }}`, `{{ hostname }}`, `{{ localUrl }}`, `{{ publicUrl }}` |
| Process bindings | `{{ port }}`, `{{ ports.rpc }}`, `{{ internalUrl }}` (direct loopback for HTTP routes) |
| Selected peer | `{{ services.api.origin }}`, `{{ services.api.ports.rpc }}`, `{{ services.api.exports.urls.primary }}` |
| Bound context (`composition`) | `{{ contexts.paper.name }}`, `{{ contexts.paper.values.width }}` (also available during preparation) |

Use `services.<id>.` to read another selected provider's available endpoint properties.
For multiple TCP ports use the named form. `localUrl` stays local; `publicUrl` falls back to the
local URL. Service values are unavailable to preparation tasks. Removal hooks have only hook metadata.

`${NAME}`, `${NAME:-fallback}` and `${NAME:?message}` look for a nonempty value in the current merged
environment, then the host shell. If neither supplies a value, the first expands to an empty string,
the second uses the fallback and the third fails with `REQUIRED_ENV_MISSING`.
Escape a literal `${NAME}` as `$${NAME}` when interpolation is active.
`interpolate: false` leaves task and check commands, readiness and health TCP payloads and expectations,
and verification request bodies literal. Use `${NAME}` directly there. Other fields, including HTTP
URLs, headers, assertions and environment maps, retain their own template rules.

### Declared URLs

`url` accepts literal HTTP(S) endpoints, bound context strings and public string exports such as
`https://{{ services.api.exports.host }}/docs`. References require selection. Nested or chained
exports and patches must resolve offline from configuration alone. Use a narrow path when siblings
need runtime values. Shell expansion, process inputs, allocated endpoints, credentials and sensitive
parameters are unavailable here. Inspect with `explain`. `TEMPLATE_NOT_SUPPORTED` identifies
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

Runtree builds each object before applying RFC 7396. Object patches merge recursively, null members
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
`runtree env client --id ID --explain ENDPOINTS --json` and the client's `/settings` response."#;

const COMMANDS_SECTION: &str = r#"## Operate and investigate a run (`commands`)

Use `runtree` for the workspace or `runtree start -i` to compose a selection (`composition`).
`init --dry-run --json` previews planned files, checkout paths, `existingConfig` and `projectSource`.
`init` offers an editable starter; replace its placeholder command. `--agents` and `--gitignore`
are opt-in. `init --agents-only --dry-run` previews guide generation for an existing configuration.

### Preview and launch

`runtree start client=local api=hosted --dry-run --compact --json` shows selected providers,
endpoints, reuse, protection, warnings and validation. Omit `--compact` for redacted inputs,
commands, startup order, routes and setup details. A preview can evaluate `envCommand` and inspect
live bindings. It skips preparation checks, launch, readiness and verification. For offline selection
inspection use `explain`. Use `doctor --services` for machine checks (`verify`).

`validation.status` describes input resolution: `complete` means no outstanding required input gaps,
`deferred` uses pending file sources, `unverified` indicates uncertain setup outputs and `missing`
indicates unavailable inputs. `--allow-missing-env` tolerates missing required inputs for inspection.
Read `validated`, `assumed` and `unverified` separately: even a complete preview can have symbolic
ports and untested behavior.

Remove `--dry-run` to start. Add `--foreground` to stream logs and stop on SIGINT/SIGTERM.
`--no-wait` skips readiness, verification and the final process check. `--no-verify` skips verification.
With `--json`, `ok` describes the requested operation. Inspect:

- `id`, `worktree`, `selections` and `services` keyed by ID. `action` describes what Runtree did,
  `state` what it observed, `readiness` the startup probe and `health` ongoing monitoring.
  A process can exit after observation. There is no grace period or log-based success test.
- `passed` means the check succeeded, `not-configured` that no check was specified, and `skipped`
  that checks did not run. Inspect `verify.status` separately from readiness.
- Compact starts and restarts summarize `tasks` by ID and `setup` when applicable. Full output
  includes successful task logs. Both include `recentLogs` when available (up to 10 complete lines
  per newly launched runner). Reuse has no new startup excerpt.

### Target an existing run

`runtree status --active --compact --json` returns `deployments[]`, even for zero or one run.
Full status groups runs under `worktrees[]`. Omit `--active` to include retained exited runners.
Passive status never evaluates secret commands. Use `--id` whenever several runs could match.

| Command | Purpose |
|---|---|
| `runtree url SERVICE --id ID` | Print a live URL. Use `open --list` to inspect links. |
| `runtree env SERVICE --id ID --explain KEY --json` | Reconstruct an input with live bindings. |
| `runtree exec -s SERVICE --id ID -- ./inspect` | Run in service context; `--json` captures redacted output. |
| `runtree shell SERVICE --id ID` | Open an interactive shell. `attach` focuses a pane; `--raw` attaches directly. |
| `runtree restart SERVICE --id ID` | Restart a managed service. Omit SERVICE for a full restart (`tasks`). |
| `runtree stop --id ID` | Release one run. `stop --all` uses recorded ownership across this repository. |

### Recover

Inspect `error.code`, `error.hint` and `error.details`. Startup exits, readiness timeouts and
verification failures include up to 25 lines where available. Each excerpt is redacted and bounded
to 8 KiB (`logsTruncated` when shortened). Snapshots can be empty. Use logs as context.

After rollback, `runnerAvailable: false` means no runner pane remains. Use captured diagnostics,
repair with repository tooling and retry the same selection. For a retained run inspect
`runtree status --id ID --compact --logs 25 --json` for later output and `processExitCode`.
Use `runtree logs SERVICE --id ID --tail 100 --plain` for more or press `d` in the TUI.
For `VERIFY_FAILED` retry the failing check (`verify`). For task failures see `tasks`."#;

const EXIT_CODES_SECTION: &str = r#"## Semantic exit codes (`exit-codes`)

0 success (including successful previews); 1 general error; 2 invalid arguments, configuration or
missing required inputs; 3 not found; 4 confirmation required; 5 conflict; 6 readiness timeout
or verification failure; 7 early service exit or task failure.
`exec` with passthrough stdio preserves the child exit code."#;

const DOC_SECTIONS: &[(&str, &str)] = &[
    ("authoring", AUTHORING_SECTION),
    ("walkthrough", WALKTHROUGH_SECTION),
    ("composition", COMPOSITION_SECTION),
    ("concepts", CONCEPTS_SECTION),
    ("routing", ROUTING_SECTION),
    ("env", ENV_SECTION),
    ("ready", READY_SECTION),
    ("verify", VERIFY_SECTION),
    ("tasks", TASKS_SECTION),
    ("worktrees", WORKTREES_SECTION),
    ("templates", TEMPLATES_SECTION),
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
        ] {
            let doc = render_doc_section(section).unwrap();
            let yaml = doc
                .split_once("```yaml\n")
                .unwrap()
                .1
                .split_once("```")
                .unwrap()
                .0;
            let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
            cfg.validate().unwrap();
            assert!(cfg.presets.is_empty() && cfg.default_preset.is_none());
            for selection in selections {
                crate::composition::catalog(&cfg)
                    .resolve(selection)
                    .unwrap();
            }
        }
    }
}
