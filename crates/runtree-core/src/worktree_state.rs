use chrono::Utc;
use nix::fcntl::{Flock, FlockArg};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use runtree_protocol::{AgentOrigin, ExitCode, RuntreeError, RuntreeResult, WorktreeHooksConfig};

use crate::paths::{
    ensure_secure_dir, runtree_home_dir, worktree_lock_path, worktree_stamp_path,
    worktrees_state_dir,
};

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

/// Computes deterministic per-file FNV-1a digests (`rel_path -> "present:<len>:<hex>" | "absent"`)
/// for a list of repo-relative input paths inside `wt_dir`, along with a combined aggregate digest.
/// Creating, modifying, or deleting any watched file immediately alters its digest.
pub fn hash_worktree_input_files(
    wt_dir: &Path,
    rel_paths: &[String],
) -> (String, BTreeMap<String, String>) {
    let mut per_file = BTreeMap::new();
    for raw in rel_paths {
        let rel = raw.trim().trim_start_matches("./").to_string();
        if rel.is_empty() || per_file.contains_key(&rel) {
            continue;
        }
        let full = wt_dir.join(&rel);
        let digest = match fs::read(&full) {
            Ok(bytes) => format!("present:{}:{}", bytes.len(), fnv1a64_bytes_hex(&bytes)),
            Err(_) => "absent".to_string(),
        };
        per_file.insert(rel, digest);
    }
    let mut combined = String::new();
    for (k, v) in &per_file {
        combined.push_str(k);
        combined.push('=');
        combined.push_str(v);
        combined.push('\n');
    }
    (format!("fnv1a64:{}", fnv1a64_hex(&combined)), per_file)
}

/// Computes a stable hash of only the worktree hydration configuration (and optional `.worktreeinclude`
/// file contents) so unrelated edits to services/links do not spuriously re-run `postCreate`.
pub fn compute_worktree_config_hash(
    worktree_cfg: &WorktreeHooksConfig,
    worktreeinclude_content: Option<&str>,
) -> String {
    let serialized = serde_json::to_string(worktree_cfg).unwrap_or_default();
    let combined = match worktreeinclude_content {
        Some(inc) => format!("{serialized}\n--worktreeinclude--\n{inc}"),
        None => serialized,
    };
    format!("fnv1a64:{}", fnv1a64_hex(&combined))
}

/// Out-of-tree hydration stamp and worktree metadata record stored under `~/.runtree/worktrees/<hash>.json`.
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
    pub worktree_config_hash: String,
    /// `"ready"` | `"failed"` | `"registered"`
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copied: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cloned: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clone_skipped_unsupported: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symlinked: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_existing: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post_create_ran: Vec<String>,
    /// Per-hook composite hash (`"<idx>:<raw_cmd>" -> "fnv1a64:..."`) covering effective command + input digests.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_create_hashes: BTreeMap<String, String>,
    /// Per-hook per-input file digests (`"<idx>:<raw_cmd>" -> { "<rel_path>": "present:..." | "absent" }`)
    /// so `runtree` can report the exact changed lockfile/config path(s) when re-running a hook.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_create_input_hashes: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl WorktreeStateRecord {
    pub fn now_rfc3339() -> String {
        Utc::now().to_rfc3339()
    }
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
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|e| {
            RuntreeError::new(
                "WORKTREE_LOCK_ERROR",
                format!("Failed opening worktree lockfile {}: {e}", lock_path.display()),
                ExitCode::GeneralError,
            )
        })?;
    let _ = fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600));
    let flock = Flock::lock(file, FlockArg::LockExclusive).map_err(|(_, e)| {
        RuntreeError::new(
            "WORKTREE_LOCK_ERROR",
            format!("Failed locking worktree lockfile {}: {e}", lock_path.display()),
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
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let json = serde_json::to_string_pretty(record).map_err(|e| {
        RuntreeError::new(
            "WORKTREE_STATE_ERROR",
            format!("Failed to serialize worktree state: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    fs::write(&tmp, json).map_err(|e| {
        RuntreeError::new(
            "WORKTREE_STATE_ERROR",
            format!("Failed writing temp worktree state {}: {e}", tmp.display()),
            ExitCode::GeneralError,
        )
    })?;
    let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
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
    if let Ok(lock) = worktree_lock_path(&hash) {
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
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(rec) = serde_json::from_str::<WorktreeStateRecord>(&content) {
                records.push(rec);
            }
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
