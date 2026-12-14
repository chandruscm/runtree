# runtree

Worktree-aware local dev-stack orchestrator for humans and AI coding agents — shipped as a single zero-dependency binary.

> [!WARNING]
> **Experimental (Alpha):** `runtree` is currently in early alpha (`0.1.0-alpha.*`). Expect rough edges, bugs, and breaking changes to `runtree.yaml` and CLI flags as it evolves. Feedback and bug reports are very welcome.

## Why `runtree`?

Running multiple git worktrees in parallel (especially alongside AI coding agents) usually breaks local dev setups: hardcoded ports collide, gitignored `.env` files are missing in new worktrees, and agents get stuck managing background dev servers or reading noisy terminal output.

With `runtree`, you define your stack **once** in `runtree.yaml`, and every worktree — whether started by you, a teammate, or a coding agent — gets isolated ports, clean URLs, hydrated `.env` files, queryable logs, and one-command links to your browser and DB tools.

## Highlights

- **One-time setup, repeatable across every worktree & teammate:** Author `runtree.yaml` once (manually or by pasting `runtree init`'s setup prompt into your coding agent). New worktrees automatically copy `.env` files (or bootstrap from `.env.example`) and run `postCreate` install hooks on first `runtree start` — and `runtree start` automatically re-runs affected install hooks when lockfiles or `.npmrc` change after `git pull`.
- **Collision-free ports & built-in reverse proxy:** Automatically allocates free ports, injects port/host flags across common frameworks (Vite, Next.js, FastAPI/Uvicorn, Rails, Astro, etc.), and routes clean URLs like `http://<worktree>.<project>.localhost:1356` — including `/api` path routing on the same hostname, WebSockets, and optional local HTTPS (`runtree daemon tls trust`).
- **Persistent PTY panes & interactive TUI:** Runs services inside real OS pseudoterminals via a background daemon so stacks survive closing your terminal. Run `runtree` for a split-pane TUI with each service's live runner alongside a pre-configured `$SHELL` pane in that service's directory and environment.
- **Queryable, secret-redacted service logs:** Pull or follow logs from any running or crashed service (`runtree logs api -f`, `--tail 100`, `--plain` to strip ANSI codes, `--grep error` or `/regex/i`), with automatic redaction of tokens, passwords, and connection-string credentials.
- **Deep links for TablePlus, DBeaver, browsers & Proxyman:** Open routed apps, API docs, or per-worktree database connections via `runtree open db` — including native app integration like **TablePlus** (with environment color tags via `statusColor: "{{ env.color }}"`). Teammates can remap apps or enable Proxyman locally in `~/.runtree/config.yaml` without editing the repo's `runtree.yaml`.
- **Shared or isolated infrastructure & multi-env guardrails:** Share heavy services like Postgres/Redis across worktrees (`scope: shared`) while isolating database names or Redis DB indices per worktree (`{{ worktree.dbSlug }}`, `{{ worktree.slot % 16 }}`), and switch between `local` and `staging` (`confirm: true` protection).

## Built for AI Coding Agents

`runtree` gives coding agents (Antigravity, Claude Code, Cursor, Codex) a reliable way to run, inspect, and verify your app without babysitting background shell sessions:

- **Generated repo skill (`.agents/skills/runtree/SKILL.md`):** `runtree init` writes an agent skill and `AGENTS.md` snippet tailored to your repo so agents immediately know your services, environments, tasks, and URLs.
- **Structured `--json` & semantic exit codes:** Every command emits machine-readable JSON envelopes and distinct exit codes (config error, confirmation required, port/lock conflict, readiness/verify failure, early crash with recent logs).
- **Token-efficient debugging:** Agents can preflight binaries and Docker (`runtree doctor --services --json`), inspect clean filtered logs (`runtree logs api --plain --grep error`), run `ready:` and `verify:` HTTP/JSON/TCP checks, and look up config definitions offline (`runtree docs --schema ServiceConfig --compact`).
- **Shared visibility with humans:** When an agent starts or restarts a stack in a worktree, you can open `runtree` at any time to watch its live panes, open links, or type directly into a service shell.

## Install

### Homebrew (macOS & Linux)
```bash
brew install chandruscm/tap/runtree
```

### From Source (Rust 1.88+)
```bash
cargo install --git https://github.com/chandruscm/runtree.git --locked runtree-cli
```

Supported on macOS (Apple Silicon & Intel) and Linux (`x86_64` & `aarch64`, including WSL2).

## Quick Start

**1. Set up a repo (one-time):**
```bash
runtree init          # Copy an AI setup prompt for your coding agent, or scaffold runtree.yaml + agent skill
runtree start         # Start the stack in the background and wait for ready checks
runtree               # Open the interactive split-pane TUI
```

**2. Onboard a fresh clone or new worktree:**
```bash
runtree wt setup --from-example
runtree start
```

**3. Inspect logs & open tools:**
```bash
runtree logs api --plain --grep error
runtree open web      # Opens routed app URL in your browser
runtree open db       # Opens worktree DB connection in TablePlus (or your configured DB client)
```

## Example `runtree.yaml`

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
version: 1
project: myapp

services:
  postgres:
    command: docker compose up postgres
    scope: shared
    ready:
      tcp: 127.0.0.1:5432
    detect:
      port: 5432
      matchCwd: false
    links:
      db:
        url: "postgresql://postgres:postgres@127.0.0.1:5432/{{ project }}_{{ worktree.dbSlug }}"
        app: TablePlus
        query:
          statusColor: "{{ env.color }}"

  api:
    dir: apps/api
    command: uvicorn main:app --reload
    dependsOn: [postgres]
    beforeStart: [migrate]
    route:
      paths: ["/api"]
    ready:
      http: "{{ internalUrl }}/api/health"
    links:
      docs: "{{ url }}/api/docs"

  web:
    dir: apps/web
    command: pnpm dev
    dependsOn: [api]
    route: true

tasks:
  migrate:
    dir: apps/api
    envFrom: api
    command: alembic upgrade head

worktree:
  copy: [".env"]
  postCreate:
    - pnpm install --frozen-lockfile

environments:
  local:
    default: true
    color: "2E8B57"
    services: [postgres, api, web]
  staging:
    confirm: true
    color: "D97706"
    envFiles: [{ path: ".env.staging", required: true }]
    services: [api, web]
```

Run `runtree docs` or `runtree docs --schema` for the full offline reference.

## Commands

| Command | Description |
|---|---|
| `runtree` | Open the interactive split-pane TUI |
| `runtree init` | Copy AI setup/onboarding prompt or scaffold `runtree.yaml` + `.agents/skills/runtree/SKILL.md` |
| `runtree start [services...]` | Start stack or specific services (auto-hydrates worktrees; `--dry-run`, `--foreground`) |
| `runtree stop [services...]` | Stop current deployment (`--all` stops across all worktrees) |
| `runtree restart [services...]` | Restart services or full deployment |
| `runtree status [--routes]` | Live service status, allocated ports, and proxy routes across worktrees |
| `runtree logs [service] [-f]` | Read or follow redacted logs (`-n/--tail`, `--plain`, `--grep <pattern>`, `--pane`) |
| `runtree verify` | Run post-start `verify:` smoke checks against the active deployment |
| `runtree run [task]` | Run a one-shot task defined under `tasks:` (`--set KEY=VAL`) |
| `runtree open [link]` | Open a routed URL or native app link (`--list`) |
| `runtree shell [service]` | Open `$SHELL` in a service directory with its resolved environment |
| `runtree env [service]` | Print resolved environment variables (secrets redacted unless `--reveal`) |
| `runtree wt list \| setup \| new \| rm \| gc` | Create, hydrate (`--from-example`), list, remove, or garbage-collect git worktrees |
| `runtree doctor [--services]` | Check DNS, proxy port, config portability, `.env` templates, and service binaries/Docker |
| `runtree prompt [setup\|onboard\|debug] [-c]` | Generate or copy AI prompts for repo setup, machine onboarding, or live debugging |
| `runtree daemon status \| stop \| routes \| tls` | Inspect/stop the background daemon, view routes, or trust local HTTPS CA |
| `runtree docs` | Built-in config reference (`--section`) and JSON Schema (`--schema [DEF] [--compact]`) |

Global flags: `-w, --worktree <wt>`, `-e, --env <env>`, `--json`, `-q, --quiet`, `--config <path>`, `--state-dir <dir>`.

## Personal Machine Preferences (`~/.runtree/config.yaml`)

Keep committed `runtree.yaml` portable for the team and put personal tool preferences (preferred DB client, HTTP debugging proxy like Proxyman, etc.) in `~/.runtree/config.yaml` or gitignored `runtree.local.yaml`:

```yaml
proxy:
  enabled: false
  url: http://127.0.0.1:9090
  caCert: ~/.proxyman/proxyman-ca.pem
open:
  schemes:
    postgresql: DBeaver   # override TablePlus -> DBeaver, or "none" to print/copy URI
    redis: none
```

## License

[MIT](./LICENSE) © Chandramohan Sudar
