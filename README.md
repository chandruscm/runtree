# runtree

Agent-first, application-agnostic development environment orchestrator across Git worktrees — shipped as a single native binary.

> **runtree understands infrastructure. Coding agents understand applications. Users define workflows.**

## Why `runtree`?

Running multiple configurations or Git worktrees side by side usually breaks local development: ports collide, fresh worktrees lack untracked files, shared infrastructure gets started twice or torn down under active consumers, and coding agents end up babysitting fragile background shells.

With `runtree`, you describe your application's capabilities and providers once in `runtree.yaml` — leaving application sources and `.env` files intact — and compose isolated or shared environments predictably from the CLI or TUI.

## Highlights

- **Composable services, environments and shared contexts:** Model each independently selectable capability as a `service` and each complete provider (`command`, declared `url`, or configuration-only `exports`) as an `environment`. Combine explicit `service=environment` selections (or opt-in `presets`), enforce selection-only rules with `requires` versus startup/readiness ordering with `dependsOn`, coordinate shared public settings and `confirm: true` protection with `contexts` and `bind`, and consume optional peers via `{{ services.<id>?.<prop> ?? <fallback> }}`.
- **Stateless worktree hydration and preparation:** Seed missing files into linked worktrees with `worktree.{copy,clone,symlink}` (using Copy-on-Write clones where supported) and automate recurring work with scoped `tasks` (`prepare`, `beforeStart`, `afterReady`, `watch`, `interval`). runtree observes current filesystem, process and check conditions on every run rather than persisting task fingerprints or completion records, respecting work done outside runtree.
- **Collision-free routing and isolated ownership:** Run multiple compositions concurrently in one checkout or across linked worktrees. Choose either direct routing (`routing.mode: direct`) or the built-in HTTP/WS/TLS reverse proxy (`routing.mode: proxy`, with optional `routing.shareCookies: true`). Resources are isolated per run by default, shareable at `worktree` or `repository` scope when compatible, and external reuse (`reuseExternal`) is opt-in — runtree never stops external processes, even with `--force`.
- **Layered, redacted configuration and structured patches:** Resolve `envFiles`, `envCommand` (cached in daemon RAM, never written to disk; refresh via `--refresh-env`), `env`, `envJson` and `envJsonPatch` in order, plus public `exports` and `exportsPatch` with computed keys. Secrets are redacted across previews, diffs, traces, logs and errors.
- **Observe, don't infer:** Managed processes run inside persistent OS pseudoterminals (PTYs) via a background daemon and interactive split-pane TUI. Availability, liveness and behavior come strictly from process lifecycle events, exit codes and explicitly configured `ready`, `health` and `verify` (HTTP, JSON, TCP, command) checks — never log heuristics or arbitrary startup delays.
- **Built-in design audit, diffing and offline docs:** Audit whole configurations (`runtree inspect --text`), expand YAML anchors (`runtree inspect config`), compare resolved inputs side-by-side (`runtree inspect diff`), preview resolution (`runtree explain`, `runtree start --dry-run`), and query embedded documentation and JSON Schema (`runtree docs`).

## Built for People and AI Coding Agents

Authoring `runtree.yaml` is usually a one-time investment; everyday CLI and TUI workflows serve both developers and coding agents:

- **Self-describing offline setup:** `runtree prompt setup` guides a coding agent through inspecting your repository, authoring `runtree.yaml`, auditing combinations with `runtree inspect` / `inspect diff`, and verifying live runs using embedded docs (`runtree docs --section list`) and field-level schema lookup (`runtree docs --schema EnvironmentConfig --fields-only`).
- **Consistent machine and human output:** Every command supports `--json` (with `--compact` for concise single-line JSON), global `--text` for concise human-readable output in pipes, semantic exit codes (`0`–`7`), stable `UPPER_SNAKE_CASE` error codes and concrete recovery hints.
- **Zero extra repo files required:** `runtree init` writes only `runtree.yaml` by default; `runtree prompt operate` and `runtree prompt onboard` generate config-driven instructions dynamically, while `runtree init --agents` optionally writes `.agents/skills/runtree/SKILL.md` and an `AGENTS.md` block.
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
runtree prompt setup --copy           # Copy the agent setup prompt (or run `runtree init` for a starter file)
runtree inspect --text                # Audit contexts, coupling, protection and valid combinations
runtree start client=local api=hosted --dry-run --text   # Preview resolved endpoints and inputs
```

**2. Compose and run environments:**
```bash
runtree start client=local api=hosted                     # Start an explicit combination
runtree start client=local api=local db=local             # Run another combination concurrently
runtree start -i                                          # Compose interactively in the terminal
runtree                                                   # Open the interactive split-pane TUI
```

**3. Inspect, verify and stop:**
```bash
runtree status --active --compact --json
runtree verify --id <RUN_ID> --compact --json
runtree logs api --id <RUN_ID> --plain --grep error
runtree stop --id <RUN_ID>
```

**4. Hydrate a fresh clone or linked worktree:**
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
| `runtree explain [SVC=ENV...]` | Inspect provider requirements, contexts, launch waves and checks offline (`--text`, `--compact`) |
| `runtree inspect [design\|config\|diff]` | Audit whole-config design (`design`), view anchor-expanded YAML (`config`), or diff resolved inputs (`diff`) |
| `runtree start [SVC=ENV...]` | Start a preset (`-p`) or explicit selection (`-i`, `--dry-run`, `--configured`, `--compact`, `--foreground`, `--save-preset`) |
| `runtree stop [SERVICES...]` | Release a run, stop specific services, or stop all owned runs (`--all`, `--force`, `--compact`) |
| `runtree restart [SERVICES...]` | Re-evaluate preparation and restart a run or named managed services (`--compact`, `--no-wait`, `--refresh-env`) |
| `runtree status` | Inspect active or retained runs, ports, routes, readiness and `lastVerify` (`--active`, `--compact`, `--routes`, `--logs N`) |
| `runtree verify [--check ID]` | Run configured post-start `verify:` checks or retry one exact check (`--compact`) |
| `runtree logs [SERVICE] [-f]` | Read or follow redacted service logs (`-n/--tail`, `--plain`, `--grep <pattern>`, `--pane`) |
| `runtree run [TASK]` | Run a one-shot task defined under `tasks:` (`--dry-run`, `--set KEY=VAL`, `--yes`) |
| `runtree exec [-s SVC] -- <CMD...>` | Run an ad-hoc command in a service or worktree environment (`--cwd`, `--shell`, `--set`, `--configured`, `--dry-run`, `--timeout`) |
| `runtree attach [SERVICE]` | Focus a service pane in the TUI or attach via direct raw PTY (`--raw`, `--pane`) |
| `runtree shell [SERVICE]` | Open an interactive `$SHELL` in a service directory with resolved environment variables (`--configured`) |
| `runtree url [TARGET]` | Print a live resolved service or link URL (bare stdout for scripts, or `--json`) |
| `runtree open [LINK]` | Open a configured URL or native link (`--list`) |
| `runtree env [SERVICE]` | Inspect redacted environment variables or trace one key (`--explain KEY`, `--configured`, `--format`, `--reveal`, `--refresh-env`) |
| `runtree init` | Guided onboarding or editable starter (`--dry-run`, `--agents`, `--agents-only`, `--gitignore`, `--copy-prompt`) |
| `runtree wt list \| setup \| new \| rm \| gc` | Manage Git worktrees, hydrate missing files (`--from-example`, `--dry-run`), check CoW disk usage (`--disk`), or prune stale worktrees |
| `runtree doctor [--services]` | Check configuration, machine prerequisites and executables (`--select SVC=ENV`, `-p PRESET`, `--compact`) |
| `runtree daemon status \| stop \| routes \| tls` | Inspect or stop the background daemon, view active proxy routes, or manage the local HTTPS Root CA |
| `runtree prompt [setup\|onboard\|operate\|debug]` | Generate or copy (`-c`) agent prompts for setup, onboarding, operation or debugging (`--id ID`) |
| `runtree docs` | Embedded reference (`--section NAME\|list`) and JSON Schema (`--schema [DEF\|list]`, `--fields-only`, `--props`, `--field NAME`, `--compact`) |
| `runtree completion <SHELL>` | Generate shell completions (`bash`, `zsh`, `fish`) |

Global flags: `-w, --worktree <wt>`, `-p, --preset <name>`, `--id <id>`, `--select <svc=env>` (repeatable), `--json`, `--text`, `-q, --quiet`, `--config <path>`, `--state-dir <dir>`.

## Personal Machine Preferences

Keep committed `runtree.yaml` portable for the team. Store personal preferences in `~/.runtree/config.yaml` (global), `~/.runtree/projects/<repo-hash>/config.yaml` (per-repository, outside the checkout), or an optional gitignored `runtree.local.yaml`:

```yaml
runtime:
  allowExternalReuse: true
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

Native URI schemes beyond `http`/`https` can only be trusted from personal `~/.runtree/` configuration — repository files and `runtree.local.yaml` cannot grant native scheme permissions or override a personal `allowExternalReuse: false`.

## License

[MIT](./LICENSE) © Chandramohan Sudar
