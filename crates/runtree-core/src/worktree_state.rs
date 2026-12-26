use nix::fcntl::{Flock, FlockArg};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::sync::atomic::{AtomicU64, Ordering};

use runtree_protocol::{AgentOrigin, ExitCode, RuntreeError, RuntreeResult};

use crate::paths::{
    ensure_secure_dir, runtree_home_dir, worktree_lock_path, worktree_stamp_path,
    worktrees_state_dir,
};

static WORKTREE_STATE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Computes a deterministic 64-bit FNV-1a hex digest (`16` lowercase hex chars).
pub fn fnv1a64_hex(input: &str) -> String {
    fnv1a64_bytes_hex(input.as_bytes())
}

/// Computes a deterministic 64-bit FNV-1a hex digest over raw bytes (`16` lowercase hex chars).
pub fn fnv1a64_bytes_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Out-of-tree worktree cleanup metadata record stored under `~/.runtree/worktrees/<hash>.json`.
/// Never creates files inside the git repository.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeStateRecord {
    pub worktree_path: String,
    pub repo_root: String,
    pub worktree_slug: String,
    pub db_slug: String,
    pub slot: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<AgentOrigin>,
}

/// RAII exclusive OS file lock for serializing concurrent hydration on a single worktree path.
pub struct WorktreeLockGuard {
    _flock: Flock<File>,
}

/// Acquires a blocking exclusive `flock` on `~/.runtree/worktrees/<hash>.lock`.
pub fn acquire_worktree_lock(worktree_path: &str) -> RuntreeResult<WorktreeLockGuard> {
    let home = runtree_home_dir()?;
    ensure_secure_dir(&home)?;
    let dir = worktrees_state_dir()?;
    ensure_secure_dir(&dir)?;

    let hash = fnv1a64_hex(worktree_path);
    let lock_path = worktree_lock_path(&hash)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| {
            RuntreeError::new(
                "WORKTREE_LOCK_ERROR",
                format!(
                    "Failed opening worktree lockfile {}: {e}",
                    lock_path.display()
                ),
                ExitCode::GeneralError,
            )
        })?;
    fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600)).map_err(|e| {
        RuntreeError::new(
            "WORKTREE_LOCK_ERROR",
            format!(
                "Failed setting permissions on worktree lockfile {}: {e}",
                lock_path.display()
            ),
            ExitCode::GeneralError,
        )
    })?;
    let flock = Flock::lock(file, FlockArg::LockExclusive).map_err(|(_, e)| {
        RuntreeError::new(
            "WORKTREE_LOCK_ERROR",
            format!(
                "Failed locking worktree lockfile {}: {e}",
                lock_path.display()
            ),
            ExitCode::GeneralError,
        )
    })?;
    Ok(WorktreeLockGuard { _flock: flock })
}

pub fn load_worktree_state(worktree_path: &str) -> Option<WorktreeStateRecord> {
    let hash = fnv1a64_hex(worktree_path);
    let path = worktree_stamp_path(&hash).ok()?;
    let content = fs::read_to_string(path).ok()?;
    serde_json::from_str::<WorktreeStateRecord>(&content).ok()
}

pub fn save_worktree_state(record: &WorktreeStateRecord) -> RuntreeResult<()> {
    let home = runtree_home_dir()?;
    ensure_secure_dir(&home)?;
    let dir = worktrees_state_dir()?;
    ensure_secure_dir(&dir)?;

    let hash = fnv1a64_hex(&record.worktree_path);
    let path = worktree_stamp_path(&hash)?;
    let seq = WORKTREE_STATE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
    let json = serde_json::to_string_pretty(record).map_err(|e| {
        RuntreeError::new(
            "WORKTREE_STATE_ERROR",
            format!("Failed to serialize worktree state: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    let mut tmp_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| {
            RuntreeError::new(
                "WORKTREE_STATE_ERROR",
                format!("Failed creating temp worktree state {}: {e}", tmp.display()),
                ExitCode::GeneralError,
            )
        })?;
    if let Err(e) = tmp_file.write_all(json.as_bytes()) {
        drop(tmp_file);
        let _ = fs::remove_file(&tmp);
        return Err(RuntreeError::new(
            "WORKTREE_STATE_ERROR",
            format!("Failed writing temp worktree state {}: {e}", tmp.display()),
            ExitCode::GeneralError,
        ));
    }
    if let Err(e) = tmp_file.set_permissions(fs::Permissions::from_mode(0o600)) {
        drop(tmp_file);
        let _ = fs::remove_file(&tmp);
        return Err(RuntreeError::new(
            "WORKTREE_STATE_ERROR",
            format!(
                "Failed setting permissions on temp worktree state {}: {e}",
                tmp.display()
            ),
            ExitCode::GeneralError,
        ));
    }
    drop(tmp_file);
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        RuntreeError::new(
            "WORKTREE_STATE_ERROR",
            format!("Failed committing worktree state {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
    })?;
    Ok(())
}

pub fn remove_worktree_state(worktree_path: &str) {
    let hash = fnv1a64_hex(worktree_path);
    if let Ok(stamp) = worktree_stamp_path(&hash) {
        let _ = fs::remove_file(stamp);
    }
    if let Ok(lock) = worktree_lock_path(&hash)
        && let Ok(file) = OpenOptions::new().read(true).write(true).open(&lock)
        && let Ok(_guard) = Flock::lock(file, FlockArg::LockExclusiveNonblock)
    {
        let _ = fs::remove_file(lock);
    }
}

pub fn list_all_worktree_states() -> Vec<WorktreeStateRecord> {
    let Ok(dir) = worktrees_state_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(content) = fs::read_to_string(&path)
            && let Ok(rec) = serde_json::from_str::<WorktreeStateRecord>(&content)
        {
            records.push(rec);
        }
    }
    records.sort_by(|a, b| a.worktree_slug.cmp(&b.worktree_slug));
    records
}

pub fn list_worktree_states_for_repo(repo_root: &str) -> Vec<WorktreeStateRecord> {
    list_all_worktree_states()
        .into_iter()
        .filter(|r| r.repo_root == repo_root)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::with_test_home;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn concurrent_save_worktree_state_avoids_tmp_collision_and_sets_secure_modes() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let home = tmp.path().join("runtree-home");

        let mut handles = Vec::new();
        for slot in 0..8u32 {
            let home = home.clone();
            handles.push(std::thread::spawn(move || {
                with_test_home(&home, || {
                    for _ in 0..10 {
                        let rec = WorktreeStateRecord {
                            worktree_path: "/tmp/repo/wt-shared".into(),
                            repo_root: "/tmp/repo".into(),
                            worktree_slug: "wt-shared".into(),
                            db_slug: "wt_shared".into(),
                            slot,
                            config_path: None,
                            origin: None,
                        };
                        save_worktree_state(&rec).expect("save_worktree_state");
                    }
                });
            }));
        }
        for handle in handles {
            handle.join().expect("thread join");
        }

        with_test_home(&home, || {
            let _lock = acquire_worktree_lock("/tmp/repo/wt-shared").expect("acquire lock");
            let loaded = load_worktree_state("/tmp/repo/wt-shared").expect("loaded state");
            assert_eq!(loaded.worktree_slug, "wt-shared");

            let home_mode = fs::metadata(&home).expect("home meta").mode() & 0o777;
            assert_eq!(home_mode, 0o700);
            let wt_dir = worktrees_state_dir().expect("wt dir");
            let wt_dir_mode = fs::metadata(&wt_dir).expect("wt dir meta").mode() & 0o777;
            assert_eq!(wt_dir_mode, 0o700);

            let hash = fnv1a64_hex("/tmp/repo/wt-shared");
            let stamp_path = worktree_stamp_path(&hash).expect("stamp path");
            let stamp_mode = fs::metadata(&stamp_path).expect("stamp meta").mode() & 0o777;
            assert_eq!(stamp_mode, 0o600);

            let lock_path = worktree_lock_path(&hash).expect("lock path");
            let lock_mode = fs::metadata(&lock_path).expect("lock meta").mode() & 0o777;
            assert_eq!(lock_mode, 0o600);

            // Confirm no leftover `.tmp.*` files remain.
            let leftovers: Vec<_> = fs::read_dir(&wt_dir)
                .expect("read_dir")
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
                .collect();
            assert!(
                leftovers.is_empty(),
                "expected no leftover temp files: {leftovers:?}"
            );
        });
    }
}
