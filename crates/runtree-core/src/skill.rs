use std::fs;
use std::path::{Path, PathBuf};

use runtree_protocol::{
    EnvironmentConfig, ExitCode, RouteMode, RuntreeConfig, RuntreeError, RuntreeResult,
    ServiceRouteConfig, ServiceScope,
};

use crate::worktree_state::fnv1a64_hex;

const AGENTS_SECTION_START: &str = "<!-- runtree:start -->";
const AGENTS_SECTION_END: &str = "<!-- runtree:end -->";
const FINGERPRINT_PREFIX: &str = "<!-- runtree:fingerprint=";
const FINGERPRINT_SUFFIX: &str = " -->";

#[derive(Debug, Clone)]
pub struct GuidePaths {
    pub directory: &'static str,
    pub skill: PathBuf,
    pub instructions: PathBuf,
}

/// Prefer an installed skill, then a skills directory, then project instructions.
/// The order within a tier is also the default for unattended commands.
pub fn guide_choices(root: &Path) -> Vec<GuidePaths> {
    let agents = root.join("AGENTS.md");
    let claude = [root.join("CLAUDE.md"), root.join(".claude/CLAUDE.md")];
    let mut choices = Vec::new();
    let mut best = 0;
    for directory in [".agents", ".claude", ".cursor", ".opencode", "skills"] {
        let base = root.join(directory);
        let legacy = directory == "skills";
        let skills = if legacy {
            base.clone()
        } else {
            base.join("skills")
        };
        let skill = skills.join("runtree/SKILL.md");
        let rank = if skill.is_file() {
            4
        } else if legacy {
            continue;
        } else if skills.is_dir() {
            3
        } else if base.is_dir()
            || (directory == ".claude" && claude[0].is_file())
            || (directory == ".agents" && agents.is_file())
        {
            2
        } else if directory == ".agents" {
            1
        } else {
            continue;
        };
        if rank < best {
            continue;
        }
        if rank > best {
            choices.clear();
            best = rank;
        }
        let instructions = if directory == ".claude" {
            let candidates = [&claude[0], &claude[1], &agents];
            candidates
                .into_iter()
                .find(|p| {
                    p.is_file()
                        && check_guide_path(root, p).is_ok()
                        && fs::read_to_string(p).is_ok_and(|s| s.contains(AGENTS_SECTION_START))
                })
                .or_else(|| candidates.into_iter().find(|p| p.is_file()))
                .unwrap_or(&claude[0])
        } else {
            &agents
        };
        choices.push(GuidePaths {
            directory,
            skill,
            instructions: instructions.clone(),
        });
    }
    choices
}

fn effective_service_route_mode(
    config: &RuntreeConfig,
    svc: &EnvironmentConfig,
) -> Option<RouteMode> {
    match svc.route.as_ref()? {
        ServiceRouteConfig::Enabled(false) => None,
        ServiceRouteConfig::Enabled(true) => {
            if config.routing.mode == RouteMode::Direct || config.routing.enabled {
                Some(config.routing.mode)
            } else {
                None
            }
        }
        ServiceRouteConfig::Detailed(obj) => {
            let m = obj.mode.unwrap_or(config.routing.mode);
            if m == RouteMode::Direct || config.routing.enabled {
                Some(m)
            } else {
                None
            }
        }
    }
}

/// Include every rendered choice and instruction in guide drift detection.
pub fn compute_skill_fingerprint(config: &RuntreeConfig) -> String {
    fnv1a64_hex(&format!(
        "guide:16\n{}",
        render_operating_instructions(config)
    ))
}

/// Common explanation for onboarding and day-to-day operations. Cloning is
/// optional and a clone-only config has no automatic install fallback.
pub(crate) fn clone_guidance(config: &RuntreeConfig) -> Option<String> {
    let hooks = &config.worktree;
    if hooks.clone.is_empty() {
        return None;
    }
    let mut note = format!(
        "`worktree.clone` seeds `{}` from the main checkout into linked worktrees using Copy-on-Write (CoW). Check `cloned`, `cloneSkippedUnsupported` and `missingSources` in `runtree wt setup --json`.",
        hooks.clone.join("`, `")
    );
    note.push_str(" A clone is only a seed. If startup reveals missing dependencies, use the repository's tooling to repair the checkout and retry.");
    Some(note)
}

pub(crate) fn start_target(config: &RuntreeConfig) -> String {
    config
        .default_preset
        .as_ref()
        .map(|name| format!("-p {name}"))
        .unwrap_or_else(|| "PAIRS".into())
}

pub(crate) fn doctor_command(config: &RuntreeConfig) -> &'static str {
    if config.default_preset.is_some() {
        "runtree doctor --services"
    } else {
        "runtree doctor --services --select SERVICE=ENV"
    }
}

pub(crate) fn choices(config: &RuntreeConfig) -> String {
    config
        .services
        .iter()
        .flat_map(|(id, svc)| {
            svc.environments
                .keys()
                .map(move |name| format!("`{id}={name}`"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Renders config-driven instructions for this repository
/// `runtree prompt operate` and optional `.agents/skills/runtree/SKILL.md`).
pub fn render_operating_instructions(config: &RuntreeConfig) -> String {
    let start_target = start_target(config);
    let catalog = crate::composition::catalog(config);
    let mut sections = vec![format!("# Operating `{}`", config.project)];
    if !config.notes.is_empty() {
        sections.push(config.notes.join("\n"));
    }
    let service_list = config
        .services
        .iter()
        .map(|(id, svc)| {
            let names = svc
                .environments
                .iter()
                .map(|(name, env)| {
                    let kind = if env.url.is_some() {
                        "remote"
                    } else if env.command.is_empty() {
                        "configuration"
                    } else if env.scope == ServiceScope::Worktree {
                        "worktree shared"
                    } else if env.scope == ServiceScope::Repository {
                        "repository shared"
                    } else {
                        "managed"
                    };
                    let protected = if catalog.protected(env) {
                        ", Requires confirmation"
                    } else {
                        ""
                    };
                    let preparation = if env.prepare.is_empty() {
                        String::new()
                    } else {
                        format!(", prepare: {}", env.prepare.join(", "))
                    };
                    let bindings = env
                        .bind
                        .iter()
                        .filter_map(|(id, name)| {
                            name.as_ref().map(|name| format!(", binds {id}: {name}"))
                        })
                        .collect::<String>();
                    let remote_logs = if env.logs.is_some() {
                        ", on-demand logs"
                    } else {
                        ""
                    };
                    format!("`{id}={name}` ({kind}{protected}{preparation}{bindings}{remote_logs})")
                })
                .collect::<Vec<_>>();
            format!("- {}", names.join(", "))
        })
        .collect::<Vec<_>>();
    let compatibility_lines: Vec<String> = config
        .services
        .iter()
        .flat_map(|(id, svc)| {
            svc.environments.iter().filter_map(move |(name, env)| {
                if env.compatible_with.is_empty() {
                    return None;
                }
                let rules = env
                    .compatible_with
                    .iter()
                    .map(|(target, rule)| {
                        let allowed: std::collections::BTreeSet<String> =
                            rule.to_vec().into_iter().collect();
                        format!(
                            "`{target}={}`",
                            allowed.into_iter().collect::<Vec<_>>().join("|")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                Some(format!("- `{id}={name}` allows {rules} when selected"))
            })
        })
        .collect();
    let compat_block = if compatibility_lines.is_empty() {
        String::new()
    } else {
        format!(
            "\n\n### Compatibility rules\n\n{}",
            compatibility_lines.join("\n")
        )
    };
    sections.push(format!(
        "## Choices\n\n{}{compat_block}",
        service_list.join("\n")
    ));
    if !config.contexts.is_empty() {
        sections.push("Selected environments must agree on each context they bind. Inspect `contexts` in `runtree explain PAIRS --text` (or `--compact --json`), or review all bindings with `runtree inspect --text`. For missing bindings, see `error.details.missingContexts.<id>.providers`.".into());
    }
    for (name, pairs) in &config.presets {
        let default = if config.default_preset.as_ref() == Some(name) {
            " (default)"
        } else {
            ""
        };
        sections.push(format!(
            "Preset `{name}`{default}: `runtree start -p {name}` selects `{}`",
            crate::composition::selection_key(pairs).replace(',', " ")
        ));
    }
    sections.push(format!(r#"## Run

Replace PAIRS with every required `service=environment` pair. Use explicit choices or a complete preset.

1. Check `runtree status --active --compact --json` for existing runs. Read `deployments[].lastVerify` and `deployments[].services.<id>.startupReadiness` (`readiness` in `start --json`) separately. Look for `services.<id>.url` and, when different, `services.<id>.originUrl`. Full `status --json` includes both under `worktrees[].deployments[]`.
2. Review the project with `runtree inspect --text`, check active config layers with `runtree inspect config --paths`, and compare inputs with `runtree inspect diff api=local --vs api=local db=local --text` (space-separated pairs, or `--preset-left`/`--preset-right`). `env.changed[].redactedDifference` flags changes to hidden values.
3. Check one selection with `runtree explain PAIRS --text`. JSON shows startup order in `launchWaves` and missing services in `error.details.missing`. Full JSON includes `services.<id>.requirements`, `prerequisitesCount`, `verifyCount` and `services.<id>.optionalReads`. Compact output may omit empty values. Use `--text` for readable output in pipes.
4. Preview file setup and Git visibility with `runtree wt setup --dry-run --text`. Leave application `.env` files intact.
5. When authorized, run `runtree start {start_target} --compact --json`. Ask before using `--yes`. Verify application behavior.

In a terminal, use `runtree start -i <service>=<environment>` to complete a selection. Use ↑/↓ and Enter to choose services and environments. Tab cycles through compatible choices. Save a personal copy with `--save-preset NAME` on start.

Target the returned ID: `runtree status --id ID --compact --json`, `runtree env SERVICE --id ID --explain KEY --json`, `runtree wait --id ID --compact --json`, `runtree restart [SERVICE] --id ID --compact --json`, `runtree stop --id ID --compact --json`. Use `runtree prepare {start_target}` to run worktree file setup and `prepare:` tasks without starting services or the daemon. For atomic hermetic CI or one-shot verification without touching local daemon state, use `runtree ci {start_target} [-- <cmd>]` (or `runtree start --ephemeral --exec`) with optional `--junit`, `--summary-markdown` and `--diagnostics-dir`. Respect other owners and external processes. Keep secrets private.

For help running the project locally use `runtree prompt onboard`. To investigate a run use `runtree prompt debug --id ID`."#));
    if !config.verify.is_empty() || config.environments().any(|e| !e.verify.is_empty()) {
        sections.push("On `VERIFY_FAILED` (run retained; failing checks appear first in `error.details.checks[]`), retry one check with `runtree verify --id ID --check CHECK --compact --json`.".into());
    }
    let mut direct = std::collections::BTreeSet::new();
    let mut has_urls = false;
    let mut has_proxy = false;
    let mut has_on_demand_logs = false;
    let mut has_memory_limit = false;
    for env in config.environments() {
        let mode = effective_service_route_mode(config, env);
        has_urls |= mode.is_some() || env.url.is_some();
        has_proxy |= mode == Some(RouteMode::Proxy);
        has_on_demand_logs |= env.logs.is_some();
        has_memory_limit |= env
            .limits
            .as_ref()
            .is_some_and(|l| !l.max_memory.trim().is_empty());
        if mode == Some(RouteMode::Direct) {
            let host = match &env.route {
                Some(ServiceRouteConfig::Detailed(route)) => route.host.as_deref(),
                _ => None,
            };
            direct.insert(
                host.or(config.routing.host.as_deref())
                    .unwrap_or("localhost"),
            );
        }
    }
    let mut debug_lines = vec![
        "## Observe and debug".to_string(),
        String::new(),
        "1. Start with `runtree logs --summary --id ID --text` for service states, log rates, and recent errors.".to_string(),
        "2. Drill down with `runtree logs [SERVICES...] --id ID --text` (name specific services to skip noisy peers, or filter lines with `--exclude PATTERN`) using `--after CURSOR`, `logs mark NAME` / `--since-mark` / `--between A..B`, `--include-lifecycle`, `--since-restart`, `--grep PATTERN -B 2 -A 5`, `--count`, or `--plain`. Prefer bounded `--wait-for PATTERN --timeout 10s` / `--wait-quiet 500ms` over unbounded `-f` in non-interactive shells.".to_string(),
        "3. Reproduce and capture service logs in one call with `runtree exec --capture-logs all --settle 250ms --id ID -- <cmd>`.".to_string(),
        "4. Rolled-back starts retain redacted crash logs in RAM for 15 minutes (`runtree logs --id ID --text` or `runtree prompt debug --id ID --compact`).".to_string(),
        "5. After a fix, restart and re-verify directly: `runtree restart SERVICE --id ID --compact --json`, then `runtree verify --id ID --compact --json`.".to_string(),
    ];
    if has_proxy || has_on_demand_logs || has_memory_limit {
        debug_lines.push(String::new());
    }
    if has_memory_limit {
        debug_lines.push(
            "- Services with `limits.maxMemory` report live `rssBytes` and `restarts` in `runtree status --id ID --compact --json` and emit `memory-limit-exceeded` events visible with `runtree logs --include-lifecycle --since-restart --id ID --text`.".to_string(),
        );
    }
    if has_proxy {
        debug_lines.push(
            "- Inspect proxied HTTP failures with `runtree traffic --id ID --errors --text` and live routes with `runtree status --routes` / `runtree daemon routes` (`runtree daemon default-route --id ID` retargets fallback traffic); pass `X-Request-Id`, W3C `traceId`, or `Server-Timing: trace;desc` directly into `runtree logs --request-id REQ_ID --id ID --text`.".to_string(),
        );
    }
    if has_on_demand_logs {
        debug_lines.push(
            "- Remote `url:` services with on-demand logs appear under `onDemandLogs` in `logs --summary`; fetch them explicitly with `runtree logs SERVICE --id ID --since 5m --text` (or offline with `--select`).".to_string(),
        );
    }
    sections.push(debug_lines.join("\n"));
    if has_urls {
        sections.push("Read the live address with `runtree url <service> --id ID`.".into());
    }
    if has_proxy && config.routing.share_cookies {
        let public_note = config
            .routing
            .public_domain
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|domain| format!(" (or `Domain={domain}` on public preview routes)"))
            .unwrap_or_default();
        sections.push(format!(
            "`routing.shareCookies: true` scopes eligible cookies to `Domain={}.{}`{public_note}.",
            crate::worktrees::slugify(&config.project),
            config.routing.tld
        ));
    }
    for host in direct {
        sections.push(format!(
            "For direct HTTP/HTTPS on `{host}`, ports alone do not isolate cookies."
        ));
    }
    if let Some(note) = clone_guidance(config) {
        sections.push(note);
    }
    if !config.worktree.auto_hydrate {
        sections.push(
            "`worktree.autoHydrate` is disabled. Use `runtree wt setup` for missing files.".into(),
        );
    }
    if !config.tasks.is_empty() {
        let task_lines: Vec<String> = config
            .tasks
            .iter()
            .map(|(id, t)| {
                let desc = t
                    .description
                    .as_deref()
                    .map(|d| format!(" — {d}"))
                    .unwrap_or_default();
                let mut labels = vec![format!("{:?}", t.scope).to_lowercase()];
                if t.confirm == Some(true) {
                    labels.push("Requires confirmation".into());
                }
                if t.check.is_some() {
                    labels.push("checked".into());
                }
                if let Some(w) = &t.watch {
                    labels.push(
                        if w.options().notify_only {
                            "notify only"
                        } else {
                            "watched"
                        }
                        .into(),
                    );
                }
                if let Some(i) = &t.interval {
                    labels.push(format!("every {i}"));
                }
                format!("- `runtree run {id} --id ID`{desc} ({})", labels.join(", "))
            })
            .collect();
        let has_notify_only = config
            .tasks
            .values()
            .any(|t| t.watch.as_ref().is_some_and(|w| w.options().notify_only));
        let stale_note = if has_notify_only {
            "\n\nWatched tasks with `notifyOnly: true` mark owning services `stale: true` with `staleTasks` in `status`; run `runtree prepare` or `runtree run <task>`, then `runtree restart` and `runtree wait` to settle."
        } else {
            ""
        };
        sections.push(format!("## Tasks\n\n{}{stale_note}\n\nFor trigger behavior and recovery see `runtree docs --section tasks`.", task_lines.join("\n")));
    }
    sections.join("\n\n")
}

pub fn render_agent_skill(config: &RuntreeConfig) -> String {
    let body = render_operating_instructions(config);
    let fp = compute_skill_fingerprint(config);
    format!(
        "---\n\
         name: runtree\n\
         description: Use runtree to set up `{project}` locally, prepare Git worktrees, start or stop services, run tasks, read logs and investigate failures.\n\
         ---\n\n\
         {AGENTS_SECTION_START}\n\
         {FINGERPRINT_PREFIX}{fp}{FINGERPRINT_SUFFIX}\n\
         {body}\n\
         {AGENTS_SECTION_END}\n",
        project = config.project,
    )
}

/// Builds the idempotent marker-delimited `AGENTS.md` summary snippet.
pub fn build_agents_md_snippet(config: &RuntreeConfig) -> String {
    let clone = if config.worktree.clone.is_empty() {
        ""
    } else {
        " `worktree.clone` only seeds missing paths."
    };
    format!(
        r#"{AGENTS_SECTION_START}
## runtree

Use `runtree prompt operate` for project commands and `runtree prompt onboard` for help running the project locally.{clone}
Inspect `runtree status --active --compact --json`, check logs with `runtree logs --summary --id ID --text`, or investigate failures with `runtree prompt debug --id ID`. Use explicit selections or `runtree start -i`.
Ask before using `--yes`, keep secrets private and target existing runs by `--id`.
{AGENTS_SECTION_END}"#
    )
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiffSummary {
    pub path: String,
    pub status: String, // "created" | "updated" | "unchanged"
    pub added_lines: usize,
    pub removed_lines: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct WrittenAgentDocs {
    pub skill_path: PathBuf,
    pub agents_md_path: PathBuf,
    pub updated_skill: bool,
    pub updated_agents_md: bool,
    pub changes: Vec<FileDiffSummary>,
}

fn compute_file_diff(path: &Path, before: Option<&str>, after: &str) -> FileDiffSummary {
    let path_str = path.to_string_lossy().to_string();
    let Some(old_text) = before else {
        let added = after.lines().count();
        return FileDiffSummary {
            path: path_str,
            status: "created".to_string(),
            added_lines: added,
            removed_lines: 0,
            preview: vec![],
        };
    };

    if old_text == after {
        return FileDiffSummary {
            path: path_str,
            status: "unchanged".to_string(),
            added_lines: 0,
            removed_lines: 0,
            preview: vec![],
        };
    }

    let old_lines: Vec<&str> = old_text.lines().collect();
    let new_lines: Vec<&str> = after.lines().collect();

    // Pure-Rust LCS line diff so updated files show exact added/removed lines with zero external deps.
    let n = old_lines.len();
    let m = new_lines.len();
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if old_lines[i] == new_lines[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    let mut added_lines = 0usize;
    let mut removed_lines = 0usize;
    let mut preview = Vec::new();
    let mut i = 0usize;
    let mut j = 0usize;
    while i < n && j < m {
        if old_lines[i] == new_lines[j] {
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            removed_lines += 1;
            if preview.len() < 24 {
                preview.push(format!("- {}", old_lines[i]));
            }
            i += 1;
        } else {
            added_lines += 1;
            if preview.len() < 24 {
                preview.push(format!("+ {}", new_lines[j]));
            }
            j += 1;
        }
    }
    while i < n {
        removed_lines += 1;
        if preview.len() < 24 {
            preview.push(format!("- {}", old_lines[i]));
        }
        i += 1;
    }
    while j < m {
        added_lines += 1;
        if preview.len() < 24 {
            preview.push(format!("+ {}", new_lines[j]));
        }
        j += 1;
    }

    FileDiffSummary {
        path: path_str,
        status: "updated".to_string(),
        added_lines,
        removed_lines,
        preview,
    }
}

/// Update only the marked sections. Validate both destinations before writing either.
pub fn write_agent_docs(
    repo_root: &Path,
    config: &RuntreeConfig,
) -> RuntreeResult<WrittenAgentDocs> {
    plan_agent_docs(repo_root, &guide_choices(repo_root)[0], config)?.write()
}

pub struct GuidePlan {
    root: PathBuf,
    paths: GuidePaths,
    files: [(FileDiffSummary, String); 2],
}

fn guide_io(path: &Path, e: std::io::Error) -> RuntreeError {
    RuntreeError::new(
        "IO_ERROR",
        format!("Can't update {}: {e}", path.display()),
        ExitCode::GeneralError,
    )
}

fn check_guide_path(root: &Path, path: &Path) -> RuntreeResult<()> {
    if !path.strip_prefix(root).is_ok_and(|rel| {
        rel.components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    }) {
        return Err(RuntreeError::new(
            "PATH_ESCAPE",
            "Agent guides must stay inside the worktree.",
            ExitCode::InvalidArgs,
        ));
    }
    for part in path.ancestors().take_while(|p| *p != root) {
        if part.is_symlink() {
            return Err(RuntreeError::new(
                "PATH_ESCAPE",
                format!("{} is a symbolic link.", part.display()),
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Use a regular file and directories inside this worktree for agent guides.",
            ));
        }
    }
    if path.exists() && !path.is_file() {
        return Err(RuntreeError::new(
            "IO_ERROR",
            format!("{} isn't a regular file.", path.display()),
            ExitCode::GeneralError,
        ));
    }
    Ok(())
}

fn read_guide_nofollow(path: &Path) -> RuntreeResult<Option<String>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) if e.raw_os_error() == Some(nix::libc::ELOOP) => {
            return Err(RuntreeError::new(
                "PATH_ESCAPE",
                format!("{} is a symbolic link.", path.display()),
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Use a regular file and directories inside this worktree for agent guides.",
            ));
        }
        Err(e) => return Err(guide_io(path, e)),
    };
    let meta = file.metadata().map_err(|e| guide_io(path, e))?;
    if !meta.is_file() {
        return Err(RuntreeError::new(
            "IO_ERROR",
            format!("{} isn't a regular file.", path.display()),
            ExitCode::GeneralError,
        ));
    }
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|e| guide_io(path, e))?;
    Ok(Some(text))
}

fn write_guide_atomic(root: &Path, path: &Path, text: &str) -> RuntreeResult<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    static GUIDE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    check_guide_path(root, path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| guide_io(path, e))?;
    }
    check_guide_path(root, path)?;
    let parent = path.parent().unwrap_or(root);
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("guide");
    let seq = GUIDE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{file_name}.runtree-tmp.{}.{seq}",
        std::process::id()
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .mode(0o644)
        .open(&tmp)
        .map_err(|e| guide_io(path, e))?;
    if let Err(e) = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(guide_io(path, e));
    }
    drop(file);
    if let Err(e) = check_guide_path(root, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(guide_io(path, e));
    }
    Ok(())
}

fn plan_guide(root: &Path, path: &Path, fresh: String) -> RuntreeResult<(FileDiffSummary, String)> {
    check_guide_path(root, path)?;
    let Some(before) = read_guide_nofollow(path)? else {
        return Ok((compute_file_diff(path, None, &fresh), fresh));
    };
    let section = fresh[fresh.find(AGENTS_SECTION_START).unwrap()..].trim_end();
    let after = match (
        before.split_once(AGENTS_SECTION_START),
        before.split_once(AGENTS_SECTION_END),
    ) {
        (None, None) if before.is_empty() => fresh,
        (None, None) => {
            let sep = if before.ends_with('\n') { "\n" } else { "\n\n" };
            format!("{before}{sep}{section}\n")
        }
        (Some((prefix, rest)), Some((_, suffix)))
            if !prefix.contains(AGENTS_SECTION_END)
                && !rest.contains(AGENTS_SECTION_START)
                && !suffix.contains(AGENTS_SECTION_END) =>
        {
            format!("{prefix}{section}{suffix}")
        }
        _ => return Err(RuntreeError::new(
            "INVALID_GUIDE_MARKERS",
            format!("Can't identify the runtree section in {}.", path.display()),
            ExitCode::Conflict,
        )
        .with_hint(format!(
            "Keep one pair of markers in order: {AGENTS_SECTION_START} and {AGENTS_SECTION_END}."
        ))),
    };
    Ok((compute_file_diff(path, Some(&before), &after), after))
}

pub fn plan_agent_docs(
    root: &Path,
    paths: &GuidePaths,
    config: &RuntreeConfig,
) -> RuntreeResult<GuidePlan> {
    let instructions = format!(
        "# Agent Instructions\n\n{}\n",
        build_agents_md_snippet(config)
    );
    Ok(GuidePlan {
        root: root.to_path_buf(),
        paths: paths.clone(),
        files: [
            plan_guide(root, &paths.skill, render_agent_skill(config))?,
            plan_guide(root, &paths.instructions, instructions)?,
        ],
    })
}

impl GuidePlan {
    pub fn write(self) -> RuntreeResult<WrittenAgentDocs> {
        for (path, (change, text)) in [&self.paths.skill, &self.paths.instructions]
            .into_iter()
            .zip(&self.files)
        {
            if change.status != "unchanged" {
                write_guide_atomic(&self.root, path, text)?;
            }
        }
        let changes = self.files.map(|(change, _)| change);
        Ok(WrittenAgentDocs {
            skill_path: self.paths.skill,
            agents_md_path: self.paths.instructions,
            updated_skill: changes[0].status != "unchanged",
            updated_agents_md: changes[1].status != "unchanged",
            changes: changes.into(),
        })
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSyncStatus {
    pub exists: bool,
    pub path: String,
    pub in_sync: bool,
    pub missing_envs: Vec<String>,
}

/// Check the same skill that an unattended guide update would select.
pub fn check_skill_sync(repo_root: &Path, config: &RuntreeConfig) -> SkillSyncStatus {
    let path = &guide_choices(repo_root)[0].skill;

    let path_str = path.to_string_lossy().to_string();
    let Ok(content) = check_guide_path(repo_root, path)
        .and_then(|_| fs::read_to_string(path).map_err(|e| guide_io(path, e)))
    else {
        return SkillSyncStatus {
            exists: false,
            path: path_str,
            in_sync: false,
            missing_envs: config.presets.keys().cloned().collect(),
        };
    };

    let mut missing = Vec::new();
    for env_name in config.presets.keys() {
        if !content.contains(&format!("`{env_name}`")) {
            missing.push(env_name.clone());
        }
    }
    let fingerprint_matches = if let Some(start) = content.find(FINGERPRINT_PREFIX) {
        let rest = &content[start + FINGERPRINT_PREFIX.len()..];
        let existing_fp = rest
            .split_once(FINGERPRINT_SUFFIX)
            .map(|(fp, _)| fp.trim())
            .unwrap_or("");
        existing_fp == compute_skill_fingerprint(config)
    } else {
        true
    };
    let in_sync = missing.is_empty() && content.contains(&config.project) && fingerprint_matches;
    SkillSyncStatus {
        exists: true,
        path: path_str,
        in_sync,
        missing_envs: missing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_skills_take_priority_and_invalid_instructions_stop_both_writes() {
        for dir in [
            ".agents/skills",
            ".opencode/skills",
            ".cursor/skills",
            "skills",
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            let cfg = crate::scaffolder::starter_config("sample");
            let skill = root.join(dir).join("runtree/SKILL.md");
            fs::create_dir_all(root.join(".claude/skills")).unwrap();
            fs::create_dir_all(skill.parent().unwrap()).unwrap();
            fs::write(&skill, "Team notes").unwrap();
            fs::write(root.join("AGENTS.md"), AGENTS_SECTION_END).unwrap();
            assert_eq!(
                write_agent_docs(root, &cfg).unwrap_err().code,
                "INVALID_GUIDE_MARKERS"
            );
            assert_eq!(fs::read_to_string(&skill).unwrap(), "Team notes");
            fs::write(root.join("AGENTS.md"), "Keep this").unwrap();
            assert_eq!(write_agent_docs(root, &cfg).unwrap().skill_path, skill);
            assert!(check_skill_sync(root, &cfg).in_sync);
        }
    }

    #[test]
    fn guide_writes_do_not_follow_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("repo");
        fs::create_dir(&root).unwrap();
        std::os::unix::fs::symlink(tmp.path(), root.join(".cursor")).unwrap();
        let cfg = crate::scaffolder::starter_config("sample");
        assert_eq!(
            write_agent_docs(&root, &cfg).unwrap_err().code,
            "PATH_ESCAPE"
        );
        assert!(!tmp.path().join("skills").exists());
        assert!(!root.join("AGENTS.md").exists());
    }
}
