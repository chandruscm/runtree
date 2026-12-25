use serde::{Deserialize, Serialize};
use std::path::Path;

use runtree_protocol::{RoutingGlobalConfig, StdioMode, valid_public_url_template};

/// Networking preferences and desktop availability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeEnvironmentInfo {
    pub is_remote_ssh: bool,
    pub is_headless: bool,
    pub default_bind: String,
    pub effective_bind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_override: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdio_override: Option<StdioMode>,
}

fn non_empty_env<F>(get_env: &F, key: &str) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
{
    get_env(key)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn trim_trailing_slash(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

fn parse_tls_override(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" | "false" | "0" => Some(false),
        "on" | "true" | "1" => Some(true),
        _ => None,
    }
}

fn parse_stdio_override(raw: &str) -> Option<StdioMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" => Some(StdioMode::Auto),
        "pty" => Some(StdioMode::Pty),
        "pipe" => Some(StdioMode::Pipe),
        _ => None,
    }
}

/// Only explicit settings may change proxy exposure.
pub fn detect_runtime_environment_from<F>(
    get_env: F,
    is_macos: bool,
    cfg_public_url: Option<&str>,
    cfg_bind: Option<&str>,
) -> RuntimeEnvironmentInfo
where
    F: Fn(&str) -> Option<String>,
{
    let is_remote_ssh = non_empty_env(&get_env, "SSH_CONNECTION").is_some()
        || non_empty_env(&get_env, "SSH_TTY").is_some();

    let public_url = non_empty_env(&get_env, "RUNTREE_PUBLIC_URL")
        .or_else(|| cfg_public_url.map(str::to_string))
        .map(|u| trim_trailing_slash(&u))
        .filter(|u| valid_public_url_template(u));
    let tls_override = non_empty_env(&get_env, "RUNTREE_TLS").and_then(|v| parse_tls_override(&v));
    let stdio_override =
        non_empty_env(&get_env, "RUNTREE_STDIO").and_then(|v| parse_stdio_override(&v));
    let default_bind = "127.0.0.1".to_string();

    // Precedence for bind IP: RUNTREE_BIND > routing.bind > default_bind
    let env_bind =
        non_empty_env(&get_env, "RUNTREE_BIND").filter(|b| b.parse::<std::net::IpAddr>().is_ok());
    let effective_bind = env_bind
        .or_else(|| {
            cfg_bind
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| default_bind.clone());

    let has_linux_gui = non_empty_env(&get_env, "DISPLAY").is_some()
        || non_empty_env(&get_env, "WAYLAND_DISPLAY").is_some();
    let is_headless = is_remote_ssh || (!is_macos && !has_linux_gui);

    RuntimeEnvironmentInfo {
        is_remote_ssh,
        is_headless,
        default_bind,
        effective_bind,
        public_url,
        tls_override,
        stdio_override,
    }
}

/// Detects the current runtime environment using process environment variables and OS markers.
pub fn detect_runtime_environment(routing: &RoutingGlobalConfig) -> RuntimeEnvironmentInfo {
    detect_runtime_environment_from(
        |k| std::env::var(k).ok(),
        cfg!(target_os = "macos"),
        routing.public_url.as_deref(),
        routing.bind.as_deref(),
    )
}

/// Returns the best available interactive shell on macOS, Linux, WSL2, or minimal containers
/// without assuming `/bin/zsh` exists.
pub fn default_interactive_shell() -> String {
    if let Ok(sh) = std::env::var("SHELL") {
        let trimmed = sh.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_file() {
            return trimmed.to_string();
        }
    }
    for candidate in ["/bin/zsh", "/bin/bash", "/usr/bin/bash", "/bin/sh"] {
        if Path::new(candidate).is_file() {
            return candidate.to_string();
        }
    }
    "/bin/sh".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tls_stdio_and_parameterized_public_url_overrides() {
        let env = |k: &str| match k {
            "RUNTREE_TLS" => Some("off".into()),
            "RUNTREE_STDIO" => Some("PIPE".into()),
            "RUNTREE_PUBLIC_URL" => Some("https://{port}-sbx.example.test/".into()),
            _ => None,
        };
        let info = detect_runtime_environment_from(env, false, None, None);
        assert_eq!(info.tls_override, Some(false));
        assert_eq!(info.stdio_override, Some(StdioMode::Pipe));
        assert_eq!(
            info.public_url.as_deref(),
            Some("https://{port}-sbx.example.test")
        );

        let bad_env = |k: &str| match k {
            "RUNTREE_TLS" => Some("maybe".into()),
            "RUNTREE_STDIO" => Some("invalid".into()),
            "RUNTREE_PUBLIC_URL" => Some("https://{host}.example.test".into()),
            _ => None,
        };
        let bad = detect_runtime_environment_from(bad_env, false, None, None);
        assert_eq!(bad.tls_override, None);
        assert_eq!(bad.stdio_override, None);
        assert_eq!(bad.public_url, None);
    }
}
