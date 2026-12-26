//! Short ephemeral state directory (`rt-eph-<rand>`) and private daemon lifecycle.

use std::fs::{self, DirBuilder};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::process::Command;

use runtree_daemon::client::DaemonClient;
use runtree_daemon::subreaper::{pid_is_alive, signal_pid_kill, signal_process_group_kill};
use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};

const MAX_SHORT_XDG_DIR_LEN: usize = 24;
const MAX_EPHEMERAL_STATE_DIR_LEN: usize = 45;

/// RAII guard for a short `0o700` ephemeral state directory (`rt-eph-<rand>`).
pub(crate) struct EphemeralStateDir {
    path: PathBuf,
}

static EPHEMERAL_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

impl EphemeralStateDir {
    pub(crate) fn create() -> RuntreeResult<Self> {
        let xdg = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let base = select_short_temp_base_dir(xdg.as_deref());
        match Self::create_in(&base) {
            Ok(dir) => Ok(dir),
            Err(_) if base != Path::new("/tmp") => Self::create_in(Path::new("/tmp")),
            Err(err) => Err(err),
        }
    }

    pub(super) fn create_in(base: &Path) -> RuntreeResult<Self> {
        let pid = std::process::id() as u64;
        for attempt in 0..64u64 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            let seq = EPHEMERAL_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
            // SplitMix64 avalanche for short 8-hex collision-resistant suffix.
            let mut z = nanos
                .wrapping_add(pid.wrapping_mul(0x9E37_79B9_7F4A_7C15))
                .wrapping_add(seq.wrapping_mul(0xBF58_476D_1CE4_E5B9))
                .wrapping_add(attempt);
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            let suffix = (z ^ (z >> 31)) as u32;
            let candidate = base.join(format!("rt-eph-{suffix:08x}"));
            if candidate.as_os_str().len() >= MAX_EPHEMERAL_STATE_DIR_LEN {
                return Err(RuntreeError::new(
                    "EPHEMERAL_STATE_DIR_TOO_LONG",
                    format!(
                        "Ephemeral state directory path exceeds {} bytes: {}",
                        MAX_EPHEMERAL_STATE_DIR_LEN,
                        candidate.display()
                    ),
                    ExitCode::GeneralError,
                ));
            }
            match DirBuilder::new().mode(0o700).create(&candidate) {
                Ok(()) => {
                    if let Err(e) =
                        fs::set_permissions(&candidate, fs::Permissions::from_mode(0o700))
                    {
                        let _ = fs::remove_dir(&candidate);
                        return Err(RuntreeError::new(
                            "EPHEMERAL_STATE_DIR_FAILED",
                            format!(
                                "Failed securing ephemeral state directory {}: {e}",
                                candidate.display()
                            ),
                            ExitCode::GeneralError,
                        ));
                    }
                    return Ok(Self { path: candidate });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(RuntreeError::new(
                        "EPHEMERAL_STATE_DIR_FAILED",
                        format!(
                            "Failed creating ephemeral state directory {}: {e}",
                            candidate.display()
                        ),
                        ExitCode::GeneralError,
                    )
                    .with_hint("Ensure `/tmp` or `XDG_RUNTIME_DIR` is writable."));
                }
            }
        }
        Err(RuntreeError::new(
            "EPHEMERAL_STATE_DIR_FAILED",
            "Unable to allocate unique ephemeral state directory after 64 attempts",
            ExitCode::GeneralError,
        ))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for EphemeralStateDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Chooses a short writable base directory for `rt-eph-<rand>` so the Unix domain socket
/// path stays well under macOS's 104-byte `SUN_LEN` limit.
pub(super) fn select_short_temp_base_dir(xdg_runtime_dir: Option<&Path>) -> PathBuf {
    if let Some(xdg) = xdg_runtime_dir
        && xdg.is_absolute()
        && xdg.as_os_str().len() <= MAX_SHORT_XDG_DIR_LEN
        && !runtree_core::paths::is_wsl_drvfs_path(xdg)
        && runtree_core::paths::is_owned_non_symlink_dir(xdg)
        && let Ok(meta) = fs::symlink_metadata(xdg)
        && (meta.mode() & 0o022) == 0
        && is_writable_dir(xdg, meta.mode())
    {
        return xdg.to_path_buf();
    }
    PathBuf::from("/tmp")
}

fn is_writable_dir(dir: &Path, mode: u32) -> bool {
    // Check basic write/exec bits and verify with a non-mutating metadata lookup.
    // Final writeability is enforced by `DirBuilder::create` with fallback to `/tmp`.
    if (mode & 0o300) != 0o300 {
        return false;
    }
    fs::read_dir(dir).is_ok()
}

pub(super) struct EphemeralDaemon {
    child: tokio::process::Child,
    pid: Option<u32>,
}

impl EphemeralDaemon {
    pub(super) async fn spawn(state_dir: &Path) -> RuntreeResult<Self> {
        let exe = std::env::current_exe().map_err(|e| {
            RuntreeError::new(
                "EXE_NOT_FOUND",
                format!("Failed locating current runtree binary: {e}"),
                ExitCode::GeneralError,
            )
        })?;

        let mut cmd = Command::new(exe);
        cmd.env_clear();
        for key in [
            "HOME",
            "PATH",
            "SHELL",
            "TMPDIR",
            "LANG",
            "SSL_CERT_FILE",
            "XDG_RUNTIME_DIR",
            "WSL_DISTRO_NAME",
            "WSL_INTEROP",
            "RUNTREE_DAEMON_TELEMETRY_MS",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd.env("RUNTREE_HOME", state_dir);
        cmd.env("RUNTREE_SUBREAPER", "1");
        cmd.env("RUNTREE_DAEMON_IDLE_TIMEOUT_SECS", "0");
        cmd.arg("__daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            RuntreeError::new(
                "DAEMON_SPAWN_FAILED",
                format!("Failed spawning ephemeral runtree daemon: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        let pid = child.id();

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(RuntreeError::new(
                    "DAEMON_START_FAILED",
                    format!("Ephemeral runtree daemon exited early with status {status}"),
                    ExitCode::GeneralError,
                ));
            }
            if let Ok(Some(mut client)) = DaemonClient::try_connect().await
                && client.ping().await.is_ok()
            {
                return Ok(Self { child, pid });
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }

        if let Some(p) = pid {
            signal_process_group_kill(p);
            signal_pid_kill(p);
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
        Err(RuntreeError::new(
            "DAEMON_START_TIMEOUT",
            format!(
                "Timed out waiting for ephemeral runtree daemon in {}",
                state_dir.display()
            ),
            ExitCode::GeneralError,
        ))
    }

    pub(super) async fn shutdown(mut self, deadline: tokio::time::Instant) {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining >= Duration::from_millis(50) {
            let connect_budget = remaining.min(Duration::from_millis(200));
            if let Ok(Ok(Some(mut client))) =
                tokio::time::timeout(connect_budget, DaemonClient::try_connect()).await
            {
                let rpc_budget = deadline.saturating_duration_since(tokio::time::Instant::now());
                if !rpc_budget.is_zero() {
                    let _ = tokio::time::timeout(rpc_budget, client.shutdown()).await;
                }
            }
        }

        let wait_budget = deadline.saturating_duration_since(tokio::time::Instant::now());
        let exited = if wait_budget.is_zero() {
            matches!(self.child.try_wait(), Ok(Some(_)))
        } else {
            matches!(
                tokio::time::timeout(wait_budget, self.child.wait()).await,
                Ok(Ok(_))
            )
        };
        if !exited {
            if let Some(pid) = self.pid
                && pid_is_alive(pid)
            {
                signal_process_group_kill(pid);
                signal_pid_kill(pid);
            }
            let _ = self.child.kill().await;
            let _ = tokio::time::timeout(Duration::from_millis(150), self.child.wait()).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_temp_dir_selection_and_raii_cleanup() {
        // Missing or long XDG_RUNTIME_DIR falls back to /tmp.
        assert_eq!(select_short_temp_base_dir(None), PathBuf::from("/tmp"));
        let long_xdg = PathBuf::from("/tmp/this-xdg-runtime-dir-path-is-much-too-long");
        assert_eq!(
            select_short_temp_base_dir(Some(&long_xdg)),
            PathBuf::from("/tmp")
        );
        // Short writable existing directory is accepted.
        let short_base = EphemeralStateDir::create_in(Path::new("/tmp")).unwrap();
        let created_path = short_base.path().to_path_buf();
        assert!(created_path.exists());
        assert!(
            created_path.as_os_str().len() < MAX_EPHEMERAL_STATE_DIR_LEN,
            "path too long: {}",
            created_path.display()
        );
        let mode = fs::metadata(&created_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        // Verify socket path fits comfortably inside macOS's 104-byte SUN_LEN limit.
        let sock = created_path.join("daemon.sock");
        assert!(sock.as_os_str().len() < 100);
        drop(short_base);
        assert!(!created_path.exists(), "RAII drop must remove temp dir");
    }

    #[test]
    fn short_temp_base_dir_rejects_group_or_world_writable_xdg() {
        let dir = EphemeralStateDir::create_in(Path::new("/tmp")).unwrap();
        let path = dir.path().to_path_buf();
        assert_eq!(select_short_temp_base_dir(Some(&path)), path);

        // Group/world-writable directory must be rejected in favor of /tmp.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(
            select_short_temp_base_dir(Some(&path)),
            PathBuf::from("/tmp")
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
}
