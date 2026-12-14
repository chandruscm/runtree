use serde::{Deserialize, Serialize};
use std::path::Path;

use runtree_protocol::RoutingGlobalConfig;

/// Detected execution environment (local desktop, Linux/Docker container, remote SSH, or cloud AI sandbox).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeEnvironmentInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub is_cloud_sandbox: bool,
    pub is_container: bool,
    pub is_remote_ssh: bool,
    pub is_headless: bool,
    pub default_bind: String,
    pub effective_bind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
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

fn synthesize_gitpod_url(workspace_url: &str, proxy_port: u16) -> Option<String> {
    let parsed = url::Url::parse(workspace_url.trim()).ok()?;
    let host = parsed.host_str()?;
    Some(format!("{}://{proxy_port}-{host}", parsed.scheme()))
}

/// Pure, unit-testable runtime environment detection supporting GitHub Codespaces,
/// E2B, Daytona, Gitpod/Ona, Fly.io Sprites, DevContainers, Docker, and Remote SSH.
pub fn detect_runtime_environment_from<F>(
    get_env: F,
    has_dockerenv: bool,
    is_macos: bool,
    proxy_port: u16,
    cfg_public_url: Option<&str>,
    cfg_bind: Option<&str>,
) -> RuntimeEnvironmentInfo
where
    F: Fn(&str) -> Option<String>,
{
    let is_remote_ssh = non_empty_env(&get_env, "SSH_CONNECTION").is_some()
        || non_empty_env(&get_env, "SSH_TTY").is_some();

    let is_devcontainer = non_empty_env(&get_env, "DEVCONTAINER").is_some()
        || non_empty_env(&get_env, "REMOTE_CONTAINERS").is_some();

    let is_container = has_dockerenv
        || is_devcontainer
        || non_empty_env(&get_env, "KUBERNETES_SERVICE_HOST").is_some();

    let mut provider: Option<String> = None;
    let mut is_cloud_sandbox = false;
    let mut detected_public_url: Option<String> = None;

    if let Some(cs_name) = non_empty_env(&get_env, "CODESPACE_NAME") {
        provider = Some("codespaces".to_string());
        is_cloud_sandbox = true;
        let domain = non_empty_env(&get_env, "GITHUB_CODESPACES_PORT_FORWARDING_DOMAIN")
            .unwrap_or_else(|| "app.github.dev".to_string());
        detected_public_url = Some(format!("https://{cs_name}-{proxy_port}.{domain}"));
    } else if let Some(sbx_id) = non_empty_env(&get_env, "E2B_SANDBOX_ID") {
        provider = Some("e2b".to_string());
        is_cloud_sandbox = true;
        let domain = non_empty_env(&get_env, "E2B_DOMAIN").unwrap_or_else(|| "e2b.app".to_string());
        detected_public_url = Some(format!("https://{proxy_port}-{sbx_id}.{domain}"));
    } else if non_empty_env(&get_env, "DAYTONA_WORKSPACE_ID").is_some()
        || non_empty_env(&get_env, "DAYTONA_SANDBOX_ID").is_some()
    {
        provider = Some("daytona".to_string());
        is_cloud_sandbox = true;
        if let Some(tpl) = non_empty_env(&get_env, "DAYTONA_PREVIEW_URL") {
            detected_public_url = Some(trim_trailing_slash(
                &tpl.replace("{port}", &proxy_port.to_string()),
            ));
        }
    } else if let Some(gp_url) = non_empty_env(&get_env, "GITPOD_WORKSPACE_URL") {
        provider = Some("gitpod".to_string());
        is_cloud_sandbox = true;
        detected_public_url = synthesize_gitpod_url(&gp_url, proxy_port);
    } else if let Some(sprite_url) = non_empty_env(&get_env, "SPRITE_URL") {
        provider = Some("fly-sprites".to_string());
        is_cloud_sandbox = true;
        detected_public_url = Some(trim_trailing_slash(&sprite_url));
    } else if let Some(fly_app) = non_empty_env(&get_env, "FLY_APP_NAME") {
        provider = Some("fly".to_string());
        is_cloud_sandbox = true;
        detected_public_url = Some(format!("https://{fly_app}.fly.dev"));
    } else if non_empty_env(&get_env, "MODAL_TASK_ID").is_some()
        || non_empty_env(&get_env, "MODAL_SANDBOX_ID").is_some()
    {
        provider = Some("modal".to_string());
        is_cloud_sandbox = true;
    } else if is_devcontainer {
        provider = Some("devcontainer".to_string());
    } else if is_container {
        provider = Some("container".to_string());
    } else if is_remote_ssh {
        provider = Some("ssh".to_string());
    }

    // Precedence for public URL: RUNTREE_PUBLIC_URL > routing.publicUrl > auto-detected cloud URL
    let public_url = non_empty_env(&get_env, "RUNTREE_PUBLIC_URL")
        .or_else(|| cfg_public_url.map(str::to_string))
        .map(|u| trim_trailing_slash(&u))
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .or(detected_public_url);

    let default_bind = if is_cloud_sandbox || is_container {
        "0.0.0.0".to_string()
    } else {
        "127.0.0.1".to_string()
    };

    // Precedence for bind IP: RUNTREE_BIND > routing.bind > default_bind
    let env_bind = non_empty_env(&get_env, "RUNTREE_BIND")
        .filter(|b| b.parse::<std::net::IpAddr>().is_ok());
    let effective_bind = env_bind
        .or_else(|| cfg_bind.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| default_bind.clone());

    let has_linux_gui = non_empty_env(&get_env, "DISPLAY").is_some()
        || non_empty_env(&get_env, "WAYLAND_DISPLAY").is_some();
    let is_headless = if is_macos {
        is_remote_ssh || is_cloud_sandbox || is_container
    } else {
        is_remote_ssh || is_cloud_sandbox || is_container || !has_linux_gui
    };

    RuntimeEnvironmentInfo {
        provider,
        is_cloud_sandbox,
        is_container,
        is_remote_ssh,
        is_headless,
        default_bind,
        effective_bind,
        public_url,
    }
}

/// Detects the current runtime environment using process environment variables and OS markers.
pub fn detect_runtime_environment(routing: &RoutingGlobalConfig) -> RuntimeEnvironmentInfo {
    let has_dockerenv = Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists();
    detect_runtime_environment_from(
        |k| std::env::var(k).ok(),
        has_dockerenv,
        cfg!(target_os = "macos"),
        routing.effective_port(),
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
