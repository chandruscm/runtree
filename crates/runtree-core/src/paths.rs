use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};

#[cfg(test)]
std::thread_local! {
    static TEST_HOME_OVERRIDE: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub fn with_test_home<F, R>(dir: &Path, f: F) -> R
where
    F: FnOnce() -> R,
{
    TEST_HOME_OVERRIDE.with(|slot| *slot.borrow_mut() = Some(dir.to_path_buf()));
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_HOME_OVERRIDE.with(|slot| *slot.borrow_mut() = None);
        }
    }
    let _reset = Reset;
    f()
}

/// Normalizes a state directory or socket parent path by resolving `.` / `..` segments
/// against existing ancestors while preserving symlink detection on the final component
/// and leaving paths with `..` after a missing directory untouched for `INSECURE_PATH` checks.
pub fn normalize_state_path(path: PathBuf) -> PathBuf {
    let abs = if path.is_absolute() {
        path
    } else {
        std::path::absolute(&path).unwrap_or(path)
    };
    let has_dot_segments = abs.components().any(|c| {
        matches!(
            c,
            std::path::Component::ParentDir | std::path::Component::CurDir
        )
    });
    if let Ok(meta) = fs::symlink_metadata(&abs) {
        if meta.file_type().is_symlink() {
            // Preserve the symlink final component so `ensure_secure_dir` rejects it,
            // while normalizing its parent if it contains `.` / `..`.
            if let (Some(parent), Some(name)) = (abs.parent(), abs.file_name()) {
                let norm_parent = normalize_state_path(parent.to_path_buf());
                return norm_parent.join(name);
            }
            return abs;
        }
        if let Ok(canon) = fs::canonicalize(&abs)
            && (has_dot_segments || canon.as_os_str().len() < abs.as_os_str().len())
        {
            return canon;
        }
        return abs;
    }

    for ancestor in abs.ancestors().skip(1) {
        if ancestor.as_os_str().is_empty() {
            break;
        }
        let Ok(canon) = fs::canonicalize(ancestor) else {
            continue;
        };
        let Ok(suffix) = abs.strip_prefix(ancestor) else {
            break;
        };
        if suffix
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        {
            return abs;
        }
        let candidate = canon.join(suffix);
        if has_dot_segments || candidate.as_os_str().len() < abs.as_os_str().len() {
            return candidate;
        }
        return abs;
    }
    abs
}

/// Returns the root state directory (`~/.runtree` or parent of `RUNTREE_DAEMON_SOCKET` if overridden).
pub fn runtree_home_dir() -> RuntreeResult<PathBuf> {
    #[cfg(test)]
    if let Some(p) = TEST_HOME_OVERRIDE.with(|slot| slot.borrow().clone()) {
        return Ok(p);
    }
    if let Ok(sock) = std::env::var("RUNTREE_DAEMON_SOCKET") {
        let trimmed = sock.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if let Some(parent) = p.parent()
                && !parent.as_os_str().is_empty()
            {
                return Ok(normalize_state_path(parent.to_path_buf()));
            }
        }
    }
    if let Ok(home) = std::env::var("RUNTREE_HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return Ok(normalize_state_path(PathBuf::from(trimmed)));
        }
    }
    let home = dirs::home_dir().ok_or_else(|| {
        RuntreeError::new(
            "HOME_NOT_FOUND",
            "Unable to determine user home directory",
            ExitCode::GeneralError,
        )
    })?;
    Ok(home.join(".runtree"))
}

fn map_state_dir_io_error(dir: &Path, err: std::io::Error) -> RuntreeError {
    let kind = err.kind();
    if kind == std::io::ErrorKind::PermissionDenied || kind == std::io::ErrorKind::AlreadyExists {
        return RuntreeError::new(
            "SANDBOX_PERMISSION_DENIED",
            format!(
                "Cannot access or write runtree state directory {} ({err})",
                dir.display()
            ),
            ExitCode::GeneralError,
        )
        .with_detail("sandboxRestricted", serde_json::json!(true))
        .with_detail("stateDir", serde_json::json!(dir.to_string_lossy()))
        .with_hint("Running inside a sandbox? Re-run unsandboxed, set `RUNTREE_HOME=/tmp/runtree`, or pass `--state-dir /tmp/runtree`.".to_string());
    }
    RuntreeError::new(
        "IO_ERROR",
        format!(
            "Failed to access/create state directory {}: {err}",
            dir.display()
        ),
        ExitCode::GeneralError,
    )
}

/// Ensures `dir` exists, is not a symlink, is owned by the current UID, and has mode `0o700`.
pub fn ensure_secure_dir(dir: &Path) -> RuntreeResult<()> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(RuntreeError::new(
                    "INSECURE_PATH",
                    format!(
                        "Refusing to use symlinked state directory: {}",
                        dir.display()
                    ),
                    ExitCode::GeneralError,
                ));
            }
            if !meta.is_dir() {
                return Err(RuntreeError::new(
                    "INSECURE_PATH",
                    format!("Expected directory at {}", dir.display()),
                    ExitCode::GeneralError,
                ));
            }
            let my_uid = nix::unistd::geteuid().as_raw();
            if meta.uid() != my_uid {
                return Err(RuntreeError::new(
                    "INSECURE_PATH",
                    format!(
                        "State directory {} is owned by uid {}, expected {}",
                        dir.display(),
                        meta.uid(),
                        my_uid
                    ),
                    ExitCode::GeneralError,
                ));
            }
            // Verify we can actually update/write in the directory (macOS sandboxes can allow stat but block writes)
            if let Err(e) = fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                && e.kind() == std::io::ErrorKind::PermissionDenied
            {
                return Err(map_state_dir_io_error(dir, e));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|ce| map_state_dir_io_error(dir, ce))?;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
            Ok(())
        }
        Err(e) => Err(map_state_dir_io_error(dir, e)),
    }
}

pub fn daemon_socket_path() -> RuntreeResult<PathBuf> {
    if let Ok(sock) = std::env::var("RUNTREE_DAEMON_SOCKET") {
        let trimmed = sock.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if let (Some(parent), Some(name)) = (p.parent(), p.file_name())
                && !parent.as_os_str().is_empty()
            {
                return Ok(normalize_state_path(parent.to_path_buf()).join(name));
            }
            return Ok(p);
        }
    }
    Ok(runtree_home_dir()?.join("daemon.sock"))
}

pub fn daemon_meta_path() -> RuntreeResult<PathBuf> {
    Ok(runtree_home_dir()?.join("daemon.json"))
}

pub fn state_file_path() -> RuntreeResult<PathBuf> {
    Ok(runtree_home_dir()?.join("state.json"))
}

pub fn worktrees_state_dir() -> RuntreeResult<PathBuf> {
    Ok(runtree_home_dir()?.join("worktrees"))
}

pub fn worktree_stamp_path(worktree_hash: &str) -> RuntreeResult<PathBuf> {
    Ok(worktrees_state_dir()?.join(format!("{worktree_hash}.json")))
}

pub fn worktree_lock_path(worktree_hash: &str) -> RuntreeResult<PathBuf> {
    Ok(worktrees_state_dir()?.join(format!("{worktree_hash}.lock")))
}

pub fn tls_dir_path() -> RuntreeResult<PathBuf> {
    Ok(runtree_home_dir()?.join("tls"))
}

pub fn ca_cert_path() -> RuntreeResult<PathBuf> {
    Ok(tls_dir_path()?.join("ca.pem"))
}

pub fn ca_key_path() -> RuntreeResult<PathBuf> {
    Ok(tls_dir_path()?.join("ca-key.pem"))
}

pub fn runs_scratch_root() -> RuntreeResult<PathBuf> {
    Ok(runtree_home_dir()?.join("runs"))
}

/// Returns the ephemeral per-run scratch directory `<state-dir>/runs/<run-id>`.
/// Validates that `run_id` is a safe single path segment. Does not create directories.
pub fn run_scratch_dir(run_id: &str) -> RuntreeResult<PathBuf> {
    if run_id.is_empty()
        || run_id == "."
        || run_id == ".."
        || run_id.contains('/')
        || run_id.contains('\\')
        || run_id.contains("..")
    {
        return Err(RuntreeError::new(
            "INSECURE_PATH",
            format!("Invalid run ID for scratch directory: `{run_id}`"),
            ExitCode::InvalidArgs,
        ));
    }
    Ok(runs_scratch_root()?.join(run_id))
}

pub fn worktree_data_root() -> RuntreeResult<PathBuf> {
    Ok(runtree_home_dir()?.join("worktree-data"))
}

/// Returns the persistent per-worktree data directory `<state-dir>/worktree-data/<hash>`.
/// Hashes `worktree_path` directly without canonicalizing so removed worktrees resolve identically.
/// Does not create directories.
pub fn worktree_data_dir(worktree_path: &str) -> RuntreeResult<PathBuf> {
    let hash = crate::worktree_state::fnv1a64_hex(worktree_path);
    Ok(worktree_data_root()?.join(hash))
}

/// Ensures an ephemeral/worktree scratch directory exists with `0o700` owner-only permissions.
pub fn ensure_scratch_dir(path: &Path) -> RuntreeResult<()> {
    let home = runtree_home_dir()?;
    ensure_secure_dir(&home)?;
    if let Some(parent) = path.parent()
        && parent != home
    {
        ensure_secure_dir(parent)?;
    }
    ensure_secure_dir(path)
}

/// Safely removes a scratch directory if it exists, refusing symlinks or foreign-owned directories.
pub fn remove_scratch_dir_if_exists(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return;
    }
    if meta.uid() != nix::unistd::geteuid().as_raw() {
        return;
    }
    let _ = fs::remove_dir_all(path);
}

/// A stable readable prefix plus the canonical main checkout's identity. Never
/// consult a remote or the YAML (either may change while this clone stays put).
pub fn project_config_dir_for_repo(repo_root: &Path) -> RuntreeResult<PathBuf> {
    let canon = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let hash = crate::worktree_state::fnv1a64_hex(&canon.to_string_lossy());
    let (name, _) = crate::worktrees::infer_repo_name(&canon, None);
    let slug = crate::worktrees::slugify(&name);
    Ok(runtree_home_dir()?
        .join("projects")
        .join(format!("{slug}-{}", &hash[..8])))
}

/// The same filename inside the checkout has no special meaning.
pub fn personal_config_path(repo_root: &Path) -> RuntreeResult<PathBuf> {
    let dir = project_config_dir_for_repo(repo_root)?;
    let yaml = dir.join("runtree.local.yaml");
    let yml = dir.join("runtree.local.yml");
    if !yaml.exists() && !yaml.is_symlink() && (yml.exists() || yml.is_symlink()) {
        Ok(yml)
    } else {
        Ok(yaml)
    }
}

/// Resolve the existing prefix, including symlinks above the state directory.
/// A custom state root must not turn personal setup into a checkout edit.
pub fn check_personal_destination(
    path: &Path,
    worktrees: &[runtree_protocol::WorktreeInfo],
) -> RuntreeResult<()> {
    check_personal_path(path)?;
    check_outside_checkouts(path, worktrees.iter().map(|wt| Path::new(&wt.path)))
}

pub(crate) fn check_outside_checkouts<'a>(
    path: &Path,
    roots: impl IntoIterator<Item = &'a Path>,
) -> RuntreeResult<()> {
    let absolute = std::path::absolute(path).map_err(|e| map_state_dir_io_error(path, e))?;
    for ancestor in absolute.ancestors() {
        let existing = match ancestor.canonicalize() {
            Ok(dir) => dir,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(map_state_dir_io_error(ancestor, e)),
        };
        let suffix = absolute.strip_prefix(ancestor).unwrap();
        // Creating a missing component before `..` can change which symlinks
        // and checkout roots are traversed. Require an unambiguous prefix.
        if suffix
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        {
            return Err(RuntreeError::new(
                "INSECURE_PATH",
                format!(
                    "Unresolved parent directory in personal config path: {}",
                    path.display()
                ),
                ExitCode::InvalidArgs,
            )
            .with_hint("Use a --state-dir without `..` after a missing directory."));
        }
        let destination = existing.join(suffix);
        let canonical_roots: Vec<PathBuf> = roots
            .into_iter()
            .map(|root| root.canonicalize().unwrap_or_else(|_| root.to_path_buf()))
            .collect();
        let home = std::env::home_dir()
            .and_then(|dir| dir.canonicalize().ok())
            .filter(|dir| !canonical_roots.iter().any(|root| root == dir));
        // A linked checkout has a .git file. Check ancestors too, so passive
        // loads can reject grants in siblings without running Git. Ignore
        // `$HOME/.git` when `$HOME` is not itself a checkout root, and ignore
        // unreadable ancestor directories outside the destination.
        let in_git_checkout = destination.ancestors().skip(1).any(|dir| {
            if home.as_deref() == Some(dir) {
                return false;
            }
            match dir.join(".git").try_exists() {
                Ok(exists) => exists,
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => false,
                Err(_) => true,
            }
        });
        if canonical_roots
            .iter()
            .any(|root| destination.starts_with(root))
            || in_git_checkout
        {
            return Err(RuntreeError::new(
                "INSECURE_PATH",
                format!(
                    "Personal config would be inside a checkout: {}",
                    path.display()
                ),
                ExitCode::InvalidArgs,
            )
            .with_hint("Choose a --state-dir outside the repository and its worktrees."));
        }
        return Ok(());
    }
    Err(RuntreeError::new(
        "INSECURE_PATH",
        format!("Cannot resolve personal config path: {}", path.display()),
        ExitCode::InvalidArgs,
    ))
}

/// Check the file, project directory, projects directory and state root without
/// creating anything or changing permissions during passive discovery.
pub(crate) fn check_personal_path(path: &Path) -> RuntreeResult<()> {
    for candidate in path.ancestors().take(4) {
        let meta = match fs::symlink_metadata(candidate) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(map_state_dir_io_error(candidate, e)),
        };
        if meta.uid() != nix::unistd::geteuid().as_raw()
            || meta.mode() & 0o022 != 0
            || if candidate == path {
                !meta.is_file() || meta.nlink() != 1
            } else {
                !meta.is_dir()
            }
        {
            return Err(RuntreeError::new(
                "INSECURE_PATH",
                format!("Unsafe personal config path: {}", candidate.display()),
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Use a private directory you own, without links or group/other write permissions.",
            ));
        }
    }
    Ok(())
}

/// Expands a leading `~` or `~/...` against the current user's home directory.
/// Leaves non-tilde paths untouched.
pub fn expand_tilde_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "~" {
        if let Some(home) = dirs::home_dir() {
            return home.to_string_lossy().to_string();
        }
        return trimmed.to_string();
    }
    if let Some(rest) = trimmed.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest).to_string_lossy().to_string();
    }
    trimmed.to_string()
}
