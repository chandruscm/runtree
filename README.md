# runtree

Worktree-aware local dev-stack orchestrator for humans and AI coding agents — shipped as a single zero-dependency binary.

> [!WARNING]
> **Experimental (Alpha):** `runtree` is currently in early alpha (`0.1.0-alpha.*`). Expect rough edges, bugs, and breaking changes to `runtree.yaml` and CLI flags as it evolves. Feedback and bug reports are very welcome.

## Why `runtree`?

Running multiple git worktrees in parallel (especially alongside AI coding agents) usually breaks local dev setups: hardcoded ports collide, gitignored `.env` files are missing in new worktrees, and agents get stuck managing background dev servers or reading noisy terminal output.

With `runtree`, you define your stack **once** in `runtree.yaml`, and every worktree — whether started by you, a teammate, or a coding agent — gets isolated ports, clean URLs, hydrated `.env` files, queryable logs, and one-command links to your browser and DB tools.

## Highlights

- **One-file adoption (zero codebase changes) & instant CoW worktree seeding:** Define your stack once in `runtree.yaml` without editing application source code, bundler configs, lockfiles, or `.gitignore` (`runtree init` writes only `runtree.yaml` by default; `--agents` and `--gitignore` are opt-in). New worktrees automatically copy `.env`/cert files (via CoW when available), optionally CoW-clone heavy dependency dirs via `worktree.clone:` (`clonefile(2)` on macOS APFS / `ioctl(FICLONE)` on Linux Btrfs/XFS) skipping redundant `postCreate` installs when lockfiles match `main`, and selectively re-run affected hooks when lockfiles change after `git pull`.
- **Collision-free ports — reverse proxy OR direct HTTPS (plus opt-in cross-worktree cookie sharing):** Automatically allocates free ports and injects port flags across common frameworks (Vite, Next.js, FastAPI/Uvicorn, Rails, Astro, etc.). Choose either the built-in HTTP/WS/TLS reverse proxy (`routing.mode: proxy`, default `*.localhost`, with optional `routing.shareCookies: true` so dev sign-in sessions carry across worktrees) or direct app-terminated HTTP/HTTPS (`routing.mode: direct` with your existing dev domain & trusted TLS certs, exposing `{{ origin }}`, `{{ wsOrigin }}`, and `{{ url }}` without clobbering `vite.config.*`).
- **Dynamic secrets (`envCommand:`) & structured JSON overrides:** Fetch secrets dynamically from Doppler, 1Password, AWS Secrets Manager, or Vault via `envCommand:` (cached strictly in daemon RAM — never written to disk; refresh via `--refresh-env`), then layer `.env` files, `env:`, `envJson:` (YAML → JSON string), and `envJsonPatch:` (RFC 7396 merge patch preserving existing keys in JSON env vars) with `envExclude:` filtering.
- **Persistent PTY panes, continuous health monitoring & interactive TUI:** Runs services inside real OS pseudoterminals via a background daemon so stacks survive closing your terminal. Enable optional `health:` checks (`health: true` or `{ http/tcp/command, interval, failures, action: warn|restart }`) to track `degraded`/`unhealthy` states and auto-recover wedged processes. Run `runtree` for a split-pane TUI with each service's live runner alongside a pre-configured `$SHELL` pane.
- **Queryable, secret-redacted service logs:** Pull or follow logs from any running or crashed service (`runtree logs api -f`, `--tail 100`, `--plain` to strip ANSI codes, `--grep error` or `/regex/i`), with automatic redaction of tokens, passwords, and connection-string credentials.
- **Deep links & pipe-friendly URLs:** Open routed apps, API docs, or per-worktree database connections via `runtree open db` (including **TablePlus** color tags via `statusColor: "{{ env.color }}"`) or print bare live URLs for scripts and browser automation via `runtree url webapp`. Put personal preferences in `~/.runtree/config.yaml` or per-repo `~/.runtree/projects/<hash>/config.yaml` without touching `.gitignore`.
- **Shared or isolated infrastructure & machine prerequisites:** Share heavy services like Postgres/Redis or external SSH tunnels across worktrees (`scope: shared` + `detect:`), declare machine checks under `prerequisites:` (`file`, `host`, `command`, `skipIfReused`, custom `hint`) for `runtree doctor --services`, and switch between `local` and `staging` (`confirm: true` protection).

## Built for AI Coding Agents

`runtree` gives coding agents (Antigravity, Claude Code, Cursor, Codex) a reliable way to run, inspect, and verify your app without babysitting background shell sessions:

- **Zero-file operating instructions (`runtree prompt operate`) & optional repo skill:** Agents can fetch config-tailored operating instructions dynamically with `runtree prompt operate`, or you can opt in to generating `.agents/skills/runtree/SKILL.md` and `AGENTS.md` via `runtree init --agents` (preserving custom sections outside generated markers).
- **Compact JSON, live URLs & semantic exit codes:** Every command emits machine-readable `--json` envelopes and distinct exit codes (`status -w current --compact --json`, `status --active --compact --json`, `runtree url <service>`).
- **Token-efficient debugging:** Agents can preflight binaries, Docker, and repo-declared `prerequisites:` (`runtree doctor --services --json`), inspect clean filtered logs (`runtree logs api --plain --grep error`), run `ready:` and `verify:` HTTP/JSON/TCP checks, and look up config definitions offline (`runtree docs --schema ServiceConfig --compact`).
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
| `runtree init` | Copy AI setup/onboarding prompt or scaffold `runtree.yaml` (`--agents`, `--gitignore` opt-in) |
| `runtree start [services...]` | Start stack or specific services (auto-hydrates worktrees; `--dry-run`, `--foreground`) |
| `runtree stop [services...]` | Stop current deployment (`--all` stops across all worktrees) |
| `runtree restart [services...]` | Restart services or full deployment |
| `runtree status [--routes]` | Live service status, allocated ports, and routes (`--compact`, `--active`) |
| `runtree url [service\|link]` | Print a live resolved URL (bare stdout for scripts/pipes, `--json`, or omit target to list all) |
| `runtree logs [service] [-f]` | Read or follow redacted logs (`-n/--tail`, `--plain`, `--grep <pattern>`, `--pane`) |
| `runtree verify` | Run post-start `verify:` smoke checks against the active deployment |
| `runtree run [task]` | Run a one-shot task defined under `tasks:` (`--set KEY=VAL`) |
| `runtree exec [-s service] -- <cmd...>` | Run any ad-hoc command in a service's or worktree's resolved CWD, live ports & env (alias: `x`; `--shell`, `--set`, `--timeout`, `--json`) |
| `runtree open [link]` | Open a routed URL or native app link (`--list`) |
| `runtree shell [service]` | Open `$SHELL` in a service directory with its resolved environment |
| `runtree env [service]` | Print resolved environment variables (secrets redacted unless `--reveal`; `--refresh-env` refreshes `envCommand` cache) |
| `runtree wt list \| setup \| new \| rm \| gc` | Create, hydrate (`--from-example`), inspect CoW disk usage (`list --disk`), remove, or prune stale clean worktrees (`gc --stale 7d`) |
| `runtree doctor [--services]` | Check DNS, proxy, config portability, `.env` templates, service binaries/Docker, and `prerequisites:` |
| `runtree prompt [setup\|onboard\|operate\|debug] [-c]` | Generate or copy AI prompts for setup, onboarding, daily operation, or debugging |
| `runtree daemon status \| stop \| routes \| tls` | Inspect/stop the background daemon, view routes, or trust local HTTPS CA |
| `runtree docs` | Built-in config reference (`--section`) and JSON Schema (`--schema [DEF] [--compact]`) |

Global flags: `-w, --worktree <wt>`, `-e, --env <env>`, `--json`, `-q, --quiet`, `--config <path>`, `--state-dir <dir>`.

## Personal Machine Preferences (`~/.runtree/config.yaml`)

Keep committed `runtree.yaml` portable for the team and put personal tool preferences (preferred DB client, HTTP debugging proxy like Proxyman, etc.) in `~/.runtree/config.yaml` (global), `~/.runtree/projects/<repo-hash>/config.yaml` (per-repo out-of-tree — zero `.gitignore` changes), or optional gitignored `runtree.local.yaml`:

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
