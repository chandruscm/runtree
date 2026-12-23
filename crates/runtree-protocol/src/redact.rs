use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub const REDACTED: &str = "***REDACTED***";

/// Per-resolution redaction material. Only sent over the private launch RPC,
/// never included in status, persisted selections or diagnostic Debug output.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct SensitiveValues(std::collections::BTreeSet<String>);

impl std::fmt::Debug for SensitiveValues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SensitiveValues(..)")
    }
}

impl SensitiveValues {
    pub fn merge(&self, other: &Self) -> Self {
        let mut combined = self.0.clone();
        combined.extend(other.0.iter().cloned());
        Self(combined)
    }

    fn record_raw(&mut self, value: &str) {
        if !is_globally_redactable(value) {
            return;
        }
        self.0.insert(value.into());
        // JSON string escaping must not undo the classification of an interpolated leaf.
        let encoded = serde_json::to_string(value).unwrap();
        self.0.insert(encoded[1..encoded.len() - 1].to_owned());
        // Link query parameters are serialized after interpolation.
        self.0
            .insert(url::form_urlencoded::byte_serialize(value.as_bytes()).collect());
    }

    pub fn record(&mut self, key: &str, value: &str) {
        if !is_secret_key(key) || value.trim().is_empty() {
            return;
        }
        self.record_raw(value);
    }

    pub fn record_url(&mut self, raw: &str) {
        let Ok(url) = url::Url::parse(raw) else {
            return;
        };
        let scrubbed = scrub_text(raw);
        if let Some(pw) = url.password()
            && !pw.trim().is_empty()
            && pw.len() >= 4
            && !scrubbed.contains(pw)
        {
            self.record_raw(pw);
            let decoded: String = url::form_urlencoded::parse(pw.as_bytes())
                .map(|(k, v)| {
                    if v.is_empty() {
                        k.into_owned()
                    } else {
                        format!("{k}={v}")
                    }
                })
                .collect();
            if !decoded.trim().is_empty() && decoded.len() >= 4 && !scrubbed.contains(&decoded) {
                self.record_raw(&decoded);
            }
        }
        for pair in url.query().unwrap_or_default().split('&') {
            if let Some((key, value)) = url::form_urlencoded::parse(pair.as_bytes()).next() {
                self.record(&key, &value);
                if let Some((_, encoded)) = pair.split_once('=') {
                    self.record(&key, encoded);
                }
            }
        }
    }

    pub fn record_env(&mut self, map: &BTreeMap<String, String>) {
        for (key, value) in map {
            self.record(key, value);
            if value.contains("://") {
                self.record_url(value);
            }
            if value.starts_with(['{', '['])
                && let Ok(json) = serde_json::from_str(value)
            {
                self.record_json(&json);
            }
        }
    }

    pub fn record_exports(&mut self, exports: &BTreeMap<String, serde_json::Value>) {
        for (key, value) in exports {
            self.record_export_value(value, is_secret_key(key));
        }
    }

    fn record_export_value(&mut self, value: &serde_json::Value, force_secret: bool) {
        match value {
            serde_json::Value::String(s) => {
                if force_secret {
                    self.record_raw(s);
                }
                if s.contains("://") {
                    self.record_url(s);
                }
                if s.starts_with(['{', '['])
                    && let Ok(json) = serde_json::from_str(s)
                {
                    self.record_export_value(&json, force_secret);
                }
            }
            serde_json::Value::Object(obj) => {
                for (k, v) in obj {
                    self.record_export_value(v, force_secret || is_secret_key(k));
                }
            }
            serde_json::Value::Array(items) => {
                for v in items {
                    self.record_export_value(v, force_secret);
                }
            }
            _ => {}
        }
    }

    fn record_json(&mut self, value: &serde_json::Value) {
        self.record_export_value(value, false);
    }

    pub fn relevant_to(&self, text: &str) -> Self {
        Self(
            self.0
                .iter()
                .filter(|v| is_globally_redactable(v) && text.contains(v.as_str()))
                .cloned()
                .collect(),
        )
    }

    pub fn hide(&self, text: &str) -> String {
        let mut matches: Vec<_> = self
            .0
            .iter()
            .filter(|s| is_globally_redactable(s) && text.contains(s.as_str()))
            .collect();
        matches.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
        matches
            .into_iter()
            .fold(text.to_owned(), |t, value| t.replace(value, REDACTED))
    }

    pub fn scrub(&self, text: &str) -> String {
        scrub_text(&self.hide(text))
    }

    pub fn argv(&self, args: &[String]) -> Vec<String> {
        scrub_argv(args)
            .into_iter()
            .map(|s| self.hide(&s))
            .collect()
    }

    pub fn links(&self, links: &[crate::ResolvedLink]) -> Vec<crate::ResolvedLink> {
        links
            .iter()
            .cloned()
            .map(|mut link| {
                link.url = self.scrub(&link.url);
                link.label = self.hide(&link.label);
                link
            })
            .collect()
    }

    pub fn env(&self, map: &BTreeMap<String, String>, reveal: bool) -> BTreeMap<String, String> {
        let mut result = redact_env_map(map, reveal);
        if !reveal {
            for value in result.values_mut() {
                if self
                    .0
                    .iter()
                    .any(|s| is_globally_redactable(s) && value.contains(s.as_str()))
                {
                    *value = REDACTED.into();
                }
            }
        }
        result
    }

    pub fn hide_json(&self, value: &mut serde_json::Value) {
        match value {
            serde_json::Value::String(s) => *s = self.scrub(s),
            serde_json::Value::Array(items) => {
                for v in items {
                    self.hide_json(v);
                }
            }
            serde_json::Value::Object(obj) => {
                for (key, mut v) in std::mem::take(obj) {
                    self.hide_json(&mut v);
                    obj.insert(self.scrub(&key), v);
                }
            }
            _ => {}
        }
    }

    pub fn error(&self, mut err: crate::RuntreeError) -> crate::RuntreeError {
        err.message = self.scrub(&err.message);
        err.hint = err.hint.map(|s| self.scrub(&s));
        if let Some(details) = &mut err.details {
            for v in details.values_mut() {
                self.hide_json(v);
            }
        }
        err
    }
}

/// Returns whether a secret value is specific enough for unanchored global
/// substring replacement across free text (logs, paths, service names, errors,
/// previews, and non-secret env values).
///
/// Short values (< 8 chars) and simple single-class ASCII words/identifiers
/// (such as `postgres`, `polar`, `password`, `development`, `localhost`) are
/// skipped so common local dev defaults cannot corrupt paths, selection pairs,
/// or service names (e.g. `postgres=local` or `/var/run/postgresql/`). Those
/// secrets still receive whole-value redaction in `env` maps for secret keys,
/// URL userinfo, inline `KEY=VALUE`, and CLI option patterns.
fn is_globally_redactable(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.len() < 8 {
        return false;
    }
    if trimmed.len() < 16
        && (trimmed.bytes().all(|b| b.is_ascii_lowercase())
            || trimmed.bytes().all(|b| b.is_ascii_uppercase())
            || trimmed.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    true
}

static SECRET_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[_\-.])(?:secret|token|password|passwd|pwd|api[_-]?key|app[_-]?key|master[_-]?key|secret[_-]?key|auth[_-]?key|hmac[_-]?key|jwt[_-]?key|creds[_-]?(?:key|iv)|private[_-]?key|access[_-]?key|auth|credential|jwt|cookie|session[_-]?key|encryption[_-]?key|signing[_-]?key|webhook)(?:$|[_\-.])",
    )
    .expect("valid secret key regex")
});

static WEBHOOK_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[_\-.])(?:webhook)(?:$|[_\-.])").expect("valid webhook key regex")
});

/// Non-secret metadata suffixes (lifetimes, algorithms, flags, endpoints, file paths)
/// that should not trigger whole-value redaction — values still pass through `scrub_text`.
static NON_SECRET_METADATA_SUFFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[_\-.](?:EXPIRES_IN|EXPIRY|EXPIRATION|TTL|LIFETIME|TIMEOUT|ALGORITHM|ALG|ISSUER|AUDIENCE|HEADER|PREFIX|TYPE|ENABLED|MODE|NAME|PATH|FILE|DIR|URL|HOST|PORT|DOMAIN|ORIGIN|REDIRECT_URI|CALLBACK_URL)$",
    )
    .expect("valid metadata suffix regex")
});

static INLINE_URL_CREDS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([a-zA-Z][a-zA-Z0-9+.-]*://[^/\s:@?#]+:)([^/?#@\s]+)(@)")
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
        r#"(?i)\b([A-Z0-9_]*(?:SECRET|TOKEN|PASSWORD|PASSWD|API_KEY|APP_KEY|MASTER_KEY|SECRET_KEY|AUTH_KEY|HMAC_KEY|JWT_KEY|CREDS_KEY|CREDS_IV|PRIVATE_KEY|ACCESS_KEY|AUTH_TOKEN|JWT|WEBHOOK_URL)[A-Z0-9_]*)\s*([=:])\s*(?:"([^"]*)"|'([^']*)'|([^\s,;]+))"#,
    )
    .expect("valid inline kv secret regex")
});

static INLINE_BEARER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(Bearer\s+)([A-Za-z0-9._~+/=-]{8,})").expect("valid bearer regex")
});

static SECRET_OPTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(--(?:[\w-]*[-_])?(?:token|secret|password|passwd|api[-_]?key|app[-_]?key|master[-_]?key|secret[-_]?key|auth[-_]?key|hmac[-_]?key|jwt[-_]?key|creds[-_]?(?:key|iv)|access[-_]?key|credential|auth|cookie))([= \t]+)(?:"[^"]*"|'[^']*'|[^\s;]+)"#)
        .expect("valid secret option regex")
});

/// Keep argument boundaries, including a quoted value containing whitespace.
pub fn scrub_argv(args: &[String]) -> Vec<String> {
    let mut hide_next = false;
    args.iter()
        .map(|arg| {
            let hidden = hide_next;
            hide_next =
                !hidden && arg.starts_with("--") && !arg.contains(['=', ' ']) && is_secret_key(arg);
            if hidden {
                REDACTED.into()
            } else {
                scrub_text(arg)
            }
        })
        .collect()
}

static INLINE_KNOWN_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:sk-[A-Za-z0-9_-]{16,}|(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|(?:AKIA|ASIA)[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35})\b",
    )
    .expect("valid token regex")
});

fn normalize_camel_boundaries(key: &str) -> std::borrow::Cow<'_, str> {
    let chars: Vec<char> = key.chars().collect();
    let mut needs_split = false;
    for i in 1..chars.len() {
        let prev = chars[i - 1];
        let curr = chars[i];
        let next = chars.get(i + 1).copied();
        if ((prev.is_ascii_lowercase() || prev.is_ascii_digit()) && curr.is_ascii_uppercase())
            || (prev.is_ascii_uppercase()
                && curr.is_ascii_uppercase()
                && next.is_some_and(|n| n.is_ascii_lowercase()))
        {
            needs_split = true;
            break;
        }
    }
    if !needs_split {
        return std::borrow::Cow::Borrowed(key);
    }
    let mut out = String::with_capacity(key.len() + 4);
    for (i, &curr) in chars.iter().enumerate() {
        if i > 0 {
            let prev = chars[i - 1];
            let next = chars.get(i + 1).copied();
            if ((prev.is_ascii_lowercase() || prev.is_ascii_digit()) && curr.is_ascii_uppercase())
                || (prev.is_ascii_uppercase()
                    && curr.is_ascii_uppercase()
                    && next.is_some_and(|n| n.is_ascii_lowercase()))
            {
                out.push('_');
            }
        }
        out.push(curr);
    }
    std::borrow::Cow::Owned(out)
}

pub fn is_secret_key(key: &str) -> bool {
    let normalized = normalize_camel_boundaries(key);
    let target = normalized.as_ref();
    if WEBHOOK_KEY_RE.is_match(target) {
        return true;
    }
    SECRET_KEY_RE.is_match(target) && !NON_SECRET_METADATA_SUFFIX_RE.is_match(target)
}

pub fn strip_ansi_escapes(text: &str) -> String {
    static ANSI_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)")
            .expect("valid ansi regex")
    });
    ANSI_RE.replace_all(text, "").into_owned()
}

/// Scrubs credentials embedded in URLs, Bearer headers, known API token prefixes,
/// webhook URLs, and inline `KEY=value` secret assignments.
pub fn scrub_text(input: &str) -> String {
    let s1 = INLINE_URL_CREDS_RE.replace_all(input, format!("$1{REDACTED}$3"));
    let s2 = INLINE_WEBHOOK_URL_RE.replace_all(&s1, format!("$1{REDACTED}"));
    let s3 = INLINE_BEARER_RE.replace_all(&s2, format!("$1{REDACTED}"));
    let s4 = INLINE_KNOWN_TOKEN_RE.replace_all(&s3, REDACTED);
    let s5 = INLINE_KV_SECRET_RE.replace_all(&s4, |caps: &regex::Captures<'_>| {
        let key = &caps[1];
        if NON_SECRET_METADATA_SUFFIX_RE.is_match(key) && !WEBHOOK_KEY_RE.is_match(key) {
            caps[0].to_string()
        } else {
            format!("{key}{}{REDACTED}", &caps[2])
        }
    });
    SECRET_OPTION_RE
        .replace_all(&s5, format!("$1$2{REDACTED}"))
        .into_owned()
}

/// Redacts secret environment keys and scrubs inline credentials in remaining values.
/// Empty values remain `""` so unset variables remain clearly distinguishable.
pub fn redact_env_map(env: &BTreeMap<String, String>, reveal: bool) -> BTreeMap<String, String> {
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
