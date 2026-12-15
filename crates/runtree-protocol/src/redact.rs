use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub const REDACTED: &str = "***REDACTED***";

static SECRET_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|_|-)(?:secret|token|password|passwd|pwd|api[_-]?key|private[_-]?key|access[_-]?key|auth|credential|jwt|cookie|session[_-]?key|encryption[_-]?key|signing[_-]?key|webhook)(?:$|_|-)",
    )
    .expect("valid secret key regex")
});

static WEBHOOK_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|_|-)(?:webhook)(?:$|_|-)").expect("valid webhook key regex")
});

/// Non-secret metadata suffixes (lifetimes, algorithms, flags, endpoints, file paths)
/// that should not trigger whole-value redaction — values still pass through `scrub_text`.
static NON_SECRET_METADATA_SUFFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:_EXPIRES_IN|_EXPIRY|_EXPIRATION|_TTL|_LIFETIME|_TIMEOUT|_ALGORITHM|_ALG|_ISSUER|_AUDIENCE|_HEADER|_PREFIX|_TYPE|_ENABLED|_MODE|_NAME|_PATH|_FILE|_DIR|_URL|_HOST|_PORT|_DOMAIN|_ORIGIN|_REDIRECT_URI|_CALLBACK_URL)$",
    )
    .expect("valid metadata suffix regex")
});

static INLINE_URL_CREDS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([a-zA-Z][a-zA-Z0-9+.-]*://[^/\s:@]+:)([^@\s]+)(@)")
        .expect("valid url creds regex")
});

static INLINE_WEBHOOK_URL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(https://(?:hooks\.slack\.com/services/|(?:ptb\.|canary\.)?discord(?:app)?\.com/api/webhooks/))([A-Za-z0-9/_-]+)",
    )
    .expect("valid webhook url regex")
});

static INLINE_KV_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b([A-Z0-9_]*(?:SECRET|TOKEN|PASSWORD|PASSWD|API_KEY|PRIVATE_KEY|ACCESS_KEY|AUTH_TOKEN|JWT|WEBHOOK_URL)[A-Z0-9_]*)\s*([=:])\s*(?:"([^"]*)"|'([^']*)'|([^\s,;]+))"#,
    )
    .expect("valid inline kv secret regex")
});

static INLINE_BEARER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(Bearer\s+)([A-Za-z0-9._~+/=-]{8,})").expect("valid bearer regex")
});

static SECRET_OPTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(--(?:[\w-]*[-_])?(?:token|secret|password|passwd|api[-_]?key|access[-_]?key|credential|auth|cookie))([= \t]+)(?:"[^"]*"|'[^']*'|[^\s;]+)"#)
        .expect("valid secret option regex")
});

/// Keep argument boundaries, including a quoted value containing whitespace.
pub fn scrub_argv(args: &[String]) -> Vec<String> {
    let mut hide_next = false;
    args.iter().map(|arg| {
        let hidden = hide_next;
        hide_next = !hidden && arg.starts_with("--") && !arg.contains(['=', ' ']) && is_secret_key(arg);
        if hidden { REDACTED.into() } else { scrub_text(arg) }
    }).collect()
}

static INLINE_KNOWN_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:sk-[A-Za-z0-9_-]{16,}|(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|(?:AKIA|ASIA)[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35})\b",
    )
    .expect("valid token regex")
});

pub fn is_secret_key(key: &str) -> bool {
    if WEBHOOK_KEY_RE.is_match(key) {
        return true;
    }
    SECRET_KEY_RE.is_match(key) && !NON_SECRET_METADATA_SUFFIX_RE.is_match(key)
}

/// Scrubs credentials embedded in URLs, Bearer headers, known API token prefixes,
/// webhook URLs, and inline `KEY=value` secret assignments.
pub fn scrub_text(input: &str) -> String {
    let s1 = INLINE_URL_CREDS_RE.replace_all(input, format!("$1{REDACTED}$3"));
    let s2 = INLINE_WEBHOOK_URL_RE.replace_all(&s1, format!("$1{REDACTED}"));
    let s3 = INLINE_BEARER_RE.replace_all(&s2, format!("$1{REDACTED}"));
    let s4 = INLINE_KNOWN_TOKEN_RE.replace_all(&s3, REDACTED);
    let s5 = INLINE_KV_SECRET_RE.replace_all(&s4, format!("$1$2{REDACTED}"));
    SECRET_OPTION_RE.replace_all(&s5, format!("$1$2{REDACTED}")).into_owned()
}

/// Redacts secret environment keys and scrubs inline credentials in remaining values.
/// Empty values remain `""` so unset variables remain clearly distinguishable.
pub fn redact_env_map(
    env: &BTreeMap<String, String>,
    reveal: bool,
) -> BTreeMap<String, String> {
    if reveal {
        return env.clone();
    }
    env.iter()
        .map(|(k, v)| {
            if v.trim().is_empty() {
                (k.clone(), v.clone())
            } else if is_secret_key(k) {
                (k.clone(), REDACTED.to_string())
            } else {
                (k.clone(), scrub_text(v))
            }
        })
        .collect()
}
