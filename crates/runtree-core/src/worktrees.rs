use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use runtree_protocol::{
    AgentOrigin, ExitCode, RepoContext, RuntreeConfig, RuntreeError, RuntreeResult, WorktreeInfo,
    parse_duration_ms, scrub_text,
};

use crate::config::find_config_file;
use crate::cow::{
    CowOutcome, cow_clone_file, cow_clone_tree_strict, is_mountpoint, is_same_filesystem,
};
use crate::state::{get_or_assign_worktree_slot, release_worktree_slot};
use crate::worktree_state::{
    WorktreeStateRecord, acquire_worktree_lock, compute_worktree_config_hash, fnv1a64_hex,
    hash_worktree_input_files, load_worktree_state, remove_worktree_state, save_worktree_state,
};

static HOOK_TEMPLATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{\s*([^}]+?)\s*\}\}").expect("valid hook template regex"));

const MAX_HOOK_OUTPUT_BYTES: usize = 32 * 1024;
const WORKTREEINCLUDE_MAX_DEPTH: usize = 6;
const WORKTREEINCLUDE_MAX_ENTRIES: usize = 10_000;
const WORKTREEINCLUDE_SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    ".venv",
    "venv",
    "target",
    "dist",
    ".next",
    ".nuxt",
    "__pycache__",
    ".turbo",
    ".cache",
    "vendor",
    ".claude",
    ".cursor",
    ".codex",
];

/// Produces a clean, deterministic DNS-safe slug (max 32 chars) from a branch or folder name.
pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    let capped = if trimmed.len() > 32 {
        trimmed[..32].trim_end_matches('-')
    } else {
        trimmed
    };
    if capped.is_empty() {
        "worktree".to_string()
    } else {
        capped.to_string()
    }
}

/// Produces an underscore-only SQL/Docker-safe identifier (max 32 chars) from a branch or slug,
/// prefixing `wt_` if it would start with a digit (safe for unquoted Postgres/MySQL DB & schema names).
pub fn db_slug(input: &str) -> String {
    let mut out = String::new();
    let mut prev_under = false;
    for ch in input.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_under = false;
        } else if !prev_under && !out.is_empty() {
            out.push('_');
            prev_under = true;
        }
    }
    let trimmed = out.trim_matches('_');
    let prefixed = if trimmed.is_empty() {
        "worktree".to_string()
    } else if trimmed
        .chars()
        .next()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false)
    {
        format!("wt_{trimmed}")
    } else {
        trimmed.to_string()
    };
    if prefixed.len() > 32 {
        prefixed[..32].trim_end_matches('_').to_string()
    } else {
        prefixed
    }
}

/// Renders template variables (`{{ project }}`, `{{ worktree.slug }}`, `{{ worktree.dbSlug }}`,
/// `{{ worktree.branch }}`, `{{ worktree.slot }}`, `{{ worktree.path }}`, `{{ worktree.mainPath }}`)
/// inside a worktree lifecycle hook command and returns matching `RUNTREE_*` env vars.
pub fn render_worktree_hook_with_main(
    cmd: &str,
    project: &str,
    wt: &WorktreeInfo,
    slot: u32,
    main_repo_root: Option<&str>,
) -> (String, BTreeMap<String, String>) {
    let db_s = db_slug(&wt.slug);
    let branch = wt.branch.as_deref().unwrap_or(&wt.slug);
    let slot_s = slot.to_string();

    let rendered = HOOK_TEMPLATE_RE
        .replace_all(cmd, |caps: &regex::Captures| match caps[1].trim() {
            "project" => project.to_string(),
            "worktree.slug" => wt.slug.clone(),
            "worktree.dbSlug" => db_s.clone(),
            "worktree.branch" => branch.to_string(),
            "worktree.slot" => slot_s.clone(),
            "worktree.path" => wt.path.clone(),
            "worktree.mainPath" => main_repo_root.unwrap_or(&wt.path).to_string(),
            _ => caps[0].to_string(),
        })
        .into_owned();

    let mut env = BTreeMap::new();
    env.insert("RUNTREE_PROJECT".into(), project.to_string());
    env.insert("RUNTREE_WORKTREE_SLUG".into(), wt.slug.clone());
    env.insert("RUNTREE_WORKTREE_DB_SLUG".into(), db_s);
    env.insert("RUNTREE_WORKTREE_BRANCH".into(), branch.to_string());
    env.insert("RUNTREE_WORKTREE_SLOT".into(), slot_s);
    env.insert("RUNTREE_WORKTREE_PATH".into(), wt.path.clone());
    if let Some(main_root) = main_repo_root {
        env.insert("RUNTREE_MAIN_WORKTREE_PATH".into(), main_root.to_string());
    }
    (rendered, env)
}

/// Renders template variables inside a worktree lifecycle hook command and returns matching `RUNTREE_*` env vars.
pub fn render_worktree_hook(
    cmd: &str,
    project: &str,
    wt: &WorktreeInfo,
    slot: u32,
) -> (String, BTreeMap<String, String>) {
    render_worktree_hook_with_main(cmd, project, wt, slot, None)
}

/// Classifies which coding agent (or git/main) created a worktree based on path conventions.
pub fn classify_agent_origin(path: &str, is_main: bool) -> AgentOrigin {
    if is_main {
        return AgentOrigin::Main;
    }
    let lower = path.to_ascii_lowercase();
    if lower.contains("/.gemini/antigravity/worktrees/")
        || lower.contains("/antigravity/worktrees/")
        || lower.contains("/.antigravity/worktrees/")
    {
        return AgentOrigin::Antigravity;
    }
    if lower.contains("/.claude/worktrees/") || lower.contains("/claude-worktrees/") {
        return AgentOrigin::Claude;
    }
    if lower.contains("/.codex/worktrees/") || lower.contains("/codex-worktrees/") {
        return AgentOrigin::Codex;
    }
    if lower.contains("/.cursor/worktrees/") || lower.contains("/cursor-worktrees/") {
        return AgentOrigin::Cursor;
    }
    if lower.contains("/.worktrunk/") || lower.contains("/worktrunk/") {
        return AgentOrigin::Worktrunk;
    }
    if lower.contains("/.clove/") || lower.contains("/clove-clones/") {
        return AgentOrigin::Clove;
    }
    AgentOrigin::Git
}

/// Computes the age in seconds since a linked worktree was last active, using the most recent
/// timestamp among its hydration record `completed_at`, `.git` file mtime, and directory mtime.
pub fn inspect_worktree_activity_age_secs(
    wt_path: &Path,
    rec: Option<&WorktreeStateRecord>,
) -> Option<u64> {
    use std::time::SystemTime;

    let now_unix = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let mut latest_unix: Option<u64> = None;

    if let Some(ts_str) = rec.and_then(|r| r.completed_at.as_deref()) {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts_str) {
            let secs = dt.timestamp().max(0) as u64;
            latest_unix = Some(latest_unix.map_or(secs, |cur| cur.max(secs)));
        }
    }
    for probe in [wt_path.join(".git"), wt_path.to_path_buf()] {
        if let Ok(meta) = fs::metadata(&probe) {
            if let Ok(modified) = meta.modified() {
                if let Ok(d) = modified.duration_since(SystemTime::UNIX_EPOCH) {
                    let secs = d.as_secs();
                    latest_unix = Some(latest_unix.map_or(secs, |cur| cur.max(secs)));
                }
            }
        }
    }

    latest_unix.map(|ts| now_unix.saturating_sub(ts))
}

/// Checks whether a worktree has a clean working tree (`git status --porcelain` empty)
/// and whether it has any local unpushed/unmerged commits (returns `(is_clean, has_unpushed_commits)`).
pub fn inspect_worktree_git_cleanliness(
    wt_path: &Path,
    main_repo_root: Option<&Path>,
) -> (bool, bool) {
    let is_clean = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(wt_path)
        .output()
        .map(|o| o.status.success() && o.stdout.iter().all(|b| b.is_ascii_whitespace()))
        .unwrap_or(false);

    // 1. Check upstream tracking branch first.
    let upstream_check = Command::new("git")
        .args(["rev-list", "--count", "@{u}..HEAD"])
        .current_dir(wt_path)
        .output();
    let has_unpushed = match upstream_check {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .trim()
            .parse::<u64>()
            .map(|n| n > 0)
            .unwrap_or(true),
        _ => {
            // 2. If remote-tracking refs exist, check whether HEAD has commits not on any remote.
            let has_remotes = Command::new("git")
                .args(["for-each-ref", "--count=1", "refs/remotes"])
                .current_dir(wt_path)
                .output()
                .map(|o| o.status.success() && !o.stdout.iter().all(|b| b.is_ascii_whitespace()))
                .unwrap_or(false);

            if has_remotes {
                Command::new("git")
                    .args(["rev-list", "--count", "HEAD", "--not", "--remotes"])
                    .current_dir(wt_path)
                    .output()
                    .map(|o| {
                        if !o.status.success() {
                            true
                        } else {
                            String::from_utf8_lossy(&o.stdout)
                                .trim()
                                .parse::<u64>()
                                .map(|n| n > 0)
                                .unwrap_or(true)
                        }
                    })
                    .unwrap_or(true)
            } else if let Some(main_root) = main_repo_root {
                // 3. Purely local repo with no remotes: protect commits not yet reachable from main HEAD.
                let main_head = Command::new("git")
                    .args(["rev-parse", "HEAD"])
                    .current_dir(main_root)
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .filter(|s| !s.is_empty());
                match main_head {
                    Some(base) => Command::new("git")
                        .args(["rev-list", "--count", &format!("{base}..HEAD")])
                        .current_dir(wt_path)
                        .output()
                        .map(|o| {
                            if !o.status.success() {
                                true
                            } else {
                                String::from_utf8_lossy(&o.stdout)
                                    .trim()
                                    .parse::<u64>()
                                    .map(|n| n > 0)
                                    .unwrap_or(true)
                            }
                        })
                        .unwrap_or(true),
                    None => true,
                }
            } else {
                true
            }
        }
    };

    (is_clean, has_unpushed)
}

fn canonical_string(p: &Path) -> String {
    fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .to_string()
}

fn run_git(cwd: &Path, args: &[&str]) -> RuntreeResult<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|e| {
            RuntreeError::new(
                "GIT_EXEC_ERROR",
                format!("Failed to execute git: {e}"),
                ExitCode::GeneralError,
            )
            .with_hint("Ensure `git` is installed and available on PATH.")
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(RuntreeError::new(
            "GIT_ERROR",
            if stderr.is_empty() {
                format!("git {} failed", args.join(" "))
            } else {
                stderr
            },
            ExitCode::GeneralError,
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Walks upward from `start` looking for a directory containing a `runtree.{yaml,yml,jsonc,json}` file.
fn find_config_root_upward(start: &Path) -> Option<PathBuf> {
    let mut cur = start.to_path_buf();
    loop {
        if find_config_file(&cur).is_some() {
            return Some(cur);
        }
        if !cur.pop() {
            return None;
        }
    }
}

/// Parses `<gitdir>/HEAD` best-effort (tolerating `EPERM` under sandboxes) into `(head_sha, branch, is_detached)`.
fn read_head_file_best_effort(gitdir: &Path) -> (String, Option<String>, bool) {
    let Ok(raw) = fs::read_to_string(gitdir.join("HEAD")) else {
        return (String::new(), None, false);
    };
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("ref:") {
        let target = rest.trim();
        let branch = target
            .strip_prefix("refs/heads/")
            .unwrap_or(target)
            .to_string();
        (String::new(), Some(branch), false)
    } else if !trimmed.is_empty() {
        (trimmed.to_string(), None, true)
    } else {
        (String::new(), None, false)
    }
}

/// Fallback git discovery used when `git rev-parse` or `git worktree list` fails (for example,
/// inside a terminal sandbox that grants access to the linked worktree directory while blocking
/// `<main-repo>/.git/worktrees/<slug>`).
///
/// Recovers linked worktree identity directly from the `.git` file (`gitdir: <main>/.git/worktrees/<leaf>`)
/// so hostnames, `worktree.dbSlug`, `worktree.slot`, and `origin` remain accurate and never silently
/// collide with `main`.
pub fn discover_git_dotfile_fallback(start: &Path) -> Option<RepoContext> {
    let mut cur = start.to_path_buf();
    loop {
        let dot_git = cur.join(".git");
        if let Ok(meta) = fs::symlink_metadata(&dot_git) {
            let wt_path = canonical_string(&cur);
            let wt_folder_name = Path::new(&wt_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("worktree")
                .to_string();

            if meta.is_file() {
                if let Ok(content) = fs::read_to_string(&dot_git) {
                    if let Some(raw_gitdir) = content
                        .lines()
                        .find_map(|line| line.trim().strip_prefix("gitdir:"))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        let resolved_gitdir = if Path::new(raw_gitdir).is_absolute() {
                            PathBuf::from(raw_gitdir)
                        } else {
                            cur.join(raw_gitdir)
                        };
                        let gitdir_norm = resolved_gitdir
                            .to_string_lossy()
                            .replace('\\', "/");

                        if let Some((main_raw, leaf_raw)) =
                            gitdir_norm.rsplit_once("/.git/worktrees/")
                        {
                            let main_repo_root = canonical_string(Path::new(main_raw));
                            let repo_name = Path::new(&main_repo_root)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("repo")
                                .to_string();
                            let (head, branch, is_detached) =
                                read_head_file_best_effort(&resolved_gitdir);
                            let leaf = leaf_raw.trim_matches('/');
                            let slug_src = branch
                                .as_deref()
                                .or(if !leaf.is_empty() { Some(leaf) } else { None })
                                .unwrap_or(&wt_folder_name);
                            let slug = slugify(slug_src);
                            let origin = classify_agent_origin(&wt_path, false);
                            let wt = WorktreeInfo {
                                path: wt_path.clone(),
                                head,
                                branch,
                                slug,
                                is_main: false,
                                is_detached,
                                is_locked: false,
                                is_prunable: false,
                                origin,
                            };
                            return Some(RepoContext {
                                repo_root: main_repo_root,
                                repo_name,
                                current_worktree_path: wt_path,
                                worktrees: vec![wt.clone()],
                                current_worktree: wt,
                                is_git_repo: true,
                                git_sandbox_restricted: true,
                            });
                        }

                        // Submodule or non-worktree `.git` file
                        let (head, branch, is_detached) =
                            read_head_file_best_effort(&resolved_gitdir);
                        let slug = slugify(branch.as_deref().unwrap_or("main"));
                        let wt = WorktreeInfo {
                            path: wt_path.clone(),
                            head,
                            branch,
                            slug,
                            is_main: true,
                            is_detached,
                            is_locked: false,
                            is_prunable: false,
                            origin: AgentOrigin::Main,
                        };
                        return Some(RepoContext {
                            repo_root: wt_path.clone(),
                            repo_name: wt_folder_name,
                            current_worktree_path: wt_path,
                            worktrees: vec![wt.clone()],
                            current_worktree: wt,
                            is_git_repo: true,
                            git_sandbox_restricted: true,
                        });
                    }
                }
            } else if meta.is_dir() {
                let (head, branch, is_detached) = read_head_file_best_effort(&dot_git);
                let slug = slugify(branch.as_deref().unwrap_or("main"));
                let wt = WorktreeInfo {
                    path: wt_path.clone(),
                    head,
                    branch,
                    slug,
                    is_main: true,
                    is_detached,
                    is_locked: false,
                    is_prunable: false,
                    origin: AgentOrigin::Main,
                };
                return Some(RepoContext {
                    repo_root: wt_path.clone(),
                    repo_name: wt_folder_name,
                    current_worktree_path: wt_path,
                    worktrees: vec![wt.clone()],
                    current_worktree: wt,
                    is_git_repo: true,
                    git_sandbox_restricted: true,
                });
            }
        }
        if !cur.pop() {
            return None;
        }
    }
}

/// Discovers the git repository root and all active worktrees (main, git, and agent worktrees).
/// When executed inside a sandboxed linked worktree where `<main>/.git/worktrees` is blocked,
/// recovers worktree identity from `.git` with `git_sandbox_restricted: true`.
/// When executed outside a git repository (e.g. cloud sandboxes, containers, or fresh folders),
/// synthesizes a single workspace context with `is_git_repo: false`.
pub fn discover_repo_context(cwd: &Path) -> RuntreeResult<RepoContext> {
    let git_top = run_git(cwd, &["rev-parse", "--show-toplevel"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let Some(current_top) = git_top else {
        if let Some(fallback) = discover_git_dotfile_fallback(cwd) {
            return Ok(fallback);
        }
        let root_path = find_config_root_upward(cwd).unwrap_or_else(|| cwd.to_path_buf());
        let repo_root = canonical_string(&root_path);
        let repo_name = Path::new(&repo_root)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace")
            .to_string();
        let slug = slugify(&repo_name);
        let wt = WorktreeInfo {
            path: repo_root.clone(),
            head: String::new(),
            branch: None,
            slug,
            is_main: true,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Main,
        };
        return Ok(RepoContext {
            repo_root: repo_root.clone(),
            repo_name,
            current_worktree_path: repo_root,
            worktrees: vec![wt.clone()],
            current_worktree: wt,
            is_git_repo: false,
            git_sandbox_restricted: false,
        });
    };

    let current_wt_path = canonical_string(Path::new(&current_top));
    let porcelain = match run_git(Path::new(&current_wt_path), &["worktree", "list", "--porcelain"])
    {
        Ok(out) => out,
        Err(err) => {
            if let Some(fallback) = discover_git_dotfile_fallback(Path::new(&current_wt_path)) {
                return Ok(fallback);
            }
            return Err(err);
        }
    };

    let mut raw_entries: Vec<WorktreeInfo> = Vec::new();
    let mut cur_path: Option<String> = None;
    let mut cur_head = String::new();
    let mut cur_branch: Option<String> = None;
    let mut cur_detached = false;
    let mut cur_locked = false;
    let mut cur_prunable = false;
    let mut is_first = true;

    let flush = |entries: &mut Vec<WorktreeInfo>,
                 cur_path: &mut Option<String>,
                 cur_head: &mut String,
                 cur_branch: &mut Option<String>,
                 cur_detached: &mut bool,
                 cur_locked: &mut bool,
                 cur_prunable: &mut bool,
                 is_first: &mut bool| {
        if let Some(p) = cur_path.take() {
            let canon = canonical_string(Path::new(&p));
            let is_main = *is_first;
            *is_first = false;
            let folder_name = Path::new(&canon)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("worktree");
            let raw_slug_src = if is_main {
                cur_branch.as_deref().unwrap_or("main")
            } else {
                cur_branch.as_deref().unwrap_or(folder_name)
            };
            let slug = slugify(raw_slug_src);
            let origin = classify_agent_origin(&canon, is_main);
            entries.push(WorktreeInfo {
                path: canon,
                head: std::mem::take(cur_head),
                branch: cur_branch.take(),
                slug,
                is_main,
                is_detached: std::mem::take(cur_detached),
                is_locked: std::mem::take(cur_locked),
                is_prunable: std::mem::take(cur_prunable),
                origin,
            });
        }
    };

    for line in porcelain.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(
                &mut raw_entries,
                &mut cur_path,
                &mut cur_head,
                &mut cur_branch,
                &mut cur_detached,
                &mut cur_locked,
                &mut cur_prunable,
                &mut is_first,
            );
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("worktree ") {
            cur_path = Some(rest.trim().to_string());
        } else if let Some(rest) = trimmed.strip_prefix("HEAD ") {
            cur_head = rest.trim().to_string();
        } else if let Some(rest) = trimmed.strip_prefix("branch ") {
            let b = rest.trim().strip_prefix("refs/heads/").unwrap_or(rest.trim());
            cur_branch = Some(b.to_string());
        } else if trimmed == "detached" {
            cur_detached = true;
        } else if trimmed.starts_with("locked") {
            cur_locked = true;
        } else if trimmed.starts_with("prunable") {
            cur_prunable = true;
        }
    }
    flush(
        &mut raw_entries,
        &mut cur_path,
        &mut cur_head,
        &mut cur_branch,
        &mut cur_detached,
        &mut cur_locked,
        &mut cur_prunable,
        &mut is_first,
    );

    // Deduplicate colliding slugs deterministically
    let mut seen_counts: BTreeMap<String, usize> = BTreeMap::new();
    for wt in &mut raw_entries {
        let count = seen_counts.entry(wt.slug.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            wt.slug = format!("{}-{}", wt.slug, *count);
        }
    }

    let main_wt = raw_entries.first().cloned().ok_or_else(|| {
        RuntreeError::new(
            "NO_WORKTREES",
            "git worktree list returned no worktrees",
            ExitCode::GeneralError,
        )
    })?;

    let repo_root = main_wt.path.clone();
    let repo_name = Path::new(&repo_root)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo")
        .to_string();

    let current_worktree = raw_entries
        .iter()
        .find(|w| w.path == current_wt_path)
        .cloned()
        .unwrap_or(main_wt);

    Ok(RepoContext {
        repo_root,
        repo_name,
        current_worktree_path: current_wt_path,
        worktrees: raw_entries,
        current_worktree,
        is_git_repo: true,
        git_sandbox_restricted: false,
    })
}

/// Resolves a worktree selector (slug, branch name, exact path, or `"current"` / `None`).
pub fn resolve_worktree(ctx: &RepoContext, selector: Option<&str>) -> RuntreeResult<WorktreeInfo> {
    let Some(raw) = selector.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(ctx.current_worktree.clone());
    };
    if raw == "current" || raw == "." {
        return Ok(ctx.current_worktree.clone());
    }
    let slug_sel = slugify(raw);

    if let Some(wt) = ctx.worktrees.iter().find(|w| w.slug == raw) {
        return Ok(wt.clone());
    }
    if let Some(wt) = ctx
        .worktrees
        .iter()
        .find(|w| w.branch.as_deref() == Some(raw))
    {
        return Ok(wt.clone());
    }
    if let Some(wt) = ctx.worktrees.iter().find(|w| w.slug == slug_sel) {
        return Ok(wt.clone());
    }
    let canon = canonical_string(Path::new(raw));
    if let Some(wt) = ctx.worktrees.iter().find(|w| w.path == raw || w.path == canon) {
        return Ok(wt.clone());
    }

    let available: Vec<String> = ctx.worktrees.iter().map(|w| w.slug.clone()).collect();
    Err(RuntreeError::new(
        "WORKTREE_NOT_FOUND",
        format!("Worktree \"{raw}\" not found"),
        ExitCode::NotFound,
    )
    .with_hint(format!("Available worktrees: {}", available.join(", "))))
}

/// Verifies a relative hook path stays strictly inside `root` (prevents `../` traversal).
pub fn resolve_confined_path(root: &Path, relative: &str) -> RuntreeResult<PathBuf> {
    let rel = Path::new(relative);
    if rel.is_absolute() {
        return Err(RuntreeError::new(
            "PATH_ESCAPE",
            format!("Worktree hook path must be relative: \"{relative}\""),
            ExitCode::InvalidArgs,
        ));
    }
    for comp in rel.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(RuntreeError::new(
                "PATH_ESCAPE",
                format!("Worktree hook path escapes repo root: \"{relative}\""),
                ExitCode::InvalidArgs,
            ));
        }
    }
    Ok(root.join(rel))
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.push(comp.as_os_str());
                } else {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn copy_recursive(src_root: &Path, src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let link_target = fs::read_link(src)?;
        if link_target.is_absolute() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Refusing to copy absolute symlink {}", src.display()),
            ));
        }
        let resolved = normalize_lexical(&src.parent().unwrap_or(src_root).join(&link_target));
        let norm_root = normalize_lexical(src_root);
        if !resolved.starts_with(&norm_root) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "Refusing to copy symlink escaping repository root: {}",
                    src.display()
                ),
            ));
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::symlink_metadata(dst).is_ok() {
            let _ = fs::remove_file(dst);
        }
        std::os::unix::fs::symlink(&link_target, dst)?;
    } else if meta.is_dir() {
        if let Ok(dst_meta) = fs::symlink_metadata(dst) {
            if dst_meta.file_type().is_symlink() || dst_meta.is_file() {
                fs::remove_file(dst)?;
            }
        }
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(src_root, &entry.path(), &dst.join(entry.file_name()))?;
        }
    } else {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Ok(dst_meta) = fs::symlink_metadata(dst) {
            if dst_meta.is_dir() && !dst_meta.file_type().is_symlink() {
                fs::remove_dir_all(dst)?;
            } else {
                fs::remove_file(dst)?;
            }
        }
        match cow_clone_file(src, dst)? {
            CowOutcome::Cloned => {}
            CowOutcome::Unsupported => {
                fs::copy(src, dst)?;
            }
        }
    }
    Ok(())
}

/// Converts a `.gitignore`-style `.worktreeinclude` pattern into a regex matching repo-relative paths.
fn compile_worktreeinclude_pattern(raw: &str) -> Option<(Regex, Option<String>)> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return None;
    }
    let anchored = trimmed.starts_with('/') || trimmed.trim_end_matches('/').contains('/');
    let dir_only = trimmed.ends_with('/');
    let core = trimmed
        .trim_start_matches("./")
        .trim_start_matches('/')
        .trim_end_matches('/');
    if core.is_empty() {
        return None;
    }

    let is_literal = !core.contains('*') && !core.contains('?') && !core.contains('[');
    let literal = if is_literal && !dir_only {
        Some(core.to_string())
    } else {
        None
    };

    let mut re = String::from("^");
    if !anchored {
        re.push_str("(?:.*/)?");
    }
    let bytes = core.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'*' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                if i + 2 < bytes.len() && bytes[i + 2] == b'/' {
                    re.push_str("(?:.*/)?");
                    i += 3;
                } else {
                    re.push_str(".*");
                    i += 2;
                }
            } else {
                re.push_str("[^/]*");
                i += 1;
            }
        } else if bytes[i] == b'?' {
            re.push_str("[^/]");
            i += 1;
        } else {
            let ch = core[i..].chars().next()?;
            re.push_str(&regex::escape(&ch.to_string()));
            i += ch.len_utf8();
        }
    }
    if dir_only {
        re.push_str("/.*$");
    } else {
        re.push_str("(?:/.*)?$");
    }

    Regex::new(&re).ok().map(|compiled| (compiled, literal))
}

fn collect_repo_files_bounded(
    root: &Path,
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    out: &mut Vec<String>,
) {
    if depth > WORKTREEINCLUDE_MAX_DEPTH || *visited >= WORKTREEINCLUDE_MAX_ENTRIES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if *visited >= WORKTREEINCLUDE_MAX_ENTRIES {
            break;
        }
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if WORKTREEINCLUDE_SKIP_DIRS.contains(&name_str.as_ref()) {
                continue;
            }
            collect_repo_files_bounded(root, &path, depth + 1, visited, out);
        } else if ft.is_file() {
            *visited += 1;
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

/// Filters `candidates` to ONLY those paths that git considers ignored (never copies tracked files).
fn filter_gitignored_paths(main_repo_root: &Path, candidates: &[String]) -> Vec<String> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let mut child = match Command::new("git")
        .args(["check-ignore", "--stdin"])
        .current_dir(main_repo_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    if let Some(mut stdin) = child.stdin.take() {
        for p in candidates {
            let _ = writeln!(stdin, "{p}");
        }
    }
    let Ok(output) = child.wait_with_output() else {
        return Vec::new();
    };
    // `git check-ignore` exits 0 when matches found, 1 when none matched, 128 on error
    if !matches!(output.status.code(), Some(0) | Some(1)) {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut matched: BTreeSet<String> = BTreeSet::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            matched.insert(trimmed.to_string());
        }
    }
    matched.into_iter().collect()
}

/// Read-only `.worktreeinclude` interop: resolves gitignored files in `main_repo_root` matching
/// `<main_repo_root>/.worktreeinclude` patterns (`.gitignore`-style syntax, `!` negation supported).
/// Returns `(resolved_relative_paths, raw_file_content)`.
pub fn resolve_worktreeinclude_entries(main_repo_root: &Path) -> (Vec<String>, Option<String>) {
    let inc_path = main_repo_root.join(".worktreeinclude");
    let Ok(content) = fs::read_to_string(&inc_path) else {
        return (Vec::new(), None);
    };

    let mut rules: Vec<(bool, Regex)> = Vec::new();
    let mut literal_candidates: BTreeSet<String> = BTreeSet::new();
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (negated, pat) = match trimmed.strip_prefix('!') {
            Some(rest) => (true, rest.trim()),
            None => (false, trimmed),
        };
        if let Some((re, lit)) = compile_worktreeinclude_pattern(pat) {
            if !negated {
                if let Some(l) = lit {
                    literal_candidates.insert(l);
                }
            }
            rules.push((negated, re));
        }
    }
    if rules.is_empty() {
        return (Vec::new(), Some(content));
    }

    let mut all_files = Vec::new();
    let mut visited = 0usize;
    collect_repo_files_bounded(main_repo_root, main_repo_root, 0, &mut visited, &mut all_files);
    for lit in literal_candidates {
        if let Ok(full) = resolve_confined_path(main_repo_root, &lit) {
            if full.is_file() && !all_files.contains(&lit) {
                all_files.push(lit);
            }
        }
    }

    let mut matched: Vec<String> = Vec::new();
    for rel in all_files {
        let mut included = false;
        for (negated, re) in &rules {
            if re.is_match(&rel) {
                included = !negated;
            }
        }
        if included && resolve_confined_path(main_repo_root, &rel).is_ok() {
            matched.push(rel);
        }
    }
    matched.sort();
    matched.dedup();

    let gitignored_only = filter_gitignored_paths(main_repo_root, &matched);
    (gitignored_only, Some(content))
}

fn append_bounded(buf: &Arc<Mutex<Vec<u8>>>, chunk: &[u8]) {
    if let Ok(mut g) = buf.lock() {
        if chunk.len() >= MAX_HOOK_OUTPUT_BYTES {
            g.clear();
            g.extend_from_slice(&chunk[chunk.len() - MAX_HOOK_OUTPUT_BYTES..]);
        } else {
            let total = g.len() + chunk.len();
            if total > MAX_HOOK_OUTPUT_BYTES {
                g.drain(..(total - MAX_HOOK_OUTPUT_BYTES));
            }
            g.extend_from_slice(chunk);
        }
    }
}

fn spawn_pipe_drainer(
    mut reader: impl Read + Send + 'static,
    buf: Arc<Mutex<Vec<u8>>>,
    echo_stderr: bool,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut tmp = [0u8; 4096];
        loop {
            match reader.read(&mut tmp) {
                Ok(0) => break,
                Ok(n) => {
                    let slice = &tmp[..n];
                    append_bounded(&buf, slice);
                    if echo_stderr {
                        let _ = std::io::stderr().write_all(slice);
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    })
}

/// Executes a shell hook command inside its own Unix process group with a strict timeout,
/// capturing scrubbed stdout/stderr (so CLI `--json` stdout is never corrupted) and reaping
/// the entire descendant process group on timeout.
fn run_shell_hook_with_timeout(
    hook_kind: &str,
    cmd_str: &str,
    cwd: &Path,
    env: &BTreeMap<String, String>,
    timeout_ms: u64,
    stream_stderr: bool,
) -> RuntreeResult<(i32, String)> {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", cmd_str])
        .current_dir(cwd)
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);

    let mut child = cmd.spawn().map_err(|e| {
        RuntreeError::new(
            format!("{hook_kind}_ERROR"),
            format!("Failed executing {hook_kind} hook \"{}\": {e}", scrub_text(cmd_str)),
            ExitCode::GeneralError,
        )
    })?;

    let pgid = child.id() as i32;
    let output_buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let h_out = child
        .stdout
        .take()
        .map(|r| spawn_pipe_drainer(r, Arc::clone(&output_buf), stream_stderr));
    let h_err = child
        .stderr
        .take()
        .map(|r| spawn_pipe_drainer(r, Arc::clone(&output_buf), stream_stderr));

    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(100));
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status.code().unwrap_or(1)),
            Ok(None) => {
                if Instant::now() >= deadline {
                    if pgid > 1 {
                        let _ = killpg(Pid::from_raw(pgid), Signal::SIGTERM);
                        let grace = Instant::now() + Duration::from_millis(400);
                        while Instant::now() < grace {
                            if matches!(child.try_wait(), Ok(Some(_))) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(25));
                        }
                        let _ = killpg(Pid::from_raw(pgid), Signal::SIGKILL);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(_) => {
                let _ = child.wait();
                break Some(1);
            }
        }
    };

    if let Some(h) = h_out {
        let _ = h.join();
    }
    if let Some(h) = h_err {
        let _ = h.join();
    }

    let raw_out = output_buf
        .lock()
        .map(|g| String::from_utf8_lossy(&g).into_owned())
        .unwrap_or_default();
    let clean_out = scrub_text(raw_out.trim());

    match exit_code {
        Some(code) => Ok((code, clean_out)),
        None => Err(RuntreeError::new(
            "WORKTREE_HOOK_TIMEOUT",
            format!("{hook_kind} hook \"{}\" timed out after {timeout_ms}ms", scrub_text(cmd_str)),
            ExitCode::ReadyTimeout,
        )
        .with_detail("command", serde_json::json!(scrub_text(cmd_str)))
        .with_detail("timeoutMs", serde_json::json!(timeout_ms))
        .with_detail("output", serde_json::json!(clean_out))
        .with_hint("Increase `worktree.setupTimeout` in runtree.yaml if cold installs need more time.")),
    }
}

/// Optional step filter for `runtree wt setup --only <step>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HydrateStepFilter {
    Copy,
    Clone,
    Symlink,
    PostCreate,
}

impl HydrateStepFilter {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "copy" => Ok(Self::Copy),
            "clone" => Ok(Self::Clone),
            "symlink" => Ok(Self::Symlink),
            "postcreate" | "post-create" | "post_create" => Ok(Self::PostCreate),
            other => Err(format!(
                "Invalid --only step \"{other}\"; expected copy, clone, symlink, or postCreate"
            )),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct HydrateOptions {
    pub force: bool,
    pub only: Option<HydrateStepFilter>,
    pub dry_run: bool,
    pub show_progress: bool,
    /// Marks explicit `runtree wt setup` / `runtree init` invocation on `main` (distinguishes
    /// `"not-configured"` from `"skipped-main"` when `postCreate` is empty).
    pub allow_main: bool,
    /// Initialize missing `.env` files from sibling `.env.example` / `.env.sample` / `.env.template`
    /// templates when the target `.env` file does not exist (never overwrites existing `.env` files).
    pub from_example: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostCreateHookRun {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_command: Option<String>,
    /// `"initial"` | `"inputs-changed"` | `"config-changed"` | `"forced"`
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_inputs: Vec<String>,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostCreateDecision {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<String>,
    pub command: String,
    pub action: &'static str,
    pub reason: &'static str,
    pub explanation: &'static str,
    pub inputs: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed_inputs: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeHydrateResult {
    /// `"hydrated"` | `"already-hydrated"` | `"skipped-main"` | `"not-configured"` | `"dry-run"`
    pub status: String,
    pub worktree_slug: String,
    pub worktree_path: String,
    /// `"config"` | `"worktreeinclude"` | `"none"`
    pub copy_source: String,
    pub hydrated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copied: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cloned: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clone_skipped_unsupported: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub initialized_from_example: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symlinked: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_existing: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post_create_ran: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post_create_skipped_by_clone: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post_create_details: Vec<PostCreateHookRun>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub post_create_plan: Vec<PostCreateDecision>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_copy: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_clone: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_init_from_example: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_symlink: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_run_post_create: Vec<String>,
    pub duration_ms: u64,
}

fn is_shell_env_assignment(tok: &str) -> bool {
    let Some((k, _)) = tok.split_once('=') else {
        return false;
    };
    !k.is_empty()
        && k.chars()
            .enumerate()
            .all(|(i, c)| c == '_' || (i > 0 && c.is_ascii_alphanumeric()) || c.is_ascii_alphabetic())
}

/// Splits a shell command line into `(segment, following_separator)` pairs on top-level `&&`, `||`, `;`, or `\n`
/// while respecting single and double quotes.
fn split_shell_segments_preserving_seps(cmd: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = cmd.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;

    while let Some(ch) = chars.next() {
        match ch {
            '\\' if !in_single => {
                cur.push(ch);
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            '\'' if !in_double => {
                in_single = !in_single;
                cur.push(ch);
            }
            '"' if !in_single => {
                in_double = !in_double;
                cur.push(ch);
            }
            '&' if !in_single && !in_double && chars.peek() == Some(&'&') => {
                let _ = chars.next();
                out.push((std::mem::take(&mut cur), "&&".to_string()));
            }
            '|' if !in_single && !in_double && chars.peek() == Some(&'|') => {
                let _ = chars.next();
                out.push((std::mem::take(&mut cur), "||".to_string()));
            }
            ';' | '\n' if !in_single && !in_double => {
                out.push((std::mem::take(&mut cur), ch.to_string()));
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() || out.is_empty() {
        out.push((cur, String::new()));
    }
    out
}

fn rewrite_pnpm_install_segment(seg: &str) -> String {
    let tokens: Vec<&str> = seg.split_whitespace().collect();
    if tokens.is_empty() {
        return seg.to_string();
    }
    if tokens.iter().any(|t| {
        let lower = t.to_ascii_lowercase();
        lower.starts_with("--config.confirmmodulespurge")
            || lower.starts_with("--config.confirm-modules-purge")
    }) {
        return seg.to_string();
    }

    let mut idx = 0;
    while idx < tokens.len() && is_shell_env_assignment(tokens[idx]) {
        idx += 1;
    }
    if idx < tokens.len() && (tokens[idx] == "corepack" || tokens[idx].ends_with("/corepack")) {
        idx += 1;
    }
    if idx >= tokens.len() {
        return seg.to_string();
    }
    let pnpm_tok = tokens[idx];
    if !(pnpm_tok == "pnpm" || pnpm_tok.ends_with("/pnpm")) {
        return seg.to_string();
    }

    const PNPM_VALUE_FLAGS: &[&str] = &[
        "--dir",
        "-C",
        "--filter",
        "-F",
        "--store-dir",
        "--virtual-store-dir",
        "--modules-dir",
        "--reporter",
        "--loglevel",
        "--network-concurrency",
        "--child-concurrency",
        "--workspace-concurrency",
    ];
    let mut scan = idx + 1;
    let mut subcmd: Option<&str> = None;
    while scan < tokens.len() {
        let t = tokens[scan];
        if t == "--" {
            break;
        }
        if PNPM_VALUE_FLAGS.contains(&t) {
            scan += 2;
            continue;
        }
        if t.starts_with('-') {
            scan += 1;
            continue;
        }
        subcmd = Some(t);
        break;
    }

    if !matches!(subcmd, Some("install" | "i")) {
        return seg.to_string();
    }

    let mut search_from = 0usize;
    for &prior in &tokens[..idx] {
        if let Some(rel_pos) = seg[search_from..].find(prior) {
            search_from += rel_pos + prior.len();
        }
    }
    if let Some(rel_pos) = seg[search_from..].find(pnpm_tok) {
        let insert_at = search_from + rel_pos + pnpm_tok.len();
        let mut rewritten = String::with_capacity(seg.len() + 36);
        rewritten.push_str(&seg[..insert_at]);
        rewritten.push_str(" --config.confirmModulesPurge=false");
        rewritten.push_str(&seg[insert_at..]);
        rewritten
    } else {
        seg.to_string()
    }
}

/// Rewrites recognized non-interactive hazards in a `postCreate` command when `inject_flags` is enabled
/// (e.g. injecting `--config.confirmModulesPurge=false` on `pnpm install` / `pnpm i` so `.npmrc` hoist
/// updates never silently abort with exit code `0` on non-TTY `/dev/null` stdin).
pub fn prepare_post_create_command(cmd: &str, inject_flags: bool) -> String {
    if !inject_flags {
        return cmd.to_string();
    }
    let segments = split_shell_segments_preserving_seps(cmd);
    let mut out = String::with_capacity(cmd.len() + 40);
    for (seg, sep) in segments {
        out.push_str(&rewrite_pnpm_install_segment(&seg));
        out.push_str(&sep);
    }
    out
}

fn sanitize_inferred_rel_dir(base_cd: Option<&str>, sub_dir: Option<&str>) -> Option<String> {
    let mut combined = PathBuf::new();
    if let Some(cd) = base_cd {
        let trimmed = cd.trim().trim_matches('"').trim_matches('\'');
        if !trimmed.is_empty() && trimmed != "." {
            combined.push(trimmed);
        }
    }
    if let Some(sd) = sub_dir {
        let trimmed = sd.trim().trim_matches('"').trim_matches('\'');
        if !trimmed.is_empty() && trimmed != "." {
            let p = Path::new(trimmed);
            if p.is_absolute() {
                return None;
            }
            combined.push(p);
        }
    }
    let raw_str = combined.to_string_lossy();
    if raw_str.contains("{{") || raw_str.contains('$') {
        return None;
    }
    let mut norm = PathBuf::new();
    for comp in combined.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !norm.pop() {
                    return None;
                }
            }
            Component::Normal(s) => norm.push(s),
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    let s = norm.to_string_lossy().replace('\\', "/");
    Some(if s.is_empty() { ".".to_string() } else { s })
}

fn push_inferred_files(out: &mut BTreeSet<String>, rel_dir: &str, files: &[&str]) {
    for f in files {
        out.insert((*f).to_string());
        if rel_dir != "." && !rel_dir.is_empty() {
            out.insert(format!("{rel_dir}/{f}"));
        }
    }
}

/// Automatically infers repo-relative lockfiles and package-manager config files watched by a
/// `postCreate` command across `pnpm`, `npm`, `yarn`, `bun`, `uv`/`poetry`/`pip`, `cargo`,
/// `bundle`, `go`, and `composer` (including monorepo `cd <dir> && ...`, `--dir`, `-C`, `--directory`,
/// `--cwd`, `--prefix`, and `--manifest-path` targets).
pub fn infer_post_create_inputs(cmd: &str) -> Vec<String> {
    let mut inferred = BTreeSet::new();
    let mut current_cd: Option<String> = None;

    for (seg, _) in split_shell_segments_preserving_seps(cmd) {
        let tokens: Vec<&str> = seg.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        if tokens[0] == "cd" && tokens.len() >= 2 {
            current_cd = sanitize_inferred_rel_dir(current_cd.as_deref(), Some(tokens[1]));
            continue;
        }

        let mut idx = 0;
        while idx < tokens.len() && is_shell_env_assignment(tokens[idx]) {
            idx += 1;
        }
        if idx < tokens.len() && (tokens[idx] == "corepack" || tokens[idx].ends_with("/corepack")) {
            idx += 1;
        }
        if idx >= tokens.len() {
            continue;
        }

        let bin = Path::new(tokens[idx])
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(tokens[idx]);
        let rest = &tokens[idx + 1..];

        let mut flag_dir: Option<String> = None;
        let mut subcmd: Option<&str> = None;
        let mut i = 0;
        while i < rest.len() {
            let t = rest[i];
            if t == "--" {
                break;
            }
            if matches!(
                t,
                "--dir" | "-C" | "--directory" | "--project" | "--cwd" | "--prefix" | "--working-dir" | "-d"
            ) {
                if let Some(&val) = rest.get(i + 1) {
                    flag_dir = Some(val.to_string());
                }
                i += 2;
                continue;
            }
            if let Some(val) = t
                .strip_prefix("--dir=")
                .or_else(|| t.strip_prefix("--directory="))
                .or_else(|| t.strip_prefix("--project="))
                .or_else(|| t.strip_prefix("--cwd="))
                .or_else(|| t.strip_prefix("--prefix="))
                .or_else(|| t.strip_prefix("--working-dir="))
            {
                flag_dir = Some(val.to_string());
                i += 1;
                continue;
            }
            if t == "--manifest-path" {
                if let Some(&val) = rest.get(i + 1) {
                    let parent = Path::new(val)
                        .parent()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_else(|| ".".to_string());
                    flag_dir = Some(parent);
                }
                i += 2;
                continue;
            }
            if let Some(val) = t.strip_prefix("--manifest-path=") {
                let parent = Path::new(val)
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|| ".".to_string());
                flag_dir = Some(parent);
                i += 1;
                continue;
            }
            if matches!(t, "--filter" | "-F" | "-w" | "--workspace" | "-r" | "-f") {
                i += 2;
                continue;
            }
            if t.starts_with('-') {
                i += 1;
                continue;
            }
            if subcmd.is_none() {
                subcmd = Some(t);
            }
            i += 1;
        }

        let Some(rel_dir) = sanitize_inferred_rel_dir(current_cd.as_deref(), flag_dir.as_deref())
        else {
            continue;
        };

        match bin {
            "pnpm" if matches!(subcmd, Some("install" | "i")) => {
                push_inferred_files(
                    &mut inferred,
                    &rel_dir,
                    &["pnpm-lock.yaml", ".npmrc", "pnpm-workspace.yaml"],
                );
            }
            "npm" if matches!(subcmd, Some("ci" | "install" | "i")) => {
                push_inferred_files(
                    &mut inferred,
                    &rel_dir,
                    &["package-lock.json", "npm-shrinkwrap.json", ".npmrc"],
                );
            }
            "yarn" if matches!(subcmd, Some("install") | None) => {
                push_inferred_files(
                    &mut inferred,
                    &rel_dir,
                    &["yarn.lock", ".yarnrc.yml", ".npmrc"],
                );
            }
            "bun" if matches!(subcmd, Some("install" | "i" | "ci")) => {
                push_inferred_files(
                    &mut inferred,
                    &rel_dir,
                    &["bun.lock", "bun.lockb", "bunfig.toml"],
                );
            }
            "uv" if matches!(subcmd, Some("sync" | "pip")) => {
                push_inferred_files(
                    &mut inferred,
                    &rel_dir,
                    &["uv.lock", "pyproject.toml", "requirements.txt"],
                );
            }
            "poetry" if matches!(subcmd, Some("install" | "sync")) => {
                push_inferred_files(&mut inferred, &rel_dir, &["poetry.lock", "pyproject.toml"]);
            }
            "pip" | "pip3" if matches!(subcmd, Some("install")) => {
                push_inferred_files(
                    &mut inferred,
                    &rel_dir,
                    &["requirements.txt", "pyproject.toml"],
                );
            }
            "cargo" if matches!(subcmd, Some("build" | "fetch" | "check" | "install")) => {
                push_inferred_files(&mut inferred, &rel_dir, &["Cargo.lock"]);
            }
            "bundle" | "bundler" if matches!(subcmd, Some("install") | None) => {
                push_inferred_files(&mut inferred, &rel_dir, &["Gemfile.lock"]);
            }
            "go" if matches!(subcmd, Some("mod")) => {
                push_inferred_files(&mut inferred, &rel_dir, &["go.sum", "go.mod"]);
            }
            "composer" if matches!(subcmd, Some("install")) => {
                push_inferred_files(&mut inferred, &rel_dir, &["composer.lock"]);
            }
            _ => {}
        }
    }

    inferred.into_iter().collect()
}

fn apply_noninteractive_hook_env(cmd: &str, hook_env: &mut BTreeMap<String, String>) {
    // Environment applies to the whole shell, so only adapt a single install
    // (optionally preceded by `cd ... &&`), never unrelated follow-up commands.
    let segments = split_shell_segments_preserving_seps(cmd);
    let mut commands = segments.iter().filter(|(seg, sep)| {
        !(sep == "&&" && seg.trim_start().starts_with("cd "))
    });
    let Some((segment, _)) = commands.next() else { return };
    if commands.next().is_some() || segment.contains(['|', '&', '`', '$', '(', ')']) {
        return;
    }
    let mut tokens = segment.split_whitespace().skip_while(|t| is_shell_env_assignment(t));
    let basename = |s: &str| s.rsplit('/').next().unwrap_or("").to_string();
    let mut tool = tokens.next().map(basename).unwrap_or_default();
    if tool == "corepack" {
        tool = tokens.next().map(basename).unwrap_or_default();
    }
    let sub = tokens.next();
    let vars: &[(&str, &str)] = match tool.as_str() {
        "pnpm" if rewrite_pnpm_install_segment(segment) != *segment => &[
            ("COREPACK_ENABLE_AUTO_PIN", "0"), ("COREPACK_ENABLE_DOWNLOAD_PROMPT", "0"),
            ("npm_config_yes", "true"),
        ],
        "yarn" if matches!(sub, None | Some("install")) => &[
            ("COREPACK_ENABLE_AUTO_PIN", "0"), ("COREPACK_ENABLE_DOWNLOAD_PROMPT", "0"),
        ],
        "npm" if matches!(sub, Some("ci" | "install" | "i")) => &[("npm_config_yes", "true")],
        "pip" | "pip3" if sub == Some("install") => &[("PIP_NO_INPUT", "1")],
        _ => return,
    };
    for &(key, val) in vars {
        if std::env::var_os(key).is_none() {
            hook_env.entry(key.to_string()).or_insert_with(|| val.to_string());
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NonInteractivePromptCheck {
    Clean,
    Warning(String),
    Aborted(String),
}

static INTERACTIVE_PROMPT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\(y/n\)|\[y/n\]|\byes/no\b|proceed\?\s*[\(\[]?y/n)").expect("valid prompt regex")
});

/// Detects non-TTY interactive prompt aborts in captured `postCreate` output even when the tool
/// exited with status `0` (such as `pnpm` aborting `node_modules` purge on `/dev/null` stdin).
pub fn inspect_post_create_output_for_prompts(output: &str) -> NonInteractivePromptCheck {
    if output.contains("ERR_PNPM_ABORTED_REMOVE_MODULES_DIR_NO_TTY") {
        return NonInteractivePromptCheck::Aborted(
            "Non-interactive pnpm aborted modules purge (ERR_PNPM_ABORTED_REMOVE_MODULES_DIR_NO_TTY)"
                .to_string(),
        );
    }
    if INTERACTIVE_PROMPT_RE.is_match(output) {
        return NonInteractivePromptCheck::Warning(
            "Command emitted an interactive (Y/n) prompt while running with non-TTY stdin (/dev/null)"
                .to_string(),
        );
    }
    NonInteractivePromptCheck::Clean
}

/// Scans configured `envFiles` (root, default environment, and enabled services) plus `worktree.copy`
/// env entries for missing `.env*` files that have a sibling `.example` / `.sample` / `.template` file.
/// Returns a map of `missing_relative_path -> template_relative_path`.
pub fn find_missing_env_template_pairs(
    config: &RuntreeConfig,
    wt_dir: &Path,
) -> BTreeMap<String, String> {
    let mut candidates: BTreeSet<String> = BTreeSet::new();
    for entry in &config.env_files {
        let p = entry.path().trim();
        if !p.is_empty() {
            candidates.insert(p.to_string());
        }
    }
    let default_env_name = config
        .environments
        .iter()
        .find(|(_, e)| e.default == Some(true))
        .map(|(k, _)| k.as_str())
        .or_else(|| config.environments.contains_key("local").then_some("local"))
        .or_else(|| config.environments.keys().next().map(String::as_str));

    if let Some(env_k) = default_env_name {
        if let Some(env_cfg) = config.environments.get(env_k) {
            for entry in &env_cfg.env_files {
                let p = entry.path().trim();
                if !p.is_empty() {
                    candidates.insert(p.to_string());
                }
            }
            for svc_id in &env_cfg.services {
                if let Some(svc) = config.services.get(svc_id) {
                    let prefix = if svc.dir == "." {
                        String::new()
                    } else {
                        format!("{}/", svc.dir.trim_end_matches('/'))
                    };
                    for entry in &svc.env_files {
                        let p = entry.path().trim();
                        if !p.is_empty() {
                            candidates.insert(format!("{prefix}{p}"));
                        }
                    }
                }
            }
        }
    }
    for rel in &config.worktree.copy {
        let trimmed = rel.trim();
        let file_name = Path::new(trimmed)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if file_name.starts_with(".env") {
            candidates.insert(trimmed.to_string());
        }
    }

    let mut pairs = BTreeMap::new();
    for rel in candidates {
        let Ok(target_path) = resolve_confined_path(wt_dir, &rel) else {
            continue;
        };
        if target_path.exists() {
            continue;
        }
        for suffix in [".example", ".sample", ".template"] {
            let tpl_rel = format!("{rel}{suffix}");
            if let Ok(tpl_path) = resolve_confined_path(wt_dir, &tpl_rel) {
                if tpl_path.is_file() {
                    pairs.insert(rel.clone(), tpl_rel);
                    break;
                }
            }
        }
    }
    pairs
}

fn is_venv_clone_path(rel: &str) -> bool {
    let trimmed = rel.trim().trim_end_matches('/');
    let last = Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(last.as_str(), ".venv" | "venv" | ".virtualenv")
}

// A clone can also succeed for files and symlinks. Only a directory reached
// without traversing links can satisfy a declared output. Its contents may
// include symlinks (e.g. package manager bins).
fn isolated_directory(root: &Path, rel: &str) -> bool {
    let mut path = root.to_path_buf();
    for component in Path::new(rel).components() {
        match component {
            Component::CurDir => continue,
            Component::Normal(name) => path.push(name),
            _ => return false,
        }
        if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) { return false; }
    }
    path != root
}

fn clone_covers_outputs(cloned_paths: &BTreeSet<String>, outputs: &[String]) -> bool {
    !outputs.is_empty() && outputs.iter().all(|out| {
        cloned_paths.iter().any(|p| Path::new(p.trim().trim_start_matches("./")) == Path::new(out))
    })
}

fn check_copy_symlink_fresh(
    rec: &WorktreeStateRecord,
    wt_dir: &Path,
    main_repo_root: &Path,
    is_main: bool,
    copy_entries: &[String],
    clone_entries: &[String],
    symlink_entries: &[String],
) -> bool {
    if rec.state != "ready" {
        return false;
    }
    if is_main {
        return true;
    }
    for rel in copy_entries {
        if let (Ok(src), Ok(dst)) = (
            resolve_confined_path(main_repo_root, rel),
            resolve_confined_path(wt_dir, rel),
        ) {
            if src.exists() && !dst.exists() {
                return false;
            }
        }
    }
    for rel in clone_entries {
        if rec.clone_skipped_unsupported.contains(rel) {
            continue;
        }
        if let (Ok(src), Ok(dst)) = (
            resolve_confined_path(main_repo_root, rel),
            resolve_confined_path(wt_dir, rel),
        ) {
            if src.exists() && !dst.exists() && is_same_filesystem(&src, wt_dir) {
                return false;
            }
        }
    }
    for rel in symlink_entries {
        if let (Ok(src), Ok(dst)) = (
            resolve_confined_path(main_repo_root, rel),
            resolve_confined_path(wt_dir, rel),
        ) {
            if src.exists() && fs::symlink_metadata(&dst).is_err() {
                return false;
            }
        }
    }
    true
}

struct PreparedPostCreateHook {
    outputs: Vec<String>,
    skip_on_clone: bool,
    key: String,
    rendered_cmd: String,
    effective_cmd: String,
    hook_env: BTreeMap<String, String>,
    composite_hash: String,
    per_file_hashes: BTreeMap<String, String>,
    should_run: bool,
    reason: String,
    changed_inputs: Vec<String>,
}

fn hook_hash(command: &str, inputs: &str, outputs: &[String], skip_on_clone: bool) -> String {
    let mut definition = format!("{command}\n--inputs--\n{inputs}");
    if !outputs.is_empty() {
        definition.push_str(&format!("\n--outputs--\n{outputs:?}:{skip_on_clone}"));
    }
    format!("fnv1a64:{}", fnv1a64_hex(&definition))
}

impl PreparedPostCreateHook {
    fn preview(&self, existing_dirs: &BTreeSet<String>) -> PostCreateDecision {
        let inputs = self.per_file_hashes.keys().cloned().collect::<Vec<_>>();
        let (reason, explanation) = match self.reason.as_str() {
            "forced" => ("forced", "Explicitly requested a fresh run."),
            "up-to-date" => ("inputs-unchanged", "The command and watched inputs match the last successful setup."),
            "inputs-changed" => ("inputs-changed", "Watched inputs changed since the last successful setup."),
            "config-changed" => ("config-changed", "The hook definition or effective command changed."),
            "seeded-by-clone" => ("seeded-by-clone", "Matching inputs allow a skip if the planned CoW clone succeeds."),
            _ if clone_covers_outputs(existing_dirs, &self.outputs) => (
                "untracked-existing-directory",
                "A configured clone directory already exists, but no successful setup stamp verifies this hook.",
            ),
            _ => ("initial", "No successful setup stamp for this hook."),
        };
        PostCreateDecision {
            outputs: self.outputs.clone(),
            command: runtree_protocol::scrub_text(&self.effective_cmd),
            action: if self.should_run { "run" } else { "skip" },
            reason,
            explanation,
            inputs,
            changed_inputs: self.changed_inputs.clone(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_post_create_plan(
    config: &RuntreeConfig,
    wt: &WorktreeInfo,
    wt_dir: &Path,
    main_repo_root: &Path,
    slot: u32,
    repo_root: &str,
    existing_rec: Option<&WorktreeStateRecord>,
    main_state: Option<&WorktreeStateRecord>,
    seeded_clones: &BTreeSet<String>,
    force: bool,
) -> RuntreeResult<Vec<PreparedPostCreateHook>> {
    let mut plan = Vec::with_capacity(config.worktree.post_create.len());
    for (idx, hook) in config.worktree.post_create.iter().enumerate() {
        let raw_cmd = hook.command();
        let (rendered_cmd, mut hook_env) =
            render_worktree_hook_with_main(raw_cmd, &config.project, wt, slot, Some(repo_root));
        if hook.inject_flags() {
            apply_noninteractive_hook_env(&rendered_cmd, &mut hook_env);
        }
        let effective_cmd = prepare_post_create_command(&rendered_cmd, hook.inject_flags());

        let tracked_inputs: Vec<String> = match hook.inputs() {
            Some(explicit) => {
                let mut clean = Vec::with_capacity(explicit.len());
                for inp in explicit {
                    let _ = resolve_confined_path(wt_dir, inp.trim())?;
                    clean.push(inp.trim().trim_start_matches("./").to_string());
                }
                clean
            }
            None => infer_post_create_inputs(&rendered_cmd),
        };
        let (inputs_agg, per_file_hashes) = hash_worktree_input_files(wt_dir, &tracked_inputs);
        let outputs: Vec<_> = hook.outputs().iter()
            .map(|s| s.trim().trim_start_matches("./").trim_end_matches('/').to_owned())
            .collect();
        for out in &outputs {
            resolve_confined_path(wt_dir, out)?;
        }
        // The composite hash tracks the exact command. Never persist its credentials in map keys.
        let key = format!("{idx}:{}", scrub_text(raw_cmd));
        let composite_hash = hook_hash(&effective_cmd, &inputs_agg, &outputs, hook.skip_on_clone());

        let (mut should_run, mut reason, changed_inputs) = if force {
            (true, "forced".to_string(), Vec::new())
        } else if let Some(rec) = existing_rec.filter(|r| r.state == "ready") {
            match rec.post_create_hashes.get(&key) {
                Some(prev) if prev == &composite_hash => (false, "up-to-date".to_string(), Vec::new()),
                Some(_) => {
                    let mut changed = Vec::new();
                    if let Some(prev_files) = rec.post_create_input_hashes.get(&key) {
                        for (rel, cur_dig) in &per_file_hashes {
                            if prev_files.get(rel) != Some(cur_dig) {
                                changed.push(rel.clone());
                            }
                        }
                        for prev_rel in prev_files.keys() {
                            if !per_file_hashes.contains_key(prev_rel) && !changed.contains(prev_rel) {
                                changed.push(prev_rel.clone());
                            }
                        }
                    }
                    let why = if !changed.is_empty() {
                        "inputs-changed"
                    } else {
                        "config-changed"
                    };
                    (true, why.to_string(), changed)
                }
                None => {
                    let why = if rec.post_create_hashes.is_empty() {
                        "initial"
                    } else {
                        "config-changed"
                    };
                    (true, why.to_string(), Vec::new())
                }
            }
        } else {
            (true, "initial".to_string(), Vec::new())
        };

        // Skip initial install hook if a matching `worktree.clone:` dir was CoW-cloned from `main`
        // AND every watched input file hash in this worktree matches `main` (and `main` is not known stale/failed).
        if should_run
            && !force
            && !wt.is_main
            && reason == "initial"
            && hook.skip_on_clone()
            && clone_covers_outputs(seeded_clones, &outputs)
        {
            let has_present_input = per_file_hashes
                .values()
                .any(|v| v.starts_with("present:"));
            let main_known_bad = main_state
                .map(|ms| {
                    if ms.state == "failed" {
                        return true;
                    }
                    if ms.state == "ready" {
                        if let Some(prev_main_inputs) = ms.post_create_input_hashes.get(&key) {
                            let (_, cur_main_inputs) =
                                hash_worktree_input_files(main_repo_root, &tracked_inputs);
                            return *prev_main_inputs != cur_main_inputs;
                        }
                    }
                    false
                })
                .unwrap_or(false);
            if has_present_input && !main_known_bad {
                let (_, main_file_hashes) =
                    hash_worktree_input_files(main_repo_root, &tracked_inputs);
                if main_file_hashes == per_file_hashes {
                    should_run = false;
                    reason = "seeded-by-clone".to_string();
                }
            }
        }

        plan.push(PreparedPostCreateHook {
            outputs,
            skip_on_clone: hook.skip_on_clone(),
            key,
            rendered_cmd,
            effective_cmd,
            hook_env,
            composite_hash,
            per_file_hashes,
            should_run,
            reason,
            changed_inputs,
        });
    }
    Ok(plan)
}

/// Records lightweight worktree metadata under `~/.runtree/worktrees/<hash>.json` so external
/// worktree deletion cleanup (`runtree wt gc`) can still find the worktree's `slug`, `dbSlug`, and `slot`
/// even when no `worktree:` hooks are configured.
pub fn register_worktree_metadata(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: Option<&Path>,
    wt: &WorktreeInfo,
) {
    if wt.is_main {
        return;
    }
    let existing = load_worktree_state(&wt.path);
    if existing.as_ref().map(|r| r.state.as_str()) == Some("ready") {
        return;
    }
    let slot = get_or_assign_worktree_slot(&ctx.repo_root, &wt.slug, wt.is_main);
    let rec = WorktreeStateRecord {
        worktree_path: wt.path.clone(),
        repo_root: ctx.repo_root.clone(),
        worktree_slug: wt.slug.clone(),
        db_slug: db_slug(&wt.slug),
        slot,
        config_path: config_path.map(|p| p.to_string_lossy().to_string()),
        origin: Some(wt.origin),
        worktree_config_hash: compute_worktree_config_hash(&config.worktree, None),
        state: "registered".into(),
        completed_at: Some(WorktreeStateRecord::now_rfc3339()),
        duration_ms: 0,
        copied: vec![],
        cloned: vec![],
        clone_skipped_unsupported: vec![],
        symlinked: vec![],
        skipped_existing: vec![],
        missing_sources: vec![],
        post_create_ran: vec![],
        post_create_hashes: BTreeMap::new(),
        post_create_input_hashes: BTreeMap::new(),
        error: None,
    };
    let _ = save_worktree_state(&rec);
}

/// Idempotently hydrates a worktree by applying `worktree.copy` (or read-only `.worktreeinclude`
/// fallback), `worktree.symlink` (linked worktrees only), and selective input-hashed `worktree.postCreate`
/// hooks (on both `main` and linked worktrees), serialized under an OS `flock` and stamped out-of-tree
/// under `~/.runtree/worktrees/<hash>.json`.
pub fn hydrate_worktree(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: Option<&Path>,
    wt: &WorktreeInfo,
    opts: &HydrateOptions,
) -> RuntreeResult<WorktreeHydrateResult> {
    let started = Instant::now();
    let main_repo_root = Path::new(&ctx.repo_root);
    let wt_dir = Path::new(&wt.path);

    let (copy_entries, copy_source, raw_worktreeinclude): (Vec<String>, &str, Option<String>) =
        if !config.worktree.copy.is_empty() {
            (config.worktree.copy.clone(), "config", None)
        } else {
            let (inc_entries, raw_inc) = resolve_worktreeinclude_entries(main_repo_root);
            if !inc_entries.is_empty() {
                (inc_entries, "worktreeinclude", raw_inc)
            } else {
                (Vec::new(), "none", raw_inc)
            }
        };

    // Never copy/clone/symlink `main` onto itself; on `main` we run optional `--from-example` + selective `postCreate`.
    let effective_copy_entries: Vec<String> = if wt.is_main {
        Vec::new()
    } else {
        copy_entries
    };
    let effective_clone_entries: Vec<String> = if wt.is_main {
        Vec::new()
    } else {
        config.worktree.clone.clone()
    };
    let effective_symlink_entries: Vec<String> = if wt.is_main {
        Vec::new()
    } else {
        config.worktree.symlink.clone()
    };
    let missing_example_pairs = if opts.from_example {
        find_missing_env_template_pairs(config, wt_dir)
    } else {
        BTreeMap::new()
    };

    if effective_copy_entries.is_empty()
        && effective_clone_entries.is_empty()
        && effective_symlink_entries.is_empty()
        && missing_example_pairs.is_empty()
        && config.worktree.post_create.is_empty()
    {
        if !opts.dry_run {
            register_worktree_metadata(ctx, config, config_path, wt);
        }
        let empty_status = if wt.is_main && !opts.allow_main {
            "skipped-main"
        } else {
            "not-configured"
        };
        return Ok(WorktreeHydrateResult {
            status: empty_status.into(),
            worktree_slug: wt.slug.clone(),
            worktree_path: wt.path.clone(),
            copy_source: copy_source.into(),
            hydrated: true,
            copied: vec![],
            cloned: vec![],
            clone_skipped_unsupported: vec![],
            initialized_from_example: vec![],
            symlinked: vec![],
            skipped_existing: vec![],
            missing_sources: vec![],
            post_create_ran: vec![],
            post_create_skipped_by_clone: vec![],
            post_create_details: vec![],
            post_create_plan: vec![],
            warnings: vec![],
            would_copy: vec![],
            would_clone: vec![],
            would_init_from_example: vec![],
            would_symlink: vec![],
            would_run_post_create: vec![],
            duration_ms: started.elapsed().as_millis() as u64,
        });
    }

    let config_hash =
        compute_worktree_config_hash(&config.worktree, raw_worktreeinclude.as_deref());
    let slot = get_or_assign_worktree_slot(&ctx.repo_root, &wt.slug, wt.is_main);

    let run_copy = opts.only.is_none() || opts.only == Some(HydrateStepFilter::Copy);
    let run_clone = opts.only.is_none() || opts.only == Some(HydrateStepFilter::Clone);
    let run_symlink = opts.only.is_none() || opts.only == Some(HydrateStepFilter::Symlink);
    let run_post = opts.only.is_none() || opts.only == Some(HydrateStepFilter::PostCreate);

    let pre_lock_rec = load_worktree_state(&wt.path);
    let main_state_rec = if wt.is_main {
        None
    } else {
        load_worktree_state(&ctx.repo_root)
    };
    let pre_copy_fresh = pre_lock_rec
        .as_ref()
        .map(|r| {
            check_copy_symlink_fresh(
                r,
                wt_dir,
                main_repo_root,
                wt.is_main,
                &effective_copy_entries,
                &effective_clone_entries,
                &effective_symlink_entries,
            )
        })
        .unwrap_or(false);

    // Simulate which `worktree.clone` entries would CoW-clone for dry-run preview & fast-path check
    let mut simulated_clones: BTreeSet<String> = BTreeSet::new();
    if run_clone && (!pre_copy_fresh || opts.force || opts.only == Some(HydrateStepFilter::Clone)) {
        for rel in &effective_clone_entries {
            if let (Ok(src), Ok(dst)) = (
                resolve_confined_path(main_repo_root, rel),
                resolve_confined_path(wt_dir, rel),
            ) {
                if isolated_directory(main_repo_root, rel)
                    && (dst.symlink_metadata().is_err() || opts.force)
                    && is_same_filesystem(&src, wt_dir)
                {
                    simulated_clones.insert(rel.clone());
                }
            }
        }
    }

    let pre_plan = build_post_create_plan(
        config,
        wt,
        wt_dir,
        main_repo_root,
        slot,
        &ctx.repo_root,
        pre_lock_rec.as_ref(),
        main_state_rec.as_ref(),
        &simulated_clones,
        opts.force || opts.only == Some(HydrateStepFilter::PostCreate),
    )?;
    let pre_post_fresh = pre_plan.iter().all(|h| !h.should_run);
    let pre_all_fresh = pre_copy_fresh && pre_post_fresh && missing_example_pairs.is_empty();

    if opts.dry_run {
        let mut would_copy = Vec::new();
        let mut would_clone = Vec::new();
        let mut would_init_from_example = Vec::new();
        let mut would_symlink = Vec::new();
        let mut skipped_existing = Vec::new();
        let mut missing_sources = Vec::new();
        let mut would_run_post_create = Vec::new();
        let mut post_create_skipped_by_clone = Vec::new();
        let mut dry_warnings = Vec::new();

        for rel in &effective_clone_entries {
            if is_venv_clone_path(rel) {
                dry_warnings.push(format!(
                    "worktree.clone entry \"{rel}\" looks like a Python virtualenv — cloned .venv shebangs still point to the main worktree path; prefer `uv sync --frozen` in `worktree.postCreate` instead."
                ));
            }
        }

        if !(pre_all_fresh && !opts.force && opts.only.is_none()) {
            if run_copy && (!pre_copy_fresh || opts.force || opts.only == Some(HydrateStepFilter::Copy) || !missing_example_pairs.is_empty()) {
                for (target_rel, tpl_rel) in &missing_example_pairs {
                    would_init_from_example.push(format!("{tpl_rel} -> {target_rel}"));
                }
                for rel in &effective_copy_entries {
                    let src = resolve_confined_path(main_repo_root, rel)?;
                    let dst = resolve_confined_path(wt_dir, rel)?;
                    if !src.exists() {
                        missing_sources.push(rel.clone());
                    } else if dst.exists() && !opts.force {
                        skipped_existing.push(rel.clone());
                    } else {
                        would_copy.push(rel.clone());
                    }
                }
            }
            if run_clone && (!pre_copy_fresh || opts.force || opts.only == Some(HydrateStepFilter::Clone)) {
                for rel in &effective_clone_entries {
                    let src = resolve_confined_path(main_repo_root, rel)?;
                    let dst = resolve_confined_path(wt_dir, rel)?;
                    if !src.exists() {
                        missing_sources.push(rel.clone());
                    } else if dst.exists() && !opts.force {
                        skipped_existing.push(rel.clone());
                    } else if is_same_filesystem(&src, wt_dir) {
                        would_clone.push(rel.clone());
                    }
                }
            }
            if run_symlink && (!pre_copy_fresh || opts.force || opts.only == Some(HydrateStepFilter::Symlink)) {
                for rel in &effective_symlink_entries {
                    let src = resolve_confined_path(main_repo_root, rel)?;
                    let dst = resolve_confined_path(wt_dir, rel)?;
                    if !src.exists() {
                        missing_sources.push(rel.clone());
                    } else if fs::symlink_metadata(&dst).is_ok() && !opts.force {
                        skipped_existing.push(rel.clone());
                    } else {
                        would_symlink.push(rel.clone());
                    }
                }
            }
        }

        let mut post_create_plan = Vec::new();
        if run_post {
            let existing_dirs = effective_clone_entries.iter()
                .filter(|rel| isolated_directory(wt_dir, rel))
                .cloned()
                .collect();
            for h in &pre_plan {
                if h.should_run {
                    would_run_post_create.push(runtree_protocol::scrub_text(&h.effective_cmd));
                } else if h.reason == "seeded-by-clone" {
                    post_create_skipped_by_clone.push(runtree_protocol::scrub_text(&h.rendered_cmd));
                }
                post_create_plan.push(h.preview(&existing_dirs));
            }
        }
        return Ok(WorktreeHydrateResult {
            status: "dry-run".into(),
            worktree_slug: wt.slug.clone(),
            worktree_path: wt.path.clone(),
            copy_source: copy_source.into(),
            hydrated: pre_all_fresh,
            copied: vec![],
            cloned: vec![],
            clone_skipped_unsupported: vec![],
            initialized_from_example: vec![],
            symlinked: vec![],
            skipped_existing,
            missing_sources,
            post_create_ran: vec![],
            post_create_skipped_by_clone,
            post_create_details: vec![],
            post_create_plan,
            warnings: dry_warnings,
            would_copy,
            would_clone,
            would_init_from_example,
            would_symlink,
            would_run_post_create,
            duration_ms: started.elapsed().as_millis() as u64,
        });
    }

    // Fast path before lock if stamp and all watched lockfile/config inputs are fresh (<1ms)
    if !opts.force && opts.only.is_none() && pre_all_fresh {
        return Ok(WorktreeHydrateResult {
            status: "already-hydrated".into(),
            worktree_slug: wt.slug.clone(),
            worktree_path: wt.path.clone(),
            copy_source: copy_source.into(),
            hydrated: true,
            copied: vec![],
            cloned: vec![],
            clone_skipped_unsupported: vec![],
            initialized_from_example: vec![],
            symlinked: vec![],
            skipped_existing: vec![],
            missing_sources: vec![],
            post_create_ran: vec![],
            post_create_skipped_by_clone: vec![],
            post_create_details: vec![],
            post_create_plan: vec![],
            warnings: vec![],
            would_copy: vec![],
            would_clone: vec![],
            would_init_from_example: vec![],
            would_symlink: vec![],
            would_run_post_create: vec![],
            duration_ms: started.elapsed().as_millis() as u64,
        });
    }

    let _lock = acquire_worktree_lock(&wt.path)?;

    // Re-check after acquiring lock in case a concurrent caller just finished hydration
    let missing_example_pairs = if opts.from_example {
        find_missing_env_template_pairs(config, wt_dir)
    } else {
        BTreeMap::new()
    };
    let locked_rec = load_worktree_state(&wt.path);
    let copy_fresh = locked_rec
        .as_ref()
        .map(|r| {
            check_copy_symlink_fresh(
                r,
                wt_dir,
                main_repo_root,
                wt.is_main,
                &effective_copy_entries,
                &effective_clone_entries,
                &effective_symlink_entries,
            )
        })
        .unwrap_or(false);
    let empty_clones = BTreeSet::new();
    let pre_locked_post_plan = build_post_create_plan(
        config,
        wt,
        wt_dir,
        main_repo_root,
        slot,
        &ctx.repo_root,
        locked_rec.as_ref(),
        main_state_rec.as_ref(),
        &empty_clones,
        opts.force || opts.only == Some(HydrateStepFilter::PostCreate),
    )?;
    let post_fresh = pre_locked_post_plan.iter().all(|h| !h.should_run);

    if !opts.force && opts.only.is_none() && copy_fresh && post_fresh && missing_example_pairs.is_empty() {
        return Ok(WorktreeHydrateResult {
            status: "already-hydrated".into(),
            worktree_slug: wt.slug.clone(),
            worktree_path: wt.path.clone(),
            copy_source: copy_source.into(),
            hydrated: true,
            copied: vec![],
            cloned: vec![],
            clone_skipped_unsupported: vec![],
            initialized_from_example: vec![],
            symlinked: vec![],
            skipped_existing: vec![],
            missing_sources: vec![],
            post_create_ran: vec![],
            post_create_skipped_by_clone: vec![],
            post_create_details: vec![],
            post_create_plan: vec![],
            warnings: vec![],
            would_copy: vec![],
            would_clone: vec![],
            would_init_from_example: vec![],
            would_symlink: vec![],
            would_run_post_create: vec![],
            duration_ms: started.elapsed().as_millis() as u64,
        });
    }

    let mut copied = Vec::new();
    let mut cloned = Vec::new();
    let mut clone_skipped_unsupported = Vec::new();
    let mut seeded_clones: BTreeSet<String> = BTreeSet::new();
    let mut initialized_from_example = Vec::new();
    let mut symlinked = Vec::new();
    let mut skipped_existing = Vec::new();
    let mut missing_sources = Vec::new();
    let mut post_create_ran = Vec::new();
    let mut post_create_skipped_by_clone = Vec::new();
    let mut post_create_details = Vec::new();
    let mut warnings = Vec::new();

    if run_copy && (!copy_fresh || opts.force || opts.only == Some(HydrateStepFilter::Copy) || !missing_example_pairs.is_empty()) {
        for (target_rel, tpl_rel) in &missing_example_pairs {
            let src = resolve_confined_path(wt_dir, tpl_rel)?;
            let dst = resolve_confined_path(wt_dir, target_rel)?;
            if dst.exists() {
                skipped_existing.push(target_rel.clone());
                continue;
            }
            if opts.show_progress {
                eprintln!("  initializing {target_rel} from {tpl_rel}...");
            }
            copy_recursive(wt_dir, &src, &dst).map_err(|e| {
                RuntreeError::new(
                    "HOOK_COPY_ERROR",
                    format!("Failed initializing {target_rel} from {tpl_rel}: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
            if dst.is_file() {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o600));
            }
            initialized_from_example.push(format!("{tpl_rel} -> {target_rel}"));
        }
        for rel in &effective_copy_entries {
            let src = resolve_confined_path(main_repo_root, rel)?;
            let dst = resolve_confined_path(wt_dir, rel)?;
            match fs::symlink_metadata(&src) {
                Ok(_) => {
                    if fs::symlink_metadata(&dst).is_ok() && !opts.force {
                        skipped_existing.push(rel.clone());
                        continue;
                    }
                    if opts.show_progress {
                        eprintln!("  copying {rel} from main worktree...");
                    }
                    copy_recursive(main_repo_root, &src, &dst).map_err(|e| {
                        RuntreeError::new(
                            "HOOK_COPY_ERROR",
                            format!("Failed copying {rel} into worktree: {e}"),
                            ExitCode::GeneralError,
                        )
                    })?;
                    copied.push(rel.clone());
                }
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    return Err(RuntreeError::new(
                        "SANDBOX_PERMISSION_DENIED",
                        format!(
                            "Cannot read {rel} from main worktree {} ({e})",
                            main_repo_root.display()
                        ),
                        ExitCode::GeneralError,
                    )
                    .with_detail("sandboxRestricted", serde_json::json!(true))
                    .with_detail("mainRepoRoot", serde_json::json!(ctx.repo_root))
                    .with_hint(
                        "Running inside a sandbox? Re-run unsandboxed so runtree can copy gitignored files from the main worktree.",
                    ));
                }
                Err(_) => {
                    missing_sources.push(rel.clone());
                }
            }
        }
    }

    if run_clone && (!copy_fresh || opts.force || opts.only == Some(HydrateStepFilter::Clone)) {
        for rel in &effective_clone_entries {
            if is_venv_clone_path(rel) {
                warnings.push(format!(
                    "worktree.clone entry \"{rel}\" looks like a Python virtualenv — cloned .venv shebangs still point to the main worktree path; prefer `uv sync --frozen` in `worktree.postCreate` instead."
                ));
            }
            let src = resolve_confined_path(main_repo_root, rel)?;
            let dst = resolve_confined_path(wt_dir, rel)?;
            match fs::symlink_metadata(&src) {
                Ok(_) => {
                    if let Ok(dst_meta) = fs::symlink_metadata(&dst) {
                        if !opts.force {
                            skipped_existing.push(rel.clone());
                            continue;
                        }
                        if dst_meta.is_dir() && !dst_meta.file_type().is_symlink() {
                            let _ = fs::remove_dir_all(&dst);
                        } else {
                            let _ = fs::remove_file(&dst);
                        }
                    }
                    if opts.show_progress {
                        eprintln!("  CoW-cloning {rel} from main worktree...");
                    }
                    match cow_clone_tree_strict(&src, &dst) {
                        Ok(CowOutcome::Cloned) => {
                            cloned.push(rel.clone());
                            if isolated_directory(main_repo_root, rel) && isolated_directory(wt_dir, rel) {
                                seeded_clones.insert(rel.clone());
                            }
                        }
                        Ok(CowOutcome::Unsupported) => {
                            clone_skipped_unsupported.push(rel.clone());
                            warnings.push(format!(
                                "Skipped worktree.clone \"{rel}\" (filesystem does not support Copy-on-Write or spans volumes); falling back to postCreate."
                            ));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                            return Err(RuntreeError::new(
                                "SANDBOX_PERMISSION_DENIED",
                                format!(
                                    "Cannot CoW-clone {rel} from main worktree {} ({e})",
                                    main_repo_root.display()
                                ),
                                ExitCode::GeneralError,
                            )
                            .with_detail("sandboxRestricted", serde_json::json!(true))
                            .with_detail("mainRepoRoot", serde_json::json!(ctx.repo_root))
                            .with_hint(
                                "Running inside a sandbox? Re-run unsandboxed so runtree can CoW-clone from the main worktree.",
                            ));
                        }
                        Err(e) => {
                            return Err(RuntreeError::new(
                                "HOOK_CLONE_ERROR",
                                format!("Failed CoW-cloning {rel} into worktree: {e}"),
                                ExitCode::GeneralError,
                            ));
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    return Err(RuntreeError::new(
                        "SANDBOX_PERMISSION_DENIED",
                        format!(
                            "Cannot read {rel} from main worktree {} ({e})",
                            main_repo_root.display()
                        ),
                        ExitCode::GeneralError,
                    )
                    .with_detail("sandboxRestricted", serde_json::json!(true))
                    .with_detail("mainRepoRoot", serde_json::json!(ctx.repo_root))
                    .with_hint(
                        "Running inside a sandbox? Re-run unsandboxed so runtree can CoW-clone from the main worktree.",
                    ));
                }
                Err(_) => {
                    missing_sources.push(rel.clone());
                }
            }
        }
    }

    if run_symlink && (!copy_fresh || opts.force || opts.only == Some(HydrateStepFilter::Symlink)) {
        for rel in &effective_symlink_entries {
            let src = resolve_confined_path(main_repo_root, rel)?;
            let dst = resolve_confined_path(wt_dir, rel)?;
            match fs::metadata(&src) {
                Ok(_) => {
                    if let Ok(meta) = fs::symlink_metadata(&dst) {
                        if !opts.force {
                            skipped_existing.push(rel.clone());
                            continue;
                        }
                        if meta.is_dir() && !meta.file_type().is_symlink() {
                            let _ = fs::remove_dir_all(&dst);
                        } else {
                            let _ = fs::remove_file(&dst);
                        }
                    }
                    if let Some(parent) = dst.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if opts.show_progress {
                        eprintln!("  symlinking {rel} from main worktree...");
                    }
                    std::os::unix::fs::symlink(&src, &dst).map_err(|e| {
                        RuntreeError::new(
                            "HOOK_SYMLINK_ERROR",
                            format!("Failed symlinking {rel} into worktree: {e}"),
                            ExitCode::GeneralError,
                        )
                    })?;
                    symlinked.push(rel.clone());
                }
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    return Err(RuntreeError::new(
                        "SANDBOX_PERMISSION_DENIED",
                        format!(
                            "Cannot access {rel} in main worktree {} ({e})",
                            main_repo_root.display()
                        ),
                        ExitCode::GeneralError,
                    )
                    .with_detail("sandboxRestricted", serde_json::json!(true))
                    .with_hint("Re-run unsandboxed so runtree can symlink from the main worktree."));
                }
                Err(_) => {
                    missing_sources.push(rel.clone());
                }
            }
        }
    }

    let post_plan = build_post_create_plan(
        config,
        wt,
        wt_dir,
        main_repo_root,
        slot,
        &ctx.repo_root,
        locked_rec.as_ref(),
        main_state_rec.as_ref(),
        &seeded_clones,
        opts.force || opts.only == Some(HydrateStepFilter::PostCreate),
    )?;

    let mut next_post_hashes: BTreeMap<String, String> = locked_rec
        .as_ref()
        .map(|r| r.post_create_hashes.clone())
        .unwrap_or_default();
    let mut next_input_hashes: BTreeMap<String, BTreeMap<String, String>> = locked_rec
        .as_ref()
        .map(|r| r.post_create_input_hashes.clone())
        .unwrap_or_default();

    if run_post && !post_plan.is_empty() {
        let timeout_ms =
            parse_duration_ms(&config.worktree.setup_timeout).unwrap_or(5 * 60 * 1_000);
        let active_keys: BTreeSet<&str> = post_plan.iter().map(|h| h.key.as_str()).collect();
        next_post_hashes.retain(|k, _| active_keys.contains(k.as_str()));
        next_input_hashes.retain(|k, _| active_keys.contains(k.as_str()));

        for h in &post_plan {
            let display = scrub_text(&h.rendered_cmd);
            let effective = scrub_text(&h.effective_cmd);
            if !h.should_run {
                next_post_hashes.insert(h.key.clone(), h.composite_hash.clone());
                next_input_hashes.insert(h.key.clone(), h.per_file_hashes.clone());
                if h.reason == "seeded-by-clone" {
                    post_create_skipped_by_clone.push(display);
                }
                continue;
            }
            if opts.show_progress {
                if !h.changed_inputs.is_empty() {
                    eprintln!(
                        "  running postCreate ({}: {}): `{}`...",
                        h.reason,
                        h.changed_inputs.join(", "),
                        effective
                    );
                } else {
                    eprintln!("  running postCreate: `{effective}`...");
                }
            }
            let hook_t0 = Instant::now();
            let (code, output) = match run_shell_hook_with_timeout(
                "POST_CREATE",
                &h.effective_cmd,
                wt_dir,
                &h.hook_env,
                timeout_ms,
                opts.show_progress,
            ) {
                Ok(res) => res,
                Err(err) => {
                    let failed_rec = WorktreeStateRecord {
                        worktree_path: wt.path.clone(),
                        repo_root: ctx.repo_root.clone(),
                        worktree_slug: wt.slug.clone(),
                        db_slug: db_slug(&wt.slug),
                        slot,
                        config_path: config_path.map(|p| p.to_string_lossy().to_string()),
                        origin: Some(wt.origin),
                        worktree_config_hash: config_hash.clone(),
                        state: "failed".into(),
                        completed_at: Some(WorktreeStateRecord::now_rfc3339()),
                        duration_ms: started.elapsed().as_millis() as u64,
                        copied: copied.clone(),
                        cloned: cloned.clone(),
                        clone_skipped_unsupported: clone_skipped_unsupported.clone(),
                        symlinked: symlinked.clone(),
                        skipped_existing: skipped_existing.clone(),
                        missing_sources: missing_sources.clone(),
                        post_create_ran: post_create_ran.clone(),
                        post_create_hashes: next_post_hashes,
                        post_create_input_hashes: next_input_hashes,
                        error: Some(err.message.clone()),
                    };
                    let _ = save_worktree_state(&failed_rec);
                    return Err(err);
                }
            };
            let hook_duration_ms = hook_t0.elapsed().as_millis() as u64;

            if code != 0 {
                let err_msg = format!(
                    "postCreate hook \"{}\" exited with code {code}",
                    effective
                );
                let failed_rec = WorktreeStateRecord {
                    worktree_path: wt.path.clone(),
                    repo_root: ctx.repo_root.clone(),
                    worktree_slug: wt.slug.clone(),
                    db_slug: db_slug(&wt.slug),
                    slot,
                    config_path: config_path.map(|p| p.to_string_lossy().to_string()),
                    origin: Some(wt.origin),
                    worktree_config_hash: config_hash.clone(),
                    state: "failed".into(),
                    completed_at: Some(WorktreeStateRecord::now_rfc3339()),
                    duration_ms: started.elapsed().as_millis() as u64,
                    copied: copied.clone(),
                    cloned: cloned.clone(),
                    clone_skipped_unsupported: clone_skipped_unsupported.clone(),
                    symlinked: symlinked.clone(),
                    skipped_existing: skipped_existing.clone(),
                    missing_sources: missing_sources.clone(),
                    post_create_ran: post_create_ran.clone(),
                    post_create_hashes: next_post_hashes,
                    post_create_input_hashes: next_input_hashes,
                    error: Some(err_msg.clone()),
                };
                let _ = save_worktree_state(&failed_rec);
                let mut err = RuntreeError::new("POST_CREATE_FAILED", err_msg, ExitCode::ServiceExited)
                    .with_detail("command", serde_json::json!(display))
                    .with_detail("effectiveCommand", serde_json::json!(effective))
                    .with_detail("exitCode", serde_json::json!(code))
                    .with_detail("durationMs", serde_json::json!(hook_duration_ms));
                if !output.is_empty() {
                    err = err.with_detail("output", serde_json::json!(output));
                }
                return Err(err.with_hint(
                    "Fix the failing setup command and re-run `runtree wt setup` (or `runtree start`).",
                ));
            }

            let prompt_warning = match inspect_post_create_output_for_prompts(&output) {
                NonInteractivePromptCheck::Clean => None,
                NonInteractivePromptCheck::Warning(w) => {
                    let msg = format!("postCreate `{}`: {w}", runtree_protocol::scrub_text(&h.rendered_cmd));
                    warnings.push(msg);
                    Some(w)
                }
                NonInteractivePromptCheck::Aborted(reason) => {
                    let err_msg = format!(
                        "postCreate hook \"{}\" aborted an interactive prompt on non-TTY stdin ({reason})",
                        effective
                    );
                    let failed_rec = WorktreeStateRecord {
                        worktree_path: wt.path.clone(),
                        repo_root: ctx.repo_root.clone(),
                        worktree_slug: wt.slug.clone(),
                        db_slug: db_slug(&wt.slug),
                        slot,
                        config_path: config_path.map(|p| p.to_string_lossy().to_string()),
                        origin: Some(wt.origin),
                        worktree_config_hash: config_hash.clone(),
                        state: "failed".into(),
                        completed_at: Some(WorktreeStateRecord::now_rfc3339()),
                        duration_ms: started.elapsed().as_millis() as u64,
                        copied: copied.clone(),
                        cloned: cloned.clone(),
                        clone_skipped_unsupported: clone_skipped_unsupported.clone(),
                        symlinked: symlinked.clone(),
                        skipped_existing: skipped_existing.clone(),
                        missing_sources: missing_sources.clone(),
                        post_create_ran: post_create_ran.clone(),
                        post_create_hashes: next_post_hashes,
                        post_create_input_hashes: next_input_hashes,
                        error: Some(err_msg.clone()),
                    };
                    let _ = save_worktree_state(&failed_rec);
                    let mut err = RuntreeError::new(
                        "POST_CREATE_INTERACTIVE_ABORT",
                        err_msg,
                        ExitCode::ServiceExited,
                    )
                    .with_detail("command", serde_json::json!(display))
                    .with_detail("effectiveCommand", serde_json::json!(effective))
                    .with_detail("durationMs", serde_json::json!(hook_duration_ms));
                    if !output.is_empty() {
                        err = err.with_detail("output", serde_json::json!(output));
                    }
                    return Err(err.with_hint(
                        "Pass a non-interactive flag (e.g. `--yes`, `--config.confirmModulesPurge=false`, or `CI=true` for that command) in `worktree.postCreate`.",
                    ));
                }
            };

            let tracked_after: Vec<String> = h.per_file_hashes.keys().cloned().collect();
            let (after_agg, after_files) = hash_worktree_input_files(wt_dir, &tracked_after);
            let final_hash = hook_hash(&h.effective_cmd, &after_agg, &h.outputs, h.skip_on_clone);
            next_post_hashes.insert(h.key.clone(), final_hash);
            next_input_hashes.insert(h.key.clone(), after_files);

            post_create_ran.push(display.clone());
            post_create_details.push(PostCreateHookRun {
                command: display,
                effective_command: (h.effective_cmd != h.rendered_cmd)
                    .then_some(effective),
                reason: h.reason.clone(),
                changed_inputs: h.changed_inputs.clone(),
                duration_ms: hook_duration_ms,
                warning: prompt_warning,
            });
        }
    }

    let duration_ms = started.elapsed().as_millis() as u64;
    if opts.only.is_none() || opts.only == Some(HydrateStepFilter::PostCreate) {
        let state_val = if opts.only.is_none()
            || locked_rec.as_ref().map(|r| r.state.as_str()) == Some("ready")
            || wt.is_main
        {
            "ready"
        } else {
            "registered"
        };
        let ready_rec = WorktreeStateRecord {
            worktree_path: wt.path.clone(),
            repo_root: ctx.repo_root.clone(),
            worktree_slug: wt.slug.clone(),
            db_slug: db_slug(&wt.slug),
            slot,
            config_path: config_path.map(|p| p.to_string_lossy().to_string()),
            origin: Some(wt.origin),
            worktree_config_hash: config_hash,
            state: state_val.into(),
            completed_at: Some(WorktreeStateRecord::now_rfc3339()),
            duration_ms,
            copied: copied.clone(),
            cloned: cloned.clone(),
            clone_skipped_unsupported: clone_skipped_unsupported.clone(),
            symlinked: symlinked.clone(),
            skipped_existing: skipped_existing.clone(),
            missing_sources: missing_sources.clone(),
            post_create_ran: post_create_ran.clone(),
            post_create_hashes: next_post_hashes,
            post_create_input_hashes: next_input_hashes,
            error: None,
        };
        let _ = save_worktree_state(&ready_rec);
    }

    Ok(WorktreeHydrateResult {
        status: "hydrated".into(),
        worktree_slug: wt.slug.clone(),
        worktree_path: wt.path.clone(),
        copy_source: copy_source.into(),
        hydrated: opts.only.is_none() || wt.is_main,
        copied,
        cloned,
        clone_skipped_unsupported,
        initialized_from_example,
        symlinked,
        skipped_existing,
        missing_sources,
        post_create_ran,
        post_create_skipped_by_clone,
        post_create_details,
        post_create_plan: vec![],
        warnings,
        would_copy: vec![],
        would_clone: vec![],
        would_init_from_example: vec![],
        would_symlink: vec![],
        would_run_post_create: vec![],
        duration_ms,
    })
}

/// Runs configured `worktree.postRemove` commands from `repo_root` after a linked worktree
/// directory was deleted externally (expanding `{{ worktree.slug }}`, `{{ worktree.dbSlug }}`,
/// `{{ worktree.slot }}`, `{{ worktree.path }}`, and `{{ worktree.mainPath }}` from the deleted
/// worktree's cached metadata so `main`'s own resources are never targeted).
pub fn run_post_remove_hooks(
    config: &RuntreeConfig,
    repo_root: &str,
    deleted_slug: &str,
    deleted_path: &str,
    deleted_slot: u32,
    show_progress: bool,
) -> RuntreeResult<Vec<String>> {
    if config.worktree.post_remove.is_empty() {
        return Ok(Vec::new());
    }
    let synthetic_wt = WorktreeInfo {
        path: deleted_path.to_string(),
        head: String::new(),
        branch: Some(deleted_slug.to_string()),
        slug: deleted_slug.to_string(),
        is_main: false,
        is_detached: false,
        is_locked: false,
        is_prunable: true,
        origin: classify_agent_origin(deleted_path, false),
    };
    let timeout_ms = parse_duration_ms(&config.worktree.setup_timeout).unwrap_or(5 * 60 * 1_000);
    let mut ran = Vec::new();
    for raw_cmd in &config.worktree.post_remove {
        let (cmd, hook_env) = render_worktree_hook_with_main(
            raw_cmd,
            &config.project,
            &synthetic_wt,
            deleted_slot,
            Some(repo_root),
        );
        let display = scrub_text(&cmd);
        if show_progress {
            eprintln!("  running postRemove for `{deleted_slug}`: `{display}`...");
        }
        let (code, output) = run_shell_hook_with_timeout(
            "POST_REMOVE",
            &cmd,
            Path::new(repo_root),
            &hook_env,
            timeout_ms,
            show_progress,
        )?;
        if code != 0 {
            let mut err = RuntreeError::new(
                "POST_REMOVE_FAILED",
                format!("postRemove hook \"{display}\" for `{deleted_slug}` exited with code {code}"),
                ExitCode::GeneralError,
            )
            .with_detail("command", serde_json::json!(display))
            .with_detail("exitCode", serde_json::json!(code));
            if !output.is_empty() {
                err = err.with_detail("output", serde_json::json!(output));
            }
            return Err(err);
        }
        ran.push(display);
    }
    Ok(ran)
}

/// Runs `git worktree prune` inside `repo_root`.
pub fn prune_git_worktrees(repo_root: &Path) -> RuntreeResult<()> {
    run_git(repo_root, &["worktree", "prune"])?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct CreatedWorktree {
    pub worktree: WorktreeInfo,
    pub copied: Vec<String>,
    pub cloned: Vec<String>,
    pub symlinked: Vec<String>,
    pub post_create_ran: Vec<String>,
    pub post_create_skipped_by_clone: Vec<String>,
}

/// Creates a new git worktree and hydrates it using the shared `hydrate_worktree` engine.
pub fn create_worktree(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: Option<&Path>,
    branch: &str,
    from_ref: Option<&str>,
    base_dir_override: Option<&str>,
) -> RuntreeResult<CreatedWorktree> {
    if !ctx.is_git_repo {
        return Err(RuntreeError::new(
            "NOT_A_GIT_REPO",
            format!(
                "Cannot create git worktree: {} is not a git repository",
                ctx.repo_root
            ),
            ExitCode::InvalidArgs,
        )
        .with_hint("Initialize git with `git init` before using `runtree wt` commands."));
    }
    let branch = branch.trim();
    if branch.is_empty() || branch.starts_with('-') {
        return Err(RuntreeError::new(
            "INVALID_BRANCH_NAME",
            format!("Invalid branch name \"{branch}\""),
            ExitCode::InvalidArgs,
        ));
    }
    if let Some(r) = from_ref {
        if r.trim().is_empty() || r.trim().starts_with('-') {
            return Err(RuntreeError::new(
                "INVALID_REF_NAME",
                format!("Invalid base ref \"{r}\""),
                ExitCode::InvalidArgs,
            ));
        }
    }
    let repo_root = Path::new(&ctx.repo_root);
    let slug = slugify(branch);

    let base_dir = if let Some(b) = base_dir_override.or(config.worktree.base_dir.as_deref()) {
        let p = PathBuf::from(b);
        if p.is_absolute() {
            p
        } else {
            repo_root.join(p)
        }
    } else {
        repo_root
            .parent()
            .unwrap_or(repo_root)
            .join(format!("{}-worktrees", ctx.repo_name))
    };

    fs::create_dir_all(&base_dir).map_err(|e| {
        RuntreeError::new(
            "IO_ERROR",
            format!(
                "Failed to create worktrees base dir {}: {e}",
                base_dir.display()
            ),
            ExitCode::GeneralError,
        )
    })?;

    let target_dir = base_dir.join(&slug);
    if target_dir.exists() {
        return Err(RuntreeError::new(
            "WORKTREE_EXISTS",
            format!(
                "Target worktree directory already exists: {}",
                target_dir.display()
            ),
            ExitCode::Conflict,
        ));
    }

    // Check if branch already exists
    let branch_exists = Command::new("git")
        .args([
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ])
        .current_dir(repo_root)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let target_str = target_dir.to_string_lossy().to_string();
    if branch_exists {
        run_git(repo_root, &["worktree", "add", &target_str, branch])?;
    } else if let Some(base_ref) = from_ref {
        run_git(
            repo_root,
            &["worktree", "add", "-b", branch, &target_str, base_ref],
        )?;
    } else {
        run_git(repo_root, &["worktree", "add", "-b", branch, &target_str])?;
    }

    let updated = discover_repo_context(&target_dir)?;
    let wt = updated
        .worktrees
        .iter()
        .find(|w| w.path == canonical_string(&target_dir))
        .cloned()
        .ok_or_else(|| {
            RuntreeError::new(
                "WORKTREE_NOT_FOUND",
                "Created worktree could not be rediscovered",
                ExitCode::GeneralError,
            )
        })?;

    let hydrated = hydrate_worktree(
        &updated,
        config,
        config_path,
        &wt,
        &HydrateOptions {
            force: false,
            only: None,
            dry_run: false,
            show_progress: false,
            allow_main: false,
            from_example: false,
        },
    )?;

    Ok(CreatedWorktree {
        worktree: wt,
        copied: hydrated.copied,
        cloned: hydrated.cloned,
        symlinked: hydrated.symlinked,
        post_create_ran: hydrated.post_create_ran,
        post_create_skipped_by_clone: hydrated.post_create_skipped_by_clone,
    })
}

/// Runs configured `worktree.preRemove` hooks (with template interpolation + `RUNTREE_WORKTREE_*` env),
/// removes the git worktree, and frees its persisted numeric worktree slot and hydration stamp.
pub fn remove_worktree(
    ctx: &RepoContext,
    config: Option<&RuntreeConfig>,
    target: &WorktreeInfo,
    force: bool,
) -> RuntreeResult<Vec<String>> {
    if !ctx.is_git_repo {
        return Err(RuntreeError::new(
            "NOT_A_GIT_REPO",
            format!(
                "Cannot remove git worktree: {} is not a git repository",
                ctx.repo_root
            ),
            ExitCode::InvalidArgs,
        ));
    }
    if target.is_main {
        return Err(RuntreeError::new(
            "CANNOT_REMOVE_MAIN",
            "Cannot remove the main repository worktree",
            ExitCode::InvalidArgs,
        ));
    }
    if !force && is_mountpoint(Path::new(&target.path)) {
        return Err(RuntreeError::new(
            "MOUNTED_WORKTREE_VOLUME",
            format!(
                "Worktree \"{}\" ({}) sits on a separate mounted filesystem volume",
                target.slug, target.path
            ),
            ExitCode::Conflict,
        )
        .with_detail("worktree", serde_json::json!(target.slug))
        .with_detail("path", serde_json::json!(target.path))
        .with_hint(format!(
            "Stop services with `runtree stop -w {}` and remove this worktree using the tool that mounted its volume (e.g. `clove rm`), or pass `--force` to remove anyway.",
            target.slug
        )));
    }

    let mut pre_remove_ran = Vec::new();
    if let Some(cfg) = config {
        if !cfg.worktree.pre_remove.is_empty() && Path::new(&target.path).is_dir() {
            let slot = get_or_assign_worktree_slot(&ctx.repo_root, &target.slug, target.is_main);
            let timeout_ms =
                parse_duration_ms(&cfg.worktree.setup_timeout).unwrap_or(5 * 60 * 1_000);
            for raw_cmd in &cfg.worktree.pre_remove {
                let (cmd, hook_env) = render_worktree_hook_with_main(
                    raw_cmd,
                    &cfg.project,
                    target,
                    slot,
                    Some(&ctx.repo_root),
                );
                let (code, output) = run_shell_hook_with_timeout(
                    "PRE_REMOVE",
                    &cmd,
                    Path::new(&target.path),
                    &hook_env,
                    timeout_ms,
                    false,
                )?;
                if code != 0 && !force {
                    let mut err = RuntreeError::new(
                        "PRE_REMOVE_FAILED",
                        format!("preRemove hook \"{cmd}\" exited with code {code}"),
                        ExitCode::GeneralError,
                    )
                    .with_detail("command", serde_json::json!(cmd))
                    .with_detail("exitCode", serde_json::json!(code));
                    if !output.is_empty() {
                        err = err.with_detail("output", serde_json::json!(output));
                    }
                    return Err(err.with_hint(
                        "Pass `--force` to remove the worktree even if preRemove fails.",
                    ));
                }
                pre_remove_ran.push(cmd);
            }
        }
    }

    let repo_root = Path::new(&ctx.repo_root);
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&target.path);
    run_git(repo_root, &args)?;
    release_worktree_slot(&ctx.repo_root, &target.slug);
    remove_worktree_state(&target.path);
    Ok(pre_remove_ran)
}
