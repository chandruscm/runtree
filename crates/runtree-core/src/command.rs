use regex::Regex;
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use runtree_protocol::ResolvedService;

static SHELL_META_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[;&|><\n`$()*?\[\]{}~]").expect("valid shell meta regex"));
static LEADING_ENV_ASSIGN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*=").expect("valid env assign regex"));

/// Returns `true` when a command requires execution via `sh -c` rather than direct `exec`.
pub fn needs_shell_wrapper(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return true;
    }
    SHELL_META_RE.is_match(trimmed) || LEADING_ENV_ASSIGN_RE.is_match(trimmed)
}

/// Splits a simple command string into argv tokens respecting quotes and escapes.
/// Returns `None` if quotes are unbalanced.
pub fn tokenize_simple_command(command: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut has_token = false;

    for ch in command.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        if let Some(q) = quote {
            if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\\' => {
                escaped = true;
                has_token = true;
            }
            '\'' | '"' => {
                quote = Some(ch);
                has_token = true;
            }
            c if c.is_whitespace() => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            _ => {
                current.push(ch);
                has_token = true;
            }
        }
    }

    if quote.is_some() || escaped {
        return None;
    }
    if has_token {
        tokens.push(current);
    }
    Some(tokens)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchCommand {
    /// Execute directly with argv (no intermediate shell process).
    Direct(Vec<String>),
    /// Execute via `/bin/sh -c <script>`.
    Shell(String),
}

pub const SERVICE_SHELL: &str = "/bin/sh";

impl LaunchCommand {
    fn executable(&self) -> Option<&str> {
        match self {
            Self::Direct(argv) => argv.first().map(String::as_str).filter(|s| !s.is_empty()),
            Self::Shell(script) => (!script.is_empty()).then_some(SERVICE_SHELL),
        }
    }
}

const SHELL_BUILTINS: &[&str] = &[
    "exec", "export", "cd", "set", "unset", "umask", "eval", "source", ".", "trap", "ulimit",
    "shift", "command",
];

pub fn build_launch_command(command: &str) -> LaunchCommand {
    if !needs_shell_wrapper(command)
        && let Some(tokens) = tokenize_simple_command(command)
        && !tokens.is_empty()
    {
        if tokens[0] == "exec"
            && tokens.len() >= 2
            && !tokens[1].starts_with('-')
            && !SHELL_BUILTINS.contains(&tokens[1].as_str())
        {
            return LaunchCommand::Direct(tokens[1..].to_vec());
        }
        if !SHELL_BUILTINS.contains(&tokens[0].as_str()) {
            return LaunchCommand::Direct(tokens);
        }
    }
    LaunchCommand::Shell(command.trim().to_owned())
}

/// A custom runner split may supply its own command.
pub fn runner_command(service: &ResolvedService) -> &str {
    service
        .splits
        .iter()
        .find(|s| s.run)
        .and_then(|s| s.command.as_deref())
        .unwrap_or(&service.command)
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicePreflightResult {
    pub service: String,
    pub binary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_path: Option<String>,
    /// Machine-readable status: `"ok"` | `"reused_external"` | `"sandbox_restricted"` | `"missing"` | `"broken"`.
    pub status: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox_restricted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reuse: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// Quote one literal argument for a copyable shell command.
pub fn shell_arg(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn worktree_arg(path: &str) -> String {
    format!("-w {}", shell_arg(path))
}

/// Keep explicit targets in commands shown by both the wizard and the workspace.
pub fn command_prefix(
    worktree: Option<&Path>,
    state: Option<&Path>,
    config: Option<&Path>,
) -> String {
    let mut prefix = String::from("runtree");
    for (flag, path) in [
        ("-w", worktree),
        ("--state-dir", state),
        ("--config", config),
    ] {
        if let Some(path) = path {
            prefix.push_str(&format!(" {flag} {}", shell_arg(&path.to_string_lossy())));
        }
    }
    prefix
}

/// Inspect the current filesystem. Preparation may supply a missing executable,
/// but the check cannot establish what an arbitrary task will produce.
pub fn inspect_service_executable(
    config: &runtree_protocol::RuntreeConfig,
    deployment: &runtree_protocol::ResolvedDeployment,
    svc: &ResolvedService,
    caller_path: Option<&str>,
    externally_satisfied: Option<&str>,
) -> ServicePreflightResult {
    let mut check = check_service_binary_preflight_with_external(
        &svc.id,
        runner_command(svc),
        Path::new(
            svc.splits
                .iter()
                .find(|split| split.run)
                .map_or(&svc.cwd, |s| &s.cwd),
        ),
        &svc.env,
        caller_path,
        externally_satisfied,
    );
    let prepare = config
        .services
        .get(&svc.id)
        .and_then(|s| s.environments.get(&svc.environment))
        .map(|e| e.prepare.as_slice())
        .unwrap_or(&[]);
    if check.status == "missing" && !prepare.is_empty() {
        let pairs = deployment
            .services
            .iter()
            .map(|s| format!("{}={}", s.id, s.environment))
            .collect::<Vec<_>>()
            .join(" ");
        check.hint = Some(format!(
            "Checked before preparation. Review whether the configured tasks ({}) supply this executable. In a Git checkout, run `runtree wt setup {pairs} {}` to prepare without launching, then retry doctor.",
            prepare.join(", "),
            worktree_arg(&deployment.worktree.path)
        ));
    }
    check
}

pub fn looks_like_sandbox_permission_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("operation not permitted")
        || lower.contains("permission denied")
        || lower.contains("eperm")
        || lower.contains("eacces")
        || lower.contains("read-only file system")
        || lower.contains("erofs")
        || lower.contains("sandbox")
}

/// Inspect only the executable the launcher will invoke.
pub fn extract_primary_executable(command: &str) -> Option<String> {
    build_launch_command(command)
        .executable()
        .map(str::to_owned)
}

fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

enum ResolveBinError {
    PermissionDenied {
        path: std::path::PathBuf,
        message: String,
    },
    Missing(String),
    Broken(String),
}

fn check_candidate_binary(
    bin: &str,
    candidate: &Path,
) -> Option<Result<std::path::PathBuf, ResolveBinError>> {
    match fs::symlink_metadata(candidate) {
        Ok(sym) => {
            if sym.file_type().is_symlink() {
                match fs::metadata(candidate) {
                    Ok(meta) if meta.is_file() => {
                        use std::os::unix::fs::PermissionsExt;
                        if (meta.permissions().mode() & 0o111) != 0 {
                            return Some(Ok(candidate.to_path_buf()));
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                        return Some(Err(ResolveBinError::PermissionDenied {
                            path: candidate.to_path_buf(),
                            message: format!(
                                "Permission denied resolving symlink target for `{bin}` at {} ({e}) — re-run unsandboxed to verify",
                                candidate.display()
                            ),
                        }));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        return Some(Err(ResolveBinError::Broken(format!(
                            "Broken symlink for `{bin}` at {} (dangling target)",
                            candidate.display()
                        ))));
                    }
                    _ => {}
                }
            } else if is_executable_file(candidate) {
                return Some(Ok(candidate.to_path_buf()));
            }
            None
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            Some(Err(ResolveBinError::PermissionDenied {
                path: candidate.to_path_buf(),
                message: format!(
                    "Permission denied inspecting `{bin}` at {} ({e}) — re-run unsandboxed to verify",
                    candidate.display()
                ),
            }))
        }
        Err(_) => None,
    }
}

fn resolve_executable_in_path(
    bin: &str,
    cwd: &Path,
    effective_path: Option<&str>,
) -> Result<std::path::PathBuf, ResolveBinError> {
    if bin.contains('/') {
        let candidate = if Path::new(bin).is_absolute() {
            std::path::PathBuf::from(bin)
        } else {
            cwd.join(bin)
        };
        if let Some(res) = check_candidate_binary(bin, &candidate) {
            return res;
        }
        return Err(ResolveBinError::Missing(format!(
            "Executable not found or not executable: {}",
            candidate.display()
        )));
    }

    let mut first_perm_denied: Option<ResolveBinError> = None;
    let mut first_broken: Option<ResolveBinError> = None;
    if let Some(path_str) = effective_path {
        for dir in std::env::split_paths(path_str) {
            let candidate = cwd.join(dir).join(bin);
            match check_candidate_binary(bin, &candidate) {
                Some(Ok(found)) => return Ok(found),
                Some(Err(err @ ResolveBinError::PermissionDenied { .. })) => {
                    if first_perm_denied.is_none() {
                        first_perm_denied = Some(err);
                    }
                }
                Some(Err(err @ ResolveBinError::Broken(_))) => {
                    if first_broken.is_none() {
                        first_broken = Some(err);
                    }
                }
                Some(Err(err)) => return Err(err),
                None => {}
            }
        }
    }

    if let Some(broken_err) = first_broken {
        return Err(broken_err);
    }
    if let Some(perm_err) = first_perm_denied {
        return Err(perm_err);
    }

    Err(ResolveBinError::Missing(format!(
        "Binary `{bin}` not found on service PATH"
    )))
}

/// Resolves `bin` against `effective_path` (or `cwd` if `bin` contains `/`),
/// returning the canonical path when available.
pub fn resolve_executable_path(
    bin: &str,
    cwd: &Path,
    effective_path: Option<&str>,
) -> Option<std::path::PathBuf> {
    let found = resolve_executable_in_path(bin, cwd, effective_path).ok()?;
    Some(fs::canonicalize(&found).unwrap_or(found))
}

/// Verify executable availability without running application code.
pub fn check_service_binary_preflight(
    service: &str,
    command: &str,
    cwd: &Path,
    env: &std::collections::BTreeMap<String, String>,
    caller_path: Option<&str>,
) -> ServicePreflightResult {
    check_service_binary_preflight_with_external(service, command, cwd, env, caller_path, None)
}

/// Same as `check_service_binary_preflight`, but if a `scope: repository` service is already satisfied
/// by an externally running process/port (`externally_satisfied = Some(...)`), avoids flagging a
/// configured executable that will not be used.
pub fn check_service_binary_preflight_with_external(
    service: &str,
    command: &str,
    cwd: &Path,
    env: &std::collections::BTreeMap<String, String>,
    caller_path: Option<&str>,
    externally_satisfied: Option<&str>,
) -> ServicePreflightResult {
    let launch = build_launch_command(command);
    let Some(bin) = launch.executable().map(str::to_owned) else {
        return ServicePreflightResult {
            service: service.to_string(),
            binary: String::new(),
            resolved_path: None,
            status: "broken".to_string(),
            ok: false,
            sandbox_restricted: false,
            reuse: None,
            error: Some("Unable to parse primary executable from service command".to_string()),
            hint: None,
        };
    };

    if let Some(external) = externally_satisfied {
        return ServicePreflightResult {
            service: service.to_string(),
            binary: bin,
            resolved_path: None,
            status: "reused_external".to_string(),
            ok: true,
            sandbox_restricted: false,
            reuse: Some(external.to_string()),
            error: None,
            hint: None,
        };
    }

    let effective_path = env.get("PATH").map(String::as_str).or(caller_path);
    let resolved = match resolve_executable_in_path(&bin, cwd, effective_path) {
        Ok(p) => p,
        Err(ResolveBinError::PermissionDenied { path, message }) => {
            return ServicePreflightResult {
                service: service.to_string(),
                binary: bin,
                resolved_path: Some(path.to_string_lossy().to_string()),
                status: "sandbox_restricted".to_string(),
                ok: false,
                sandbox_restricted: true,
                reuse: None,
                error: Some(message),
                hint: None,
            };
        }
        Err(ResolveBinError::Broken(msg)) => {
            return ServicePreflightResult {
                service: service.to_string(),
                binary: bin,
                resolved_path: None,
                status: "broken".to_string(),
                ok: false,
                sandbox_restricted: false,
                reuse: None,
                error: Some(msg),
                hint: None,
            };
        }
        Err(ResolveBinError::Missing(msg)) => {
            return ServicePreflightResult {
                service: service.to_string(),
                binary: bin,
                resolved_path: None,
                status: "missing".to_string(),
                ok: false,
                sandbox_restricted: false,
                reuse: None,
                error: Some(msg),
                hint: None,
            };
        }
    };

    let resolved_str = resolved.to_string_lossy().to_string();
    ServicePreflightResult {
        service: service.to_string(),
        binary: bin,
        resolved_path: Some(resolved_str),
        status: "ok".to_string(),
        ok: true,
        sandbox_restricted: false,
        reuse: None,
        error: None,
        hint: matches!(launch, LaunchCommand::Shell(_)).then(||
            "Checked the shell interpreter only. Commands inside the script were not inspected or executed.".into()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_launch_command_strips_leading_exec_and_routes_shell_builtins() {
        assert_eq!(
            build_launch_command("exec ./serve --port 8080"),
            LaunchCommand::Direct(vec!["./serve".into(), "--port".into(), "8080".into()])
        );
        assert_eq!(
            build_launch_command("./serve --port 8080"),
            LaunchCommand::Direct(vec!["./serve".into(), "--port".into(), "8080".into()])
        );
        assert_eq!(
            build_launch_command("exec -a alias ./serve"),
            LaunchCommand::Shell("exec -a alias ./serve".into())
        );
        assert_eq!(
            build_launch_command("exec"),
            LaunchCommand::Shell("exec".into())
        );
        for builtin_cmd in [
            "cd subdir",
            "umask 077",
            "export FOO",
            "command -v tool",
            ". ./env.sh",
        ] {
            assert_eq!(
                build_launch_command(builtin_cmd),
                LaunchCommand::Shell(builtin_cmd.into()),
                "expected shell wrapper for `{builtin_cmd}`"
            );
        }
        assert_eq!(
            extract_primary_executable("exec ./serve --port 8080"),
            Some("./serve".into())
        );
    }
}
