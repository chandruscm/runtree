//! Shared parser for Runtree `{{ ... }}` template expressions, including
//! optional peer references with explicit `??` fallbacks:
//! `{{ services.<id>?.<prop> ?? <fallback> }}`.
use runtree_protocol::{ExitCode, RuntreeError};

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

/// Returns the inner trimmed expression when `raw` is a single standalone `{{ ... }}` token
/// with no surrounding literal text or additional template blocks.
pub fn standalone_expr(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if !(trimmed.starts_with("{{") && trimmed.ends_with("}}")) {
        return None;
    }
    let inner = &trimmed[2..trimmed.len() - 2];
    if inner.contains("{{") || inner.contains("}}") {
        return None;
    }
    Some(inner.trim())
}

/// Returns true only when `raw` is *strictly* `{{ ... }}` (no leading/trailing whitespace outside).
pub fn exact_standalone_expr(raw: &str) -> Option<&str> {
    if !(raw.starts_with("{{") && raw.ends_with("}}")) {
        return None;
    }
    let inner = &raw[2..raw.len() - 2];
    if inner.contains("{{") || inner.contains("}}") {
        return None;
    }
    Some(inner.trim())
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
        } else {
            out.push(ch);
        }
    }
    Ok(Some(out))
}

fn is_service_id_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn parse_service_ref(raw: &str) -> Result<Option<ServiceRef>, TemplateSyntaxError> {
    let Some(rest) = raw.strip_prefix("services.") else {
        return Ok(None);
    };
    if let Some((svc, prop)) = rest.split_once("?.") {
        if !is_service_id_token(svc) || prop.is_empty() || prop.contains('?') {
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
    if let Some((svc, tail)) = rest.split_once(".exports.")
        && is_service_id_token(svc)
        && !tail.is_empty()
    {
        return Ok(Some(ServiceRef {
            service: svc.into(),
            optional: false,
            property: format!("exports.{tail}"),
        }));
    }
    if let Some((svc, tail)) = rest.split_once(".ports.")
        && is_service_id_token(svc)
        && !tail.is_empty()
    {
        return Ok(Some(ServiceRef {
            service: svc.into(),
            optional: false,
            property: format!("ports.{tail}"),
        }));
    }
    if let Some((svc, prop)) = rest.rsplit_once('.')
        && is_service_id_token(svc)
        && !prop.is_empty()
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
    if t.starts_with("contexts.") {
        return Ok(CoalesceTerm::ContextRef(t.into()));
    }
    if let Some(var) = t.strip_prefix("env.") {
        if !var.is_empty()
            && var
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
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
        return Ok(TemplateExpr::Single(term));
    }
    let mut terms = Vec::with_capacity(raw_parts.len());
    for part in raw_parts {
        terms.push(parse_term(part)?);
    }
    Ok(TemplateExpr::Coalesce(terms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_optional_coalesce_chains_literals_and_null() {
        let expr =
            parse_expr(r#"services.web?.origin ?? contexts.tier.values.appUrl ?? "https://a.test""#)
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
        assert_eq!(
            keep.terms()[0],
            CoalesceTerm::ServiceRef(ServiceRef {
                service: "web".into(),
                optional: true,
                property: "exports.publicUrl".into(),
            })
        );

        // Escaped quotes & ?? inside string literals stay intact.
        let lit = parse_expr(r#"services.web?.origin ?? "https://a.test/?a=1??b=2""#).unwrap();
        assert_eq!(
            lit.terms()[1],
            CoalesceTerm::Literal("https://a.test/?a=1??b=2".into())
        );
    }

    #[test]
    fn rejects_bare_optional_ref_and_malformed_coalesce() {
        assert!(matches!(
            parse_expr("services.web?.origin"),
            Err(TemplateSyntaxError::MissingFallback(_))
        ));
        assert!(matches!(
            parse_expr("services.web?.origin ??"),
            Err(TemplateSyntaxError::InvalidSyntax(_))
        ));
        assert!(matches!(
            parse_expr("?? \"fallback\""),
            Err(TemplateSyntaxError::InvalidSyntax(_))
        ));
        assert!(matches!(
            parse_expr("services.web?.origin ?? \"unterminated"),
            Err(TemplateSyntaxError::InvalidSyntax(_))
        ));
    }
}
