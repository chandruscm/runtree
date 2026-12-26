//! Shared parser and quote-aware scanner for runtree `{{ ... }}` template expressions,
//! including optional peer references with explicit `??` fallbacks:
//! `{{ services.<id>?.<prop> ?? <fallback> }}`.
use crate::config::is_valid_identifier;
use crate::{ExitCode, RuntreeError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemplateSpan<'a> {
    /// Byte start of `{{` in the input string.
    pub start: usize,
    /// Byte end (exclusive) after `}}` in the input string.
    pub end: usize,
    /// Raw slice between `{{` and `}}`.
    pub inner: &'a str,
}

impl<'a> TemplateSpan<'a> {
    pub fn raw(&self, input: &'a str) -> &'a str {
        &input[self.start..self.end]
    }
}

/// Returns the first `{{ ... }}` template span in `input` while respecting single- and
/// double-quoted literals (with backslash escapes) inside the token, without allocating.
///
/// If an expression opens a string quote and never closes it before a `}}`, falls back to the
/// first `}}` so `parse_expr` still surfaces an `unterminated string literal` diagnostic.
pub fn scan_first_template(input: &str) -> Option<TemplateSpan<'_>> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i + 1 < len {
        if bytes[i] == b'{' && bytes[i + 1] == b'{' {
            let start = i;
            let mut j = i + 2;
            let mut quote: Option<u8> = None;
            let mut first_quoted_close: Option<usize> = None;
            let mut closed_at: Option<usize> = None;

            while j < len {
                let b = bytes[j];
                if let Some(q) = quote {
                    if b == b'\\' && j + 1 < len {
                        j += 2;
                        continue;
                    }
                    if b == b'}'
                        && j + 1 < len
                        && bytes[j + 1] == b'}'
                        && first_quoted_close.is_none()
                    {
                        first_quoted_close = Some(j);
                    }
                    if b == q {
                        quote = None;
                    }
                    j += 1;
                    continue;
                }
                if b == b'"' || b == b'\'' {
                    quote = Some(b);
                    j += 1;
                    continue;
                }
                if b == b'}' && j + 1 < len && bytes[j + 1] == b'}' {
                    closed_at = Some(j);
                    break;
                }
                j += 1;
            }

            let close = closed_at.or(first_quoted_close)?;
            return Some(TemplateSpan {
                start,
                end: close + 2,
                inner: &input[start + 2..close],
            });
        }
        i += 1;
    }

    None
}

/// Scans `input` for `{{ ... }}` template tokens while respecting single- and double-quoted
/// literals (with backslash escapes) inside each token, so quoted braces such as
/// `{{ services.web?.origin ?? '{"mode":"local"}' }}` are scanned as a single expression.
///
/// If an expression opens a string quote and never closes it before a `}}`, falls back to the
/// first `}}` so `parse_expr` still surfaces an `unterminated string literal` diagnostic.
pub fn scan_templates(input: &str) -> Vec<TemplateSpan<'_>> {
    let mut spans = Vec::new();
    let mut offset = 0usize;

    while let Some(span) = scan_first_template(&input[offset..]) {
        spans.push(TemplateSpan {
            start: offset + span.start,
            end: offset + span.end,
            inner: span.inner,
        });
        offset += span.end;
    }

    spans
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceRef {
    pub service: String,
    pub optional: bool,
    pub property: String,
}

impl ServiceRef {
    pub fn export_key(&self) -> Option<&str> {
        self.property.strip_prefix("exports.")
    }

    pub fn port_name(&self) -> Option<&str> {
        self.property.strip_prefix("ports.")
    }

    pub fn canonical_path(&self) -> String {
        format!("services.{}.{}", self.service, self.property)
    }

    pub fn display_ref(&self) -> String {
        if self.optional {
            format!("services.{}?.{}", self.service, self.property)
        } else {
            format!("services.{}.{}", self.service, self.property)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoalesceTerm {
    Literal(String),
    Null,
    ServiceRef(ServiceRef),
    ContextRef(String),
    EnvVar(String),
    Other(String),
}

impl CoalesceTerm {
    pub fn display_label(&self) -> String {
        match self {
            Self::Literal(s) => format!("{s:?}"),
            Self::Null => "null".into(),
            Self::ServiceRef(r) => r.display_ref(),
            Self::ContextRef(c) => c.clone(),
            Self::EnvVar(v) => format!("env.{v}"),
            Self::Other(o) => o.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateExpr {
    Single(CoalesceTerm),
    Coalesce(Vec<CoalesceTerm>),
}

impl TemplateExpr {
    pub fn terms(&self) -> &[CoalesceTerm] {
        match self {
            Self::Single(t) => std::slice::from_ref(t),
            Self::Coalesce(v) => v.as_slice(),
        }
    }

    pub fn has_null_fallback(&self) -> bool {
        self.terms().iter().any(|t| matches!(t, CoalesceTerm::Null))
    }

    pub fn has_optional_service(&self) -> bool {
        self.terms()
            .iter()
            .any(|t| matches!(t, CoalesceTerm::ServiceRef(r) if r.optional))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateSyntaxError {
    MissingFallback(String),
    InvalidSyntax(String),
}

impl TemplateSyntaxError {
    pub fn into_runtree_error(self, field: &str) -> RuntreeError {
        match self {
            Self::MissingFallback(expr) => RuntreeError::new(
                "TEMPLATE_INVALID",
                format!("{field}: optional reference `{expr}` requires an explicit `??` fallback"),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", field.into())
            .with_hint(
                "Provide an explicit fallback after `??`, e.g. `{{ services.web?.origin ?? null }}` (preserve existing env/omit if unset) or `{{ services.web?.origin ?? \"https://fallback.example.test\" }}`.",
            ),
            Self::InvalidSyntax(msg) => RuntreeError::new(
                "TEMPLATE_INVALID",
                format!("{field}: invalid template expression ({msg})"),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", field.into())
            .with_hint(
                "Check quoted literals and `??` operands inside `{{ ... }}`. See `runtree docs --section templates`.",
            ),
        }
    }
}

/// Returns the trimmed inner expression only when `raw` is *strictly* a single `{{ ... }}`
/// token spanning the entire string (no leading or trailing text outside the braces).
pub fn exact_standalone_expr(raw: &str) -> Option<&str> {
    let spans = scan_templates(raw);
    if spans.len() == 1 && spans[0].start == 0 && spans[0].end == raw.len() {
        Some(spans[0].inner.trim())
    } else {
        None
    }
}

/// Built-in templates whose value varies across linked worktrees of the same repository.
/// Excludes `worktree.mainPath`, which is constant across all checkouts.
pub fn is_worktree_varying_builtin(other: &str) -> bool {
    if matches!(
        other,
        "worktree.slug"
            | "worktree.dbSlug"
            | "worktree.slot"
            | "worktree.branch"
            | "worktree.path"
            | "worktree.dataDir"
    ) {
        return true;
    }
    other
        .strip_prefix("worktree.slot")
        .and_then(|rest| rest.trim().strip_prefix('%'))
        .and_then(|div| div.trim().parse::<u64>().ok())
        .is_some_and(|divisor| divisor > 0)
}

/// Built-in templates whose value varies across runs within the same checkout.
pub fn is_run_varying_builtin(other: &str) -> bool {
    matches!(other, "run.id" | "run.dir")
}

/// Returns true when `other` names a built-in runtree template variable (as opposed to an
/// unrecognized identifier or unquoted literal).
pub fn is_known_builtin_term(other: &str) -> bool {
    if is_worktree_varying_builtin(other) || is_run_varying_builtin(other) {
        return true;
    }
    if matches!(
        other,
        "project"
            | "worktree.mainPath"
            | "environment"
            | "origin"
            | "wsOrigin"
            | "url"
            | "localUrl"
            | "publicUrl"
            | "hostname"
            | "port"
            | "internalUrl"
    ) {
        return true;
    }
    if let Some(port_name) = other.strip_prefix("ports.")
        && is_valid_identifier(port_name)
    {
        return true;
    }
    false
}

fn split_coalesce(input: &str) -> Result<Vec<&str>, TemplateSyntaxError> {
    let bytes = input.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'{' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            return Err(TemplateSyntaxError::InvalidSyntax(
                "nested `{{` inside template expression".into(),
            ));
        }
        if b == b'?' && i + 1 < bytes.len() && bytes[i + 1] == b'?' {
            parts.push(&input[start..i]);
            i += 2;
            start = i;
            continue;
        }
        i += 1;
    }
    if quote.is_some() {
        return Err(TemplateSyntaxError::InvalidSyntax(
            "unterminated string literal".into(),
        ));
    }
    parts.push(&input[start..]);
    Ok(parts)
}

fn parse_quoted_literal(raw: &str) -> Result<Option<String>, TemplateSyntaxError> {
    let bytes = raw.as_bytes();
    if bytes.is_empty() || (bytes[0] != b'"' && bytes[0] != b'\'') {
        return Ok(None);
    }
    let q = bytes[0];
    if bytes.len() < 2 || bytes[bytes.len() - 1] != q {
        return Err(TemplateSyntaxError::InvalidSyntax(
            "unterminated string literal".into(),
        ));
    }
    let quote_char = q as char;
    let inner = &raw[1..raw.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('\'') => out.push('\''),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => {
                    return Err(TemplateSyntaxError::InvalidSyntax(
                        "trailing escape in string literal".into(),
                    ));
                }
            }
        } else if ch == quote_char {
            return Err(TemplateSyntaxError::InvalidSyntax(
                "unescaped quote inside string literal".into(),
            ));
        } else {
            out.push(ch);
        }
    }
    Ok(Some(out))
}

fn is_valid_property_path(prop: &str) -> bool {
    if prop.is_empty()
        || prop == "exports"
        || prop == "ports"
        || prop.starts_with('.')
        || prop.ends_with('.')
        || prop.contains("..")
        || prop.contains('?')
    {
        return false;
    }
    if let Some(tail) = prop.strip_prefix("exports.") {
        return !tail.is_empty()
            && tail.split('.').all(|seg| {
                !seg.is_empty()
                    && seg
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            });
    }
    if let Some(tail) = prop.strip_prefix("ports.") {
        return is_valid_identifier(tail);
    }
    is_valid_identifier(prop) && !prop.contains('.')
}

fn parse_service_ref(raw: &str) -> Result<Option<ServiceRef>, TemplateSyntaxError> {
    let Some(rest) = raw.strip_prefix("services.") else {
        return Ok(None);
    };
    if let Some((svc, prop)) = rest.split_once("?.") {
        if !is_valid_identifier(svc) || !is_valid_property_path(prop) {
            return Err(TemplateSyntaxError::InvalidSyntax(format!(
                "malformed optional service reference `{raw}`"
            )));
        }
        return Ok(Some(ServiceRef {
            service: svc.into(),
            optional: true,
            property: prop.into(),
        }));
    }
    if rest.contains('?') {
        return Err(TemplateSyntaxError::InvalidSyntax(format!(
            "use `services.<id>?.<property>` for optional service references, got `{raw}`"
        )));
    }
    if let Some((svc, tail)) = rest.split_once(".exports.") {
        let prop = format!("exports.{tail}");
        if is_valid_identifier(svc) && is_valid_property_path(&prop) {
            return Ok(Some(ServiceRef {
                service: svc.into(),
                optional: false,
                property: prop,
            }));
        }
        return Err(TemplateSyntaxError::InvalidSyntax(format!(
            "malformed service export reference `{raw}`"
        )));
    }
    if let Some((svc, tail)) = rest.split_once(".ports.") {
        let prop = format!("ports.{tail}");
        if is_valid_identifier(svc) && is_valid_property_path(&prop) {
            return Ok(Some(ServiceRef {
                service: svc.into(),
                optional: false,
                property: prop,
            }));
        }
        return Err(TemplateSyntaxError::InvalidSyntax(format!(
            "malformed service port reference `{raw}`"
        )));
    }
    if let Some((svc, prop)) = rest.rsplit_once('.')
        && is_valid_identifier(svc)
        && is_valid_property_path(prop)
    {
        return Ok(Some(ServiceRef {
            service: svc.into(),
            optional: false,
            property: prop.into(),
        }));
    }
    Err(TemplateSyntaxError::InvalidSyntax(format!(
        "malformed service reference `{raw}`"
    )))
}

fn parse_context_ref(raw: &str) -> Result<Option<String>, TemplateSyntaxError> {
    let Some(rest) = raw.strip_prefix("contexts.") else {
        return Ok(None);
    };
    let Some((id, prop)) = rest.split_once('.') else {
        return Err(TemplateSyntaxError::InvalidSyntax(format!(
            "malformed context reference `{raw}`; use `contexts.<id>.name` or `contexts.<id>.values.<key>`"
        )));
    };
    if !is_valid_identifier(id)
        || id.contains('.')
        || prop.is_empty()
        || prop.starts_with('.')
        || prop.ends_with('.')
        || prop.contains("..")
        || prop.chars().any(char::is_whitespace)
    {
        return Err(TemplateSyntaxError::InvalidSyntax(format!(
            "malformed context reference `{raw}`; use `contexts.<id>.name` or `contexts.<id>.values.<key>`"
        )));
    }
    Ok(Some(raw.into()))
}

fn parse_term(raw: &str) -> Result<CoalesceTerm, TemplateSyntaxError> {
    let t = raw.trim();
    if t.is_empty() {
        return Err(TemplateSyntaxError::InvalidSyntax(
            "empty operand around `??`".into(),
        ));
    }
    if let Some(lit) = parse_quoted_literal(t)? {
        return Ok(CoalesceTerm::Literal(lit));
    }
    if t == "null" {
        return Ok(CoalesceTerm::Null);
    }
    if let Some(svc_ref) = parse_service_ref(t)? {
        return Ok(CoalesceTerm::ServiceRef(svc_ref));
    }
    if let Some(ctx_ref) = parse_context_ref(t)? {
        return Ok(CoalesceTerm::ContextRef(ctx_ref));
    }
    if let Some(var) = t.strip_prefix("env.") {
        if !var.is_empty() && var.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Ok(CoalesceTerm::EnvVar(var.into()));
        }
        return Err(TemplateSyntaxError::InvalidSyntax(format!(
            "invalid env variable name in `{t}`"
        )));
    }
    Ok(CoalesceTerm::Other(t.into()))
}

pub fn parse_expr(inner: &str) -> Result<TemplateExpr, TemplateSyntaxError> {
    let trimmed = inner.trim();
    let raw_parts = split_coalesce(trimmed)?;
    if raw_parts.len() == 1 {
        let term = parse_term(raw_parts[0])?;
        if let CoalesceTerm::ServiceRef(ref r) = term
            && r.optional
        {
            return Err(TemplateSyntaxError::MissingFallback(r.display_ref()));
        }
        if matches!(term, CoalesceTerm::Null) {
            return Err(TemplateSyntaxError::InvalidSyntax(
                "`null` can only be used as the final fallback after `??`".into(),
            ));
        }
        return Ok(TemplateExpr::Single(term));
    }
    let mut terms = Vec::with_capacity(raw_parts.len());
    for part in raw_parts {
        terms.push(parse_term(part)?);
    }
    if let Some(CoalesceTerm::ServiceRef(r)) = terms.last()
        && r.optional
    {
        return Err(TemplateSyntaxError::MissingFallback(r.display_ref()));
    }
    if terms[..terms.len() - 1]
        .iter()
        .any(|t| matches!(t, CoalesceTerm::Null))
    {
        return Err(TemplateSyntaxError::InvalidSyntax(
            "`null` can only be used as the final fallback after `??`".into(),
        ));
    }
    for term in &terms {
        if let CoalesceTerm::Other(other) = term
            && !is_known_builtin_term(other)
        {
            return Err(TemplateSyntaxError::InvalidSyntax(format!(
                "unknown coalesce operand `{other}` (quote string literals or check the reference name)"
            )));
        }
    }
    Ok(TemplateExpr::Coalesce(terms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_quoted_braces_and_unterminated_quotes() {
        let json_fallback = r#"{{ services.web?.origin ?? '{"mode":"local"}' }}"#;
        let spans = scan_templates(json_fallback);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].start, 0);
        assert_eq!(spans[0].end, json_fallback.len());
        let expr = parse_expr(spans[0].inner).unwrap();
        assert_eq!(
            expr.terms()[1],
            CoalesceTerm::Literal(r#"{"mode":"local"}"#.into())
        );
        assert_eq!(
            exact_standalone_expr(json_fallback),
            Some(r#"services.web?.origin ?? '{"mode":"local"}'"#)
        );

        let double_close = r#"prefix {{ services.web?.origin ?? "a}}b" }} suffix"#;
        let spans = scan_templates(double_close);
        assert_eq!(spans.len(), 1);
        let expr = parse_expr(spans[0].inner).unwrap();
        assert_eq!(expr.terms()[1], CoalesceTerm::Literal("a}}b".into()));

        // Unterminated quote still produces a span so parse_expr reports syntax error.
        let bad = r#"{{ services.web?.origin ?? "unterminated }}"#;
        let spans = scan_templates(bad);
        assert_eq!(spans.len(), 1);
        assert!(matches!(
            parse_expr(spans[0].inner),
            Err(TemplateSyntaxError::InvalidSyntax(_))
        ));
    }

    #[test]
    fn parses_optional_coalesce_chains_literals_and_null() {
        let expr = parse_expr(
            r#"services.web?.origin ?? contexts.tier.values.appUrl ?? "https://a.test""#,
        )
        .unwrap();
        assert_eq!(
            expr,
            TemplateExpr::Coalesce(vec![
                CoalesceTerm::ServiceRef(ServiceRef {
                    service: "web".into(),
                    optional: true,
                    property: "origin".into(),
                }),
                CoalesceTerm::ContextRef("contexts.tier.values.appUrl".into()),
                CoalesceTerm::Literal("https://a.test".into()),
            ])
        );

        let keep = parse_expr("services.web?.exports.publicUrl ?? null").unwrap();
        assert!(keep.has_null_fallback());
        assert!(keep.has_optional_service());

        let lit = parse_expr(r#"services.web?.origin ?? "https://a.test/?a=1??b=2""#).unwrap();
        assert_eq!(
            lit.terms()[1],
            CoalesceTerm::Literal("https://a.test/?a=1??b=2".into())
        );

        // Known built-in term as fallback is allowed.
        let builtin = parse_expr("services.web?.origin ?? origin").unwrap();
        assert_eq!(builtin.terms()[1], CoalesceTerm::Other("origin".into()));
    }

    #[test]
    fn rejects_invalid_coalesce_and_malformed_references() {
        // Bare or trailing optional ref -> MissingFallback
        assert!(matches!(
            parse_expr("services.web?.origin"),
            Err(TemplateSyntaxError::MissingFallback(_))
        ));
        assert!(matches!(
            parse_expr("services.a?.origin ?? services.b?.origin"),
            Err(TemplateSyntaxError::MissingFallback(_))
        ));
        // Standalone or non-terminal null -> InvalidSyntax
        assert!(matches!(
            parse_expr("null"),
            Err(TemplateSyntaxError::InvalidSyntax(_))
        ));
        assert!(matches!(
            parse_expr(r#"services.a?.origin ?? null ?? "dead""#),
            Err(TemplateSyntaxError::InvalidSyntax(_))
        ));
        // Unescaped inner quotes -> InvalidSyntax
        assert!(matches!(
            parse_expr(r#"services.a?.origin ?? "a" "b""#),
            Err(TemplateSyntaxError::InvalidSyntax(_))
        ));
        // Unquoted URL or typo in coalesce -> InvalidSyntax
        assert!(matches!(
            parse_expr("services.web?.origin ?? https://fallback.example.test"),
            Err(TemplateSyntaxError::InvalidSyntax(_))
        ));
        assert!(matches!(
            parse_expr("services.web?.origin ?? context.tier.name"),
            Err(TemplateSyntaxError::InvalidSyntax(_))
        ));
        // Malformed service & context refs -> InvalidSyntax
        for bad in [
            "services.-bad.origin",
            "services.web?.exports",
            "services.web?.exports.",
            "services.web?.ports.",
            "services.web.origin extra",
            "contexts.tier",
            "contexts.tier.",
            "services.web?.origin ??",
            r#"?? "fallback""#,
            r#"services.web?.origin ?? "unterminated"#,
        ] {
            assert!(
                matches!(parse_expr(bad), Err(TemplateSyntaxError::InvalidSyntax(_))),
                "expected InvalidSyntax for `{bad}`"
            );
        }
    }

    #[test]
    fn recognizes_scratch_dir_builtins_and_variance() {
        assert!(is_run_varying_builtin("run.dir"));
        assert!(is_run_varying_builtin("run.id"));
        assert!(!is_worktree_varying_builtin("run.dir"));

        assert!(is_worktree_varying_builtin("worktree.dataDir"));
        assert!(!is_run_varying_builtin("worktree.dataDir"));

        assert!(is_known_builtin_term("run.dir"));
        assert!(is_known_builtin_term("worktree.dataDir"));

        assert_eq!(
            parse_expr("run.dir").unwrap(),
            TemplateExpr::Single(CoalesceTerm::Other("run.dir".into()))
        );
        assert_eq!(
            parse_expr("worktree.dataDir").unwrap(),
            TemplateExpr::Single(CoalesceTerm::Other("worktree.dataDir".into()))
        );
        let fallback = parse_expr("services.cache?.exports.dir ?? run.dir").unwrap();
        assert_eq!(fallback.terms()[1], CoalesceTerm::Other("run.dir".into()));
    }
}
