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

pub fn build_launch_command(command: &str) -> LaunchCommand {
    if !needs_shell_wrapper(command)
        && let Some(tokens) = tokenize_simple_command(command)
        && !tokens.is_empty()
    {
        return LaunchCommand::Direct(tokens);
    }
    LaunchCommand::Shell(command.trim().to_owned())
}

/// A custom runner split may supply its own command.
pub fn runner_command(service: &ResolvedService) -> &str {
    service.splits.iter().find(|s| s.run)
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

/// Returns the first command segment before any unquoted `;`, `|`, or `&&` shell separator.
fn first_unquoted_command_segment(command: &str) -> &str {
    let bytes = command.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && !in_single && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if !in_single && !in_double {
            if b == b';' || b == b'|' {
                return command[..i].trim();
            }
            if b == b'&' && i + 1 < bytes.len() && bytes[i + 1] == b'&' {
                return command[..i].trim();
            }
        }
        i += 1;
    }
    command.trim()
}

/// Look up the command itself, never a tool-specific subcommand.
pub fn extract_primary_executable(command: &str) -> Option<String> {
    tokenize_simple_command(first_unquoted_command_segment(command))?
        .into_iter()
        .find(|token| !LEADING_ENV_ASSIGN_RE.is_match(token))
}

fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

enum ResolveBinError {
    PermissionDenied { path: std::path::PathBuf, message: String },
    Missing(String),
    Broken(String),
}

fn check_candidate_binary(bin: &str, candidate: &Path) -> Option<Result<std::path::PathBuf, ResolveBinError>> {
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
                Some(Err(err)) => return Err(err),
                None => {}
            }
        }
    }

    if let Some(perm_err) = first_perm_denied {
        return Err(perm_err);
    }

    Err(ResolveBinError::Missing(format!(
        "Binary `{bin}` not found on service PATH"
    )))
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
    let Some(bin) = extract_primary_executable(command) else {
        return ServicePreflightResult {
            service: service.to_string(),
            binary: command.to_string(),
            resolved_path: None,
            status: "broken".to_string(),
            ok: false,
            sandbox_restricted: false,
            reuse: None,
            error: Some("Unable to parse primary executable from service command".to_string()),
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
    }
}
