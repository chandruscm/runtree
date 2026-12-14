use std::fs;
use std::path::{Path, PathBuf};

use runtree_protocol::{ExitCode, RuntreeConfig, RuntreeError, RuntreeResult};

use crate::resolver::get_default_env_name;

const AGENTS_SECTION_START: &str = "<!-- runtree:start -->";
const AGENTS_SECTION_END: &str = "<!-- runtree:end -->";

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

/// Generates a project-tailored `.agents/skills/runtree/SKILL.md` for coding agents.
pub fn render_agent_skill(config: &RuntreeConfig) -> String {
    let default_env = get_default_env_name(config);
    let env_list: Vec<String> = config
        .environments
        .iter()
        .map(|(name, cfg)| {
            let mut flags = Vec::new();
            if cfg.default == Some(true) {
                flags.push("default");
            }
            if cfg.confirm {
                flags.push("requires `--yes`");
            }
            let badge = if flags.is_empty() {
                String::new()
            } else {
                format!(" ({})", flags.join(", "))
            };
            let desc = cfg
                .description
                .as_deref()
                .map(|d| format!(" — {d}"))
                .unwrap_or_default();
            format!(
                "- `{name}`{badge}: services `[{}]`{desc}",
                cfg.services.join(", ")
            )
        })
        .collect();

    let task_list: String = if config.tasks.is_empty() {
        "No one-shot tasks configured yet (add under `tasks:` in `runtree.yaml`).".to_string()
    } else {
        config
            .tasks
            .iter()
            .map(|(id, t)| {
                let desc = t
                    .description
                    .as_deref()
                    .map(|d| format!(" — {d}"))
                    .unwrap_or_default();
                format!("- `runtree run {id}`{desc}")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let wt_summary = {
        let mut parts = Vec::new();
        if !config.worktree.copy.is_empty() {
            parts.push(format!(
                "copies `[{}]`",
                config.worktree.copy.join(", ")
            ));
        }
        if !config.worktree.post_create.is_empty() {
            parts.push(format!(
                "runs {} `postCreate` command(s)",
                config.worktree.post_create.len()
            ));
        }
        if parts.is_empty() {
            "Linked worktrees created by any coding agent or `git worktree add` are isolated automatically by `runtree start` (if `.worktreeinclude` exists, gitignored files are copied automatically).".to_string()
        } else if config.worktree.auto_hydrate {
            format!(
                "On first `runtree start` in any linked worktree (or standalone via `runtree wt setup --json`), `runtree` automatically {} before loading `.env` files — and on every `runtree start` / full `runtree restart` (including `main`), checks lockfile/config hashes in `<2ms` and re-runs affected `postCreate` hooks after `git pull` / `git merge` (stamped out-of-tree under `~/.runtree/worktrees/`).",
                parts.join(" and ")
            )
        } else {
            format!(
                "`worktree.autoHydrate` is disabled; run `runtree wt setup --json` in fresh linked worktrees (this {}).",
                parts.join(" and ")
            )
        }
    };

    format!(
        r#"---
name: runtree
description: Operate and onboard the `{project}` local stack across git worktrees and environments using the `runtree` CLI. Use whenever setting up a fresh clone, onboarding a new developer machine, starting, stopping, restarting, inspecting logs, running lifecycle tasks, preparing fresh worktrees, or debugging services in this repository.
---

# `runtree` Workflow for `{project}`

This repository uses **`runtree`** — a zero-dependency single-binary orchestrator with built-in OS PTY split panes and a built-in HTTP/WS/TLS reverse proxy (`*.{tld}:{port}`).

## Configured Environments

{envs}

## Configured Tasks

{tasks}

## First-Time Machine Onboarding (Fresh Clone)

When helping a teammate or new machine run `{project}` for the first time after `git clone`:
1. Verify `runtree` is installed (`command -v runtree`; if missing, install via `brew install chandruscm/tap/runtree`).
2. Run `runtree doctor --services --json` to check required runtimes, Docker daemon reachability, proxy port availability, and missing `.env` templates.
3. If gitignored `.env` files are missing (with `.env.example` / `.env.sample` present), initialize them via `runtree wt setup --from-example --json` (never overwrites existing `.env`) and populate any required local dev secrets.
4. Run `runtree wt setup --json` on `main` to execute `worktree.postCreate` installs/builds, then run `runtree start -e {default_env} --json` and share the live URLs from `runtree status --routes --json`.
5. **Do NOT edit committed `runtree.yaml` for personal tools or preferences** — place personal intercepting proxy (Proxyman), DB client (`open.schemes` / `open.apps`), or custom TLD overrides in **`~/.runtree/config.yaml`** (machine-wide) or gitignored **`runtree.local.yaml`** (per-repo).

## Worktree Hydration

{wt_summary}

## Standard Agent Commands (Always Pass `--json`)

Global flags accepted everywhere: `-w <worktree>`, `-e <env>`, `--json`.

- **Check status & proxy routes before starting:** `runtree status --routes --json`
- **Bootstrap a fresh clone (`main`) or prepare a linked worktree without starting servers:** `runtree wt setup [--from-example] --json` (`runtree start` also auto-hydrates unhydrated linked worktrees automatically before loading `.env` files!)
- **Preview resolved URLs, injected flags & env vars:** `runtree start -e {default_env} --dry-run --compact --json` (add `--allow-missing-env` to preview remote envs without local secrets)
- **Start current worktree (or specific service + deps):** `runtree start -e {default_env} --json` (add `--yes` for `confirm: true` environments)
- **Read service logs (clean, ANSI-stripped, secret-redacted):** `runtree logs <service> -n 200 --plain --grep error` (or `--json`)
- **Run post-start smoke verification checks:** `runtree verify --json`
- **Restart a single service after code edits:** `runtree restart <service> --json`
- **Run one-shot tasks (migrations/seeds):** `runtree run <task> --json`
- **Stop current worktree cleanly:** `runtree stop --json` (shared DB/Redis remain alive while other worktrees use them)
- **Clean up orphaned state after external worktree deletion:** `runtree wt gc --json`
- **Diagnostics & binary/Docker preflight:** `runtree doctor --services --json`

## Version Control & Personal Preferences

- **Commit to git:** `runtree.yaml` (or `.jsonc`/`.json`), `.agents/skills/runtree/SKILL.md`, and `AGENTS.md` so teammates and coding agents share the same portable stack definition.
- **Personal machine-wide overrides (never committed):** `~/.runtree/config.yaml` (supports `proxy`, `routing`, and `open` DB-client/browser overrides across all repos).
- **Per-repo local overrides (gitignored):** `runtree.local.yaml` / `.yml` / `.json` / `.jsonc` (auto-added to `.gitignore` by `runtree init`; overrides `~/.runtree/config.yaml`).

## Key Rules

1. Never manually kill `scope: shared` services or external processes (`origin: "external"`).
2. Always respect exit codes: `0` ok (including `--dry-run`), `2` invalid config/missing required env, `4` needs `--yes`, `5` conflict (`DEPLOYMENT_BUSY`), `6` readiness timeout / verify failure, `7` service crashed early (inspect `details.recentLogs`) or task failed.
3. If a sandboxed terminal returns `SANDBOX_PERMISSION_DENIED` or `SANDBOX_GIT_BLOCKED` (because `~/.runtree/daemon.sock`, loopback ports, or `<main>/.git/worktrees` are blocked), re-run the `runtree` command unsandboxed.
4. Never commit personal paths (`/Users/...`, `/home/...`, `/opt/homebrew/...`), `proxy:`, or personal `open:` settings into `runtree.yaml`.
5. If adding a frontend dev proxy pointing at `$RUNTREE_URL_<SERVICE>`, always enable `changeOrigin: true` so the built-in proxy does not return `508 Loop Detected`.
6. After modifying `runtree.yaml` environments, tasks, or `worktree:` hooks, refresh this file with `runtree init --agents-only --force --yes`.
"#,
        project = config.project,
        tld = config.routing.tld,
        port = config.routing.effective_port(),
        envs = env_list.join("\n"),
        tasks = task_list,
        wt_summary = wt_summary,
        default_env = default_env,
    )
}

/// Builds the idempotent marker-delimited `AGENTS.md` summary snippet.
pub fn build_agents_md_snippet(config: &RuntreeConfig) -> String {
    let default_env = get_default_env_name(config);
    format!(
        "{AGENTS_SECTION_START}\n\
         ## Local Dev Services (`runtree`)\n\n\
         This repository uses `runtree` (built-in PTY panes + built-in reverse proxy) to run services per git worktree and environment.\n\
         - First-time machine setup (fresh clone): `runtree doctor --services --json`, initialize missing `.env` via `runtree wt setup --from-example --json`, then `runtree start --env {default_env} --json` (put personal prefs in `~/.runtree/config.yaml` or gitignored `runtree.local.yaml`; never edit committed `runtree.yaml`)\n\
         - Inspect status & live URLs: `runtree status --json`\n\
         - Prepare a fresh worktree (copy `.env` & install deps without booting servers): `runtree wt setup --json` (`runtree start` auto-hydrates linked worktrees automatically)\n\
         - Start current worktree: `runtree start --env {default_env} --json`\n\
         - Read service logs: `runtree logs <service> -n 120 --json`\n\
         - Stop current worktree: `runtree stop --env {default_env} --json`\n\
         - Full skill instructions: `.agents/skills/runtree/SKILL.md` (commit `runtree.yaml`, `AGENTS.md`, and `SKILL.md`; keep `runtree.local.*` gitignored)\n\
         {AGENTS_SECTION_END}"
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
pub fn write_agent_docs(repo_root: &Path, config: &RuntreeConfig) -> RuntreeResult<WrittenAgentDocs> {
    let mut changes = Vec::new();

    let skill_path = skill_file_path(repo_root);
    let skill_before = if skill_path.is_file() {
        fs::read_to_string(&skill_path).ok()
    } else {
        None
    };
    let skill_after = render_agent_skill(config);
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
                    let sep = if existing.ends_with('\n') { "\n" } else { "\n\n" };
                    format!("{existing}{sep}{snippet}\n")
                }
            } else {
                let sep = if existing.ends_with('\n') { "\n" } else { "\n\n" };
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
            missing_envs: config.environments.keys().cloned().collect(),
        };
    };

    let mut missing = Vec::new();
    for env_name in config.environments.keys() {
        if !content.contains(&format!("`{env_name}`")) {
            missing.push(env_name.clone());
        }
    }
    let in_sync = missing.is_empty() && content.contains(&config.project);
    SkillSyncStatus {
        exists: true,
        path: path_str,
        in_sync,
        missing_envs: missing,
    }
}
