use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use runtree_protocol::{
    ConfirmMode, ExitCode, MachineConfig, MachineRoutingDefaults, OpenPreferencesConfig,
    ProxyConfig, RuntreeError, RuntreeResult, parse_age_duration_secs,
};
use serde_json::Value;

#[cfg(test)]
struct TestMachineOverride {
    system_path: PathBuf,
    user_path: Option<PathBuf>,
    check_system_root_uid: bool,
}

#[cfg(test)]
std::thread_local! {
    static TEST_MACHINE_CONFIG_OVERRIDE: std::cell::RefCell<Option<TestMachineOverride>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn has_test_machine_config_override() -> bool {
    TEST_MACHINE_CONFIG_OVERRIDE.with(|slot| slot.borrow().is_some())
}

#[cfg(test)]
pub fn with_test_machine_config<F, R>(
    system_path: &Path,
    user_path: Option<&Path>,
    check_system_root_uid: bool,
    f: F,
) -> R
where
    F: FnOnce() -> R,
{
    let prev = TEST_MACHINE_CONFIG_OVERRIDE.with(|slot| {
        slot.borrow_mut().replace(TestMachineOverride {
            system_path: system_path.to_path_buf(),
            user_path: user_path.map(Path::to_path_buf),
            check_system_root_uid,
        })
    });
    struct Reset(Option<TestMachineOverride>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_MACHINE_CONFIG_OVERRIDE.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let _reset = Reset(prev);
    f()
}

/// Effective machine-wide configuration merged from optional `/etc/runtree/config.yaml`
/// and `$HOME/.runtree/config.yaml`.
#[derive(Debug, Clone)]
pub struct EffectiveMachineConfig {
    pub system_path: PathBuf,
    pub system_active: bool,
    pub user_path: Option<PathBuf>,
    pub user_active: bool,
    pub confirm_mode: ConfirmMode,
    pub confirm_mode_source: Option<String>,
    pub max_active_runs: Option<usize>,
    pub idle_timeout_secs: Option<u64>,
    pub allow_external_reuse: bool,
    pub worktree_base_dir: Option<String>,
    pub open: Option<OpenPreferencesConfig>,
    pub proxy: Option<ProxyConfig>,
    pub(crate) proxy_raw: Option<Value>,
    pub routing: MachineRoutingDefaults,
    pub warnings: Vec<String>,
}

impl Default for EffectiveMachineConfig {
    fn default() -> Self {
        Self {
            system_path: crate::paths::system_machine_config_path(),
            system_active: false,
            user_path: crate::paths::user_machine_config_path(),
            user_active: false,
            confirm_mode: ConfirmMode::AllowYes,
            confirm_mode_source: None,
            max_active_runs: None,
            idle_timeout_secs: None,
            allow_external_reuse: true,
            worktree_base_dir: None,
            open: None,
            proxy: None,
            proxy_raw: None,
            routing: MachineRoutingDefaults::default(),
            warnings: Vec::new(),
        }
    }
}

impl EffectiveMachineConfig {
    /// Returns active machine config file paths in discovery order (system first, then user).
    pub fn active_paths(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if self.system_active {
            out.push(self.system_path.clone());
        }
        if self.user_active
            && let Some(ref p) = self.user_path
        {
            out.push(p.clone());
        }
        out
    }
}

/// Deep-merges two optional `OpenPreferencesConfig` layers (`overlay` overrides `base` for
/// `schemes` and `apps` case-insensitively, and `trusted_schemes` are unioned in order without
/// case-insensitive duplicates).
pub(crate) fn merge_open_preferences(
    base: Option<OpenPreferencesConfig>,
    overlay: Option<OpenPreferencesConfig>,
) -> Option<OpenPreferencesConfig> {
    match (base, overlay) {
        (None, None) => None,
        (Some(b), None) => Some(b),
        (None, Some(o)) => Some(o),
        (Some(mut merged), Some(ov)) => {
            for (k, v) in ov.schemes {
                merged
                    .schemes
                    .retain(|existing, _| !existing.trim().eq_ignore_ascii_case(k.trim()));
                merged.schemes.insert(k, v);
            }
            for (k, v) in ov.apps {
                merged
                    .apps
                    .retain(|existing, _| !existing.trim().eq_ignore_ascii_case(k.trim()));
                merged.apps.insert(k, v);
            }
            for scheme in ov.trusted_schemes {
                if !merged
                    .trusted_schemes
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(&scheme))
                {
                    merged.trusted_schemes.push(scheme);
                }
            }
            Some(merged)
        }
    }
}

/// Field-level merge for raw `proxy` JSON objects across `/etc`, `$HOME`, and personal config.
/// Explicit `null` in `overlay` clears any lower-layer proxy configuration.
pub(crate) fn merge_proxy_raw(base: Option<Value>, overlay: Option<Value>) -> Option<Value> {
    match (base, overlay) {
        (base, None) => base,
        (_, Some(Value::Null)) => None,
        (None | Some(Value::Null), Some(ov)) => Some(ov),
        (Some(Value::Object(mut base_map)), Some(Value::Object(ov_map))) => {
            for (k, v) in ov_map {
                base_map.insert(k, v);
            }
            Some(Value::Object(base_map))
        }
        (_, Some(ov)) => Some(ov),
    }
}

struct ParsedMachineLayer {
    config: MachineConfig,
    proxy_raw: Option<Value>,
    open_explicit_null: bool,
}

fn sanitize_serde_error(err: &serde_json::Error) -> String {
    let msg = err.to_string();
    for prefix in ["invalid type: string \"", "invalid value: string \""] {
        if let Some(start) = msg.find(prefix) {
            let value_start = start + prefix.len();
            let rest = &msg[value_start..];
            let mut escaped = false;
            for (idx, ch) in rest.char_indices() {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    let before = &msg[..start + prefix.len() - 2];
                    let after = &rest[idx + 1..];
                    return format!("{before}{after}");
                }
            }
        }
    }
    msg
}

fn insecure_path_error(path: &Path, reason: &str, hint: &str) -> RuntreeError {
    RuntreeError::new(
        "INSECURE_PATH",
        format!("Unsafe machine config path {}: {reason}", path.display()),
        ExitCode::GeneralError,
    )
    .with_detail("path", path.to_string_lossy().into_owned().into())
    .with_hint(hint)
}

fn parse_and_validate_machine_yaml(
    path: &Path,
    content: &str,
) -> RuntreeResult<ParsedMachineLayer> {
    let mut raw = super::parse_yaml(content).map_err(|e| super::yaml_error(path, e))?;
    if raw.is_null() {
        raw = serde_json::json!({});
    }
    let path_str = path.to_string_lossy().into_owned();
    if !raw.is_object() {
        return Err(RuntreeError::new(
            "CONFIG_PARSE_ERROR",
            format!("{}: expected a YAML mapping", path.display()),
            ExitCode::InvalidArgs,
        )
        .with_detail("file", path_str.clone().into())
        .with_detail("path", path_str.into())
        .with_hint("Run `runtree docs --schema machine` to inspect the valid machine configuration format."));
    }
    let proxy_raw = raw.get("proxy").cloned();
    let open_explicit_null = raw.get("open").is_some_and(Value::is_null);
    let cfg: MachineConfig = serde_json::from_value(raw).map_err(|e| {
        RuntreeError::new(
            "CONFIG_INVALID",
            format!("{}: {}", path.display(), sanitize_serde_error(&e)),
            ExitCode::InvalidArgs,
        )
        .with_detail("file", path_str.clone().into())
        .with_detail("path", path_str.clone().into())
        .with_hint(
            "Run `runtree docs --schema machine` to inspect the valid machine configuration format.",
        )
    })?;
    cfg.validate().map_err(|mut err| {
        err.message = format!("{}: {}", path.display(), err.message);
        if err.details.as_ref().and_then(|d| d.get("file")).is_none() {
            err = err.with_detail("file", path_str.clone().into());
        }
        if err.details.as_ref().and_then(|d| d.get("path")).is_none() {
            err = err.with_detail("path", path_str.into());
        }
        err
    })?;
    Ok(ParsedMachineLayer {
        config: cfg,
        proxy_raw,
        open_explicit_null,
    })
}

fn open_secure_machine_file(
    path: &Path,
    hint: &str,
    layer_label: &str,
    warn_on_permission_denied: Option<&mut Vec<String>>,
) -> RuntreeResult<Option<fs::File>> {
    match OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC | nix::libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) if e.raw_os_error() == Some(nix::libc::ELOOP) => Err(insecure_path_error(
            path,
            "must be a regular file (symlinks are not allowed)",
            hint,
        )),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            if let Some(warnings) = warn_on_permission_denied {
                warnings.push(format!(
                    "Skipped {layer_label} machine config at {} (permission denied: {e}); continuing with system/default settings.",
                    path.display()
                ));
                Ok(None)
            } else {
                Err(RuntreeError::new(
                    "CONFIG_READ_ERROR",
                    format!(
                        "Failed to open {layer_label} machine config {}: {e}",
                        path.display()
                    ),
                    ExitCode::GeneralError,
                )
                .with_detail("path", path.to_string_lossy().into_owned().into()))
            }
        }
        Err(e) => Err(RuntreeError::new(
            "CONFIG_READ_ERROR",
            format!(
                "Failed to open {layer_label} machine config {}: {e}",
                path.display()
            ),
            ExitCode::GeneralError,
        )
        .with_detail("path", path.to_string_lossy().into_owned().into())),
    }
}

fn load_system_layer(
    path: &Path,
    check_root_uid: bool,
) -> RuntreeResult<Option<ParsedMachineLayer>> {
    let hint = "Ensure /etc/runtree is a real directory owned by root without group/other write permissions (mode 0755 or stricter) and /etc/runtree/config.yaml is a regular file (not a symlink or hard link) owned by root with mode 0644 or stricter.";
    let Some(mut file) = open_secure_machine_file(path, hint, "system", None)? else {
        return Ok(None);
    };

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let pmeta = fs::symlink_metadata(parent).map_err(|e| {
            RuntreeError::new(
                "CONFIG_READ_ERROR",
                format!(
                    "Failed to stat system machine config directory {}: {e}",
                    parent.display()
                ),
                ExitCode::GeneralError,
            )
            .with_detail("path", parent.to_string_lossy().into_owned().into())
        })?;
        if !pmeta.file_type().is_dir() {
            return Err(insecure_path_error(
                parent,
                "parent directory must be a real directory (symlinks are not allowed)",
                hint,
            ));
        }
        if check_root_uid && pmeta.uid() != 0 {
            return Err(insecure_path_error(
                parent,
                &format!(
                    "parent directory owned by uid {}, expected root (0)",
                    pmeta.uid()
                ),
                hint,
            ));
        }
        if pmeta.mode() & 0o022 != 0 {
            return Err(insecure_path_error(
                parent,
                &format!(
                    "parent directory permissions {:04o} allow group/other writes",
                    pmeta.mode() & 0o7777
                ),
                hint,
            ));
        }
    }

    let meta = file.metadata().map_err(|e| {
        RuntreeError::new(
            "CONFIG_READ_ERROR",
            format!(
                "Failed to stat system machine config {}: {e}",
                path.display()
            ),
            ExitCode::GeneralError,
        )
        .with_detail("path", path.to_string_lossy().into_owned().into())
    })?;
    if !meta.file_type().is_file() {
        return Err(insecure_path_error(
            path,
            "must be a regular file (symlinks are not allowed)",
            hint,
        ));
    }
    if meta.nlink() != 1 {
        return Err(insecure_path_error(
            path,
            "hard links are not allowed (expected nlink == 1)",
            hint,
        ));
    }
    if check_root_uid && meta.uid() != 0 {
        return Err(insecure_path_error(
            path,
            &format!("owned by uid {}, expected root (0)", meta.uid()),
            hint,
        ));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(insecure_path_error(
            path,
            &format!(
                "permissions {:04o} allow group/other writes",
                meta.mode() & 0o7777
            ),
            hint,
        ));
    }
    let mut content = String::new();
    file.read_to_string(&mut content).map_err(|e| {
        RuntreeError::new(
            "CONFIG_READ_ERROR",
            format!(
                "Failed to read system machine config {}: {e}",
                path.display()
            ),
            ExitCode::GeneralError,
        )
        .with_detail("path", path.to_string_lossy().into_owned().into())
    })?;
    parse_and_validate_machine_yaml(path, &content).map(Some)
}

fn load_user_layer(
    path: &Path,
    warnings: &mut Vec<String>,
) -> RuntreeResult<Option<ParsedMachineLayer>> {
    let euid = nix::unistd::geteuid().as_raw();
    let hint = "Ensure ~/.runtree is a private directory you own (not a symlink) and ~/.runtree/config.yaml is a regular file you own without hard links or group/other write permissions (e.g. `chmod 700 ~/.runtree && chmod 600 ~/.runtree/config.yaml`).";

    let Some(mut file) = open_secure_machine_file(path, hint, "user", Some(warnings))? else {
        return Ok(None);
    };

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let pmeta = match fs::symlink_metadata(parent) {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                warnings.push(format!(
                    "Skipped user machine config at {} (permission denied accessing {}: {e}); continuing with system/default settings.",
                    path.display(),
                    parent.display()
                ));
                return Ok(None);
            }
            Err(e) => {
                return Err(RuntreeError::new(
                    "CONFIG_READ_ERROR",
                    format!(
                        "Failed to stat user machine config directory {}: {e}",
                        parent.display()
                    ),
                    ExitCode::GeneralError,
                )
                .with_detail("path", parent.to_string_lossy().into_owned().into()));
            }
        };
        if !pmeta.file_type().is_dir() {
            return Err(insecure_path_error(
                parent,
                "parent directory must be a real directory (symlinks are not allowed)",
                hint,
            ));
        }
        if pmeta.uid() != euid {
            return Err(insecure_path_error(
                parent,
                &format!(
                    "parent directory owned by uid {}, expected {euid}",
                    pmeta.uid()
                ),
                hint,
            ));
        }
        if pmeta.mode() & 0o022 != 0 {
            return Err(insecure_path_error(
                parent,
                &format!(
                    "parent directory permissions {:04o} allow group/other writes",
                    pmeta.mode() & 0o7777
                ),
                hint,
            ));
        }
    }

    let meta = file.metadata().map_err(|e| {
        RuntreeError::new(
            "CONFIG_READ_ERROR",
            format!("Failed to stat user machine config {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
        .with_detail("path", path.to_string_lossy().into_owned().into())
    })?;
    if !meta.file_type().is_file() {
        return Err(insecure_path_error(
            path,
            "must be a regular file (symlinks are not allowed)",
            hint,
        ));
    }
    if meta.nlink() != 1 {
        return Err(insecure_path_error(
            path,
            "hard links are not allowed (expected nlink == 1)",
            hint,
        ));
    }
    if meta.uid() != euid {
        return Err(insecure_path_error(
            path,
            &format!("owned by uid {}, expected {euid}", meta.uid()),
            hint,
        ));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(insecure_path_error(
            path,
            &format!(
                "permissions {:04o} allow group/other writes",
                meta.mode() & 0o7777
            ),
            hint,
        ));
    }

    let mut content = String::new();
    match file.read_to_string(&mut content) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            warnings.push(format!(
                "Skipped user machine config at {} (permission denied: {e}); continuing with system/default settings.",
                path.display()
            ));
            return Ok(None);
        }
        Err(e) => {
            return Err(RuntreeError::new(
                "CONFIG_READ_ERROR",
                format!("Failed to read user machine config {}: {e}", path.display()),
                ExitCode::GeneralError,
            )
            .with_detail("path", path.to_string_lossy().into_owned().into()));
        }
    }
    parse_and_validate_machine_yaml(path, &content).map(Some)
}

/// Loads and merges machine-wide configuration from `/etc/runtree/config.yaml` and
/// `$HOME/.runtree/config.yaml` (independent of `RUNTREE_HOME` / `--state-dir`).
pub fn load_machine_config() -> RuntreeResult<EffectiveMachineConfig> {
    #[cfg(test)]
    if let Some(res) = TEST_MACHINE_CONFIG_OVERRIDE.with(|slot| {
        slot.borrow().as_ref().map(|ov| {
            load_machine_config_from(
                &ov.system_path,
                ov.user_path.as_deref(),
                ov.check_system_root_uid,
            )
        })
    }) {
        return res;
    }
    let system_path = crate::paths::system_machine_config_path();
    let user_path = crate::paths::user_machine_config_path();
    load_machine_config_from(&system_path, user_path.as_deref(), true)
}

/// Testable entry point for loading and merging explicit system and user machine config paths.
pub fn load_machine_config_from(
    system_path: &Path,
    user_path: Option<&Path>,
    check_system_root_uid: bool,
) -> RuntreeResult<EffectiveMachineConfig> {
    let mut warnings = Vec::new();
    let system_cfg = load_system_layer(system_path, check_system_root_uid)?;
    let user_cfg = match user_path {
        Some(path) => load_user_layer(path, &mut warnings)?,
        None => None,
    };

    let system_active = system_cfg.is_some();
    let user_active = user_cfg.is_some();
    let (sys, sys_proxy_raw) = match system_cfg {
        Some(layer) => (layer.config, layer.proxy_raw),
        None => (MachineConfig::default(), None),
    };
    let (usr, usr_proxy_raw, usr_open_explicit_null) = match user_cfg {
        Some(layer) => (layer.config, layer.proxy_raw, layer.open_explicit_null),
        None => (MachineConfig::default(), None, false),
    };

    // Machine-only fields: /etc wins over $HOME.
    let (confirm_mode, confirm_mode_source) = if let Some(mode) = sys.policy.confirm_mode {
        (mode, Some(system_path.display().to_string()))
    } else if let Some(mode) = usr.policy.confirm_mode {
        (mode, user_path.map(|p| p.display().to_string()))
    } else {
        (ConfirmMode::AllowYes, None)
    };

    let max_active_runs = sys.limits.max_active_runs.or(usr.limits.max_active_runs);
    let idle_timeout_secs = match sys
        .limits
        .idle_timeout
        .as_deref()
        .or(usr.limits.idle_timeout.as_deref())
    {
        Some(raw) => Some(parse_age_duration_secs(raw)?),
        None => None,
    };
    let allow_external_reuse = sys
        .runtime
        .allow_external_reuse
        .or(usr.runtime.allow_external_reuse)
        .unwrap_or(true);
    let worktree_base_dir = sys
        .worktree
        .as_ref()
        .and_then(|w| w.base_dir.clone())
        .or_else(|| usr.worktree.as_ref().and_then(|w| w.base_dir.clone()));

    // User defaults: $HOME overrides /etc (explicit `null` clears lower layer).
    let open = if usr_open_explicit_null {
        None
    } else {
        merge_open_preferences(sys.open, usr.open)
    };
    let proxy_raw = merge_proxy_raw(sys_proxy_raw, usr_proxy_raw);
    let proxy = match proxy_raw.clone() {
        Some(val) => Some(serde_json::from_value::<ProxyConfig>(val).map_err(|e| {
            RuntreeError::new(
                "CONFIG_INVALID",
                format!("Invalid merged proxy config: {}", sanitize_serde_error(&e)),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "proxy".into())
        })?),
        None => None,
    };

    let sys_routing = sys.routing.unwrap_or_default();
    let usr_routing = usr.routing.unwrap_or_default();
    let (cert, key) = if usr_routing.cert.is_some() && usr_routing.key.is_some() {
        (usr_routing.cert, usr_routing.key)
    } else {
        (sys_routing.cert, sys_routing.key)
    };
    let routing = MachineRoutingDefaults {
        tld: usr_routing.tld.or(sys_routing.tld),
        port: usr_routing.port.or(sys_routing.port),
        cert,
        key,
        bind: usr_routing.bind.or(sys_routing.bind),
    };

    Ok(EffectiveMachineConfig {
        system_path: system_path.to_path_buf(),
        system_active,
        user_path: user_path.map(Path::to_path_buf),
        user_active,
        confirm_mode,
        confirm_mode_source,
        max_active_runs,
        idle_timeout_secs,
        allow_external_reuse,
        worktree_base_dir,
        open,
        proxy,
        proxy_raw,
        routing,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::TempDir;

    fn write_secure_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::write(path, content).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    #[test]
    fn missing_machine_files_yield_clean_defaults() {
        let dir = TempDir::new().unwrap();
        let sys = dir.path().join("etc/runtree/config.yaml");
        let usr = dir.path().join("home/.runtree/config.yaml");

        let eff = load_machine_config_from(&sys, Some(&usr), false).unwrap();
        assert!(!eff.system_active);
        assert!(!eff.user_active);
        assert!(eff.active_paths().is_empty());
        assert_eq!(eff.confirm_mode, ConfirmMode::AllowYes);
        assert_eq!(eff.confirm_mode_source, None);
        assert_eq!(eff.max_active_runs, None);
        assert_eq!(eff.idle_timeout_secs, None);
        assert!(eff.allow_external_reuse);
        assert_eq!(eff.worktree_base_dir, None);
        assert!(eff.open.is_none());
        assert!(eff.proxy.is_none());
        assert!(eff.warnings.is_empty());
    }

    #[test]
    fn precedence_system_wins_machine_fields_user_wins_defaults() {
        let dir = TempDir::new().unwrap();
        let sys = dir.path().join("etc/runtree/config.yaml");
        let usr = dir.path().join("home/.runtree/config.yaml");

        write_secure_file(
            &sys,
            r#"
policy:
  confirmMode: tty-only
limits:
  maxActiveRuns: 2
  idleTimeout: 1h
runtime:
  allowExternalReuse: false
worktree:
  baseDir: /srv/worktrees
open:
  trustedSchemes: [sys-scheme, Shared]
  schemes:
    https: sys-browser
    ssh: sys-term
  apps:
    ClientA: SysA
    ClientB: SysB
proxy:
  enabled: true
  url: http://127.0.0.1:8888
routing:
  tld: internal
  port: 1400
  bind: 127.0.0.1
  cert: /etc/certs/sys.pem
  key: /etc/certs/sys.key
"#,
        );
        write_secure_file(
            &usr,
            r#"
policy:
  confirmMode: allow-yes
limits:
  maxActiveRuns: 8
  idleTimeout: 4h
runtime:
  allowExternalReuse: true
worktree:
  baseDir: ~/my-worktrees
open:
  trustedSchemes: [shared, user-scheme]
  schemes:
    https: user-browser
  apps:
    ClientB: UserB
    ClientC: UserC
proxy:
  enabled: false
  url: http://127.0.0.1:9090
routing:
  tld: test
  cert: /home/dev/user.pem
  key: /home/dev/user.key
"#,
        );

        let eff = load_machine_config_from(&sys, Some(&usr), false).unwrap();
        assert!(eff.system_active);
        assert!(eff.user_active);
        assert_eq!(eff.active_paths(), vec![sys.clone(), usr.clone()]);

        // Machine-only fields: /etc wins.
        assert_eq!(eff.confirm_mode, ConfirmMode::TtyOnly);
        assert_eq!(
            eff.confirm_mode_source.as_deref(),
            Some(sys.to_string_lossy().as_ref())
        );
        assert_eq!(eff.max_active_runs, Some(2));
        assert_eq!(eff.idle_timeout_secs, Some(3600));
        assert!(!eff.allow_external_reuse);
        assert_eq!(eff.worktree_base_dir.as_deref(), Some("/srv/worktrees"));

        // User defaults: $HOME overrides /etc.
        let open = eff.open.as_ref().unwrap();
        assert_eq!(
            open.trusted_schemes,
            vec!["sys-scheme", "Shared", "user-scheme"]
        );
        assert_eq!(
            open.schemes.get("https").map(String::as_str),
            Some("user-browser")
        );
        assert_eq!(
            open.schemes.get("ssh").map(String::as_str),
            Some("sys-term")
        );
        assert_eq!(open.apps.get("ClientA").map(String::as_str), Some("SysA"));
        assert_eq!(open.apps.get("ClientB").map(String::as_str), Some("UserB"));
        assert_eq!(open.apps.get("ClientC").map(String::as_str), Some("UserC"));

        let proxy = eff.proxy.as_ref().unwrap();
        assert!(!proxy.enabled);
        assert_eq!(proxy.url, "http://127.0.0.1:9090");

        assert_eq!(eff.routing.tld.as_deref(), Some("test"));
        assert_eq!(eff.routing.port, Some(1400));
        assert_eq!(eff.routing.bind.as_deref(), Some("127.0.0.1"));
        assert_eq!(eff.routing.cert.as_deref(), Some("/home/dev/user.pem"));
        assert_eq!(eff.routing.key.as_deref(), Some("/home/dev/user.key"));
    }

    #[test]
    fn security_checks_reject_symlinks_hardlinks_and_group_writable_paths() {
        let dir = TempDir::new().unwrap();
        let sys_missing = dir.path().join("etc/runtree/config.yaml");

        // 1. Symlinked user file -> INSECURE_PATH
        let real_file = dir.path().join("real.yaml");
        write_secure_file(&real_file, "policy: { confirmMode: deny-all }\n");
        let sym_dir = dir.path().join("sym/.runtree");
        fs::create_dir_all(&sym_dir).unwrap();
        fs::set_permissions(&sym_dir, fs::Permissions::from_mode(0o700)).unwrap();
        let sym_file = sym_dir.join("config.yaml");
        std::os::unix::fs::symlink(&real_file, &sym_file).unwrap();
        let err = load_machine_config_from(&sys_missing, Some(&sym_file), false).unwrap_err();
        assert_eq!(err.code, "INSECURE_PATH");

        // 2. Hard-linked user file (nlink > 1) -> INSECURE_PATH
        let hl_dir = dir.path().join("hl/.runtree");
        let hl_file = hl_dir.join("config.yaml");
        write_secure_file(&hl_file, "limits: { maxActiveRuns: 2 }\n");
        fs::hard_link(&hl_file, dir.path().join("hl-extra")).unwrap();
        let err = load_machine_config_from(&sys_missing, Some(&hl_file), false).unwrap_err();
        assert_eq!(err.code, "INSECURE_PATH");

        // 3. Group-writable user file (0o620) -> INSECURE_PATH
        let gw_file = dir.path().join("gw/.runtree/config.yaml");
        write_secure_file(&gw_file, "limits: { maxActiveRuns: 2 }\n");
        fs::set_permissions(&gw_file, fs::Permissions::from_mode(0o620)).unwrap();
        let err = load_machine_config_from(&sys_missing, Some(&gw_file), false).unwrap_err();
        assert_eq!(err.code, "INSECURE_PATH");

        // 4. Group-writable ~/.runtree parent dir -> INSECURE_PATH
        let gp_file = dir.path().join("gp/.runtree/config.yaml");
        write_secure_file(&gp_file, "limits: { maxActiveRuns: 2 }\n");
        fs::set_permissions(gp_file.parent().unwrap(), fs::Permissions::from_mode(0o720)).unwrap();
        let err = load_machine_config_from(&sys_missing, Some(&gp_file), false).unwrap_err();
        assert_eq!(err.code, "INSECURE_PATH");

        // 5. Symlinked ~/.runtree parent dir -> INSECURE_PATH
        let real_parent = dir.path().join("real-parent");
        write_secure_file(
            &real_parent.join("config.yaml"),
            "limits: { maxActiveRuns: 2 }\n",
        );
        let sym_parent_home = dir.path().join("sym-parent-home");
        fs::create_dir_all(&sym_parent_home).unwrap();
        let sym_dot_runtree = sym_parent_home.join(".runtree");
        std::os::unix::fs::symlink(&real_parent, &sym_dot_runtree).unwrap();
        let err = load_machine_config_from(
            &sys_missing,
            Some(&sym_dot_runtree.join("config.yaml")),
            false,
        )
        .unwrap_err();
        assert_eq!(err.code, "INSECURE_PATH");

        // 6. System file owned by non-root when check_system_root_uid=true -> INSECURE_PATH (unless running as root)
        if nix::unistd::geteuid().as_raw() != 0 {
            let sys_non_root = dir.path().join("etc-nonroot/config.yaml");
            write_secure_file(&sys_non_root, "policy: { confirmMode: deny-all }\n");
            let err = load_machine_config_from(&sys_non_root, None, true).unwrap_err();
            assert_eq!(err.code, "INSECURE_PATH");
        }
    }

    #[test]
    fn user_permission_denied_warns_and_preserves_system_config() {
        if nix::unistd::geteuid().as_raw() == 0 {
            return;
        }
        let dir = TempDir::new().unwrap();
        let sys = dir.path().join("etc/runtree/config.yaml");
        write_secure_file(&sys, "policy:\n  confirmMode: deny-all\n");

        let locked_dir = dir.path().join("locked/.runtree");
        let locked_file = locked_dir.join("config.yaml");
        write_secure_file(&locked_file, "limits:\n  maxActiveRuns: 1\n");
        fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o000)).unwrap();

        let eff = load_machine_config_from(&sys, Some(&locked_file), false).unwrap();
        let _ = fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o700));

        assert!(eff.system_active);
        assert!(!eff.user_active);
        assert_eq!(eff.confirm_mode, ConfirmMode::DenyAll);
        assert_eq!(eff.warnings.len(), 1);
        assert!(eff.warnings[0].contains("permission denied"));
    }

    #[test]
    fn parse_and_validation_errors_fail_closed() {
        let dir = TempDir::new().unwrap();
        let sys_missing = dir.path().join("etc/runtree/config.yaml");
        let usr = dir.path().join("home/.runtree/config.yaml");

        write_secure_file(&usr, "policy: [unterminated\n");
        let err = load_machine_config_from(&sys_missing, Some(&usr), false).unwrap_err();
        assert_eq!(err.code, "CONFIG_PARSE_ERROR");
        assert_eq!(err.exit_code, ExitCode::InvalidArgs as i32);

        write_secure_file(&usr, "limits:\n  maxActiveRuns: 0\n");
        let err = load_machine_config_from(&sys_missing, Some(&usr), false).unwrap_err();
        assert_eq!(err.code, "CONFIG_INVALID");
        assert_eq!(err.exit_code, ExitCode::InvalidArgs as i32);

        write_secure_file(&usr, "unknownTopLevel: true\n");
        let err = load_machine_config_from(&sys_missing, Some(&usr), false).unwrap_err();
        assert_eq!(err.code, "CONFIG_INVALID");
        assert_eq!(err.exit_code, ExitCode::InvalidArgs as i32);
    }

    #[test]
    fn layer_ownership_routing_precedence_and_inspect_report_work() {
        let repo = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let machine_dir = TempDir::new().unwrap();
        let sys = machine_dir.path().join("etc/runtree/config.yaml");
        let usr = machine_dir.path().join("user/.runtree/config.yaml");

        write_secure_file(
            &usr,
            r#"
policy:
  confirmMode: tty-only
limits:
  maxActiveRuns: 3
  idleTimeout: 30m
runtime:
  allowExternalReuse: false
worktree:
  baseDir: ~/wt-root
open:
  trustedSchemes: [machine-tool]
  schemes:
    https: machine-browser
  apps:
    Viewer: MachineViewer
proxy:
  enabled: true
  url: http://127.0.0.1:9090
routing:
  tld: test
  port: 1456
  bind: 127.0.0.1
  cert: /tmp/machine.pem
  key: /tmp/machine.key
"#,
        );

        let base_repo_yaml = r#"
version: 1
project: machine-demo
services:
  api:
    environments:
      local:
        command: ./api
        route: true
        reuseExternal:
          port: 4000
"#;
        let repo_file = repo.path().join("runtree.yaml");
        fs::write(&repo_file, base_repo_yaml).unwrap();

        crate::paths::with_test_home(home.path(), || {
            with_test_machine_config(&sys, Some(&usr), false, || {
                // 1. Machine defaults hydrate routing, open, proxy, and strip detect when allowExternalReuse=false
                let loaded = crate::config::load_config(repo.path(), repo.path(), None).unwrap();
                assert_eq!(loaded.config.routing.tld, "test");
                assert_eq!(loaded.config.routing.port, Some(1456));
                assert_eq!(loaded.config.routing.bind.as_deref(), Some("127.0.0.1"));
                assert_eq!(
                    loaded.config.routing.cert.as_deref(),
                    Some("/tmp/machine.pem")
                );
                assert_eq!(
                    loaded.config.routing.key.as_deref(),
                    Some("/tmp/machine.key")
                );
                assert_eq!(loaded.machine.confirm_mode, ConfirmMode::TtyOnly);
                assert_eq!(loaded.machine.max_active_runs, Some(3));
                assert_eq!(loaded.machine.idle_timeout_secs, Some(1800));
                assert!(!loaded.machine.allow_external_reuse);
                assert!(
                    loaded.config.services["api"].environments["local"]
                        .detect
                        .is_none(),
                    "allowExternalReuse=false must strip detect"
                );
                assert_eq!(
                    loaded.config.proxy.as_ref().map(|p| p.url.as_str()),
                    Some("http://127.0.0.1:9090")
                );
                assert_eq!(
                    loaded
                        .config
                        .open
                        .as_ref()
                        .unwrap()
                        .schemes
                        .get("https")
                        .map(String::as_str),
                    Some("machine-browser")
                );

                // 2. Explicit --config still applies machine open/proxy/routing/policy!
                let explicit =
                    crate::config::load_config(repo.path(), repo.path(), Some(&repo_file)).unwrap();
                assert_eq!(explicit.config.routing.tld, "test");
                assert!(explicit.config.proxy.is_some());
                assert!(explicit.config.open.is_some());
                assert!(
                    explicit.config.services["api"].environments["local"]
                        .detect
                        .is_none()
                );

                // 3. ConfigPaths::inspect populates report.machine
                let inspection =
                    crate::config::ConfigPaths::inspect(repo.path(), repo.path(), None).unwrap();
                let report_json = serde_json::to_value(&inspection.report).unwrap();
                assert_eq!(report_json["machine"]["confirmMode"], "tty-only");
                assert_eq!(report_json["machine"]["maxActiveRuns"], 3);
                assert_eq!(report_json["machine"]["idleTimeoutSecs"], 1800);
                assert_eq!(report_json["machine"]["allowExternalReuse"], false);
                assert_eq!(report_json["machine"]["worktreeBaseDir"], "~/wt-root");
                assert_eq!(
                    report_json["machine"]["activePaths"]
                        .as_array()
                        .unwrap()
                        .len(),
                    1
                );

                // 4. Repo routing fields beat machine routing defaults; direct mode untouched
                fs::write(
                    &repo_file,
                    format!("{base_repo_yaml}routing:\n  mode: direct\n"),
                )
                .unwrap();
                let direct = crate::config::load_config(repo.path(), repo.path(), None).unwrap();
                assert_eq!(
                    direct.config.routing.mode,
                    runtree_protocol::RouteMode::Direct
                );
                assert_eq!(direct.config.routing.tld, "localhost");
                assert_eq!(direct.config.routing.port, None);
                assert_eq!(direct.config.routing.cert, None);

                // 5. Repo rejects machine-only & user-preference keys
                for bad_snippet in [
                    "policy: { confirmMode: deny-all }\n",
                    "limits: { maxActiveRuns: 2 }\n",
                    "runtime: { allowExternalReuse: false }\n",
                    "open: { trustedSchemes: [foo] }\n",
                    "proxy: { enabled: true }\n",
                    "configMode: merge\n",
                    "worktree: { baseDir: ~/wt }\n",
                ] {
                    fs::write(&repo_file, format!("{base_repo_yaml}{bad_snippet}")).unwrap();
                    let err =
                        crate::config::load_config(repo.path(), repo.path(), None).unwrap_err();
                    assert_eq!(
                        err.code, "CONFIG_INVALID",
                        "expected CONFIG_INVALID for repo snippet `{bad_snippet}`, got {err:?}"
                    );
                }

                // 6. Personal config overrides machine open/proxy/routing and rejects machine-only keys
                fs::write(&repo_file, base_repo_yaml).unwrap();
                let personal = crate::paths::personal_config_path(repo.path()).unwrap();
                fs::create_dir_all(personal.parent().unwrap()).unwrap();
                fs::write(
                    &personal,
                    r#"
configMode: merge
routing:
  tld: localdev
open:
  trustedSchemes: [personal-tool]
  schemes:
    https: personal-browser
proxy:
  enabled: false
  url: http://127.0.0.1:7777
"#,
                )
                .unwrap();
                let merged = crate::config::load_config(repo.path(), repo.path(), None).unwrap();
                assert_eq!(merged.config.routing.tld, "localdev");
                assert_eq!(merged.config.routing.port, Some(1456));
                let open = merged.config.open.as_ref().unwrap();
                assert_eq!(open.trusted_schemes, vec!["machine-tool", "personal-tool"]);
                assert_eq!(
                    open.schemes.get("https").map(String::as_str),
                    Some("personal-browser")
                );
                assert_eq!(
                    open.apps.get("Viewer").map(String::as_str),
                    Some("MachineViewer")
                );
                assert_eq!(
                    merged.config.proxy.as_ref().map(|p| p.url.as_str()),
                    Some("http://127.0.0.1:7777")
                );

                for bad_personal in [
                    "configMode: merge\npolicy: { confirmMode: deny-all }\n",
                    "configMode: merge\nlimits: { maxActiveRuns: 2 }\n",
                    "configMode: merge\nruntime: { allowExternalReuse: false }\n",
                    "configMode: merge\nworktree: { baseDir: ~/wt }\n",
                ] {
                    fs::write(&personal, bad_personal).unwrap();
                    let err =
                        crate::config::load_config(repo.path(), repo.path(), None).unwrap_err();
                    assert_eq!(
                        err.code, "CONFIG_INVALID",
                        "expected CONFIG_INVALID for personal snippet `{bad_personal}`, got {err:?}"
                    );
                }
            });
        });
    }

    #[test]
    fn resolve_worktree_base_dir_handles_cli_override_repo_placeholder_and_auto_namespace() {
        let dir = TempDir::new().unwrap();
        let repo_root = dir.path().join("My App");
        fs::create_dir_all(&repo_root).unwrap();
        let canon = fs::canonicalize(&repo_root).unwrap();
        let wt = runtree_protocol::WorktreeInfo {
            path: canon.to_string_lossy().to_string(),
            head: "abc".into(),
            branch: Some("main".into()),
            slug: "main".into(),
            is_main: true,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: runtree_protocol::AgentOrigin::Main,
        };
        let ctx = runtree_protocol::RepoContext {
            repo_root: canon.to_string_lossy().to_string(),
            repo_name: "My App".into(),
            repo_name_source: "directory",
            current_worktree_path: wt.path.clone(),
            worktrees: vec![wt.clone()],
            current_worktree: wt,
            is_git_repo: true,
            git_sandbox_restricted: false,
        };

        // 1. Default sibling `<parent>/<repo>-worktrees`
        let default_dir = crate::worktrees::resolve_worktree_base_dir(&ctx, None, None);
        assert_eq!(
            default_dir,
            canon.parent().unwrap().join("My App-worktrees")
        );

        // 2. Machine `worktree.baseDir` without `{repo}` auto-namespaces `<base>/<slug>-<hash8>`
        let wt_root = dir.path().join("central-wt");
        let auto_ns = crate::worktrees::resolve_worktree_base_dir(
            &ctx,
            None,
            Some(wt_root.to_str().unwrap()),
        );
        let hash = crate::worktree_state::fnv1a64_hex(&canon.to_string_lossy());
        assert_eq!(auto_ns, wt_root.join(format!("my-app-{}", &hash[..8])));

        // 3. Machine `worktree.baseDir` with `{repo}` substitutes `slugify(&ctx.repo_name)`
        let tpl = format!("{}/{{repo}}/branches", wt_root.display());
        let with_placeholder = crate::worktrees::resolve_worktree_base_dir(&ctx, None, Some(&tpl));
        assert_eq!(with_placeholder, wt_root.join("my-app/branches"));

        // 4. CLI `--base-dir` wins over machine `worktree.baseDir` (relative resolves against repo_root)
        let cli_rel = crate::worktrees::resolve_worktree_base_dir(
            &ctx,
            Some("../custom-wt"),
            Some(wt_root.to_str().unwrap()),
        );
        assert_eq!(cli_rel, canon.join("../custom-wt"));
    }

    #[test]
    fn system_parent_dir_symlinks_hardlinks_and_null_sections_are_handled() {
        let dir = TempDir::new().unwrap();

        // 1. Symlinked system parent dir -> INSECURE_PATH
        let real_etc = dir.path().join("real-etc");
        write_secure_file(
            &real_etc.join("config.yaml"),
            "policy: { confirmMode: deny-all }\n",
        );
        let sym_etc = dir.path().join("sym-etc");
        std::os::unix::fs::symlink(&real_etc, &sym_etc).unwrap();
        let err = load_machine_config_from(&sym_etc.join("config.yaml"), None, false).unwrap_err();
        assert_eq!(err.code, "INSECURE_PATH");
        assert!(err.hint.as_deref().unwrap_or("").contains("/etc/runtree"));

        // 2. Group-writable system parent dir -> INSECURE_PATH
        let gw_etc = dir.path().join("gw-etc/config.yaml");
        write_secure_file(&gw_etc, "policy: { confirmMode: deny-all }\n");
        fs::set_permissions(gw_etc.parent().unwrap(), fs::Permissions::from_mode(0o720)).unwrap();
        let err = load_machine_config_from(&gw_etc, None, false).unwrap_err();
        assert_eq!(err.code, "INSECURE_PATH");

        // 3. Symlinked system file (ELOOP via O_NOFOLLOW) -> INSECURE_PATH
        let sys_sym_dir = dir.path().join("sys-sym-dir");
        fs::create_dir_all(&sys_sym_dir).unwrap();
        fs::set_permissions(&sys_sym_dir, fs::Permissions::from_mode(0o700)).unwrap();
        let sys_sym = sys_sym_dir.join("config.yaml");
        std::os::unix::fs::symlink(real_etc.join("config.yaml"), &sys_sym).unwrap();
        let err = load_machine_config_from(&sys_sym, None, false).unwrap_err();
        assert_eq!(err.code, "INSECURE_PATH");

        // 4. Hard-linked system file (nlink > 1 via fstat) -> INSECURE_PATH
        let sys_hl = dir.path().join("sys-hl/config.yaml");
        write_secure_file(&sys_hl, "limits: { maxActiveRuns: 2 }\n");
        fs::hard_link(&sys_hl, dir.path().join("sys-hl-extra")).unwrap();
        let err = load_machine_config_from(&sys_hl, None, false).unwrap_err();
        assert_eq!(err.code, "INSECURE_PATH");

        // 5. Explicit `policy: null`, `limits: null`, `runtime: null` parse cleanly to defaults.
        let null_file = dir.path().join("nulls/config.yaml");
        write_secure_file(&null_file, "policy: null\nlimits: null\nruntime: null\n");
        let eff = load_machine_config_from(&null_file, None, false).unwrap();
        assert!(eff.system_active);
        assert_eq!(eff.confirm_mode, ConfirmMode::AllowYes);
        assert_eq!(eff.max_active_runs, None);
        assert!(eff.allow_external_reuse);

        // 6. Validation errors include file path prefix and both `file` and `path` details.
        let bad_file = dir.path().join("bad/config.yaml");
        write_secure_file(&bad_file, "limits:\n  maxActiveRuns: 0\n");
        let err = load_machine_config_from(&bad_file, None, false).unwrap_err();
        assert_eq!(err.code, "CONFIG_INVALID");
        assert!(err.message.contains(&bad_file.display().to_string()));
        let details = err.details.unwrap();
        assert_eq!(details["file"], bad_file.to_string_lossy().as_ref());
        assert_eq!(details["path"], bad_file.to_string_lossy().as_ref());
    }

    #[test]
    fn case_insensitive_open_merge_partial_proxy_override_and_explicit_null_clears() {
        let dir = TempDir::new().unwrap();
        let repo = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let sys = dir.path().join("etc/runtree/config.yaml");
        let usr = dir.path().join("home/.runtree/config.yaml");

        write_secure_file(
            &sys,
            r#"
open:
  schemes:
    HTTPS: MachineBrowser
  apps:
    Viewer: MachineViewer
proxy:
  url: http://corp:8080
  caCert: /etc/corp.pem
  noProxy: .corp
"#,
        );
        write_secure_file(
            &usr,
            r#"
open:
  schemes:
    https: none
  apps:
    viewer: UserViewer
proxy:
  enabled: true
"#,
        );

        let eff = load_machine_config_from(&sys, Some(&usr), false).unwrap();
        let open = eff.open.as_ref().unwrap();
        assert_eq!(open.schemes.len(), 1);
        assert_eq!(open.schemes.get("https").map(String::as_str), Some("none"));
        assert!(!open.schemes.contains_key("HTTPS"));
        assert_eq!(open.apps.len(), 1);
        assert_eq!(
            open.apps.get("viewer").map(String::as_str),
            Some("UserViewer")
        );

        let proxy = eff.proxy.as_ref().unwrap();
        assert!(proxy.enabled);
        assert_eq!(proxy.url, "http://corp:8080");
        assert_eq!(proxy.ca_cert.as_deref(), Some("/etc/corp.pem"));
        assert_eq!(proxy.no_proxy, ".corp");

        // Personal partial proxy override preserves `/etc` + `$HOME` fields; explicit `null` clears.
        fs::write(
            repo.path().join("runtree.yaml"),
            "version: 1\nproject: merge-proxy\nservices:\n  api:\n    environments:\n      local:\n        command: ./api\n",
        )
        .unwrap();
        crate::paths::with_test_home(home.path(), || {
            with_test_machine_config(&sys, Some(&usr), false, || {
                let personal = crate::paths::personal_config_path(repo.path()).unwrap();
                fs::create_dir_all(personal.parent().unwrap()).unwrap();
                fs::write(
                    &personal,
                    "configMode: merge\nproxy:\n  noProxy: .corp,.local\nopen:\n  schemes:\n    HTTPS: PersonalBrowser\n",
                )
                .unwrap();
                let loaded = crate::config::load_config(repo.path(), repo.path(), None).unwrap();
                let p = loaded.config.proxy.as_ref().unwrap();
                assert!(p.enabled);
                assert_eq!(p.url, "http://corp:8080");
                assert_eq!(p.ca_cert.as_deref(), Some("/etc/corp.pem"));
                assert_eq!(p.no_proxy, ".corp,.local");
                let o = loaded.config.open.as_ref().unwrap();
                assert_eq!(o.schemes.len(), 1);
                assert_eq!(
                    o.schemes.get("HTTPS").map(String::as_str),
                    Some("PersonalBrowser")
                );

                // Explicit `proxy: null` and `open: null` in personal config clear machine defaults.
                fs::write(&personal, "configMode: merge\nproxy: null\nopen: null\n").unwrap();
                let cleared = crate::config::load_config(repo.path(), repo.path(), None).unwrap();
                assert!(cleared.config.proxy.is_none());
                assert!(cleared.config.open.is_none());
            });
        });
    }
}
