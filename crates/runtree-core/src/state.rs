use nix::fcntl::{Flock, FlockArg};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::sync::atomic::{AtomicU64, Ordering};

use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};

use crate::paths::{ensure_secure_dir, runtree_home_dir, state_file_path};

static STATE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct StateLockGuard {
    _flock: Flock<File>,
}

fn acquire_state_lock() -> RuntreeResult<StateLockGuard> {
    let home = runtree_home_dir()?;
    ensure_secure_dir(&home)?;
    let lock_path = home.join("state.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| {
            RuntreeError::new(
                "STATE_LOCK_ERROR",
                format!("Failed opening state lockfile {}: {e}", lock_path.display()),
                ExitCode::GeneralError,
            )
        })?;
    fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600)).map_err(|e| {
        RuntreeError::new(
            "STATE_LOCK_ERROR",
            format!(
                "Failed setting permissions on state lockfile {}: {e}",
                lock_path.display()
            ),
            ExitCode::GeneralError,
        )
    })?;
    let flock = Flock::lock(file, FlockArg::LockExclusive).map_err(|(_, e)| {
        RuntreeError::new(
            "STATE_LOCK_ERROR",
            format!("Failed locking state lockfile {}: {e}", lock_path.display()),
            ExitCode::GeneralError,
        )
    })?;
    Ok(StateLockGuard { _flock: flock })
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SharedRefState {
    /// Map of `<repoRoot>::<environment>::<serviceId>` to immutable run IDs.
    #[serde(default)]
    pub shared_owners: BTreeMap<String, Vec<String>>,
    /// The launching pane only records the first worktree. Track each owner's
    /// path separately so a shared-only checkout can be reconciled too.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shared_owner_paths: BTreeMap<String, BTreeMap<String, String>>,
    /// Map of `<repoRoot>` -> (`<worktreeSlug>` -> stable numeric worktree slot `1, 2, ...`). Main worktree is always `0`.
    #[serde(default)]
    pub worktree_slots: BTreeMap<String, BTreeMap<String, u32>>,
}

pub fn shared_service_key(repo_root: &str, env_name: &str, service_id: &str) -> String {
    format!("{repo_root}::{env_name}::{service_id}")
}

pub fn load_shared_state() -> RuntreeResult<SharedRefState> {
    let path = state_file_path()?;
    if !path.exists() {
        return Ok(SharedRefState::default());
    }
    let content = fs::read_to_string(&path).map_err(|e| {
        RuntreeError::new(
            "STATE_READ_ERROR",
            format!("Failed to read state file {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
    })?;
    serde_json::from_str(&content).map_err(|e| {
        RuntreeError::new(
            "STATE_READ_ERROR",
            format!("Invalid state file {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
        .with_hint("Repair or restore the state file before changing shared services.")
    })
}

pub fn save_shared_state(state: &SharedRefState) -> RuntreeResult<()> {
    let home = runtree_home_dir()?;
    ensure_secure_dir(&home)?;
    let path = state_file_path()?;
    let seq = STATE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
    let json = serde_json::to_string_pretty(state).map_err(|e| {
        RuntreeError::new(
            "STATE_WRITE_ERROR",
            format!("Failed to serialize state: {e}"),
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
                "STATE_WRITE_ERROR",
                format!("Failed to create temp state file: {e}"),
                ExitCode::GeneralError,
            )
        })?;
    if let Err(e) = tmp_file.write_all(json.as_bytes()) {
        drop(tmp_file);
        let _ = fs::remove_file(&tmp);
        return Err(RuntreeError::new(
            "STATE_WRITE_ERROR",
            format!("Failed to write temp state file: {e}"),
            ExitCode::GeneralError,
        ));
    }
    if let Err(e) = tmp_file.set_permissions(fs::Permissions::from_mode(0o600)) {
        drop(tmp_file);
        let _ = fs::remove_file(&tmp);
        return Err(RuntreeError::new(
            "STATE_WRITE_ERROR",
            format!("Failed setting permissions on temp state file: {e}"),
            ExitCode::GeneralError,
        ));
    }
    drop(tmp_file);
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        RuntreeError::new(
            "STATE_WRITE_ERROR",
            format!("Failed to commit state file: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    Ok(())
}

/// Returns true only for a new reference, so rollback never removes an earlier claim.
pub fn register_shared_owner(
    repo_root: &str,
    env_name: &str,
    service_id: &str,
    owner: &str,
    worktree_path: &str,
) -> RuntreeResult<bool> {
    let _lock = acquire_state_lock()?;
    let mut state = load_shared_state()?;
    let key = shared_service_key(repo_root, env_name, service_id);
    state
        .shared_owner_paths
        .entry(key.clone())
        .or_default()
        .insert(owner.into(), worktree_path.into());
    let owners = state.shared_owners.entry(key).or_default();
    let added = !owners.iter().any(|o| o == owner);
    if added {
        owners.push(owner.to_string());
        owners.sort();
    }
    save_shared_state(&state)?;
    Ok(added)
}

/// Removes `owner` from the shared service ref-count and returns the remaining owners.
pub fn release_shared_owner(
    repo_root: &str,
    env_name: &str,
    service_id: &str,
    owner: &str,
) -> RuntreeResult<Vec<String>> {
    let _lock = acquire_state_lock()?;
    let mut state = load_shared_state()?;
    let key = shared_service_key(repo_root, env_name, service_id);
    if let Some(paths) = state.shared_owner_paths.get_mut(&key) {
        paths.remove(owner);
        if paths.is_empty() {
            state.shared_owner_paths.remove(&key);
        }
    }
    let remaining = if let Some(owners) = state.shared_owners.get_mut(&key) {
        owners.retain(|o| o != owner);
        let rem = owners.clone();
        if owners.is_empty() {
            state.shared_owners.remove(&key);
        }
        rem
    } else {
        Vec::new()
    };
    save_shared_state(&state)?;
    Ok(remaining)
}

/// A new daemon has no surviving managed PTYs. Preserve persistent worktree
/// slots, but never let references to a previous daemon keep a new PTY alive.
pub fn reset_daemon_owners() -> RuntreeResult<()> {
    if !state_file_path()?.exists() {
        return Ok(());
    }
    let _lock = acquire_state_lock()?;
    let mut state = load_shared_state()?;
    if !state.shared_owners.is_empty() || !state.shared_owner_paths.is_empty() {
        state.shared_owners.clear();
        state.shared_owner_paths.clear();
        save_shared_state(&state)?;
    }
    Ok(())
}

/// Returns a stable numeric slot for `(repo_root, worktree_slug)`.
/// The main worktree always has slot `0`; secondary worktrees receive the lowest available positive
/// integer (`1, 2, ...`) persisted in `~/.runtree/state.json`. Falls back deterministically if the
/// state file is not writable (e.g. read-only sandbox).
pub fn get_or_assign_worktree_slot(repo_root: &str, slug: &str, is_main: bool) -> u32 {
    if is_main {
        return 0;
    }
    if let Ok(_lock) = acquire_state_lock() {
        if let Ok(mut state) = load_shared_state() {
            let repo_slots = state
                .worktree_slots
                .entry(repo_root.to_string())
                .or_default();
            if let Some(&existing) = repo_slots.get(slug) {
                return existing;
            }
            let used: std::collections::BTreeSet<u32> = repo_slots.values().copied().collect();
            let next = (1u32..).find(|n| !used.contains(n)).unwrap_or(1);
            repo_slots.insert(slug.to_string(), next);
            if save_shared_state(&state).is_ok() {
                return next;
            }
        }
    } else if let Ok(state) = load_shared_state()
        && let Some(&existing) = state
            .worktree_slots
            .get(repo_root)
            .and_then(|m| m.get(slug))
    {
        return existing;
    }
    // Deterministic fallback in read-only environments (1..=99)
    let mut hash: u32 = 2166136261;
    for b in slug.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    (hash % 99) + 1
}

/// Releases the persisted numeric slot when a worktree is removed via `runtree wt rm` or `runtree wt gc`.
pub fn release_worktree_slot(repo_root: &str, slug: &str) {
    let Ok(_lock) = acquire_state_lock() else {
        return;
    };
    if let Ok(mut state) = load_shared_state()
        && let Some(repo_slots) = state.worktree_slots.get_mut(repo_root)
    {
        repo_slots.remove(slug);
        if repo_slots.is_empty() {
            state.worktree_slots.remove(repo_root);
        }
        let _ = save_shared_state(&state);
    }
}

/// Returns all persisted numeric slots for `repo_root` (`slug -> slot`).
pub fn list_worktree_slots_for_repo(repo_root: &str) -> BTreeMap<String, u32> {
    load_shared_state()
        .ok()
        .and_then(|s| s.worktree_slots.get(repo_root).cloned())
        .unwrap_or_default()
}

/// Removes owners for this exact checkout from shared services belonging to `repo_root`,
/// returning `(env_name, service_id, remaining_owners)` for each shared service affected.
pub fn release_all_shared_owners_for_worktree(
    repo_root: &str,
    worktree_path: &str,
) -> RuntreeResult<Vec<(String, String, Vec<String>)>> {
    let _lock = acquire_state_lock()?;
    let mut state = load_shared_state()?;
    let prefix = format!("{repo_root}::");
    let mut affected = Vec::new();
    let mut keys_to_remove = Vec::new();

    for (key, owners) in state.shared_owners.iter_mut() {
        let Some(rest) = key.strip_prefix(&prefix) else {
            continue;
        };
        let Some((env_name, service_id)) = rest.split_once("::").filter(|(_, s)| !s.contains("::"))
        else {
            continue;
        };
        let Some(paths) = state.shared_owner_paths.get_mut(key) else {
            continue;
        };
        let before = owners.len();
        owners.retain(|o| {
            if paths.get(o).is_none_or(|path| path != worktree_path) {
                return true;
            }
            paths.remove(o);
            false
        });
        if owners.len() != before {
            let remaining = owners.clone();
            if owners.is_empty() {
                keys_to_remove.push(key.clone());
            }
            affected.push((env_name.to_string(), service_id.to_string(), remaining));
        }
    }

    for key in keys_to_remove {
        state.shared_owners.remove(&key);
        state.shared_owner_paths.remove(&key);
    }
    if !affected.is_empty() {
        save_shared_state(&state)?;
    }
    Ok(affected)
}
