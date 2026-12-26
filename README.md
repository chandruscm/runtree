# runtree

Agent-first, application-agnostic development environment orchestrator across Git worktrees — shipped as a single native binary.

> **runtree understands infrastructure. Coding agents understand applications. Users define workflows.**

## Why `runtree`?

Running multiple configurations or Git worktrees side by side usually breaks local development: ports collide, fresh worktrees lack untracked files, shared infrastructure gets started twice or torn down under active consumers, and coding agents end up babysitting fragile background shells.

Describe your services and how to run them in this project's `runtree.yaml` or your personal `runtree.local.yaml`. Then choose the services you need from the command line or interactive workspace.

## Highlights

- **Composable services, environments and shared contexts:** Model each independently selectable capability as a `service` and each complete provider (`command`, declared `url`, or configuration-only `exports`) as an `environment`. Combine explicit `service=environment` selections (or opt-in `presets`), enforce selection-only rules with `requires` versus startup/readiness ordering with `dependsOn`, coordinate shared public settings and `confirm: true` protection with `contexts` and `bind`, and consume optional peers via `{{ services.<id>?.<prop> ?? <fallback> }}`.
- **Worktree setup and lifecycle tasks:** Bring missing files over from the main checkout with `worktree.copy`, `worktree.clone` or `worktree.symlink`. Automate recurring work with `tasks` (`prepare`, `beforeStart`, `afterReady`, `beforeStop`, `afterStop`, `watch`, `interval`), run stateless setup via `runtree prepare`, and wait for watch rebuilds to settle via `runtree wait`. runtree checks current files, processes and configured conditions on every run, so it can recognize work done outside runtree.
- **Collision-free routing, wildcard previews and isolated ownership:** Run multiple compositions concurrently in one checkout or across linked worktrees. Choose either direct routing (`routing.mode: direct`) or the built-in HTTP/WS/TLS reverse proxy (`routing.mode: proxy`, with optional `routing.shareCookies: true`, single-level wildcard preview domains via `RUNTREE_PUBLIC_DOMAIN` / `routing.publicDomain`, and automatic loopback probe pinning). Resources are isolated per run by default, shareable at `worktree` or `repository` scope when compatible, and external reuse (`reuseExternal`) is opt-in — runtree never stops external processes, even with `--force`.
- **Atomic ephemeral CI and machine policy:** Run `runtree ci` (or `runtree start --ephemeral --exec`) to start existing presets or explicit selections in a private temporary daemon, run `verify` checks and an optional command, emit redacted JUnit/Markdown/diagnostics artifacts, and tear everything down cleanly. Enforce machine-wide confirmation policies, run/idle limits, external-reuse restrictions and default worktree locations in `~/.runtree/config.yaml` (or `/etc/runtree/config.yaml`).
- **Layered, redacted configuration and structured patches:** Resolve `envFiles`, `envCommand` (cached in daemon RAM, never written to disk; refresh via `--refresh-env`), `env`, `envJson` and `envJsonPatch` in order, plus public `exports` and `exportsPatch` with computed keys. Secrets are redacted across previews, diffs, traces, logs and errors.
- **Observe, don't infer:** Managed processes run inside persistent OS pseudoterminals (PTYs) via a background daemon and interactive split-pane TUI — falling back automatically to piped stdio when PTYs are unavailable — with live process-tree RSS/CPU telemetry and optional memory limits. Availability, liveness and behavior come strictly from process lifecycle events, exit codes and explicitly configured `ready`, `health` and `verify` (HTTP, JSON, TCP, command) checks — never log heuristics or arbitrary startup delays.
- **Built-in design audit, diffing and offline docs:** Audit whole configurations (`runtree inspect --text`), expand YAML anchors (`runtree inspect config`), compare resolved inputs side-by-side (`runtree inspect diff`), preview resolution (`runtree explain`, `runtree start --dry-run`), and query embedded documentation and JSON Schema (`runtree docs`).

## Built for People and AI Coding Agents

Configuration is usually a one-time investment. The CLI and TUI serve both developers and coding agents:

- **Offline setup:** `runtree prompt setup` guides a coding agent through inspecting your repository, editing the selected config, auditing combinations with `runtree inspect` / `inspect diff`, and verifying live runs using embedded docs (`runtree docs --section list`) and field-level schema lookup (`runtree docs --schema EnvironmentConfig --fields-only`).
- **Consistent machine and human output:** Every command supports `--json` (with `--compact` for concise single-line JSON), global `--text` for concise human-readable output in pipes, semantic exit codes (`0`–`7`), stable `UPPER_SNAKE_CASE` error codes and concrete recovery hints.
- **Personal setup:** Choose Personal in `runtree init` to use runtree without adding `runtree.yaml` to your repo. Optional `--agents` guides use only repository YAML.
- **Shared CLI and TUI visibility:** Start, inspect or verify runs from the CLI (`runtree start -i`, `runtree status --active --compact --json`, `runtree logs`, `runtree verify`), or open `runtree` to watch live PTY panes, open links and run commands in service shells.

## Install

### Homebrew (macOS & Linux)
```bash
brew install chandruscm/tap/runtree
```

### npm / npx (macOS & Linux)
```bash
npm install -g @runtree/cli
# or run without installing globally:
npx @runtree/cli init
```

### From Source (Rust 1.88+)
```bash
cargo install --git https://github.com/chandruscm/runtree.git --locked runtree-cli
```

Supported on macOS (Apple Silicon & Intel) and Linux (`x86_64` & `aarch64`, including WSL2).

## Quick Start

**1. Configure a repository (one-time):**
```bash
runtree init                         # Choose Repository or Personal, then edit or copy the setup prompt
runtree inspect --text                # Review dependencies and valid combinations
runtree start client=local api=hosted --dry-run --text   # Preview resolved endpoints and inputs
```

**2. Choose and start services:**
```bash
runtree start client=local api=hosted                     # Start an explicit combination
runtree start client=local api=local db=local             # Run another combination concurrently
runtree start -i                                          # Choose services and environments
runtree                                                   # Open the interactive split-pane TUI
```

In `runtree start -i` or **Start** in the workspace, choose a preset or **Custom**. With no presets, the service list opens directly. Use ↑/↓ or j/k to move and Enter to choose an environment for each service you need. Leave the others unselected. Editing a preset makes a custom copy. Choose **Start services** to run your selection.

In setup and other prompts, **Esc** goes back one step or quits at the first question. **Ctrl+C** quits the whole sequence. In the workspace, this closes the dialog. Press **q** in the main workspace to leave services running and exit. When typing in a service terminal, Ctrl+C goes to the service.

Use Page Up and Page Down to read longer menus. Set `NO_COLOR=1` to turn off menu colors or `RUNTREE_ASCII=1` for plain keyboard symbols. With `TERM=dumb`, setup and simple pickers use numbered choices. Use explicit selections and `runtree status` in place of `start -i` and the workspace.

**3. Inspect, verify and stop:**
```bash
runtree status --active --compact --json
runtree verify --id <RUN_ID> --compact --json
runtree logs api --id <RUN_ID> --plain --grep error
runtree stop --id <RUN_ID>
```

**4. Set up a fresh clone or linked worktree:**
```bash
runtree wt setup client=local api=local --dry-run --text
runtree wt setup client=local api=local --from-example
```

## Example `runtree.yaml`

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
version: 1
project: sample
routing:
  mode: direct
  host: 127.0.0.1

worktree:
  copy: [.env.shared]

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
  db:
    environments:
      local:
        scope: repository
        command: ./run-db --port 5432
        ports: { db: 5432 }
        reuseExternal: { port: 5432 }
        ready:
          tcp: 127.0.0.1:5432

  api:
    environments:
      hosted:
        url: https://api.example.test
      local:
        command: ./serve-api --port {{ port }}
        route: true
        prepare: [deps]
        dependsOn: [db]
        env:
          DB_PORT: "{{ services.db.ports.db }}"
        ready:
          http: "{{ origin }}/health"

  telemetry:
    environments:
      local:
        command: ./serve-telemetry --port {{ port }}
        route: true

  client:
    environments:
      local:
        command: ./serve-client --port {{ port }}
        route: true
        prepare: [deps, sync]
        env:
          API_URL: "{{ services.api.origin }}"
          TELEMETRY_URL: "{{ services.telemetry?.origin ?? null }}"
        ready:
          http: "{{ origin }}/health"
        verify:
          settings:
            http: "{{ origin }}/settings"
            json:
              api: "{{ services.api.origin }}"
        links:
          app: "{{ url }}"
```

With this configuration:
- `runtree start client=local api=hosted` launches only `client`, injects `https://api.example.test`, and leaves `TELEMETRY_URL` unset (or preserves an existing value from `envFiles`).
- `runtree start client=local api=local db=local` starts `db` at repository scope, waits for `db` before starting `api`, and launches `client` in parallel because endpoints resolve before launch.
- `runtree start client=local api=local db=local telemetry=local` also injects `telemetry`'s live origin into `client` without making `telemetry` mandatory.
- Add named `presets` (or save personal presets outside the checkout with `--save-preset NAME`) once your team decides which workflows to shortcut.

Run `runtree docs` (or `runtree docs --section list` / `runtree docs --schema list`) for the complete offline reference.

## Commands

| Command | Description |
|---|---|
| `runtree` | Open the interactive split-pane TUI |
| `runtree explain [SVC=ENV...]` | Review dependencies, shared settings, startup order and checks offline (`--text`, `--compact`, `--no-tls`) |
| `runtree inspect [design\|config\|diff]` | Audit whole-config design (`design`), view anchor-expanded YAML (`config`), or diff resolved inputs (`diff`) |
| `runtree prepare [SVC=ENV...\|--all]` | Run worktree file setup and `prepare:` tasks without starting services or the daemon (`--dry-run`, `--from-example`, `--compact`) |
| `runtree start [SVC=ENV...]` | Start a preset (`-p`) or explicit selection (`-i`, `--dry-run`, `--configured`, `--compact`, `--foreground`, `--no-tls`, `--ephemeral --exec`, `--save-preset`) |
| `runtree ci [SVC=ENV...] [-- CMD]` | Atomic hermetic ephemeral CI run: start, verify, optional command, redacted JUnit/Markdown/diagnostics, bounded teardown |
| `runtree stop [SERVICES...]` | Release a run, stop specific services, or stop all owned runs (`--all`, `--force`, `--compact`) |
| `runtree restart [SERVICES...]` | Re-evaluate preparation and restart a run or named managed services (`--compact`, `--no-wait`, `--no-tls`, `--refresh-env`) |
| `runtree wait [--timeout DUR]` | Block until in-flight watch tasks finish and managed services settle (`--compact`) |
| `runtree status` | Inspect active or retained runs, ports, routes, telemetry, readiness, staleness and `lastVerify` (`--active`, `--all-repos`, `--compact`, `--routes`, `--logs N`) |
| `runtree verify [--check ID]` | Run configured post-start `verify:` checks or retry one exact check (`--compact`, `--yes`) |
| `runtree logs [SERVICES...] [-f]` | Observe, filter, summarize, and checkpoint redacted service logs (`--summary`, `--after`, `--since-mark`, `--request-id`, `--grep`, `--exclude`, `--plain`, `--yes`) |
| `runtree traffic [SERVICE]` | Inspect or stream reverse-proxy HTTP traffic, errors, and request IDs (`--errors`, `--status`, `--request-id`, `-f`) |
| `runtree run [TASK]` | Run a one-shot task defined under `tasks:` (`--dry-run`, `--set KEY=VAL`, `--yes`) |
| `runtree exec [-s SVC] -- <CMD...>` | Run an ad-hoc command in a service or worktree environment (`--capture-logs`, `--settle`, `--only-stderr`, `--cwd`, `--shell`, `--set`, `--configured`, `--dry-run`, `--timeout`) |
| `runtree attach [SERVICE]` | Focus a service pane in the TUI or attach via direct raw PTY (`--raw`, `--pane`) |
| `runtree shell [SERVICE]` | Open an interactive `$SHELL` in a service directory with resolved environment variables (`--configured`, `--yes`) |
| `runtree url [TARGET]` | Print a live resolved service or link URL (bare stdout for scripts, or `--json`) |
| `runtree open [LINK]` | Open a configured URL or native link (`--list`) |
| `runtree env [SERVICE]` | Inspect redacted environment variables or trace one key (`--explain KEY`, `--configured`, `--format`, `--reveal`, `--yes`, `--refresh-env`) |
| `runtree init` | Set up a project or manage existing files (`--personal`, `--mode`, `--from-repo`, `--dry-run`, `--agents`, `--agents-only`, `--agent-dir`, `--copy-prompt`) |
| `runtree wt list \| setup \| new \| rm \| gc` | Manage Git worktrees, prepare missing files (`--from-example`, `--dry-run`), check disk usage (`--disk`), or prune stale worktrees |
| `runtree doctor [--services]` | Check configuration, runtime capabilities (PTY, socket fallback, CA bundle), prerequisites and executables (`--select SVC=ENV`, `-p PRESET`, `--compact`) |
| `runtree daemon status \| stop \| runs \| routes \| default-route \| tls` | Inspect or stop the daemon, list cross-repo active runs, view/retarget proxy routes, or manage the local HTTPS Root CA and merged CA bundle |
| `runtree prompt [setup\|onboard\|operate\|debug]` | Generate or copy (`-c`) a prompt to configure a project, run it locally, manage services or investigate a run (`--id ID`) |
| `runtree docs` | Embedded reference (`--section NAME\|list`) and JSON Schema (`--schema [personal\|machine\|DEF\|list]`, `--fields-only`, `--props`, `--field NAME`, `--compact`) |
| `runtree completion <SHELL>` | Generate shell completions (`bash`, `zsh`, `fish`) |

Global flags: `-w, --worktree <wt>`, `-p, --preset <name>`, `--id <id>`, `--select <svc=env>` (repeatable), `--json`, `--text`, `-q, --quiet`, `--config <path>`, `--state-dir <dir>`.

## Configuration hierarchy (machine, personal and repository)

runtree separates machine-wide policy/defaults, per-clone personal preferences and portable repository topology across three files. Use `runtree inspect config --paths` to inspect all paths, active sources and effective machine boundaries.

| Layer | Location | Owns | Schema |
| --- | --- | --- | --- |
| **Machine** | `/etc/runtree/config.yaml` (optional) and `~/.runtree/config.yaml` | Machine-only boundaries (`policy.confirmMode`, `limits.{maxActiveRuns, idleTimeout}`, `runtime.allowExternalReuse`, `worktree.baseDir`) plus default `open`, `proxy`, and proxy listener defaults `routing.{tld, port, cert, key, bind}` | `runtree docs --schema machine` |
| **Personal** | `~/.runtree/projects/<name>-<hash>/runtree.local.yaml` | Per-clone overrides for `open`, `proxy`, machine `routing.{tld, port, cert, key, bind}` defaults (in `merge`/`override` mode), and `configMode` (`fallback` \| `merge` \| `override`) over project topology (shared across a clone and its linked worktrees) | `runtree docs --schema personal` |
| **Repository** | `./runtree.yaml` (or `.yml`) | Portable project topology (`services`, `tasks`, `contexts`, `worktree`, `routing.publicDomain`, `routing.publicUrl`, optional `presets`) | `runtree docs --schema` |

### Machine-wide policy and defaults

For machine-only boundaries, `/etc/runtree/config.yaml` takes precedence over `$HOME/.runtree/config.yaml`, and neither can be bypassed by `--yes`, `--config`, or `--state-dir` (`RUNTREE_HOME`). Machine-only keys are rejected in repository `runtree.yaml` and personal `runtree.local.yaml`:

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.machine.schema.json
policy:
  confirmMode: tty-only   # allow-yes (default) | tty-only | deny-all
limits:
  maxActiveRuns: 8
  idleTimeout: 2h
runtime:
  allowExternalReuse: false
worktree:
  baseDir: ~/worktrees    # auto-namespaced <baseDir>/<repo>-<hash8>/<slug>, or use {repo}
```

For user defaults (`open`, `proxy`, and `routing.{tld, port, cert, key, bind}`), `$HOME/.runtree/config.yaml` overrides `/etc/runtree/config.yaml`, and personal `runtree.local.yaml` can override `open`, `proxy`, and machine `routing.{tld, port, cert, key, bind}` defaults per clone in `merge` or `override` mode. Repository `runtree.yaml` rejects `open`, `proxy`, `configMode`, `runtime`, `policy`, `limits` and `worktree.baseDir`.

### Project and personal settings

Run `runtree init` and choose **Repository** for a `runtree.yaml` intended for Git, or **Personal** for `~/.runtree/projects/<name>-<hash>/runtree.local.yaml`. The selected worktree uses its own repo file when present, then the main checkout’s. A clone and its linked worktrees share one personal file.

If the file already exists, **Use a coding agent** copies a prompt to help you run the project locally or edit the selected file on request. **Set up this worktree** uses the active settings to prepare missing files and check for setup issues without starting services. **Replace** asks before overwriting your file.

**Update agent guides** uses only this project's `runtree.yaml` or `runtree.yml`. Preview the paths with `runtree init --agents-only --dry-run`, then run `runtree init --agents-only` to write the guides. Add `--agents` when creating a starter to include guides in the same step. runtree keeps existing instructions outside its marked sections.

runtree updates an existing `runtree/SKILL.md` first. Otherwise it looks for a project skills directory, then project instructions or an agent directory. The wizard asks when several locations match. With no existing convention, it uses `.agents/skills/runtree/SKILL.md` and `AGENTS.md`. See `runtree docs --section commands` for supported locations and `--agent-dir`.

An explicit `--config FILE` selects that project file alone and excludes saved personal presets (machine-wide boundaries and machine user defaults for `open`, `proxy` and `routing` still apply). The selected file must be complete. When selecting the personal file explicitly, runtree checks `configMode` but skips automatic merging. Personal YAML accepts `configMode`:

| Mode | With repo YAML | Without repo YAML |
| --- | --- | --- |
| `fallback` (default) | Use the repo | Use personal |
| `merge` | Merge personal changes into the repo config | Use personal if complete |
| `override` | Use personal | Use personal |

Merge combines nested maps by key and replaces lists and scalars. For example, to override local proxy and link settings while retaining the repo's services:

```yaml
configMode: merge
proxy:
  enabled: false
  url: http://127.0.0.1:9090
  caCert: ~/.config/my-proxy/ca.pem
open:
  trustedSchemes:
    - custom-db
  schemes:
    custom-db: none   # print URI instead of launching an external client
```

Only out-of-tree machine or active personal files can authorize native link schemes (`open.trustedSchemes`). Inactive files contribute no permissions or restrictions. Application commands and setup tasks still run relative to the selected checkout and may create files there.

**For agents:** `runtree prompt setup --json` returns instructions, source paths and initialization commands without writing files. `runtree init --json` creates repo YAML. `runtree init --personal --json` creates a fallback starter or a merge stub if repo YAML exists. Add `--mode override` for a fresh independent config or `--from-repo` for a one-time copy. Preview with `--dry-run`.

## Wildcard preview domains

Expose every proxied service behind a single-level wildcard certificate (`*.<publicDomain>`) by setting `routing.publicDomain` or `RUNTREE_PUBLIC_DOMAIN` (with optional `RUNTREE_PUBLIC_SCHEME=https|http`, defaulting to `https`):

```bash
RUNTREE_PUBLIC_DOMAIN=preview.example.test runtree start client=local api=local
```

- **Single-label RFC-1035/6125 hostnames:** Multi-label proxy routes flatten into a single DNS label (`<= 63` chars, hash-suffixed when longer), matching `*.<publicDomain>`.
- **Template URLs (`publicUrl`) & precedence:** `routing.publicUrl` / `RUNTREE_PUBLIC_URL` also supports `{port}` (in `proxy` and `direct` modes) and optional multi-dot `{host}` (in `proxy` mode). Public-origin precedence is `RUNTREE_PUBLIC_DOMAIN > RUNTREE_PUBLIC_URL > routing.publicDomain > routing.publicUrl`.
- **Allowlisted gateway forwarding:** Behind an upstream gateway, `X-Forwarded-Host` is only evaluated when active public routes exist: the proxy matches it strictly against active public route hostnames (on loopback binds, only when `Host` is a local proxy address, rejecting untrusted or malformed values with `403`; on non-loopback binds such as `0.0.0.0`, returning `404` for untrusted or malformed values). In local-only mode with no active public routes, `X-Forwarded-Host` is ignored and stripped.
- **Shared cookies & loopback probes:** `routing.shareCookies: true` rewrites eligible cookies to `Domain=<publicDomain>` on public-domain routes. HTTP probes across `ready`, `health` and `verify` automatically pin public origins to loopback `127.0.0.1` with the target `Host` header so checks succeed inside containers and sandboxes.

## Atomic ephemeral CI (`runtree ci`)

Run existing `presets`, `defaultPreset` or explicit `service=environment` selections in a hermetic CI lifecycle without maintaining a separate CI config:

```bash
# Start services, run verify checks, execute a test command, and tear down cleanly
runtree ci client=local api=local \
  --timeout 5m --shutdown-timeout 6s \
  --junit reports/junit.xml \
  --summary-markdown reports/summary.md \
  --diagnostics-dir reports/diag --diagnostics-on failure \
  -- ./run-tests

# Verify-only mode (omit `-- <cmd>` to assert startup + verify checks pass)
runtree ci -p local
```

`runtree ci` is always non-interactive and always disables external reuse (`--no-external-reuse` implied); pass `--yes` when confirmation is needed and permitted by machine `policy.confirmMode`. Equivalent via `start`: `runtree start --ephemeral [--exec] [SVC=ENV...] -- <cmd>`, which accepts `--non-interactive`, `--no-external-reuse` and `--yes` explicitly. Each ephemeral run allocates a short private temporary `--state-dir` and private daemon (using Linux `PR_SET_CHILD_SUBREAPER` where available), runs optional `-s/--service <SVC>` commands in that service's resolved directory and environment, writes redacted JUnit XML / Markdown / diagnostics artifacts before teardown, and guarantees bounded cleanup on success, failure or interruption.

## License

Licensed under either of:

- [Apache License, Version 2.0](./LICENSE-APACHE)
- [MIT License](./LICENSE-MIT)

at your option. © Chandramohan Sudar

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in runtree by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
