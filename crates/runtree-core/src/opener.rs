use std::io::{self, IsTerminal};
use std::process::{Command, Stdio};

use runtree_protocol::{ExitCode, OpenPreferencesConfig, RuntreeError, RuntreeResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenOutcome {
    Launched,
    HeadlessFallback,
    PrintOnly,
    AppFallback {
        requested_app: Option<String>,
        reason: String,
    },
}

/// Applies optional personal `open.schemes` / `open.apps` overrides to a link's configured native `app`.
/// Precedence: `open.schemes.<scheme>` > `open.apps.<app>` > repo `links.<id>.app`.
/// A value of `"none"` suppresses launching an external app and prints/copies the URI instead.
pub fn resolve_preferred_app(
    url: &str,
    configured_app: Option<&str>,
    prefs: Option<&OpenPreferencesConfig>,
) -> Option<String> {
    let scheme = url
        .trim()
        .split_once(':')
        .map(|(s, _)| s.to_ascii_lowercase())
        .unwrap_or_default();

    if let Some(p) = prefs {
        if !scheme.is_empty()
            && let Some((_, val)) = p
                .schemes
                .iter()
                .find(|(k, _)| k.trim().eq_ignore_ascii_case(&scheme))
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        if let Some(orig) = configured_app
            && let Some((_, val)) = p
                .apps
                .iter()
                .find(|(k, _)| k.trim().eq_ignore_ascii_case(orig.trim()))
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }

    configured_app
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn validate_link_url(url: &str) -> RuntreeResult<()> {
    validate_with_preferences(url, None)
}

fn validate_with_preferences(
    url: &str,
    prefs: Option<&OpenPreferencesConfig>,
) -> RuntreeResult<()> {
    if url.is_empty() || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(RuntreeError::new(
            "UNSAFE_LINK_URI",
            "Link URL cannot be empty or contain whitespace or control characters",
            ExitCode::InvalidArgs,
        ));
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return Err(RuntreeError::new(
            "UNSAFE_LINK_URI",
            "Link URL must include an explicit URI scheme",
            ExitCode::InvalidArgs,
        ));
    };
    let lower = scheme.to_ascii_lowercase();
    let trusted = runtree_protocol::is_trustable_uri_scheme(scheme)
        && prefs.is_some_and(|p| {
            p.trusted_schemes
                .iter()
                .any(|s| s.eq_ignore_ascii_case(scheme))
        });
    if rest.is_empty() || !(matches!(lower.as_str(), "http" | "https") || trusted) {
        return Err(RuntreeError::new(
            "UNSAFE_LINK_URI",
            "Link URI is empty or uses an untrusted scheme",
            ExitCode::InvalidArgs,
        ).with_hint("Check the link and, for a trusted native app, set open.trustedSchemes in ~/.runtree/config.yaml or your personal config (`runtree inspect config --paths`)."));
    }
    Ok(())
}

fn is_http_scheme(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn is_personal_authorized_app(
    url: &str,
    app_name: &str,
    prefs: Option<&OpenPreferencesConfig>,
) -> bool {
    let Some(p) = prefs else {
        return false;
    };
    let target = app_name.trim();
    if target.is_empty() {
        return false;
    }
    let scheme = url
        .trim()
        .split_once(':')
        .map(|(s, _)| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !scheme.is_empty()
        && p.schemes
            .iter()
            .any(|(k, v)| k.trim().eq_ignore_ascii_case(&scheme) && v.trim() == target)
    {
        return true;
    }
    p.apps.values().any(|v| v.trim() == target)
}

/// Validates a repository-supplied macOS `open -a` target so untrusted repo YAML cannot pass
/// filesystem paths (such as `./evil.app` or `/tmp/payload.app`) or flag-like arguments to `open`.
#[cfg(any(target_os = "macos", test))]
fn is_safe_macos_app_name(app_name: &str) -> bool {
    let trimmed = app_name.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return false;
    }
    if trimmed.starts_with('.') || trimmed.starts_with('-') {
        return false;
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
        || trimmed.chars().any(|c| c.is_control())
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !lower.ends_with(".app")
}

#[cfg(not(target_os = "macos"))]
fn is_wsl() -> bool {
    std::env::var("WSL_DISTRO_NAME")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
        || std::env::var("WSL_INTEROP")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)
}

fn is_headless_session() -> bool {
    let ssh = std::env::var("SSH_CONNECTION").is_ok() || std::env::var("SSH_TTY").is_ok();
    #[cfg(target_os = "macos")]
    {
        ssh
    }
    #[cfg(not(target_os = "macos"))]
    {
        // WSL2 can launch Windows host browsers via `wslview` / `cmd.exe` even without X11/Wayland
        if is_wsl() {
            return ssh;
        }
        let has_gui = std::env::var("DISPLAY")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)
            || std::env::var("WAYLAND_DISPLAY")
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false);
        ssh || !has_gui
    }
}

/// Formats an OSC 8 clickable terminal hyperlink when stdout is a TTY, or plain URL otherwise.
/// Strips ASCII control characters to prevent terminal escape injection.
pub fn format_clickable_url(url: &str) -> String {
    let clean: String = url.chars().filter(|c| !c.is_control()).collect();
    if io::stdout().is_terminal() {
        format!("\x1b]8;;{clean}\x1b\\{clean}\x1b]8;;\x1b\\")
    } else {
        clean
    }
}

/// Opens a validated URL or deep link in the default browser or specified native app.
/// - If `app` is `"none"` (case-insensitive), skips launching and returns `OpenOutcome::PrintOnly`.
/// - On headless Linux, SSH, or cloud sandboxes, returns `OpenOutcome::HeadlessFallback`.
/// - If a requested macOS app isn't installed or a Linux/WSL2 URI scheme has no registered desktop
///   handler (e.g. `postgresql://` / `redis://`), falls back gracefully to default browser (HTTP/S)
///   or `OpenOutcome::AppFallback` instead of hard-failing with `OPEN_FAILED`.
pub fn open_link_target(url: &str, app: Option<&str>) -> RuntreeResult<OpenOutcome> {
    open_link_with_preferences(url, app, None)
}

pub fn open_link_with_preferences(
    url: &str,
    app: Option<&str>,
    prefs: Option<&OpenPreferencesConfig>,
) -> RuntreeResult<OpenOutcome> {
    validate_with_preferences(url, prefs)?;

    if let Some(a) = app
        && a.trim().eq_ignore_ascii_case("none")
    {
        return Ok(OpenOutcome::PrintOnly);
    }

    if is_headless_session() {
        return Ok(OpenOutcome::HeadlessFallback);
    }

    let http = is_http_scheme(url);

    #[cfg(target_os = "macos")]
    {
        if let Some(app_name) = app.map(str::trim).filter(|s| !s.is_empty()) {
            if !is_personal_authorized_app(url, app_name, prefs)
                && !is_safe_macos_app_name(app_name)
            {
                return Ok(OpenOutcome::AppFallback {
                    requested_app: Some(app_name.to_string()),
                    reason: format!(
                        "Refused to launch `{app_name}` from repository config because it is not a bare application name; configure trusted app paths in `~/.runtree/config.yaml` or your personal `runtree.local.yaml` under `open.apps` or `open.schemes`."
                    ),
                });
            }
            let out = Command::new("open")
                .args(["-a", app_name, "--", url])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .output();
            match out {
                Ok(o) if o.status.success() => return Ok(OpenOutcome::Launched),
                Ok(o) => {
                    let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    if http {
                        // Requested browser app missing -> fall back to default browser
                        if Command::new("open")
                            .arg(url)
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status()
                            .map(|s| s.success())
                            .unwrap_or(false)
                        {
                            return Ok(OpenOutcome::Launched);
                        }
                    }
                    let reason = if stderr.is_empty() {
                        format!("Application \"{app_name}\" could not open this URL")
                    } else {
                        stderr
                    };
                    return Ok(OpenOutcome::AppFallback {
                        requested_app: Some(app_name.to_string()),
                        reason,
                    });
                }
                Err(_) => return Ok(OpenOutcome::HeadlessFallback),
            }
        }

        let out = Command::new("open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output();
        match out {
            Ok(o) if o.status.success() => Ok(OpenOutcome::Launched),
            Ok(o) => {
                let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
                if !http {
                    return Ok(OpenOutcome::AppFallback {
                        requested_app: None,
                        reason: if stderr.is_empty() {
                            "No default handler registered for this URI scheme".to_string()
                        } else {
                            stderr
                        },
                    });
                }
                Err(RuntreeError::new(
                    "OPEN_FAILED",
                    format!("Opener exited with status {}", o.status.code().unwrap_or(1)),
                    ExitCode::GeneralError,
                ))
            }
            Err(_) => Ok(OpenOutcome::HeadlessFallback),
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        if is_wsl() {
            if http {
                // Prefer `wslview` (wslu), then `rundll32.exe url.dll,FileProtocolHandler <url>`
                // (avoids `cmd.exe /c start` shell metacharacter parsing on `&`, `|`, `%VAR%`, etc.)
                if Command::new("wslview")
                    .arg(url)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
                {
                    return Ok(OpenOutcome::Launched);
                }
                if Command::new("rundll32.exe")
                    .args(["url.dll,FileProtocolHandler", url])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
                {
                    return Ok(OpenOutcome::Launched);
                }
            }
            return Ok(OpenOutcome::AppFallback {
                requested_app: app.map(str::to_string),
                reason: "Running under WSL2 — copy or open the URI directly on your Windows host"
                    .to_string(),
            });
        }

        // Only execute an explicit Linux command/binary when it was authorized by the user's
        // personal `open.schemes`/`open.apps` overrides — never execute raw repository
        // `links.<id>.app` values directly.
        if let Some(app_name) = app.map(str::trim).filter(|s| !s.is_empty())
            && is_personal_authorized_app(url, app_name, prefs)
            && !app_name.contains(' ')
            && let Ok(mut child) = Command::new(app_name)
                .arg(url)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(OpenOutcome::Launched);
        }

        let out = Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output();
        match out {
            Ok(o) if o.status.success() => Ok(OpenOutcome::Launched),
            Ok(o) => {
                let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
                if !http {
                    return Ok(OpenOutcome::AppFallback {
                        requested_app: app.map(str::to_string),
                        reason: if stderr.is_empty() {
                            "No desktop MIME handler registered for this URI scheme on Linux"
                                .to_string()
                        } else {
                            stderr
                        },
                    });
                }
                Err(RuntreeError::new(
                    "OPEN_FAILED",
                    format!("Opener exited with status {}", o.status.code().unwrap_or(1)),
                    ExitCode::GeneralError,
                ))
            }
            Err(_) => Ok(OpenOutcome::HeadlessFallback),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn linux_direct_app_execution_requires_personal_open_override() {
        assert!(!is_personal_authorized_app(
            "https://example.com",
            "./evil.sh",
            None
        ));

        // Out-of-tree machine/personal open preferences authorize direct Linux command execution.
        let prefs = OpenPreferencesConfig {
            trusted_schemes: vec!["custom-scheme".into()],
            schemes: BTreeMap::from([("custom-scheme".into(), "custom-viewer".into())]),
            apps: BTreeMap::from([("ExternalClient".into(), "personal-viewer".into())]),
        };
        assert!(!is_personal_authorized_app(
            "https://example.com",
            "./evil.sh",
            Some(&prefs)
        ));
        assert!(!is_personal_authorized_app(
            "https://example.com",
            "custom-viewer",
            Some(&prefs)
        ));
        assert!(is_personal_authorized_app(
            "custom-scheme://localhost/app",
            "custom-viewer",
            Some(&prefs)
        ));
        assert!(is_personal_authorized_app(
            "https://example.com",
            "personal-viewer",
            Some(&prefs)
        ));
    }

    #[test]
    fn macos_repo_app_name_validation_rejects_paths_and_flags() {
        assert!(is_safe_macos_app_name("Google Chrome"));
        assert!(is_safe_macos_app_name("TablePlus"));
        assert!(is_safe_macos_app_name("Firefox Developer Edition"));

        for bad in [
            "",
            "   ",
            "./evil.app",
            "/tmp/evil.app",
            "/Applications/Evil.app",
            "Evil.app",
            "../Evil",
            "-b",
            ".hidden",
            "foo\\bar",
            "bad\napp",
        ] {
            assert!(
                !is_safe_macos_app_name(bad),
                "expected `{bad}` to be rejected as untrusted macOS app target"
            );
        }
    }
}
