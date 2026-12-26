# Security Policy

## Supported Versions

Security fixes are applied to `main` and released on the latest minor version line.

| Version | Supported |
| --- | --- |
| Latest `0.2.x` / `main` | Yes |
| Older prereleases | No |

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues, pull requests, or discussions.**

Report vulnerabilities privately using GitHub's Private Vulnerability Reporting:

- https://github.com/chandruscm/runtree/security/advisories/new

To help reproduce and triage the issue quickly, please include:

- A description of the vulnerability and its potential impact.
- Minimal reproduction steps or a proof-of-concept `runtree.yaml` / command sequence.
- Your `runtree --version`, operating system, and architecture.
- Any suggested fix or mitigation, if you have one.

Reports are reviewed on a best-effort basis by the maintainer, typically with an initial response within a few days. Please allow reasonable time to investigate and publish a fix before public disclosure.

## Scope

runtree is a local development orchestrator that intentionally executes commands, scripts, checks, `envCommand` hooks, and on-demand `logs:` commands configured by the user in this project's `runtree.yaml` and your personal `runtree.local.yaml`. Because running configured local commands is runtree's core function, arbitrary command execution via a repository's own `runtree.yaml` when the user invokes runtree is expected behavior—treat `runtree.yaml` with the same trust level as a repository build file or shell script.

Examples of **in-scope** vulnerabilities include:

- **Secret redaction leaks:** Secret values from `envCommand`, `envFiles` marked `secret: true`, `secrets:` patterns, redacted exports, or sensitive env vars leaking into logs (managed or on-demand `logs:`), `status --logs`, proxy traffic records, `--json` output, dry-run previews, or error messages. Note: raw interactive terminal attachment (`runtree attach --raw` and the embedded interactive TUI terminal pane) intentionally streams raw VT100 PTY bytes for interactive REPLs and TUIs rather than rewriting terminal escape sequences; use `runtree logs` for redacted output.
- **Trust boundary bypasses:** Repository configuration, CLI flags (`--yes`, `--config`, `--state-dir`), or personal config bypassing machine-wide boundaries in `/etc/runtree/config.yaml` and `~/.runtree/config.yaml` (`policy.confirmMode`, `limits`, `runtime.allowExternalReuse`, `worktree.baseDir`); repository configuration setting or authorizing out-of-tree machine or active personal `open.trustedSchemes`, `open.schemes`, or `open.apps`; or bypassing reverse-proxy `X-Forwarded-Host` allowlisting or `X-Forwarded-Proto` validation. System-wide `/etc/runtree/config.yaml` always fails closed on read or permission errors; for user-level `~/.runtree/config.yaml`, an inaccessible `$HOME/.runtree` directory (`PermissionDenied`, e.g. in restricted sandboxes using `--state-dir`) is treated as absent, while malformed or unreadable files at accessible paths fail closed.
- **Reverse proxy, TLS, and cookie isolation flaws:** Request smuggling, cross-origin/cookie leakage outside configured scopes, or mishandling of local CA certificates/keys.
- **Daemon & IPC boundary issues:** Overly permissive Unix socket / state directory permissions or unintended local privilege escalation.
- **Release & packaging integrity:** Tampering or provenance flaws in official GitHub Release archives, Homebrew formula updates, or npm packages.
