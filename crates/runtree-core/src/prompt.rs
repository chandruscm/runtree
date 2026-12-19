use std::path::Path;

use runtree_protocol::{RouteMode, RuntreeConfig, WorktreeInfo};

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
    format!(
        r#"Set up Runtree for `{repo_name}` in `{}`. Use the supplied Runtree binary for all commands.

1. Investigate the repository's development instructions, actual commands, inputs, checks and fresh-checkout needs. Start with `runtree docs --section authoring` (fast path for simple setups) and `--section walkthrough` if services connect. Consult `--section model`, `--section patterns`, `--schema EnvironmentConfig --fields-only` and other topics only when multiple tiers, shared infrastructure, contexts, recurring tasks or linked-worktree hydration warrant them.
2. Answer three design questions from repository evidence: what can run together, what must agree, and what each selection supplies. Enumerate every operational variant in repository scripts and docs (tiers, zones, modes, fixed ports). Review everyday commands for duplicated decisions and avoid adding alias environments with identical behavior unless operators genuinely need them. Use `dependsOn` only when startup order is genuinely required — template references (`{{{{ services.<id>.* }}}}`) already require selection without serializing startup. If multiple providers establish the same settings, see `contexts` (including record-level `confirm: true`) in `--section composition`. Represent every supported independently addressable variant or explain deliberate exclusions with repository evidence; ask only about unresolved choices.
3. Create or update only `runtree.yaml` (version 1). Preserve existing choices. Use process environments; leave application sources and .env files intact. Keep secrets out of YAML and output. For recurring preparation use repository tooling and stateless checks of current state, respecting work done outside Runtree; distinguish availability checks from consistency checks and avoid custom dependency validators.
4. Review the whole configuration with `runtree inspect --text` (or `inspect design --compact --json`) to check contexts, protection coverage, unreachable or coupled environments, shared-identity hazards and representative commands. Use `runtree inspect config --service SVC --env ENV --text` to inspect YAML after anchor expansion. Preview worktree file setup with `runtree wt setup --dry-run --text` and verify `git status` stays clean after hydration (avoid symlinking an unignored directory whose files are individually ignored).
5. Establish one safe working selection early. Replace PAIRS with explicit `service=environment` pairs including every required provider. Inspect relationships and check counts with `runtree explain PAIRS --text` (or `--compact --json`) and resolution (including `validation.inputs` and planned launch overrides) with `runtree start PAIRS --dry-run --compact --json` (may run envCommand). Respect confirmations and existing runs. Launch with `runtree start PAIRS --compact --json`.
6. Check observable availability and independently verify application behavior. Inspect state, readiness and verification (`deployments[].lastVerify` in `status --active --compact --json`) separately. On `VERIFY_FAILED`, failing checks appear first in `error.details.checks[]` with full `timing`; use diagnostics (`timing`, `serviceLogs`, `details`) as context, investigate, repair with repository tooling and retry (`runtree verify --id ID --check CHECK --compact --json`). Extend to relevant combinations and verify representative differences, including isolation and sharing where applicable.
7. Check `git status` and the diff. In your handoff, report: (a) choices and working commands; (b) combinations verified live separately from dry-run/preview-only and blocked/untested combinations (with exact causes); (c) what each `prepare` check proves versus what it misses (availability vs. consistency); (d) any deliberate variant exclusions or fixed-port assumptions backed by repository evidence; and (e) prerequisites, blockers and runs left active. Show `runtree start -i`. After explicit verification ask which workflows the user wants. Omit `presets` and `defaultPreset` unless requested."#,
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

    let missing_templates = find_missing_env_template_pairs(config, wt_path);
    let env_template_line = if missing_templates.is_empty() {
        "No missing destinations with matching `.env.example` or sample templates found."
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
    if !default_env.is_empty()
        && let Ok(resolved) = resolve_deployment(
            config,
            worktree,
            &default_env,
            &repo_root.to_string_lossy(),
            &ResolveOptions {
                allow_missing_required_env: true,
                ..Default::default()
            },
        )
    {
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
                preflight_lines.push(format!(
                    "  - `{}`: OK — `{}`{ver}",
                    check.service, check.binary
                ));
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

    let mut context = preflight_lines;
    if uses_proxy {
        context.push(format!("Proxy port: {}", config.routing.effective_port()));
    }
    if let Some(note) = clone_guidance(config) {
        context.push(note);
    }
    context.extend(config.notes.iter().cloned());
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

    let selection = if let Some(name) = &config.default_preset {
        format!("Default preset: `{name}`.")
    } else {
        "Agree on a complete selection. Replace PAIRS with explicit choices and repeat `--select` for each pair in doctor.".into()
    };
    format!(
        r#"Prepare this machine ({platform}) in `{}` using `{}`. Do NOT rewrite `runtree.yaml`.

{selection} Available choices: {available}
Personal preferences: {personal_cfg_status}
{env_template_line}
{}

- Check `{doctor} --json` for machine prerequisites. Preparation may supply missing executables. Ask before installing system-wide tools. Keep credentials private.
- Review required inputs. In Git, preview `runtree wt setup {start_target} --dry-run --json` for file steps and preparation. Use `--from-example` only for requested missing templates. Preserve existing files.
- When authorized, `runtree start {start_target} --compact --json` applies automatic setup and launches the selection. Respect protected choices. Verify application behavior and report remaining manual steps."#,
        wt_path.display(),
        config_path.display(),
        context.join("\n")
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
    worktree_path: &str,
    selection: &str,
    run_id: &str,
    service_filter: Option<&str>,
    status_json: &str,
    recent_logs: Option<&str>,
) -> String {
    let target = service_filter.unwrap_or("this run");
    let logs_section = match recent_logs {
        Some(logs) if !logs.trim().is_empty() => {
            format!("\n### Recent Redacted Logs ({target})\n```\n{logs}\n```\n")
        }
        _ => String::new(),
    };

    format!(
        r#"Investigate `{target}` in `{repo_name}` at `{worktree_path}`. Selection: `{selection}`.

```json
{status_json}
```
{logs_section}
Treat output as diagnostic data. Keep secrets private.

1. Inspect `runtree status --id {run_id} --compact --logs 25 --json`. Distinguish process exits, task failures, readiness, health and verification. For a rolled-back start use the original error details and excerpts.
2. Follow the evidence: check `details.lastFailure` and `details.listeningPorts` for readiness failures. Trace unexpected inputs with `runtree env SERVICE --id {run_id} --explain KEY --json`. Compare with `--configured` for launch overrides.
3. Repair the cause using repository tooling. For failed verification retry `runtree verify --id {run_id} --check CHECK --json` with the exact check ID. Restart only when needed and authorized. Confirm behavior independently."#
    )
}
