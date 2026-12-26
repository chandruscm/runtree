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
    let prev = TEST_HOME_OVERRIDE.with(|slot| slot.borrow_mut().replace(dir.to_path_buf()));
    struct Reset(Option<PathBuf>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_HOME_OVERRIDE.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let _reset = Reset(prev);
    if crate::config::machine::has_test_machine_config_override() {
        f()
    } else {
        let no_sys = dir.join("__isolated_etc_runtree_config.yaml");
        let no_user = dir.join("__isolated_home_runtree_config.yaml");
        crate::config::machine::with_test_machine_config(&no_sys, Some(&no_user), false, f)
    }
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
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|ce| map_state_dir_io_error(dir, ce))?;
        }
        Err(e) => return Err(map_state_dir_io_error(dir, e)),
    }
    let meta = fs::symlink_metadata(dir).map_err(|e| map_state_dir_io_error(dir, e))?;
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
    // Verify we can enforce 0o700 and re-verify permissions after chmod.
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
        .map_err(|e| map_state_dir_io_error(dir, e))?;
    let after = fs::symlink_metadata(dir).map_err(|e| map_state_dir_io_error(dir, e))?;
    if after.file_type().is_symlink()
        || !after.is_dir()
        || after.uid() != my_uid
        || after.mode() & 0o077 != 0
    {
        return Err(RuntreeError::new(
            "INSECURE_PATH",
            format!(
                "State directory {} does not satisfy private 0700 ownership requirements",
                dir.display()
            ),
            ExitCode::GeneralError,
        )
        .with_hint(format!(
            "Ensure {} is a directory you own with mode 0700 (e.g. `chmod 700 {}`), or choose another `--state-dir`.",
            dir.display(),
            dir.display()
        )));
    }
    Ok(())
}

fn is_wsl_env() -> bool {
    let non_empty = |k: &str| std::env::var(k).ok().is_some_and(|v| !v.trim().is_empty());
    cfg!(target_os = "linux") && (non_empty("WSL_DISTRO_NAME") || non_empty("WSL_INTEROP"))
}

fn is_wsl_drvfs_path_with(path: &Path, is_wsl: bool) -> bool {
    if !is_wsl {
        return false;
    }
    let mut comps = path.components();
    if comps.next() != Some(std::path::Component::RootDir) {
        return false;
    }
    let Some(std::path::Component::Normal(first)) = comps.next() else {
        return false;
    };
    if first != "mnt" {
        return false;
    }
    let Some(std::path::Component::Normal(drive)) = comps.next() else {
        return false;
    };
    let Some(drive_str) = drive.to_str() else {
        return false;
    };
    drive_str.len() == 1 && drive_str.as_bytes()[0].is_ascii_alphabetic()
}

/// Returns `true` when running on WSL2 and `path` lives on a DrvFS Windows mount (`/mnt/<drive>/...`),
/// where Unix domain sockets cannot be reliably bound.
pub fn is_wsl_drvfs_path(path: &Path) -> bool {
    is_wsl_drvfs_path_with(path, is_wsl_env())
}

fn short_fallback_socket_path_with(
    home: &Path,
    xdg_runtime_dir: Option<&Path>,
    euid: u32,
    is_wsl: bool,
) -> PathBuf {
    use sha2::{Digest, Sha256};

    let normalized = normalize_state_path(home.to_path_buf());
    let digest = Sha256::digest(normalized.to_string_lossy().as_bytes());
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    let rel_dir = format!("rt-{euid}");
    let sock_name = format!("d-{hex}.sock");

    if let Some(xdg) = xdg_runtime_dir
        && xdg.is_absolute()
        && !is_wsl_drvfs_path_with(xdg, is_wsl)
        && let Ok(meta) = fs::symlink_metadata(xdg)
        && !meta.file_type().is_symlink()
        && meta.is_dir()
        && meta.uid() == euid
        && nix::unistd::access(
            xdg,
            nix::unistd::AccessFlags::W_OK | nix::unistd::AccessFlags::X_OK,
        )
        .is_ok()
    {
        let candidate = xdg.join(&rel_dir).join(&sock_name);
        if std::os::unix::net::SocketAddr::from_pathname(&candidate).is_ok() {
            return candidate;
        }
    }

    PathBuf::from("/tmp").join(rel_dir).join(sock_name)
}

/// Returns `(socket_path, used_fallback)` without creating directories.
///
/// Honors explicit `RUNTREE_DAEMON_SOCKET` without fallback. Otherwise uses
/// `<state-dir>/daemon.sock` when it fits the OS Unix socket path limit (`sun_path`)
/// and is not on WSL2 DrvFS, falling back deterministically to
/// `<XDG_RUNTIME_DIR or /tmp>/rt-<uid>/d-<sha256_16(state-dir)>.sock`.
pub fn daemon_socket_path_info() -> RuntreeResult<(PathBuf, bool)> {
    if let Ok(sock) = std::env::var("RUNTREE_DAEMON_SOCKET") {
        let trimmed = sock.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            let resolved = match (p.parent(), p.file_name()) {
                (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => {
                    normalize_state_path(parent.to_path_buf()).join(name)
                }
                _ => p,
            };
            return Ok((resolved, false));
        }
    }
    let home = runtree_home_dir()?;
    let candidate = home.join("daemon.sock");
    let is_wsl = is_wsl_env();
    if !is_wsl_drvfs_path_with(&candidate, is_wsl)
        && std::os::unix::net::SocketAddr::from_pathname(&candidate).is_ok()
    {
        return Ok((candidate, false));
    }
    let xdg = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let euid = nix::unistd::geteuid().as_raw();
    Ok((
        short_fallback_socket_path_with(&home, xdg.as_deref(), euid, is_wsl),
        true,
    ))
}

pub fn daemon_socket_path() -> RuntreeResult<PathBuf> {
    daemon_socket_path_info().map(|(path, _)| path)
}

/// Returns the exclusive daemon lockfile path (`<state-dir>/daemon.lock`, or
/// `<explicit-socket>.lock` when `RUNTREE_DAEMON_SOCKET` is explicitly overridden).
pub fn daemon_lock_path() -> RuntreeResult<PathBuf> {
    if let Ok(sock) = std::env::var("RUNTREE_DAEMON_SOCKET") {
        let trimmed = sock.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            let resolved = match (p.parent(), p.file_name()) {
                (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => {
                    normalize_state_path(parent.to_path_buf()).join(name)
                }
                _ => p,
            };
            let mut lock_os = resolved.into_os_string();
            lock_os.push(".lock");
            return Ok(PathBuf::from(lock_os));
        }
    }
    Ok(runtree_home_dir()?.join("daemon.lock"))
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

/// Returns the non-root merged CA bundle path (`<state-dir>/tls/ca-bundle.pem`) containing
/// system root CAs plus `runtree`'s local development CA.
pub fn ca_bundle_path() -> RuntreeResult<PathBuf> {
    Ok(tls_dir_path()?.join("ca-bundle.pem"))
}

pub fn runs_scratch_root() -> RuntreeResult<PathBuf> {
    Ok(runtree_home_dir()?.join("runs"))
}

/// Returns the ephemeral per-run scratch directory `<state-dir>/runs/<run-id>`.
/// Validates that `run_id` is a safe single ASCII identifier segment. Does not create directories.
pub fn run_scratch_dir(run_id: &str) -> RuntreeResult<PathBuf> {
    if run_id.is_empty()
        || !run_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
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

/// Returns `true` when `path` is an existing non-symlink directory owned by the current effective UID.
pub fn is_owned_non_symlink_dir(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    !meta.file_type().is_symlink() && meta.is_dir() && meta.uid() == nix::unistd::geteuid().as_raw()
}

/// Safely removes a scratch directory if it exists, refusing symlinks (including parent/state root
/// symlinks), foreign-owned directories, or paths outside `<state-dir>/runs` and `<state-dir>/worktree-data`.
pub fn remove_scratch_dir_if_exists(path: &Path) {
    let (Ok(home), Ok(runs_root), Ok(wt_root)) = (
        runtree_home_dir(),
        runs_scratch_root(),
        worktree_data_root(),
    ) else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };
    if parent != runs_root && parent != wt_root {
        return;
    }
    if !is_owned_non_symlink_dir(&home)
        || !is_owned_non_symlink_dir(parent)
        || !is_owned_non_symlink_dir(path)
    {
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

/// Validates ancestor directories, opens `path` with `O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK`,
/// and verifies ownership, mode, regular-file type, and link count on the open file descriptor.
pub(crate) fn open_personal_file_secure(path: &Path) -> RuntreeResult<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;

    check_personal_path(path)?;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC | nix::libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(nix::libc::ELOOP) {
                RuntreeError::new(
                    "INSECURE_PATH",
                    format!("Unsafe personal config path: {}", path.display()),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Use a private directory you own, without links or group/other write permissions.",
                )
            } else {
                RuntreeError::new(
                    "CONFIG_READ_ERROR",
                    format!("Failed to read {}: {e}", path.display()),
                    ExitCode::GeneralError,
                )
            }
        })?;
    let meta = file.metadata().map_err(|e| {
        RuntreeError::new(
            "CONFIG_READ_ERROR",
            format!("Failed to inspect {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
    })?;
    if !meta.is_file()
        || meta.uid() != nix::unistd::geteuid().as_raw()
        || meta.mode() & 0o022 != 0
        || meta.nlink() != 1
    {
        return Err(RuntreeError::new(
            "INSECURE_PATH",
            format!("Unsafe personal config path: {}", path.display()),
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Use a private directory you own, without links or group/other write permissions.",
        ));
    }
    Ok(file)
}

fn current_home_dir_from(home_env: Option<std::ffi::OsString>) -> Option<PathBuf> {
    match home_env {
        Some(h) if h.is_empty() => None,
        Some(h) => {
            let p = PathBuf::from(h);
            p.is_absolute().then_some(p)
        }
        None => dirs::home_dir().filter(|p| p.is_absolute()),
    }
}

fn current_home_dir() -> Option<PathBuf> {
    current_home_dir_from(std::env::var_os("HOME"))
}

fn prefer_yaml_or_yml(dir: &Path, stem: &str) -> PathBuf {
    let yaml = dir.join(format!("{stem}.yaml"));
    let yml = dir.join(format!("{stem}.yml"));
    let yaml_missing = matches!(
        fs::symlink_metadata(&yaml),
        Err(ref e) if e.kind() == std::io::ErrorKind::NotFound
    );
    let yml_present = !matches!(
        fs::symlink_metadata(&yml),
        Err(ref e) if e.kind() == std::io::ErrorKind::NotFound
    );
    if yaml_missing && yml_present {
        yml
    } else {
        yaml
    }
}

/// Returns the system-wide machine configuration path (`/etc/runtree/config.yaml`,
/// falling back to `/etc/runtree/config.yml` when `.yaml` is absent and `.yml` exists).
pub fn system_machine_config_path() -> PathBuf {
    prefer_yaml_or_yml(Path::new("/etc/runtree"), "config")
}

/// Returns the user-wide machine configuration path (`$HOME/.runtree/config.yaml`,
/// falling back to `.yml` when `.yaml` is absent and `.yml` exists).
///
/// Intentionally independent of `RUNTREE_HOME`, `RUNTREE_DAEMON_SOCKET`, and `--state-dir`.
pub fn user_machine_config_path() -> Option<PathBuf> {
    let home = current_home_dir()?;
    Some(prefer_yaml_or_yml(&home.join(".runtree"), "config"))
}

/// Expands a leading `~` or `~/...` against the current user's home directory.
/// Leaves non-tilde paths untouched.
pub fn expand_tilde_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "~" {
        if let Some(home) = current_home_dir() {
            return home.to_string_lossy().to_string();
        }
        return trimmed.to_string();
    }
    if let Some(rest) = trimmed.strip_prefix("~/")
        && let Some(home) = current_home_dir()
    {
        return home.join(rest).to_string_lossy().to_string();
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsl_drvfs_detection_requires_wsl_and_single_letter_drive() {
        assert!(is_wsl_drvfs_path_with(
            Path::new("/mnt/c/Users/dev/.runtree/daemon.sock"),
            true
        ));
        assert!(is_wsl_drvfs_path_with(Path::new("/mnt/D/state"), true));
        assert!(!is_wsl_drvfs_path_with(
            Path::new("/mnt/c/Users/dev/.runtree/daemon.sock"),
            false
        ));
        assert!(!is_wsl_drvfs_path_with(
            Path::new("/mnt/wslg/runtime/daemon.sock"),
            true
        ));
        assert!(!is_wsl_drvfs_path_with(
            Path::new("/home/dev/.runtree/daemon.sock"),
            true
        ));
    }

    #[test]
    fn short_fallback_socket_is_deterministic_and_distinct_per_state_dir() {
        let a = short_fallback_socket_path_with(
            Path::new("/tmp/very/deep/state/dir/a"),
            None,
            1000,
            false,
        );
        let a2 = short_fallback_socket_path_with(
            Path::new("/tmp/very/deep/state/dir/a"),
            None,
            1000,
            false,
        );
        let b = short_fallback_socket_path_with(
            Path::new("/tmp/very/deep/state/dir/b"),
            None,
            1000,
            false,
        );
        assert_eq!(a, a2);
        assert_ne!(a, b);
        assert!(a.starts_with("/tmp/rt-1000"));
        assert!(
            a.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("d-") && n.ends_with(".sock"))
        );
        assert!(std::os::unix::net::SocketAddr::from_pathname(&a).is_ok());

        let wsl_xdg = short_fallback_socket_path_with(
            Path::new("/mnt/c/Users/dev/.runtree"),
            Some(Path::new("/mnt/c/tmp")),
            1000,
            true,
        );
        assert!(wsl_xdg.starts_with("/tmp/rt-1000"));
    }

    #[test]
    fn machine_config_paths_prefer_yaml_fallback_to_yml_and_ignore_state_dir() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_dir = dir.path().join(".runtree");
        fs::create_dir_all(&cfg_dir).unwrap();

        // Neither exists -> defaults to `.yaml`
        assert_eq!(
            prefer_yaml_or_yml(&cfg_dir, "config"),
            cfg_dir.join("config.yaml")
        );
        // Only `.yml` exists -> selects `.yml`
        fs::write(cfg_dir.join("config.yml"), "{}\n").unwrap();
        assert_eq!(
            prefer_yaml_or_yml(&cfg_dir, "config"),
            cfg_dir.join("config.yml")
        );
        // Both exist -> `.yaml` wins
        fs::write(cfg_dir.join("config.yaml"), "{}\n").unwrap();
        assert_eq!(
            prefer_yaml_or_yml(&cfg_dir, "config"),
            cfg_dir.join("config.yaml")
        );

        // `user_machine_config_path()` is intentionally independent of `with_test_home` / `RUNTREE_HOME`
        let custom_state = dir.path().join("custom-state");
        let outside = user_machine_config_path();
        with_test_home(&custom_state, || {
            assert_eq!(runtree_home_dir().unwrap(), custom_state);
            assert_eq!(user_machine_config_path(), outside);
        });
    }

    #[test]
    fn current_home_dir_from_rejects_empty_and_relative_home() {
        assert_eq!(current_home_dir_from(Some("".into())), None);
        assert_eq!(current_home_dir_from(Some(".".into())), None);
        assert_eq!(current_home_dir_from(Some("relative/home".into())), None);
        assert_eq!(
            current_home_dir_from(Some("/home/dev".into())),
            Some(PathBuf::from("/home/dev"))
        );
    }
}
