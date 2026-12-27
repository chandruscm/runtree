use std::path::Path;

use runtree_protocol::{RouteMode, RuntreeConfig, WorktreeInfo};

use crate::command::inspect_service_executable;
use crate::detector::RuntimeSnapshot;
use crate::resolver::{ResolveOptions, get_default_env_name, resolve_deployment};
use crate::skill::{clone_guidance, render_operating_instructions};
use crate::worktrees::find_missing_env_template_pairs;

/// Agents discover the application. Setup must not assume a user's workflows.
pub fn build_setup_prompt(repo_root: &Path, repo_name: &str) -> String {
    build_authoring_prompt(
        repo_root,
        repo_name,
        "Resolve the destination with the user if unspecified. Create new configs with `runtree init --json` (repo, recommended) or `runtree init --personal --json` (private).",
    )
}

pub fn build_authoring_prompt(repo_root: &Path, repo_name: &str, destination: &str) -> String {
    format!(
        r#"Set up runtree for `{repo_name}` in `{}`. Use the supplied binary.

**Stage 1 — First runnable loop (start here):**
1. Inspect commands, inputs and checks. Read `runtree docs --section authoring` (schemas: `--schema`, `--schema personal`, `--schema machine`).
2. Check `runtree inspect config --paths`. {destination} Keep repo `runtree.yaml` portable (no `open:`, `proxy:`, `runtime:`, `policy:`, `limits:`, or `worktree.baseDir`). Preserve tracked sources and existing `.env` files (seed missing gitignored `.env` files from examples via `prepare` or `wt setup --from-example`). Mark secrets (`secrets:` or `envFiles: [{{path, secret: true}}]`); add `logs:` on `url:` envs if remote logs exist. Start with one safe `service=environment` selection for the primary application.
3. Preview (`runtree start PAIRS --dry-run --text`), launch (`runtree start PAIRS --compact --json`), and verify the primary application live. Do not stop at `--dry-run` when `prepare`/`beforeStart` can install/build missing deps. On `VERIFY_FAILED`, check `error.details.checks[0]` and retry `runtree verify --id ID --check CHECK --compact --json`.
For 1–2 standalone services, skip straight to Stage 3.

**Stage 2 — Expand combinations & checkout setup (only if needed):**
4. From repository evidence answer: what can run together, what must agree, and what each selection supplies. Cover every operational variant or record exclusions. Use `requires` for selection, `dependsOn` for startup order, and stateless `prepare` checks.
5. Worktree isolation & safety: dynamic ports and loopback binds (`127.0.0.1`/`localhost`) on `run`/`worktree` services; scope mutable state via `{{{{ worktree.slug }}}}`, `{{{{ worktree.dbSlug }}}}`, `{{{{ worktree.slot }}}}`, `{{{{ worktree.dataDir }}}}`, `{{{{ run.id }}}}` and `{{{{ run.dir }}}}`, keeping `scope: repository` invariant (no `worktree.*`/`run.*`); set `stdio: pipe` if commands prompt on TTY; audit containers for fixed names, `0.0.0.0` binds and host socket mounts; verify real payload/origin agreement via `{{{{ services.<ui>.origin }}}}` (not placeholder HTTP 200).
6. Audit with `runtree inspect --text` (resolve `fixedPortWorktreeHazard` via dynamic ports, `{{{{ run.dir }}}}` config or `scope: repository` unless unoverridable), `runtree wt setup --dry-run --text` (clean `git status`) and `runtree inspect diff api=local --vs api=local db=local --text`. Omit broken checks or unstartable envs from presets; verify primary and representative runs live.

**Stage 3 — Handoff ledger:**
Check `git status` and report four concise bullets:
- **Verified live** vs. **preview-only** vs. **blocked/untested** combinations (exact causes).
- **Preparation-check limits** (availability vs. consistency).
- **Fixed choices & exclusions** (evidence for fixed ports or omitted variants).
- **Prerequisites, blockers & runs left active**, plus `runtree start -i`.
Ask which workflows to save as presets, and verify added presets live. Omit `presets` and `defaultPreset` unless requested."#,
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
        "No missing environment files have matching examples.".to_string()
    } else {
        let pairs: Vec<String> = missing_templates
            .iter()
            .map(|(dst, tpl)| format!("`{dst}` ← `{tpl}`"))
            .collect();
        format!(
            "Missing environment files and their examples: {}",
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
    let selection = if let Some(name) = &config.default_preset {
        format!("Default preset: `{name}`.")
    } else {
        "Agree on a complete selection. Replace PAIRS with explicit choices and repeat `--select` for each pair in doctor.".into()
    };
    format!(
        r#"Help me run this project locally on {platform}. Work in `{}` using `{}`.

{selection} Available choices: {available}
Check which files runtree uses with `runtree inspect config --paths`. Leave all runtree configuration files intact.
{env_template_line}
{}

- Run `{doctor} --json` to check local requirements. Preparation tasks may supply missing executables. Ask before installing system-wide tools. Keep credentials private.
- Review required inputs. In Git, preview `runtree wt setup {start_target} --dry-run --json` for file steps and preparation. Use `--from-example` only for requested missing templates. Preserve existing files.
- When authorized, `runtree start {start_target} --compact --json` prepares files and starts the chosen services. Ask before using `--yes`. Verify application behavior and report remaining manual steps."#,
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

1. Start with `runtree logs --summary --id {run_id} --text` and `runtree status --id {run_id} --compact --logs 25 --json`. Distinguish process exits, task failures, readiness, health, proxy errors and verification. Rolled-back starts stay queryable in RAM via `runtree logs --id {run_id} --text`; on-demand `url:` services listed with `onDemandLogs` can be fetched explicitly via `runtree logs SERVICE --id {run_id} --since 5m --text`.
2. Follow the evidence: check `details.lastFailure` and `details.listeningPorts` for readiness failures. Drill down with `runtree logs --id {run_id} --text` (`--include-lifecycle`, `--since-restart`, `--exclude`, `--grep -B 2 -A 5`, `--after`, `logs mark`, `--request-id ID`), `runtree traffic --id {run_id} --errors --text`, and `runtree status --routes`. Trace unexpected inputs with `runtree env SERVICE --id {run_id} --explain KEY --json`.
3. Reproduce and observe in one step with `runtree exec --capture-logs all --settle 250ms --id {run_id} -- <cmd>`. Repair the cause using repository tooling, remove any temporary diagnostic files so `git status` stays clean, retry `runtree verify --id {run_id} --check CHECK --json`, and confirm behavior independently."#
    )
}
