use std::path::Path;

use runtree_protocol::{RouteMode, RuntreeConfig, ServiceScope, WorktreeInfo};

use crate::command::inspect_service_executable;
use crate::detector::RuntimeSnapshot;
use crate::paths::{
    find_project_user_config_file, find_user_config_file, project_user_config_path_hint,
};
use crate::resolver::{ResolveOptions, get_default_env_name, resolve_deployment};
use crate::skill::{clone_guidance, render_operating_instructions};
use crate::worktrees::find_missing_env_template_pairs;

/// Agents discover the application. Setup must not assume a user's workflows.
pub fn build_setup_prompt(repo_root: &Path, repo_name: &str) -> String {
    format!(r#"Set up Runtree for `{repo_name}` in `{}`. Use the supplied Runtree binary for all commands.

1. Inspect the repository's development instructions, actual commands, configuration, fresh-checkout setup steps, and any incompatible cross-service environment pairings. Start with `runtree docs --section composition` and consult `env`, `worktrees`, `verify`, or `runtree docs --schema <Definition> --fields-only` only as needed.
2. Create or update only `runtree.yaml` (version 1). Preserve existing choices. Leave application sources and .env files untouched; keep secrets out of configuration and output. Define complete `services.<id>.environments.<name>` entries with explicit commands, port arguments, inputs, structured `exports`, `compatibleWith` rules where selections must align, readiness probes, and `dependsOn`. Use `worktree.copy` or `clone` only for seeding. Put installs and synchronization in named `tasks` with current-state `check` and `scope: worktree`, referenced by each relevant environment’s `prepare`. Use `beforeStart` for work needing live dependencies. Long-lived infrastructure such as tunnels are services with readiness and explicit sharing scope. Model auth, local certs, `/etc/hosts` and CLIs as `prerequisites`, application correctness as `verify`. Prefer separate configuration-only providers for independent choices. Restrict compatibility only for application invariants. Pass resolved values through process environments and prefer existing commands and inline checks.
3. Use explicit `service=environment` selections, including every required provider. Replace PAIRS below with space-separated pairs. Inspect `runtree explain PAIRS --json`, `runtree doctor --services --select ... --compact --json` (repeating `--select` per pair), `runtree wt setup PAIRS --dry-run --json`, and `runtree start PAIRS --dry-run --compact --json` (checking `validation` coverage if `--allow-missing-env` is needed). Launch a representative safe selection with `runtree start PAIRS --compact --json`. Verify actual behavior with configured checks or an independent observation. Respect confirmations and existing runs. Report missing credentials or prerequisites precisely. Exhaustive combinations are outside basic setup.
4. For ongoing synchronization prefer a checked task with native `watch` paths (see `docs --section tasks`); consider `notifyOnly` for disruptive changes. Use `interval` only for recurring work needed during active runs.
5. Check the diff. Report available choices, working example commands, what you verified live, what is automated for fresh worktrees vs. one-time machine prerequisites or blockers, and any runs left active. Show `runtree start -i` and how to save a personal preset. Ask which workflows the user wants before adding presets. Omit `presets` and `defaultPreset` unless explicitly requested."#,
        repo_root.display()
    )
}

fn describe_host_platform() -> String {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let is_wsl = std::env::var("WSL_DISTRO_NAME").is_ok() || std::env::var("WSL_INTEROP").is_ok();
    if is_wsl {
        format!("{os}/{arch} (WSL2)")
    } else {
        format!("{os}/{arch}")
    }
}

/// Generates a teammate/new-machine onboarding prompt for a repository that ALREADY has
/// `runtree.yaml` committed. Instructs the coding agent to verify prerequisites, initialize
/// missing `.env` files from `.env.example`, bootstrap `main` via `runtree wt setup`, and start
/// & verify the stack WITHOUT modifying committed `runtree.yaml` or app source files.
pub fn build_onboard_prompt(
    repo_root: &Path,
    wt_path: &Path,
    worktree: &WorktreeInfo,
    config: &RuntreeConfig,
    config_path: &Path,
) -> String {
    build_onboard_prompt_with_runtime(repo_root, wt_path, worktree, config, config_path, None)
}

pub fn build_onboard_prompt_with_runtime(
    repo_root: &Path,
    wt_path: &Path,
    worktree: &WorktreeInfo,
    config: &RuntreeConfig,
    config_path: &Path,
    runtime: Option<&RuntimeSnapshot>,
) -> String {
    let default_env = get_default_env_name(config);
    let start_target = crate::skill::start_target(config);
    let doctor = crate::skill::doctor_command(config);
    let available = crate::skill::choices(config);
    let platform = describe_host_platform();

    let mut shared_svcs = Vec::new();
    let mut app_svcs = Vec::new();
    let defaults = crate::composition::catalog(config).resolve("");
    if let Ok(ref selection) = defaults {
        for id in selection.selections.keys() {
            let svc = selection.environment(&config.services, id);
            if svc.command.is_empty() {
                continue;
            }
            match svc.scope {
                ServiceScope::Repository => shared_svcs.push(id.as_str()),
                ServiceScope::Run | ServiceScope::Worktree => app_svcs.push(id.as_str()),
            }
        }
    }

    let missing_templates = find_missing_env_template_pairs(config, wt_path);
    let env_template_line = if missing_templates.is_empty() {
        "All configured `.env` files are already present (or no `.env.example` templates missing)."
            .to_string()
    } else {
        let pairs: Vec<String> = missing_templates
            .iter()
            .map(|(dst, tpl)| format!("`{dst}` ← `{tpl}`"))
            .collect();
        format!(
            "Missing gitignored env files with templates: {}",
            pairs.join(", ")
        )
    };

    // Fast read-only preflight snapshot for the default preset
    let mut preflight_lines = Vec::new();
    let mut uses_proxy = false;
    if !default_env.is_empty() && let Ok(resolved) = resolve_deployment(
        config,
        worktree,
        &default_env,
        &repo_root.to_string_lossy(),
        &ResolveOptions {
            allow_missing_required_env: true,
            ..Default::default()
        },
    ) {
        uses_proxy = resolved.routing_enabled
            && resolved
                .services
                .iter()
                .any(|s| s.route.as_ref().is_some_and(|r| r.mode == RouteMode::Proxy));
        let reused = runtime
            .map(|s| s.external_services(&resolved))
            .unwrap_or_default();
        let caller_path = std::env::var("PATH").ok();
        for svc in &resolved.services {
            if svc.command.is_empty() {
                continue;
            }
            let check = inspect_service_executable(
                config,
                &resolved,
                svc,
                caller_path.as_deref(),
                reused.get(&svc.id).map(String::as_str),
            );
            if check.ok {
                let ver = check
                    .reuse
                    .as_deref()
                    .map(|v| format!(" ({v})"))
                    .unwrap_or_default();
                preflight_lines.push(format!("  - `{}`: OK — `{}`{ver}", check.service, check.binary));
            } else {
                preflight_lines.push(format!(
                    "  - `{}`: {} — {}",
                    check.service,
                    check.status.to_uppercase(),
                    check.error.as_deref().unwrap_or("binary check failed")
                ));
            }
            if let Some(hint) = check.hint {
                preflight_lines.push(format!("    {hint}"));
            }
        }
    }

    let preflight_block = if preflight_lines.is_empty() {
        format!("  - Choose the required pairs, then run `{doctor} --json` (repeat `--select` per pair).")
    } else {
        preflight_lines.join("\n")
    };

    let personal_cfg_status = match (
        find_user_config_file(),
        find_project_user_config_file(repo_root),
    ) {
        (Some(u), Some(p)) => format!("Global `{}`, per-repo `{}`", u.display(), p.display()),
        (Some(u), None) => format!("Global `{}`", u.display()),
        (None, Some(p)) => format!("Per-repo `{}`", p.display()),
        (None, None) => {
            let proj_hint = project_user_config_path_hint(repo_root)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "~/.runtree/projects/<hash>/config.yaml".into());
            format!(
                "None yet (optional — `~/.runtree/config.yaml` for global prefs or `{proj_hint}` for per-repo overrides)"
            )
        }
    };

    let shared_summary = if shared_svcs.is_empty() {
        "none".to_string()
    } else {
        shared_svcs.join(", ")
    };
    let app_summary = if app_svcs.is_empty() {
        "none".to_string()
    } else {
        app_svcs.join(", ")
    };

    let has_env_files = config.environments().any(|s| !s.env_files.is_empty());
    let notes_block = if config.notes.is_empty() {
        String::new()
    } else {
        let items: Vec<String> = config.notes.iter().map(|n| format!("- {n}")).collect();
        format!("\n### Project Notes\n{}\n", items.join("\n"))
    };

    let mut prereq_bullets = vec![
        "   - Missing or broken runtime binaries: tell the user what is missing and ask before installing system-wide tools."
            .to_string(),
    ];
    if !config.prerequisites.is_empty()
        || config.environments().any(|e| !e.prerequisites.is_empty())
    {
        prereq_bullets.push(
            "   - Failing `prerequisites` checks: follow each check's `hint` (e.g. auth login, cert setup, or `/etc/hosts` entry)."
                .to_string(),
        );
    }
    if uses_proxy {
        prereq_bullets.push(format!(
            "   - Port conflicts on the built-in proxy port (`{}`) or wildcard `*.localhost` DNS warnings: explain clearly and offer a personal override in `~/.runtree/config.yaml`.",
            config.routing.effective_port()
        ));
    }

    let env_phase = if has_env_files || !missing_templates.is_empty() {
        "\n### Phase 2 — Initialize Missing Gitignored Env Files\n\
         1. If any configured `envFiles` are missing and sibling `.env.example` / `.env.sample` templates exist, copy them (or run `runtree wt setup --from-example --json`, which never overwrites existing files).\n\
         2. Populate local development values as needed and ask the user for any real credentials/secrets (never commit `.env` files).\n"
    } else {
        ""
    };

    let clone_note = clone_guidance(config)
        .map(|note| format!("\n- {note}"))
        .unwrap_or_default();
    let bootstrap_phase = if !config.tasks.is_empty()
        || (!worktree.is_main && !config.worktree.clone.is_empty())
    {
        "\n### Phase 3 — Bootstrap Checkout (`runtree wt setup --json`)\n\
         1. Run `runtree wt setup PAIRS --json` with explicit selections and check the hydration status, warnings and missing sources.\n\
         2. If any step fails (e.g. toolchain version mismatch), resolve the local environment issue and re-run `runtree wt setup --json`.\n"
    } else {
        ""
    };

    let default_env = config
        .default_preset
        .as_deref()
        .unwrap_or("none — choose services with runtree start -i");
    let default_summary = if config.default_preset.is_some() {
        format!("Default managed services: worktree [{app_summary}], shared [{shared_summary}]")
    } else {
        "Ask which services to run. Include every required provider explicitly; do not invent presets or a default.".into()
    };
    format!(
        r#"You are onboarding this developer's machine to run **`{project}`** locally using its existing **`runtree`** configuration.

> **GOLDEN RULE — DO NOT EDIT COMMITTED CONFIG OR APP SOURCE:**
> `{cfg_display}` is already configured and shared by the whole team. **Do NOT rewrite `runtree.yaml`**, application configs, or app source files unless the user explicitly reports a genuine repo bug. Put any personal machine preferences strictly in **`~/.runtree/config.yaml`** (machine-wide) or **`~/.runtree/projects/<hash>/config.yaml`** (per-repo, no `.gitignore` changes needed).

### Current Machine & Repo Snapshot
- Platform: `{platform}` · Worktree: `{wt_slug}` (`isMain={is_main}`)
- Committed config: `{cfg_display}` · Default preset: `{default_env}`
- Available choices: {available}
- {default_summary}
- Preparation: run `runtree wt setup PAIRS --json` for the chosen explicit selections. Checks inspect the current checkout.{clone_note}
- Local env files: {env_template_line}
- Personal user config: {personal_cfg_status}
- Live service preflight:
{preflight_block}
{notes_block}
### Phase 1 — Verify Prerequisites (`{doctor} --json`)
1. Review `runtree explain {start_target} --json`, then `{doctor} --compact --json` for failures and hints. Omit `--compact` for successful checks and sandbox details.
2. Resolve any failing prerequisite before booting services:
{prereq_bullets}
{env_phase}{bootstrap_phase}
### Final Phase — Start, Verify & Hand Off
1. Run `runtree start {start_target} --compact --json` and confirm `exit 0`.
2. On failure, inspect `runtree logs <service> --plain --grep error` and fix the local machine issue (without altering committed `runtree.yaml` or app source).
3. Run `runtree status -w current --compact --json` and `runtree url --json`, then hand off to the user:
   - The live service URLs and quick commands: `runtree` (TUI), `runtree open`, `runtree url <service>`, `runtree stop`, and `runtree wt new <branch>`.

### Done Criteria
- [ ] `{doctor} --json` is healthy (`ok: true`) on this machine.
- [ ] `runtree start {start_target} --compact --json` exits `0`.
- [ ] `git status` is clean — committed `runtree.yaml` and repo files were not modified.
"#,
        project = config.project,
        cfg_display = config_path.display(),
        wt_slug = worktree.slug,
        is_main = worktree.is_main,
        prereq_bullets = prereq_bullets.join("\n"),
    )
}

/// Generates dynamic, strictly config-driven operating instructions (`runtree prompt operate`)
/// so coding agents can learn how to operate a single-file `runtree.yaml` repo with zero
/// extra `SKILL.md` or `AGENTS.md` files committed.
pub fn build_operate_prompt(config: &RuntreeConfig, config_path: &Path) -> String {
    let body = render_operating_instructions(config);
    format!(
        "{body}\n\n---\n_Generated dynamically from `{}` by `runtree prompt operate`._\n",
        config_path.display()
    )
}

/// Generates a structured diagnostic prompt for an AI coding agent to debug a failing stack or service.
pub fn build_debug_prompt(
    repo_name: &str,
    worktree_slug: &str,
    env_name: &str,
    service_filter: Option<&str>,
    status_json: &str,
    recent_logs: Option<&str>,
) -> String {
    let selector = if env_name.contains('=') {
        format!("--select {env_name}")
    } else if env_name.is_empty() {
        String::new()
    } else {
        format!("-p {env_name}")
    };
    let target = service_filter.unwrap_or("the active stack");
    let logs_section = match recent_logs {
        Some(logs) if !logs.trim().is_empty() => {
            format!("\n### Recent Redacted Logs ({target})\n```\n{logs}\n```\n")
        }
        _ => String::new(),
    };

    format!(
        r#"Debug `{target}` in **`{repo_name}`** (worktree `{worktree_slug}`, selection `{env_name}`) managed by `runtree`.

### Live `runtree status --json` Snapshot
```json
{status_json}
```
{logs_section}
### Investigation Checklist
1. Run `runtree doctor --services {selector} --json` and `runtree status --routes --json` to check daemon/proxy health, configuration, sandbox restrictions (`--state-dir /tmp/runtree` if blocked), and executable availability.
2. Search service logs cleanly with `runtree logs <service> -w {worktree_slug} {selector} -n 200 --plain --grep error` (or `--json`) and inspect resolved env vars with `runtree env <service> -w {worktree_slug} {selector} --json`. Compare with `--configured` to identify live route port/host overrides.
3. Run `runtree verify -w {worktree_slug} {selector} --json` to see which post-start health/smoke checks are failing.
4. Check the most common root causes:
   - **Early crash (`exitCode: 7` / `SERVICE_EXITED`):** check missing `.env` or deps in a fresh worktree (`runtree wt setup --json`), missing executables, missing env vars, or unapplied dev-mode DB migrations (`runtree run <task>`).
   - **Readiness timeout or verify failure (`exitCode: 6`):** check `details.lastFailure` and OS-observed `details.listeningPorts`. Treat `details.portsMentionedInLogs` as clues only; a logged URL can point to another process.
   - **`508 Loop Detected`:** check forwarding rules and the upstream Host header (prefer `route.paths` or `{{{{ services.<api>.internalUrl }}}}`).
   - **Cross-worktree glitches:** compare live ports, origins, shared resources and per-worktree state. Trace how the application consumes those values before proposing overrides.
5. After fixing the root cause, restart with `runtree restart <service> -w {worktree_slug} {selector} --compact --json`, re-run `runtree verify -w {worktree_slug} {selector} --json`, and confirm `runtree status -w {worktree_slug} {selector} --compact --json` reports the expected services running.
"#
    )
}
