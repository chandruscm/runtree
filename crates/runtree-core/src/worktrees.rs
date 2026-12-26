use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use regex::Regex;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use runtree_protocol::{
    AgentOrigin, ExitCode, RepoContext, RuntreeConfig, RuntreeError, RuntreeResult, WorktreeInfo,
    parse_duration_ms, strip_ansi_escapes,
};

use crate::config::find_config_file;
use crate::cow::{
    CowOutcome, cow_clone_file, cow_clone_tree_strict, is_mountpoint, is_same_filesystem,
};
use crate::state::{get_or_assign_worktree_slot, release_worktree_slot};
use crate::worktree_state::{
    WorktreeStateRecord, acquire_worktree_lock, remove_worktree_state, save_worktree_state,
};

static HOOK_TEMPLATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{\s*([^}]+?)\s*\}\}").expect("valid hook template regex"));

const MAX_HOOK_OUTPUT_BYTES: usize = 32 * 1024;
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
/// `{{ worktree.branch }}`, `{{ worktree.slot }}`, `{{ worktree.path }}`, `{{ worktree.mainPath }}`,
/// `{{ worktree.dataDir }}`) inside a worktree lifecycle hook command and returns matching `RUNTREE_*` env vars.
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
    let data_dir = crate::paths::worktree_data_dir(&wt.path)
        .ok()
        .map(|p| p.to_string_lossy().to_string());

    let rendered = HOOK_TEMPLATE_RE
        .replace_all(cmd, |caps: &regex::Captures| match caps[1].trim() {
            "project" => project.to_string(),
            "worktree.slug" => wt.slug.clone(),
            "worktree.dbSlug" => db_s.clone(),
            "worktree.branch" => branch.to_string(),
            "worktree.slot" => slot_s.clone(),
            "worktree.path" => wt.path.clone(),
            "worktree.mainPath" => main_repo_root.unwrap_or(&wt.path).to_string(),
            "worktree.dataDir" => data_dir.clone().unwrap_or_else(|| caps[0].to_string()),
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
    if let Some(ref dd) = data_dir {
        env.insert("RUNTREE_WORKTREE_DATA_DIR".into(), dd.clone());
    }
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
/// timestamp among `.git` file mtime and directory mtime for `wt gc --stale`.
pub fn inspect_worktree_activity_age_secs(wt_path: &Path) -> Option<u64> {
    use std::time::SystemTime;

    let now_unix = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let mut latest_unix: Option<u64> = None;

    for probe in [wt_path.join(".git"), wt_path.to_path_buf()] {
        if let Ok(meta) = fs::metadata(&probe)
            && let Ok(modified) = meta.modified()
            && let Ok(d) = modified.duration_since(SystemTime::UNIX_EPOCH)
        {
            let secs = d.as_secs();
            latest_unix = Some(latest_unix.map_or(secs, |cur| cur.max(secs)));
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

fn is_generic_repo_dir_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "" | "main" | "master" | "trunk" | "bare" | ".bare" | ".git"
    )
}

fn is_container_dir_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "" | "tmp"
            | "temp"
            | "var"
            | "users"
            | "home"
            | "opt"
            | "srv"
            | "workspaces"
            | "worktrees"
            | "repos"
            | "projects"
            | "src"
            | "code"
            | "dev"
    )
}

/// Extracts a repository name from a local Git remote URL (SSH, SCP-like, HTTPS, or file path)
/// without touching the network.
pub(crate) fn parse_git_remote_repo_name(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let without_git = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let segment = without_git
        .rsplit(['/', ':', '\\'])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if is_generic_repo_dir_name(segment) {
        return None;
    }
    Some(segment.to_string())
}

/// Determines a repository's display/starter name from pure Git metadata and checkout path.
/// Preserves non-generic checkout folder names verbatim; falls back to `remote.origin.url`
/// and then the parent directory when the main checkout folder is a generic Git name such as
/// `main`, `master`, `trunk`, `bare`, or `.bare`.
pub(crate) fn infer_repo_name(repo_root: &Path, git_cwd: Option<&Path>) -> (String, &'static str) {
    let folder_name = repo_root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo");
    if let Some(stem) = folder_name.strip_suffix(".git")
        && !stem.is_empty()
        && !is_generic_repo_dir_name(stem)
    {
        return (stem.to_string(), "directory");
    }
    if !is_generic_repo_dir_name(folder_name) {
        return (folder_name.to_string(), "directory");
    }
    if let Some(cwd) = git_cwd
        && let Ok(remote_url) = run_git(cwd, &["config", "--get", "remote.origin.url"])
        && let Some(from_remote) = parse_git_remote_repo_name(&remote_url)
    {
        return (from_remote, "gitOrigin");
    }
    if let Some(parent_name) = repo_root
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        && !is_generic_repo_dir_name(parent_name)
        && !is_container_dir_name(parent_name)
    {
        return (parent_name.to_string(), "parentDirectory");
    }
    (folder_name.to_string(), "directory")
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

/// Walks upward from `start` looking for a runtree configuration.
fn find_config_root_upward(start: &Path) -> Option<PathBuf> {
    let mut cur = start.to_path_buf();
    loop {
        if find_config_file(&cur).is_some()
            || crate::paths::personal_config_path(&cur).is_ok_and(|path| path.is_file())
        {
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
                if let Ok(content) = fs::read_to_string(&dot_git)
                    && let Some(raw_gitdir) = content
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
                    let gitdir_norm = resolved_gitdir.to_string_lossy().replace('\\', "/");

                    if let Some((main_raw, leaf_raw)) = gitdir_norm.rsplit_once("/.git/worktrees/")
                    {
                        let main_repo_root = canonical_string(Path::new(main_raw));
                        let (repo_name, repo_name_source) =
                            infer_repo_name(Path::new(&main_repo_root), None);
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
                            repo_name_source,
                            current_worktree_path: wt_path,
                            worktrees: vec![wt.clone()],
                            current_worktree: wt,
                            is_git_repo: true,
                            git_sandbox_restricted: true,
                        });
                    }

                    // Submodule or non-worktree `.git` file
                    let (head, branch, is_detached) = read_head_file_best_effort(&resolved_gitdir);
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
                    let (repo_name, repo_name_source) = infer_repo_name(Path::new(&wt_path), None);
                    return Some(RepoContext {
                        repo_root: wt_path.clone(),
                        repo_name,
                        repo_name_source,
                        current_worktree_path: wt_path,
                        worktrees: vec![wt.clone()],
                        current_worktree: wt,
                        is_git_repo: true,
                        git_sandbox_restricted: true,
                    });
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
                let (repo_name, repo_name_source) = infer_repo_name(Path::new(&wt_path), None);
                return Some(RepoContext {
                    repo_root: wt_path.clone(),
                    repo_name,
                    repo_name_source,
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
            repo_name_source: "directory",
            current_worktree_path: repo_root,
            worktrees: vec![wt.clone()],
            current_worktree: wt,
            is_git_repo: false,
            git_sandbox_restricted: false,
        });
    };

    let current_wt_path = canonical_string(Path::new(&current_top));
    let porcelain = match run_git(
        Path::new(&current_wt_path),
        &["worktree", "list", "--porcelain"],
    ) {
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
            let b = rest
                .trim()
                .strip_prefix("refs/heads/")
                .unwrap_or(rest.trim());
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
    let (repo_name, repo_name_source) =
        infer_repo_name(Path::new(&repo_root), Some(Path::new(&current_wt_path)));

    let current_worktree = raw_entries
        .iter()
        .find(|w| w.path == current_wt_path)
        .cloned()
        .unwrap_or(main_wt);

    Ok(RepoContext {
        repo_root,
        repo_name,
        repo_name_source,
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

    if let Some(wt) = ctx.worktrees.iter().find(|w| w.path == raw) {
        return Ok(wt.clone());
    }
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
    if let Some(wt) = ctx
        .worktrees
        .iter()
        .find(|w| w.path == raw || w.path == canon)
    {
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

fn ensure_canonical_within(root: &Path, path: &Path, label: &str) -> std::io::Result<PathBuf> {
    let canon_root = fs::canonicalize(root)?;
    let canon_path = fs::canonicalize(path)?;
    if !canon_path.starts_with(&canon_root) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("Path `{label}` resolves outside root {}", root.display()),
        ));
    }
    Ok(canon_path)
}

fn ensure_dst_parent_confined(dst_root: &Path, dst: &Path, label: &str) -> std::io::Result<()> {
    let canon_root = fs::canonicalize(dst_root)?;
    let mut ancestor = dst.parent().unwrap_or(dst_root).to_path_buf();
    while !ancestor.exists() {
        if !ancestor.pop() {
            break;
        }
    }
    let canon_ancestor = fs::canonicalize(&ancestor)?;
    if !canon_ancestor.starts_with(&canon_root) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "Destination `{label}` resolves outside worktree root {}",
                dst_root.display()
            ),
        ));
    }
    Ok(())
}

fn copy_recursive(src_root: &Path, dst_root: &Path, src: &Path, dst: &Path) -> std::io::Result<()> {
    let label = src.display().to_string();
    ensure_dst_parent_confined(dst_root, dst, &label)?;
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let canon_src_root = fs::canonicalize(src_root)?;
        let canon_src_parent = match src.parent() {
            Some(src_parent) => {
                ensure_canonical_within(src_root, src_parent, &label)?;
                fs::canonicalize(src_parent)?
            }
            None => canon_src_root.clone(),
        };
        let link_target = fs::read_link(src)?;
        if link_target.is_absolute() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Refusing to copy absolute symlink {}", src.display()),
            ));
        }
        let resolved_src = normalize_lexical(&canon_src_parent.join(&link_target));
        if !resolved_src.starts_with(&canon_src_root) {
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
            ensure_canonical_within(dst_root, parent, &label)?;
            let canon_dst_root = fs::canonicalize(dst_root)?;
            let canon_dst_parent = fs::canonicalize(parent)?;
            let resolved_dst = normalize_lexical(&canon_dst_parent.join(&link_target));
            if !resolved_dst.starts_with(&canon_dst_root) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "Refusing to create symlink escaping destination root: {}",
                        dst.display()
                    ),
                ));
            }
        }
        if fs::symlink_metadata(dst).is_ok() {
            let _ = fs::remove_file(dst);
        }
        std::os::unix::fs::symlink(&link_target, dst)?;
    } else if meta.is_dir() {
        ensure_canonical_within(src_root, src, &label)?;
        if let Ok(dst_meta) = fs::symlink_metadata(dst)
            && (dst_meta.file_type().is_symlink() || dst_meta.is_file())
        {
            fs::remove_file(dst)?;
        }
        fs::create_dir_all(dst)?;
        ensure_canonical_within(dst_root, dst, &label)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(
                src_root,
                dst_root,
                &entry.path(),
                &dst.join(entry.file_name()),
            )?;
        }
    } else {
        ensure_canonical_within(src_root, src, &label)?;
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        ensure_dst_parent_confined(dst_root, dst, &label)?;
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
    progress: ProgressSink,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut tmp = [0u8; 4096];
        loop {
            match reader.read(&mut tmp) {
                Ok(0) => break,
                Ok(n) => {
                    let slice = &tmp[..n];
                    append_bounded(&buf, slice);
                    progress.emit_bytes(slice);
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
    progress: &ProgressSink,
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
            format!("Failed executing {hook_kind} hook \"{cmd_str}\": {e}"),
            ExitCode::GeneralError,
        )
    })?;

    let pgid = child.id() as i32;
    let output_buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let h_out = child
        .stdout
        .take()
        .map(|r| spawn_pipe_drainer(r, Arc::clone(&output_buf), progress.clone()));
    let h_err = child
        .stderr
        .take()
        .map(|r| spawn_pipe_drainer(r, Arc::clone(&output_buf), progress.clone()));

    const MAX_HOOK_TIMEOUT_MS: u64 = 365 * 24 * 60 * 60 * 1000;
    let deadline = Instant::now()
        .checked_add(Duration::from_millis(
            timeout_ms.clamp(100, MAX_HOOK_TIMEOUT_MS),
        ))
        .unwrap_or_else(Instant::now);
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status.code().unwrap_or(1)),
            Ok(None) => {
                if Instant::now() >= deadline {
                    if pgid > 1 {
                        let _ = killpg(Pid::from_raw(pgid), Signal::SIGTERM);
                        let grace = Instant::now()
                            .checked_add(Duration::from_millis(400))
                            .unwrap_or_else(Instant::now);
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
    let clean_out = strip_ansi_escapes(raw_out.trim());

    match exit_code {
        Some(code) => Ok((code, clean_out)),
        None => Err(RuntreeError::new(
            "WORKTREE_HOOK_TIMEOUT",
            format!("{hook_kind} hook \"{cmd_str}\" timed out after {timeout_ms}ms"),
            ExitCode::ReadyTimeout,
        )
        .with_detail("command", serde_json::json!(cmd_str))
        .with_detail("timeoutMs", serde_json::json!(timeout_ms))
        .with_detail("output", serde_json::json!(clean_out))
        .with_hint("Increase `worktree.setupTimeout` if cold installs need more time.")),
    }
}

/// Optional step filter for `runtree wt setup --only <step>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HydrateStepFilter {
    Copy,
    Clone,
    Symlink,
}

impl HydrateStepFilter {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "copy" => Ok(Self::Copy),
            "clone" => Ok(Self::Clone),
            "symlink" => Ok(Self::Symlink),
            other => Err(format!(
                "Invalid --only step \"{other}\"; expected copy, clone or symlink"
            )),
        }
    }
}

type LineCallback = Arc<dyn Fn(&str) + Send + Sync>;
type BytesCallback = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// Optional caller-supplied sink for human progress lines and hook output.
/// Library crates emit through this sink instead of writing directly to `stderr`.
#[derive(Clone, Default)]
pub struct ProgressSink {
    on_line: Option<LineCallback>,
    on_bytes: Option<BytesCallback>,
}

impl std::fmt::Debug for ProgressSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProgressSink")
            .field("has_line_sink", &self.on_line.is_some())
            .field("has_bytes_sink", &self.on_bytes.is_some())
            .finish()
    }
}

impl ProgressSink {
    pub fn new(
        on_line: impl Fn(&str) + Send + Sync + 'static,
        on_bytes: impl Fn(&[u8]) + Send + Sync + 'static,
    ) -> Self {
        Self {
            on_line: Some(Arc::new(on_line)),
            on_bytes: Some(Arc::new(on_bytes)),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.on_line.is_some() || self.on_bytes.is_some()
    }

    pub fn emit_line(&self, line: &str) {
        if let Some(ref f) = self.on_line {
            f(line);
        }
    }

    pub fn emit_bytes(&self, bytes: &[u8]) {
        if let Some(ref f) = self.on_bytes {
            f(bytes);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct HydrateOptions {
    pub force: bool,
    pub only: Option<HydrateStepFilter>,
    pub dry_run: bool,
    pub progress: ProgressSink,
    /// Marks explicit `runtree wt setup` / `runtree init` invocation on `main` (distinguishes
    /// `"not-configured"` from `"skipped-main"`).
    pub allow_main: bool,
    /// Initialize missing `.env` files from sibling `.env.example` / `.env.sample` / `.env.template`
    /// templates when the target `.env` file does not exist (never overwrites existing `.env` files).
    pub from_example: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitVisibilityIssue {
    pub path: String,
    pub operation: String,
    /// `"untracked"` | `"tracked"`
    pub status: String,
    pub message: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeHydrateResult {
    /// `"hydrated"` | `"already-hydrated"` | `"skipped-main"` | `"not-configured"` | `"dry-run"`
    pub status: String,
    pub worktree_slug: String,
    pub worktree_path: String,
    /// `"config"` | `"none"`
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
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub git_visibility: Vec<GitVisibilityIssue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_copy: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_clone: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_init_from_example: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_symlink: Vec<String>,
    pub duration_ms: u64,
}

fn normalize_git_rel(raw: &str) -> String {
    raw.trim()
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_string()
}

fn git_ignored_set(
    wt_dir: &Path,
    queries: &[String],
) -> Option<std::collections::BTreeSet<String>> {
    if queries.is_empty() {
        return Some(std::collections::BTreeSet::new());
    }
    let mut child = Command::new("git")
        .args(["check-ignore", "--no-index", "--stdin", "-z"])
        .current_dir(wt_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        for q in queries {
            let _ = stdin.write_all(q.as_bytes());
            let _ = stdin.write_all(&[0]);
        }
    }
    let output = child.wait_with_output().ok()?;
    // `git check-ignore` exits 0 when >=1 path is ignored, 1 when 0 paths are ignored, 128 on fatal error.
    let code = output.status.code().unwrap_or(128);
    if code != 0 && code != 1 {
        return None;
    }
    let set = output
        .stdout
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    Some(set)
}

fn git_tracked_set(wt_dir: &Path, rels: &[String]) -> Option<std::collections::BTreeSet<String>> {
    if rels.is_empty() {
        return Some(std::collections::BTreeSet::new());
    }
    let mut cmd = Command::new("git");
    cmd.args(["ls-files", "-z", "--"]).current_dir(wt_dir);
    for rel in rels {
        cmd.arg(format!(":(literal){rel}"));
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let set = output
        .stdout
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    Some(set)
}

fn collect_sample_files(root: &Path, rel: &str, out: &mut Vec<String>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let dir = root.join(rel);
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= limit {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let child_rel = format!("{rel}/{name}");
        if meta.file_type().is_dir() {
            collect_sample_files(root, &child_rel, out, limit);
        } else {
            out.push(child_rel);
        }
    }
}

struct PlannedHydrateEntry {
    path: String,
    operation: &'static str,
    /// True only when the destination will be a real directory (`copy` / `clone` of a dir).
    /// Symlinks are always mode `120000` blobs in Git, never directories.
    is_real_dir: bool,
}

fn inspect_planned_git_visibility(
    ctx: &RepoContext,
    main_repo_root: &Path,
    wt_dir: &Path,
    planned: &[PlannedHydrateEntry],
) -> Vec<GitVisibilityIssue> {
    if !ctx.is_git_repo || ctx.git_sandbox_restricted || planned.is_empty() {
        return vec![];
    }
    let rels: Vec<String> = planned.iter().map(|p| normalize_git_rel(&p.path)).collect();
    let Some(tracked) = git_tracked_set(wt_dir, &rels) else {
        return vec![];
    };
    let queries: Vec<String> = planned
        .iter()
        .zip(&rels)
        .map(|(p, rel)| {
            if p.is_real_dir {
                format!("{rel}/")
            } else {
                rel.clone()
            }
        })
        .collect();
    let Some(ignored) = git_ignored_set(wt_dir, &queries) else {
        return vec![];
    };

    let mut issues = Vec::new();
    for ((entry, rel), query) in planned.iter().zip(&rels).zip(&queries) {
        if rel.is_empty() {
            continue;
        }
        let dir_prefix = format!("{rel}/");
        let is_tracked =
            tracked.contains(rel) || tracked.iter().any(|t| t.starts_with(&dir_prefix));
        if is_tracked {
            issues.push(GitVisibilityIssue {
                path: entry.path.clone(),
                operation: entry.operation.into(),
                status: "tracked".into(),
                message: format!(
                    "Planned {} `{}` overlaps path(s) already tracked by Git.",
                    entry.operation, entry.path
                ),
            });
            continue;
        }
        if ignored.contains(query) {
            continue;
        }
        if entry.is_real_dir {
            // A real directory is invisible to Git if it is empty or every file copied into it
            // is gitignored (e.g. `.gitignore` ignores `certs/*.pem` rather than `certs/`).
            let mut sample_files = Vec::new();
            collect_sample_files(main_repo_root, rel, &mut sample_files, 128);
            if sample_files.is_empty() {
                continue;
            }
            if let Some(ignored_children) = git_ignored_set(wt_dir, &sample_files)
                && sample_files.iter().all(|f| ignored_children.contains(f))
            {
                continue;
            }
        }
        let advice = if entry.operation == "symlink" && main_repo_root.join(rel).is_dir() {
            " Symlinking a directory whose children are ignored still creates an untracked symlink; consider symlinking individual ignored files instead."
        } else {
            ""
        };
        issues.push(GitVisibilityIssue {
            path: entry.path.clone(),
            operation: entry.operation.into(),
            status: "untracked".into(),
            message: format!(
                "Planned {} `{}` is not ignored by Git and would appear untracked in `git status`.{advice}",
                entry.operation, entry.path
            ),
        });
    }
    issues
}

/// Checkout setup is independent of the run selection. Only declared env files
/// are candidates for the opt-in `--from-example` step.
/// Returns a map of `missing_relative_path -> template_relative_path`.
pub fn find_missing_env_template_pairs(
    config: &RuntreeConfig,
    wt_dir: &Path,
) -> BTreeMap<String, String> {
    let mut pairs = BTreeMap::new();
    for svc in config.environments() {
        let Ok(base) = resolve_confined_path(wt_dir, &svc.dir) else {
            continue;
        };
        for entry in &svc.env_files {
            let rel = entry.path().trim();
            let Ok(root_path) = resolve_confined_path(wt_dir, rel) else {
                continue;
            };
            // Match normal resolution: a file in either location takes priority
            // over creating a new file from a template in the other location.
            if base.join(rel).exists() || root_path.exists() {
                continue;
            }
            if let Some(tpl) = crate::resolver::find_env_file_template(&base, wt_dir, rel) {
                let prefix = if svc.dir != "." && base.join(&tpl).is_file() {
                    format!("{}/", svc.dir.trim_end_matches('/'))
                } else {
                    String::new()
                };
                pairs.insert(format!("{prefix}{rel}"), format!("{prefix}{tpl}"));
            }
        }
    }
    pairs
}

/// Records lightweight worktree metadata under `~/.runtree/worktrees/<hash>.json` so external
/// worktree deletion cleanup (`runtree wt gc`) can still find the worktree's `slug`, `dbSlug`, and `slot`
/// even when no `worktree:` hooks are configured.
pub fn register_worktree_metadata(
    ctx: &RepoContext,
    _config: &RuntreeConfig,
    config_path: Option<&Path>,
    wt: &WorktreeInfo,
) {
    if wt.is_main {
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
    };
    let _ = save_worktree_state(&rec);
}

/// Idempotently hydrates a worktree by applying explicit `worktree.copy`,
/// `worktree.clone` and `worktree.symlink` under an OS lock. Only current destinations matter.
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

    let copy_entries = config.worktree.copy.clone();
    let copy_source = if copy_entries.is_empty() {
        "none"
    } else {
        "config"
    };

    // Never copy/clone/symlink `main` onto itself; on `main` we run optional `--from-example`.
    let effective_copy_entries: Vec<String> = if wt.is_main { Vec::new() } else { copy_entries };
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
            warnings: vec![],
            git_visibility: vec![],
            would_copy: vec![],
            would_clone: vec![],
            would_init_from_example: vec![],
            would_symlink: vec![],
            duration_ms: started.elapsed().as_millis() as u64,
        });
    }

    let run_copy = opts.only.is_none() || opts.only == Some(HydrateStepFilter::Copy);
    let run_clone = opts.only.is_none() || opts.only == Some(HydrateStepFilter::Clone);
    let run_symlink = opts.only.is_none() || opts.only == Some(HydrateStepFilter::Symlink);
    if opts.dry_run {
        let mut would_copy = Vec::new();
        let mut would_clone = Vec::new();
        let mut clone_skipped_unsupported = Vec::new();
        let mut would_init_from_example = Vec::new();
        let mut would_symlink = Vec::new();
        let mut skipped_existing = Vec::new();
        let mut missing_sources = Vec::new();
        let mut warnings = Vec::new();
        let mut planned_visibility = Vec::new();
        if run_copy {
            let mut planned_copy_rels = std::collections::BTreeSet::new();
            for rel in &effective_copy_entries {
                let src = resolve_confined_path(main_repo_root, rel)?;
                let dst = resolve_confined_path(wt_dir, rel)?;
                let Ok(src_meta) = fs::symlink_metadata(&src) else {
                    missing_sources.push(rel.clone());
                    continue;
                };
                if dst.symlink_metadata().is_ok() && !opts.force {
                    skipped_existing.push(rel.clone());
                } else {
                    would_copy.push(rel.clone());
                    planned_copy_rels.insert(normalize_git_rel(rel));
                    planned_visibility.push(PlannedHydrateEntry {
                        path: rel.clone(),
                        operation: "copy",
                        is_real_dir: src_meta.is_dir() && !src_meta.file_type().is_symlink(),
                    });
                }
            }
            for (target_rel, tpl_rel) in &missing_example_pairs {
                if planned_copy_rels.contains(&normalize_git_rel(target_rel)) {
                    continue;
                }
                would_init_from_example.push(format!("{tpl_rel} -> {target_rel}"));
                planned_visibility.push(PlannedHydrateEntry {
                    path: target_rel.clone(),
                    operation: "from-example",
                    is_real_dir: false,
                });
            }
        }
        if run_clone {
            for rel in &effective_clone_entries {
                let src = resolve_confined_path(main_repo_root, rel)?;
                let dst = resolve_confined_path(wt_dir, rel)?;
                let Ok(src_meta) = fs::symlink_metadata(&src) else {
                    missing_sources.push(rel.clone());
                    continue;
                };
                ensure_canonical_within(main_repo_root, &src, rel).map_err(|e| {
                    RuntreeError::new("PATH_ESCAPE", e.to_string(), ExitCode::InvalidArgs)
                })?;
                ensure_dst_parent_confined(wt_dir, &dst, rel).map_err(|e| {
                    RuntreeError::new("PATH_ESCAPE", e.to_string(), ExitCode::InvalidArgs)
                })?;
                if dst.symlink_metadata().is_ok() && !opts.force {
                    skipped_existing.push(rel.clone());
                } else if is_same_filesystem(&src, wt_dir) {
                    would_clone.push(rel.clone());
                    planned_visibility.push(PlannedHydrateEntry {
                        path: rel.clone(),
                        operation: "clone",
                        is_real_dir: src_meta.is_dir() && !src_meta.file_type().is_symlink(),
                    });
                } else {
                    clone_skipped_unsupported.push(rel.clone());
                    warnings.push(format!(
                        "Skipping worktree.clone for `{rel}`. Cloning across filesystems isn't supported."
                    ));
                }
            }
        }
        if run_symlink {
            for rel in &effective_symlink_entries {
                let src = resolve_confined_path(main_repo_root, rel)?;
                let dst = resolve_confined_path(wt_dir, rel)?;
                if fs::metadata(&src).is_err() {
                    missing_sources.push(rel.clone());
                } else if fs::symlink_metadata(&dst).is_ok() && !opts.force {
                    skipped_existing.push(rel.clone());
                } else {
                    ensure_canonical_within(main_repo_root, &src, rel).map_err(|e| {
                        RuntreeError::new("PATH_ESCAPE", e.to_string(), ExitCode::InvalidArgs)
                    })?;
                    ensure_dst_parent_confined(wt_dir, &dst, rel).map_err(|e| {
                        RuntreeError::new("PATH_ESCAPE", e.to_string(), ExitCode::InvalidArgs)
                    })?;
                    would_symlink.push(rel.clone());
                    planned_visibility.push(PlannedHydrateEntry {
                        path: rel.clone(),
                        operation: "symlink",
                        is_real_dir: false,
                    });
                }
            }
        }

        let git_visibility =
            inspect_planned_git_visibility(ctx, main_repo_root, wt_dir, &planned_visibility);
        for issue in &git_visibility {
            warnings.push(issue.message.clone());
        }

        return Ok(WorktreeHydrateResult {
            status: "dry-run".into(),
            worktree_slug: wt.slug.clone(),
            worktree_path: wt.path.clone(),
            copy_source: copy_source.into(),
            hydrated: would_copy.is_empty()
                && would_clone.is_empty()
                && would_symlink.is_empty()
                && would_init_from_example.is_empty(),
            copied: vec![],
            cloned: vec![],
            clone_skipped_unsupported,
            initialized_from_example: vec![],
            symlinked: vec![],
            skipped_existing,
            missing_sources,
            warnings,
            git_visibility,
            would_copy,
            would_clone,
            would_init_from_example,
            would_symlink,
            duration_ms: started.elapsed().as_millis() as u64,
        });
    }

    let _lock = acquire_worktree_lock(&wt.path)?;
    register_worktree_metadata(ctx, config, config_path, wt);

    let mut copied = Vec::new();
    let mut cloned = Vec::new();
    let mut clone_skipped_unsupported = Vec::new();
    let mut initialized_from_example = Vec::new();
    let mut symlinked = Vec::new();
    let mut skipped_existing = Vec::new();
    let mut missing_sources = Vec::new();
    let mut warnings = Vec::new();

    if run_copy {
        for rel in &effective_copy_entries {
            let src = resolve_confined_path(main_repo_root, rel)?;
            let dst = resolve_confined_path(wt_dir, rel)?;
            match fs::symlink_metadata(&src) {
                Ok(_) => {
                    if fs::symlink_metadata(&dst).is_ok() && !opts.force {
                        skipped_existing.push(rel.clone());
                        continue;
                    }
                    if opts.progress.is_enabled() {
                        opts.progress
                            .emit_line(&format!("  Copying {rel} from the main checkout..."));
                    }
                    copy_recursive(main_repo_root, wt_dir, &src, &dst).map_err(|e| {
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
        // Run `--from-example` after `worktree.copy` so real `.env` files from `main` take precedence.
        let missing_example_pairs = if opts.from_example {
            find_missing_env_template_pairs(config, wt_dir)
        } else {
            BTreeMap::new()
        };
        for (target_rel, tpl_rel) in &missing_example_pairs {
            let src = resolve_confined_path(wt_dir, tpl_rel)?;
            let dst = resolve_confined_path(wt_dir, target_rel)?;
            if dst.symlink_metadata().is_ok() {
                skipped_existing.push(target_rel.clone());
                continue;
            }
            if opts.progress.is_enabled() {
                opts.progress
                    .emit_line(&format!("  Creating {target_rel} from {tpl_rel}..."));
            }
            copy_recursive(wt_dir, wt_dir, &src, &dst).map_err(|e| {
                RuntreeError::new(
                    "HOOK_COPY_ERROR",
                    format!("Couldn't create {target_rel} from {tpl_rel}: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
            if dst.is_file() {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&dst, fs::Permissions::from_mode(0o600)).map_err(|e| {
                    RuntreeError::new(
                        "HOOK_COPY_ERROR",
                        format!("Couldn't restrict permissions on {target_rel}: {e}"),
                        ExitCode::GeneralError,
                    )
                })?;
            }
            initialized_from_example.push(format!("{tpl_rel} -> {target_rel}"));
        }
    }

    if run_clone {
        for rel in &effective_clone_entries {
            let src = resolve_confined_path(main_repo_root, rel)?;
            let dst = resolve_confined_path(wt_dir, rel)?;
            match fs::symlink_metadata(&src) {
                Ok(_) => {
                    ensure_canonical_within(main_repo_root, &src, rel).map_err(|e| {
                        RuntreeError::new("PATH_ESCAPE", e.to_string(), ExitCode::InvalidArgs)
                    })?;
                    ensure_dst_parent_confined(wt_dir, &dst, rel).map_err(|e| {
                        RuntreeError::new("PATH_ESCAPE", e.to_string(), ExitCode::InvalidArgs)
                    })?;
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
                    if let Some(parent) = dst.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    ensure_dst_parent_confined(wt_dir, &dst, rel).map_err(|e| {
                        RuntreeError::new("PATH_ESCAPE", e.to_string(), ExitCode::InvalidArgs)
                    })?;
                    if opts.progress.is_enabled() {
                        opts.progress
                            .emit_line(&format!("  Cloning {rel} from the main checkout..."));
                    }
                    match cow_clone_tree_strict(&src, &dst) {
                        Ok(CowOutcome::Cloned) => {
                            cloned.push(rel.clone());
                        }
                        Ok(CowOutcome::Unsupported) => {
                            clone_skipped_unsupported.push(rel.clone());
                            warnings.push(format!(
                                "Skipped worktree.clone \"{rel}\" (filesystem does not support Copy-on-Write or spans volumes); check selected preparation tasks."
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

    if run_symlink {
        for rel in &effective_symlink_entries {
            let src = resolve_confined_path(main_repo_root, rel)?;
            let dst = resolve_confined_path(wt_dir, rel)?;
            match fs::metadata(&src) {
                Ok(_) => {
                    ensure_canonical_within(main_repo_root, &src, rel).map_err(|e| {
                        RuntreeError::new("PATH_ESCAPE", e.to_string(), ExitCode::InvalidArgs)
                    })?;
                    ensure_dst_parent_confined(wt_dir, &dst, rel).map_err(|e| {
                        RuntreeError::new("PATH_ESCAPE", e.to_string(), ExitCode::InvalidArgs)
                    })?;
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
                    ensure_dst_parent_confined(wt_dir, &dst, rel).map_err(|e| {
                        RuntreeError::new("PATH_ESCAPE", e.to_string(), ExitCode::InvalidArgs)
                    })?;
                    if opts.progress.is_enabled() {
                        opts.progress
                            .emit_line(&format!("  Linking {rel} to the main checkout..."));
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
                    .with_hint(
                        "Re-run unsandboxed so runtree can symlink from the main worktree.",
                    ));
                }
                Err(_) => {
                    missing_sources.push(rel.clone());
                }
            }
        }
    }

    let duration_ms = started.elapsed().as_millis() as u64;

    Ok(WorktreeHydrateResult {
        status: if copied.is_empty()
            && cloned.is_empty()
            && symlinked.is_empty()
            && initialized_from_example.is_empty()
            && warnings.is_empty()
            && missing_sources.is_empty()
        {
            "already-hydrated"
        } else {
            "hydrated"
        }
        .into(),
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
        warnings,
        git_visibility: vec![],
        would_copy: vec![],
        would_clone: vec![],
        would_init_from_example: vec![],
        would_symlink: vec![],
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
    progress: &ProgressSink,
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
        if progress.is_enabled() {
            progress.emit_line(&format!(
                "  running postRemove for `{deleted_slug}`: `{cmd}`..."
            ));
        }
        let (code, output) = run_shell_hook_with_timeout(
            "POST_REMOVE",
            &cmd,
            Path::new(repo_root),
            &hook_env,
            timeout_ms,
            progress,
        )?;
        if code != 0 {
            let mut err = RuntreeError::new(
                "POST_REMOVE_FAILED",
                format!("postRemove hook \"{cmd}\" for `{deleted_slug}` exited with code {code}"),
                ExitCode::GeneralError,
            )
            .with_detail("command", serde_json::json!(cmd))
            .with_detail("exitCode", serde_json::json!(code));
            if !output.is_empty() {
                err = err.with_detail("output", serde_json::json!(output));
            }
            return Err(err);
        }
        ran.push(cmd);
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
}

/// Resolves the parent directory under which a new worktree `<slug>` directory will be created.
///
/// Precedence:
/// 1. `base_dir_override` (CLI `--base-dir`): expands leading `~/`; relative paths resolve against `repo_root`.
/// 2. `machine_base_dir` (`worktree.baseDir` in machine config): expands leading `~/`; if it contains `{repo}`,
///    substitutes `slugify(&ctx.repo_name)`, otherwise auto-namespaces as `<base>/<repo_slug>-<hash8>`.
/// 3. Default: `<parent_of_repo>/<repo_name>-worktrees`.
pub fn resolve_worktree_base_dir(
    ctx: &RepoContext,
    base_dir_override: Option<&str>,
    machine_base_dir: Option<&str>,
) -> PathBuf {
    let repo_root = Path::new(&ctx.repo_root);
    if let Some(b) = base_dir_override.map(str::trim).filter(|s| !s.is_empty()) {
        let expanded = crate::paths::expand_tilde_path(b);
        let p = PathBuf::from(expanded);
        return if p.is_absolute() {
            p
        } else {
            repo_root.join(p)
        };
    }
    if let Some(mb) = machine_base_dir.map(str::trim).filter(|s| !s.is_empty()) {
        let expanded = crate::paths::expand_tilde_path(mb);
        let repo_slug = slugify(&ctx.repo_name);
        if expanded.contains("{repo}") {
            let replaced = expanded.replace("{repo}", &repo_slug);
            let p = PathBuf::from(replaced);
            return if p.is_absolute() {
                p
            } else {
                repo_root.join(p)
            };
        }
        let p = PathBuf::from(expanded);
        let base = if p.is_absolute() {
            p
        } else {
            repo_root.join(p)
        };
        let canon = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
        let hash = crate::worktree_state::fnv1a64_hex(&canon.to_string_lossy());
        return base.join(format!("{repo_slug}-{}", &hash[..8]));
    }
    repo_root
        .parent()
        .unwrap_or(repo_root)
        .join(format!("{}-worktrees", ctx.repo_name))
}

/// Creates a new git worktree and hydrates it using the shared `hydrate_worktree` engine,
/// loading `worktree.baseDir` from machine config when `base_dir_override` is `None`.
pub fn create_worktree(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: Option<&Path>,
    branch: &str,
    from_ref: Option<&str>,
    base_dir_override: Option<&str>,
) -> RuntreeResult<CreatedWorktree> {
    let machine_base_dir = if base_dir_override.map(str::trim).is_none_or(str::is_empty) {
        crate::config::load_machine_config()?.worktree_base_dir
    } else {
        None
    };
    create_worktree_with_machine_base_dir(
        ctx,
        config,
        config_path,
        branch,
        from_ref,
        base_dir_override,
        machine_base_dir.as_deref(),
    )
}

/// Creates a new git worktree and hydrates it using the shared `hydrate_worktree` engine,
/// honoring an explicit CLI `base_dir_override` or a pre-loaded `machine_base_dir`.
pub fn create_worktree_with_machine_base_dir(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: Option<&Path>,
    branch: &str,
    from_ref: Option<&str>,
    base_dir_override: Option<&str>,
    machine_base_dir: Option<&str>,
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
    if let Some(r) = from_ref
        && (r.trim().is_empty() || r.trim().starts_with('-'))
    {
        return Err(RuntreeError::new(
            "INVALID_REF_NAME",
            format!("Invalid base ref \"{r}\""),
            ExitCode::InvalidArgs,
        ));
    }
    let repo_root = Path::new(&ctx.repo_root);
    let slug = slugify(branch);

    let base_dir = resolve_worktree_base_dir(ctx, base_dir_override, machine_base_dir);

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
            progress: ProgressSink::default(),
            allow_main: false,
            from_example: false,
        },
    )?;

    Ok(CreatedWorktree {
        worktree: wt,
        copied: hydrated.copied,
        cloned: hydrated.cloned,
        symlinked: hydrated.symlinked,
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
    if let Some(cfg) = config
        && !cfg.worktree.pre_remove.is_empty()
        && Path::new(&target.path).is_dir()
    {
        let slot = get_or_assign_worktree_slot(&ctx.repo_root, &target.slug, target.is_main);
        let timeout_ms = parse_duration_ms(&cfg.worktree.setup_timeout).unwrap_or(5 * 60 * 1_000);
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
                &ProgressSink::default(),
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
                return Err(
                    err.with_hint("Pass `--force` to remove the worktree even if preRemove fails.")
                );
            }
            pre_remove_ran.push(cmd);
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
    if let Ok(data_dir) = crate::paths::worktree_data_dir(&target.path) {
        crate::paths::remove_scratch_dir_if_exists(&data_dir);
    }
    Ok(pre_remove_ran)
}
