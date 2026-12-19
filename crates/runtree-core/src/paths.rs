use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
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
            if let Some(parent) = p.parent() {
                if !parent.as_os_str().is_empty() {
                    return Ok(parent.to_path_buf());
                }
            }
        }
    }
    if let Ok(home) = std::env::var("RUNTREE_HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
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
        .with_hint(format!(
            "Running inside a sandbox? Re-run unsandboxed, set `RUNTREE_HOME=/tmp/runtree`, or pass `--state-dir /tmp/runtree`."
        ));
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
            if let Err(e) = fs::set_permissions(dir, fs::Permissions::from_mode(0o700)) {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    return Err(map_state_dir_io_error(dir, e));
                }
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(dir).map_err(|ce| map_state_dir_io_error(dir, ce))?;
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
            return Ok(PathBuf::from(trimmed));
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

const USER_CONFIG_FILENAMES: &[&str] =
    &["config.yaml", "config.yml", "config.jsonc", "config.json"];

/// Returns the path to the optional global user preferences file (`~/.runtree/config.yaml`,
/// or `.yml`, respecting `RUNTREE_HOME` / `--state-dir`). Legacy files trigger a migration diagnostic.
pub fn find_user_config_file() -> Option<PathBuf> {
    let home = runtree_home_dir().ok()?;
    for name in USER_CONFIG_FILENAMES {
        let p = home.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Directory storing out-of-tree per-repository personal override configs (`~/.runtree/projects/`).
pub fn projects_config_dir() -> RuntreeResult<PathBuf> {
    Ok(runtree_home_dir()?.join("projects"))
}

/// Returns the deterministic out-of-tree per-repository config directory (`~/.runtree/projects/<hash>`).
pub fn project_config_dir_for_repo(repo_root: &Path) -> RuntreeResult<PathBuf> {
    let canon = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let hash = crate::worktree_state::fnv1a64_hex(&canon.to_string_lossy());
    Ok(projects_config_dir()?.join(hash))
}

/// Returns the preferred path (`~/.runtree/projects/<hash>/config.yaml`) for out-of-tree per-repo overrides.
pub fn project_user_config_path_hint(repo_root: &Path) -> Option<PathBuf> {
    Some(
        project_config_dir_for_repo(repo_root)
            .ok()?
            .join("config.yaml"),
    )
}

/// Finds an existing out-of-tree per-repository personal override file
/// (`~/.runtree/projects/<hash>/config.{yaml,yml}`), avoiding any `.gitignore` edits.
pub fn find_project_user_config_file(repo_root: &Path) -> Option<PathBuf> {
    let dir = project_config_dir_for_repo(repo_root).ok()?;
    for name in USER_CONFIG_FILENAMES {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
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
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest).to_string_lossy().to_string();
        }
    }
    trimmed.to_string()
}
