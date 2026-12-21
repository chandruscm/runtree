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

pub fn skill_file_path(repo_root: &Path) -> PathBuf {
    repo_root
        .join(".agents")
        .join("skills")
        .join("runtree")
        .join("SKILL.md")
}

pub fn agents_md_path(repo_root: &Path) -> PathBuf {
    repo_root.join("AGENTS.md")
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
        "guide:10\n{}",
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
                        ", protected"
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
                    format!("`{id}={name}` ({kind}{protected}{preparation}{bindings})")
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

Replace PAIRS with every required `service=environment` pair. Combine explicit choices or use a complete preset. Review the whole setup with `runtree inspect --text` and compare resolved inputs across selections with `runtree inspect diff A --vs B --text` (flags differing redacted env secrets via `env.changed[].redactedDifference`). Inspect one selection with `runtree explain PAIRS --text` (or `--compact --json`; exposes `launchWaves`, plus `prerequisitesCount`, `verifyCount` and `services.<id>.optionalReads` when nonzero/nonempty in `--compact`/`--text` — always present in full JSON along with `services.<id>.requirements` — and `error.details.missing`). Pass `--text` on any command for readable text in non-TTY shells. Use `runtree start -i <service>=<environment>` to complete a selection (↑/↓ and Enter choose a service and environment; Tab cycles compatible options). Save a personal copy with `--save-preset NAME` on start.

Check `runtree status --active --compact --json` first (read `deployments[].lastVerify`, `deployments[].services.<id>.startupReadiness` — named `readiness` in `start --json` — and `services.<id>.url`, plus `services.<id>.originUrl` when it differs from `url` or always in full `status --json` under `worktrees[].deployments[]`). Preview file setup and Git visibility with `runtree wt setup --dry-run --text`. Use `runtree start {start_target} --compact --json` when authorized. Protected choices require confirmation. Leave application `.env` files intact. Inspect state, readiness and verification separately; confirm application behavior.

Target the returned ID: `runtree status --id ID --compact --logs 25 --json`, `runtree env SERVICE --id ID --explain KEY --json`, `runtree restart --id ID --compact --json`, `runtree stop --id ID --compact --json`. Respect other owners and external processes. Keep secrets private.

For machine setup use `runtree prompt onboard`. For investigation use `runtree prompt debug --id ID`."#));
    if !config.verify.is_empty() || config.environments().any(|e| !e.verify.is_empty()) {
        sections.push("On `VERIFY_FAILED` (run retained; failing checks appear first in `error.details.checks[]`), retry one check with `runtree verify --id ID --check CHECK --compact --json`.".into());
    }
    let mut direct = std::collections::BTreeSet::new();
    let mut has_urls = false;
    let mut has_proxy = false;
    for env in config.environments() {
        let mode = effective_service_route_mode(config, env);
        has_urls |= mode.is_some() || env.url.is_some();
        has_proxy |= mode == Some(RouteMode::Proxy);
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
    if has_urls {
        sections.push("Read the live address with `runtree url <service> --id ID`.".into());
    }
    if has_proxy && config.routing.share_cookies {
        sections.push(format!(
            "`routing.shareCookies: true` scopes eligible cookies to `Domain={}.{}`.",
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
                    labels.push("protected".into());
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
        sections.push(format!("## Tasks\n\n{}\n\nFor trigger behavior and recovery see `runtree docs --section tasks`.", task_lines.join("\n")));
    }
    sections.join("\n\n")
}

pub fn render_agent_skill(config: &RuntreeConfig) -> String {
    let body = render_operating_instructions(config);
    let fp = compute_skill_fingerprint(config);
    format!(
        "---\n\
         name: runtree\n\
         description: Operate and onboard the `{project}` local stack across git worktrees and environments using the `runtree` CLI. Use whenever setting up a fresh clone, onboarding a new developer machine, starting, stopping, restarting, inspecting logs, running lifecycle tasks, preparing fresh worktrees, or debugging services in this repository.\n\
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

Use `runtree prompt operate` for project choices and `runtree prompt onboard` for machine setup.{clone}
Inspect `runtree status --active --compact --json`. Use explicit selections or `runtree start -i`.
Respect protected choices, keep secrets private and target existing runs by `--id`.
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

/// Writes `.agents/skills/runtree/SKILL.md` and idempotently inserts or updates
/// the `<!-- runtree:start --> ... <!-- runtree:end -->` snippet in `AGENTS.md`,
/// returning exact per-file diff summaries.
pub fn write_agent_docs(
    repo_root: &Path,
    config: &RuntreeConfig,
) -> RuntreeResult<WrittenAgentDocs> {
    let mut changes = Vec::new();

    let skill_path = skill_file_path(repo_root);
    let skill_before = if skill_path.is_file() {
        fs::read_to_string(&skill_path).ok()
    } else {
        None
    };
    let fresh_skill = render_agent_skill(config);
    let skill_after = match skill_before.as_deref() {
        Some(existing) => {
            if let (Some(ex_start), Some(ex_end), Some(fr_start), Some(fr_end)) = (
                existing.find(AGENTS_SECTION_START),
                existing.find(AGENTS_SECTION_END),
                fresh_skill.find(AGENTS_SECTION_START),
                fresh_skill.find(AGENTS_SECTION_END),
            ) {
                if ex_end > ex_start && fr_end > fr_start {
                    format!(
                        "{}{}{}",
                        &existing[..ex_start],
                        &fresh_skill[fr_start..fr_end + AGENTS_SECTION_END.len()],
                        &existing[ex_end + AGENTS_SECTION_END.len()..]
                    )
                } else {
                    fresh_skill
                }
            } else {
                fresh_skill
            }
        }
        None => fresh_skill,
    };
    let skill_diff = compute_file_diff(&skill_path, skill_before.as_deref(), &skill_after);
    let updated_skill = skill_diff.status != "unchanged";
    if updated_skill {
        if let Some(parent) = skill_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                RuntreeError::new(
                    "IO_ERROR",
                    format!("Failed to create {}: {e}", parent.display()),
                    ExitCode::GeneralError,
                )
            })?;
        }
        fs::write(&skill_path, &skill_after).map_err(|e| {
            RuntreeError::new(
                "IO_ERROR",
                format!("Failed to write {}: {e}", skill_path.display()),
                ExitCode::GeneralError,
            )
        })?;
    }
    changes.push(skill_diff);

    let agents_path = agents_md_path(repo_root);
    let snippet = build_agents_md_snippet(config);
    let agents_before = if agents_path.is_file() {
        fs::read_to_string(&agents_path).ok()
    } else {
        None
    };
    let agents_after = match agents_before.as_deref() {
        Some(existing) => {
            if let (Some(start_idx), Some(end_idx)) = (
                existing.find(AGENTS_SECTION_START),
                existing.find(AGENTS_SECTION_END),
            ) {
                if end_idx > start_idx {
                    format!(
                        "{}{}{}",
                        &existing[..start_idx],
                        snippet,
                        &existing[end_idx + AGENTS_SECTION_END.len()..]
                    )
                } else {
                    let sep = if existing.ends_with('\n') {
                        "\n"
                    } else {
                        "\n\n"
                    };
                    format!("{existing}{sep}{snippet}\n")
                }
            } else {
                let sep = if existing.ends_with('\n') {
                    "\n"
                } else {
                    "\n\n"
                };
                format!("{existing}{sep}{snippet}\n")
            }
        }
        None => format!("# Agent Instructions\n\n{snippet}\n"),
    };

    let agents_diff = compute_file_diff(&agents_path, agents_before.as_deref(), &agents_after);
    let updated_agents_md = agents_diff.status != "unchanged";
    if updated_agents_md {
        fs::write(&agents_path, &agents_after).map_err(|e| {
            RuntreeError::new(
                "IO_ERROR",
                format!("Failed to write {}: {e}", agents_path.display()),
                ExitCode::GeneralError,
            )
        })?;
    }
    changes.push(agents_diff);

    Ok(WrittenAgentDocs {
        skill_path,
        agents_md_path: agents_path,
        updated_skill,
        updated_agents_md,
        changes,
    })
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSyncStatus {
    pub exists: bool,
    pub path: String,
    pub in_sync: bool,
    pub missing_envs: Vec<String>,
}

/// Checks whether `.agents/skills/runtree/SKILL.md` (or fallback `skills/runtree/SKILL.md`)
/// exists and mentions all environments from `runtree.yaml`.
pub fn check_skill_sync(repo_root: &Path, config: &RuntreeConfig) -> SkillSyncStatus {
    let primary = skill_file_path(repo_root);
    let fallback = repo_root.join("skills").join("runtree").join("SKILL.md");
    let path = if primary.is_file() {
        primary
    } else if fallback.is_file() {
        fallback
    } else {
        primary
    };

    let path_str = path.to_string_lossy().to_string();
    let Ok(content) = fs::read_to_string(&path) else {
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
