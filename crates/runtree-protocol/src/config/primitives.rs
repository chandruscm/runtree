use regex::Regex;
use std::sync::LazyLock;

use super::RouteMode;
use crate::exit_code::{ExitCode, RuntreeError, RuntreeResult};

pub const DEFAULT_HTTP_PROXY_PORT: u16 = 1356;
pub const DEFAULT_HTTPS_PROXY_PORT: u16 = 1443;

static ENV_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").expect("valid env key regex"));
static IDENTIFIER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9._-]*$").expect("valid id regex"));
static ROUTE_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-zA-Z0-9](?:[a-zA-Z0-9._-]*[a-zA-Z0-9])?$").expect("valid route regex")
});
static TLD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9](?:[a-z0-9.-]*[a-z0-9])?$").expect("valid tld regex"));
static HOSTNAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-zA-Z0-9](?:[a-zA-Z0-9.-]*[a-zA-Z0-9])?$").expect("valid hostname regex")
});
static DURATION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)(ms|s|m)$").expect("valid duration regex"));

pub fn is_valid_env_key(key: &str) -> bool {
    ENV_KEY_RE.is_match(key)
}

/// Validates an entry in `secrets: [...]` (exact env/export key or trailing `*` prefix).
pub fn is_valid_secret_pattern(pattern: &str) -> bool {
    if pattern.is_empty() || (pattern.contains('*') && !pattern.ends_with('*')) {
        return false;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        !prefix.is_empty()
            && !prefix.contains('*')
            && (is_valid_env_key(prefix) || is_valid_identifier(prefix))
    } else {
        is_valid_env_key(pattern) || is_valid_identifier(pattern)
    }
}

pub fn is_valid_env_secret_pattern(pattern: &str) -> bool {
    if pattern.is_empty() || (pattern.contains('*') && !pattern.ends_with('*')) {
        return false;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        !prefix.is_empty() && !prefix.contains('*') && is_valid_env_key(prefix)
    } else {
        is_valid_env_key(pattern)
    }
}

/// Returns `true` if `key` matches any exact name or trailing `*` prefix in `patterns`.
pub fn matches_secret_pattern(key: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| {
        if let Some(prefix) = p.strip_suffix('*') {
            !prefix.is_empty() && key.starts_with(prefix)
        } else {
            key == p
        }
    })
}

pub fn valid_endpoint(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.host().is_some()
            && u.username().is_empty()
            && u.password().is_none()
    })
}

/// Validates a bare DNS wildcard preview domain suffix (e.g. `"preview.example.test"`).
/// Rejects schemes, ports, wildcards (`*`), whitespace, paths, single-label or all-numeric TLDs,
/// IP literals, and domains longer than 180 characters (ensuring `<63-char-label>.<domain>` always
/// fits within 253 bytes).
pub fn is_valid_public_domain(domain: &str) -> bool {
    if domain.trim() != domain
        || domain.is_empty()
        || domain.len() > 180
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
        || domain.parse::<std::net::IpAddr>().is_ok()
    {
        return false;
    }
    let mut last_label = "";
    let labels_ok = domain.split('.').all(|label| {
        last_label = label;
        !label.is_empty()
            && label.len() <= 63
            && label
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && label
                .as_bytes()
                .last()
                .is_some_and(u8::is_ascii_alphanumeric)
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    labels_ok && last_label.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Validates a `routing.publicUrl` / `RUNTREE_PUBLIC_URL` template.
/// Allows plain HTTP(S) origins without credentials, query, or fragment, or parameterized `{port}`
/// and/or `{host}` templates (e.g. `"https://{port}-sbx.example.test"` or `"https://{host}.preview.example.test"`).
pub fn valid_public_url_template(raw: &str) -> bool {
    if raw.chars().any(char::is_control) {
        return false;
    }
    let trimmed = raw.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return false;
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let after_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or("");
    let (authority, path_rest) = match after_scheme.find('/') {
        Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
        None => (after_scheme, ""),
    };
    if path_rest.contains("{host}") {
        return false;
    }
    let host_part = if authority.starts_with('[') {
        authority
    } else {
        authority.split_once(':').map_or(authority, |(h, _)| h)
    };
    let port_in_host = host_part.contains("{port}");
    let check_sub = |sample_port: &str, sample_host: &str| {
        let substituted = trimmed
            .replace("{port}", sample_port)
            .replace("{host}", sample_host);
        if substituted.contains('{') || substituted.contains('}') {
            return false;
        }
        url::Url::parse(&substituted).is_ok_and(|u| {
            let host_ok = match u.host() {
                None => false,
                Some(url::Host::Ipv4(_)) if port_in_host => false,
                Some(_) => true,
            };
            matches!(u.scheme(), "http" | "https")
                && host_ok
                && u.username().is_empty()
                && u.password().is_none()
                && u.query().is_none()
                && u.fragment().is_none()
        })
    };
    check_sub("1356", "app.proj") && check_sub("65535", "svc-1.proj")
}

pub fn has_interpolation(raw: &str) -> bool {
    raw.contains("{{") || raw.contains("${")
}

pub fn endpoint_context_error(path: &str) -> RuntreeError {
    RuntreeError::new(
        "TEMPLATE_CONTEXT_UNAVAILABLE",
        format!("{path} requires public configuration available before environment and route resolution"),
        ExitCode::InvalidArgs,
    )
    .with_detail("field", path.into())
    .with_detail("phase", "endpoint".into())
    .with_hint("Use a literal HTTP(S) URL, a public string export or a bound context string. See `runtree docs --schema EnvironmentConfig --field url`.")
}

/// Parses a human byte size string (`"512Mi"`, `"2Gi"`, `"100MB"`, `"256K"`, etc.) into bytes.
/// Rejects zero and overflow.
pub fn parse_byte_size(raw: &str) -> RuntreeResult<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            "Memory limit cannot be empty",
            ExitCode::InvalidArgs,
        )
        .with_hint("Use a memory limit such as \"512Mi\" or \"2Gi\"."));
    }
    let split_idx = trimmed
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(trimmed.len());
    let num_part = &trimmed[..split_idx];
    let unit_part = trimmed[split_idx..].trim().to_ascii_lowercase();
    if num_part.is_empty() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("Invalid memory limit \"{raw}\": expected a positive integer and unit"),
            ExitCode::InvalidArgs,
        )
        .with_hint("Use a memory limit such as \"512Mi\" or \"2Gi\"."));
    }
    let amount: u64 = num_part.parse().map_err(|_| {
        RuntreeError::new(
            "CONFIG_INVALID",
            format!("Memory limit \"{raw}\" exceeds supported integer range"),
            ExitCode::InvalidArgs,
        )
        .with_hint("Use a memory limit such as \"512Mi\" or \"2Gi\".")
    })?;
    if amount == 0 {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("Memory limit \"{raw}\" must be greater than 0"),
            ExitCode::InvalidArgs,
        )
        .with_hint("Use a memory limit such as \"512Mi\" or \"2Gi\"."));
    }
    let mult: u64 = match unit_part.as_str() {
        "" | "b" => 1,
        "ki" | "kib" => 1024,
        "mi" | "mib" => 1024 * 1024,
        "gi" | "gib" => 1024 * 1024 * 1024,
        "ti" | "tib" => 1024u64 * 1024 * 1024 * 1024,
        "k" | "kb" => 1_000,
        "m" | "mb" => 1_000_000,
        "g" | "gb" => 1_000_000_000,
        "t" | "tb" => 1_000_000_000_000,
        _ => {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid memory unit in \"{raw}\": expected Ki, Mi, Gi, K, M, G, KB, MB, or GB"
                ),
                ExitCode::InvalidArgs,
            )
            .with_hint("Use a memory limit such as \"512Mi\" or \"2Gi\"."));
        }
    };
    amount.checked_mul(mult).ok_or_else(|| {
        RuntreeError::new(
            "CONFIG_INVALID",
            format!("Memory limit \"{raw}\" exceeds supported byte range"),
            ExitCode::InvalidArgs,
        )
        .with_hint("Use a memory limit such as \"512Mi\" or \"2Gi\".")
    })
}

/// Parses a human age/retention duration string (`"30s"`, `"15m"`, `"24h"`, `"7d"`, `"2w"`) into seconds.
pub fn parse_age_duration_secs(raw: &str) -> RuntreeResult<u64> {
    let trimmed = raw.trim();
    let (num_part, mult) = if let Some(s) = trimmed.strip_suffix('w') {
        (s, 7 * 86_400u64)
    } else if let Some(s) = trimmed.strip_suffix('d') {
        (s, 86_400u64)
    } else if let Some(s) = trimmed.strip_suffix('h') {
        (s, 3_600u64)
    } else if let Some(s) = trimmed.strip_suffix('m') {
        (s, 60u64)
    } else if let Some(s) = trimmed.strip_suffix('s') {
        (s, 1u64)
    } else {
        return Err(RuntreeError::new(
            "INVALID_DURATION",
            format!(
                "Invalid age duration \"{raw}\": expected suffix s, m, h, d, or w (e.g. 24h, 7d, 2w)"
            ),
            ExitCode::InvalidArgs,
        ));
    };
    let val: u64 = num_part.parse().map_err(|_| {
        RuntreeError::new(
            "INVALID_DURATION",
            format!("Invalid numeric age duration \"{raw}\""),
            ExitCode::InvalidArgs,
        )
    })?;
    Ok(val.saturating_mul(mult))
}

pub fn is_valid_identifier(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && IDENTIFIER_RE.is_match(id)
}

pub fn is_valid_route_name(name: &str) -> bool {
    ROUTE_NAME_RE.is_match(name)
}

pub fn is_valid_tld(tld: &str) -> bool {
    TLD_RE.is_match(tld)
}

pub fn is_valid_direct_host(host: &str) -> bool {
    let trimmed = host.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 253
        && !trimmed.contains("..")
        && (trimmed.parse::<std::net::IpAddr>().is_ok() || HOSTNAME_RE.is_match(trimmed))
}

/// Parses a human duration string (`"250ms"`, `"20s"`, `"2m"`) into milliseconds.
pub fn parse_duration_ms(value: &str) -> RuntreeResult<u64> {
    let trimmed = value.trim();
    let Some(caps) = DURATION_RE.captures(trimmed) else {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            "Invalid duration: expected e.g. \"250ms\", \"20s\", or \"2m\"",
            ExitCode::InvalidArgs,
        ));
    };
    let amount: u64 = caps[1].parse().map_err(|_| {
        RuntreeError::new(
            "CONFIG_INVALID",
            "Duration exceeds the supported integer range",
            ExitCode::InvalidArgs,
        )
    })?;
    const MAX_DURATION_MS: u64 = 365 * 24 * 60 * 60 * 1_000;
    let mult = match &caps[2] {
        "ms" => 1,
        "s" => 1_000,
        "m" => 60_000,
        _ => unreachable!(),
    };
    let ms = amount
        .checked_mul(mult)
        .filter(|&v| v <= MAX_DURATION_MS)
        .ok_or_else(|| {
            RuntreeError::new(
                "CONFIG_INVALID",
                "Duration exceeds the supported maximum (365 days)",
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Use a shorter duration such as `30s`, `5m`, or `1440m` (at most `525600m`).",
            )
        })?;
    Ok(ms)
}

pub(super) fn default_true() -> bool {
    true
}

pub(super) fn default_dot() -> String {
    ".".to_string()
}

pub(super) fn default_tld() -> String {
    "localhost".to_string()
}

pub(super) fn default_ready_status() -> u16 {
    200
}

pub(super) fn default_ready_timeout() -> String {
    "20s".to_string()
}

pub(super) fn default_ready_interval() -> String {
    "250ms".to_string()
}

pub(super) fn default_health_interval() -> String {
    "30s".to_string()
}

pub(super) fn default_health_timeout() -> String {
    "5s".to_string()
}

pub(super) fn default_health_failures() -> u32 {
    3
}

pub(super) fn default_stop_timeout() -> String {
    "15s".to_string()
}

pub(super) fn default_max_restarts() -> u32 {
    5
}

pub(super) fn default_task_timeout() -> String {
    "2m".to_string()
}

pub(super) fn default_worktree_setup_timeout() -> String {
    "5m".to_string()
}

pub(super) fn is_true(v: &bool) -> bool {
    *v
}

pub(super) fn is_default_worktree_setup_timeout(v: &str) -> bool {
    v == "5m"
}

pub(super) fn default_verify_timeout() -> String {
    "30s".to_string()
}

pub(super) fn default_prereq_timeout() -> String {
    "10s".to_string()
}

pub(super) fn default_env_command_ttl() -> String {
    "15m".to_string()
}

pub(super) fn default_env_command_timeout() -> String {
    "15s".to_string()
}

pub(super) fn default_logs_command_timeout() -> String {
    "30s".to_string()
}

pub(super) fn is_default_route_mode(m: &RouteMode) -> bool {
    *m == RouteMode::Proxy
}

pub(super) fn default_http_method() -> String {
    "GET".to_string()
}

pub(super) fn default_proxy_url() -> String {
    "http://127.0.0.1:9090".to_string()
}

pub(super) fn default_no_proxy() -> String {
    "127.0.0.1,localhost".to_string()
}

pub(super) fn skip_codes() -> Vec<u8> {
    vec![0]
}
pub(super) fn run_codes() -> Vec<u8> {
    vec![1]
}

pub fn is_trustable_uri_scheme(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            "file" | "javascript" | "vbscript" | "data" | "blob" | "about" | "shell"
        )
}
