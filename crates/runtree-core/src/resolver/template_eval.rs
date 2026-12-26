use regex::Regex;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use runtree_protocol::{
    ExitCode, ResolvedRouteSpec, RouteMode, RuntreeError, RuntreeResult, WorktreeInfo,
};

use super::routing::{http_origin_to_ws, port_preview};
use super::trace::EnvironmentTrace;
use super::with_resolution_context;

static SHELL_VAR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)(?:(:[-?])([^}]*))?\}").expect("valid shell var regex")
});

/// Properties available to templates from a selected service environment.
#[derive(Debug, Clone)]
pub(super) struct ServiceEndpointRef {
    pub(super) environment: String,
    pub(super) exports: BTreeMap<String, serde_json::Value>,
    pub(super) origin: Option<String>,
    pub(super) ws_origin: Option<String>,
    pub(super) url: Option<String>,
    pub(super) local_url: Option<String>,
    pub(super) public_url: Option<String>,
    pub(super) hostname: Option<String>,
    pub(super) port: Option<String>,
    pub(super) internal_url: Option<String>,
    pub(super) ports: BTreeMap<String, String>,
}

pub(crate) const MAX_INTERPOLATED_STRING_BYTES: usize = 1024 * 1024;
const MAX_INTERPOLATE_DEPTH: usize = 8;
pub(crate) const MAX_COMPOSED_JSON_DEPTH: usize = 64;

pub(crate) fn json_depth_limit_error() -> RuntreeError {
    RuntreeError::new(
        "CONFIG_INVALID",
        format!("Composed JSON value exceeds maximum nesting depth of {MAX_COMPOSED_JSON_DEPTH}"),
        ExitCode::InvalidArgs,
    )
    .with_hint("Reduce nesting across chained exports, envJson, or envJsonPatch definitions.")
}

pub(crate) fn template_expansion_limit_error(detail: impl Into<String>) -> RuntreeError {
    RuntreeError::new(
        "TEMPLATE_EXPANSION_LIMIT",
        detail.into(),
        ExitCode::InvalidArgs,
    )
    .with_hint("Reduce template nesting or export sizes to stay within template expansion limits.")
}

pub(crate) fn json_value_depth(value: &serde_json::Value) -> usize {
    let mut max_depth = 0usize;
    let mut stack: Vec<(&serde_json::Value, usize)> = vec![(value, 0)];
    while let Some((cur, depth)) = stack.pop() {
        if depth > max_depth {
            max_depth = depth;
        }
        match cur {
            serde_json::Value::Array(items) => {
                for item in items {
                    stack.push((item, depth + 1));
                }
            }
            serde_json::Value::Object(map) => {
                for v in map.values() {
                    stack.push((v, depth + 1));
                }
            }
            _ => {}
        }
    }
    max_depth
}

pub(crate) fn drop_json_value(value: serde_json::Value) {
    let mut stack = vec![value];
    while let Some(cur) = stack.pop() {
        match cur {
            serde_json::Value::Array(items) => stack.extend(items),
            serde_json::Value::Object(map) => stack.extend(map.into_values()),
            _ => {}
        }
    }
}

// Declaration order controls interpolation. Keep the existing deterministic
// encoding once the application value has been constructed.
pub(super) fn compact_json(mut value: serde_json::Value) -> String {
    value.sort_all_objects();
    value.to_string()
}

pub(crate) fn export_value_to_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => compact_json(value.clone()),
    }
}

impl ServiceEndpointRef {
    pub(super) fn with_environment(
        mut self,
        name: &str,
        endpoint: Option<&str>,
    ) -> RuntreeResult<Self> {
        self.environment = name.into();
        if let Some(raw) = endpoint {
            let url = url::Url::parse(raw).map_err(|_| {
                RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid remote URL",
                    ExitCode::InvalidArgs,
                )
            })?;
            let origin = url.origin().ascii_serialization();
            self.ws_origin = Some(http_origin_to_ws(&origin));
            self.origin = Some(origin);
            self.url = Some(raw.into());
            self.public_url = Some(raw.into());
            self.hostname = url.host_str().map(String::from);
            self.port = url.port_or_known_default().map(|p| p.to_string());
        }
        Ok(self)
    }

    fn export_value(&self, path: &str) -> Option<&serde_json::Value> {
        crate::composition::lookup_export_path(&self.exports, path)
    }

    fn property(&self, field: &str) -> Option<Cow<'_, str>> {
        match field {
            "environment" => Some(Cow::Borrowed(self.environment.as_str())),
            "origin" => self.origin.as_deref().map(Cow::Borrowed),
            "wsOrigin" => self.ws_origin.as_deref().map(Cow::Borrowed),
            "url" => self.url.as_deref().map(Cow::Borrowed),
            "localUrl" => self.local_url.as_deref().map(Cow::Borrowed),
            "publicUrl" => self.public_url.as_deref().map(Cow::Borrowed),
            "hostname" => self.hostname.as_deref().map(Cow::Borrowed),
            "port" => self.port.as_deref().map(Cow::Borrowed),
            "internalUrl" => self.internal_url.as_deref().map(Cow::Borrowed),
            _ if field.starts_with("ports.") => self
                .ports
                .get(&field[6..])
                .map(|s| Cow::Borrowed(s.as_str())),
            _ if field.starts_with("exports.") => self.export_value(&field[8..]).map(|v| match v {
                serde_json::Value::String(s) => Cow::Borrowed(s.as_str()),
                other => Cow::Owned(export_value_to_string(other)),
            }),
            _ => None,
        }
    }

    /// Services and tasks must agree on `port` even before the daemon allocates it.
    pub(super) fn new(
        id: &str,
        route: Option<&ResolvedRouteSpec>,
        ports: BTreeMap<String, String>,
        detect_port: Option<u16>,
    ) -> Self {
        let port = if let Some(route) = route {
            Some(
                route
                    .allocated_port
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| port_preview(id, None)),
            )
        } else {
            match ports.len() {
                0 => detect_port.map(|p| p.to_string()),
                1 => ports.values().next().cloned(),
                _ => None,
            }
        };
        let internal_url = route.zip(port.as_ref()).map(|(r, p)| {
            let scheme = if r.mode == RouteMode::Direct && r.https {
                "https"
            } else {
                "http"
            };
            format!("{scheme}://127.0.0.1:{p}")
        });
        Self {
            environment: String::new(),
            exports: BTreeMap::new(),
            origin: route.map(|r| r.origin.clone()),
            ws_origin: route.map(|r| r.ws_origin.clone()),
            url: route.map(|r| r.url.clone()),
            local_url: route.and_then(|r| r.local_url.clone()),
            public_url: route.and_then(|r| r.public_url.clone()),
            hostname: route.map(|r| r.hostname.clone()),
            port,
            internal_url,
            ports,
        }
    }
}

pub(super) type ServiceExportTaints =
    BTreeMap<String, BTreeMap<String, crate::composition::ExportTaint>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct TaintSignal {
    pub(super) tainted: bool,
    pub(super) mixed_json: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct TemplateCtx<'a> {
    pub(super) contexts: crate::composition::ContextInputs<'a>,
    pub(super) sensitive: &'a std::cell::RefCell<runtree_protocol::SensitiveValues>,
    pub(super) run_id: &'a str,
    pub(super) run_dir: Option<&'a str>,
    pub(super) project: &'a str,
    pub(super) service_id: Option<&'a str>,
    pub(super) scope: &'a str,
    pub(super) worktree: &'a WorktreeInfo,
    pub(super) worktree_data_dir: Option<&'a str>,
    pub(super) worktree_db_slug: &'a str,
    pub(super) worktree_slot: &'a str,
    pub(super) env_name: &'a str,
    pub(super) service_origin: Option<&'a str>,
    pub(super) service_ws_origin: Option<&'a str>,
    pub(super) service_url: Option<&'a str>,
    pub(super) service_local_url: Option<&'a str>,
    pub(super) service_public_url: Option<&'a str>,
    pub(super) service_hostname: Option<&'a str>,
    pub(super) service_port: Option<&'a str>,
    pub(super) service_internal_url: Option<&'a str>,
    pub(super) service_ports: Option<&'a BTreeMap<String, String>>,
    pub(super) service_endpoints: &'a BTreeMap<String, ServiceEndpointRef>,
    pub(super) env_map: &'a BTreeMap<String, String>,
    pub(super) env_tainted: &'a BTreeSet<String>,
    pub(super) env_json_taints: Option<&'a BTreeMap<String, crate::composition::ExportTaint>>,
    pub(super) secret_patterns: &'a [String],
    pub(super) service_export_taint: &'a ServiceExportTaints,
    pub(super) taint_flag: Option<&'a std::cell::Cell<TaintSignal>>,
    pub(super) missing_required_vars: Option<&'a std::cell::RefCell<BTreeSet<String>>>,
}

impl<'a> TemplateCtx<'a> {
    fn missing_context(&self, property: &str) -> RuntreeError {
        self.error(RuntreeError::new("CONTEXT_PROPERTY_UNAVAILABLE",
            format!("Selected configuration does not provide `{property}`"), ExitCode::InvalidArgs)
            .with_detail("property",property.into())
            .with_hint("Select a provider binding a record with this property. See `runtree docs --section composition`."))
    }

    pub(super) fn with_env<'b>(
        &'b self,
        env_map: &'b BTreeMap<String, String>,
        env_tainted: &'b BTreeSet<String>,
    ) -> TemplateCtx<'b> {
        TemplateCtx {
            env_map,
            env_tainted,
            ..*self
        }
    }

    pub(super) fn with_env_and_json<'b>(
        &'b self,
        env_map: &'b BTreeMap<String, String>,
        env_tainted: &'b BTreeSet<String>,
        env_json_taints: &'b BTreeMap<String, crate::composition::ExportTaint>,
    ) -> TemplateCtx<'b> {
        TemplateCtx {
            env_map,
            env_tainted,
            env_json_taints: Some(env_json_taints),
            ..*self
        }
    }

    pub(super) fn with_taint<'b>(
        &'b self,
        flag: &'b std::cell::Cell<TaintSignal>,
    ) -> TemplateCtx<'b> {
        TemplateCtx {
            taint_flag: Some(flag),
            ..*self
        }
    }

    fn mark_tainted(&self) {
        if let Some(flag) = self.taint_flag {
            let mut cur = flag.get();
            cur.tainted = true;
            flag.set(cur);
        }
    }

    fn mark_mixed_json_tainted(&self) {
        if let Some(flag) = self.taint_flag {
            let mut cur = flag.get();
            cur.tainted = true;
            cur.mixed_json = true;
            flag.set(cur);
        }
    }

    fn error(&self, err: RuntreeError) -> RuntreeError {
        with_resolution_context(
            self.sensitive.borrow().redact_error(err),
            self.worktree,
            self.env_name,
            self.service_id,
            self.scope,
            "resolve",
        )
        .with_detail("field", self.scope.into())
    }
}

pub fn matches_env_exclude(key: &str, patterns: &[String]) -> bool {
    for raw in patterns {
        let pat = raw.trim();
        if pat.is_empty() {
            continue;
        }
        if let Some(prefix) = pat.strip_suffix('*') {
            if key.starts_with(prefix) {
                return true;
            }
        } else if key == pat {
            return true;
        }
    }
    false
}

pub(super) fn is_mixed_structured_taint(taint: &crate::composition::ExportTaint) -> bool {
    matches!(
        taint,
        crate::composition::ExportTaint::Object { .. } | crate::composition::ExportTaint::Array(_)
    )
}

#[derive(Debug, Clone)]
pub(super) struct CoalesceResolution {
    pub label: String,
    pub chosen_term: crate::template::CoalesceTerm,
}

enum TermEval {
    Present(serde_json::Value),
    Absent,
    Null,
}

enum ExprEval {
    Value {
        value: serde_json::Value,
        coalesce: Option<CoalesceResolution>,
    },
    Null {
        skipped_peers: Vec<String>,
    },
}

pub(super) enum EnvEval {
    Value {
        value: String,
        tainted: bool,
        mixed_json: bool,
        json_taint: Option<crate::composition::ExportTaint>,
        coalesce: Option<CoalesceResolution>,
    },
    KeepExisting {
        skipped_peers: Vec<String>,
    },
}

fn service_property_unavailable(ctx: &TemplateCtx<'_>, property: &str) -> RuntreeError {
    ctx.error(
        RuntreeError::new(
            "SERVICE_PROPERTY_UNAVAILABLE",
            format!("Selected configuration does not provide `{property}`"),
            ExitCode::InvalidArgs,
        )
        .with_detail("property", property.into())
        .with_hint(
            "Check the selected environment's url, route, ports and exports. For multiple TCP ports use {{ ports.<name> }} or {{ services.<id>.ports.<name> }}.",
        ),
    )
}

fn eval_other_term(
    other: &str,
    raw_token: &str,
    ctx: &TemplateCtx<'_>,
) -> RuntreeResult<serde_json::Value> {
    let val = match other {
        "project" => ctx.project.to_string(),
        "worktree.slug" => ctx.worktree.slug.clone(),
        "worktree.dbSlug" => ctx.worktree_db_slug.to_string(),
        "worktree.slot" => ctx.worktree_slot.to_string(),
        "worktree.branch" => ctx
            .worktree
            .branch
            .clone()
            .unwrap_or_else(|| ctx.worktree.slug.clone()),
        "worktree.path" => ctx.worktree.path.clone(),
        "worktree.dataDir" => ctx
            .worktree_data_dir
            .ok_or_else(|| {
                ctx.error(
                    RuntreeError::new(
                        "SCRATCH_DIR_UNAVAILABLE",
                        "Unable to resolve `{{ worktree.dataDir }}`: runtree state directory could not be determined",
                        ExitCode::InvalidArgs,
                    )
                    .with_hint("Set `RUNTREE_HOME` or `HOME` to a writable directory."),
                )
            })?
            .to_owned(),
        "run.id" => ctx.run_id.to_owned(),
        "run.dir" => ctx
            .run_dir
            .ok_or_else(|| {
                ctx.error(
                    RuntreeError::new(
                        "SCRATCH_DIR_UNAVAILABLE",
                        "Unable to resolve `{{ run.dir }}`: runtree state directory could not be determined",
                        ExitCode::InvalidArgs,
                    )
                    .with_hint("Set `RUNTREE_HOME` or `HOME` to a writable directory."),
                )
            })?
            .to_owned(),
        "environment" => ctx
            .service_id
            .and_then(|id| ctx.service_endpoints.get(id))
            .map(|ep| ep.environment.clone())
            .unwrap_or_default(),
        "origin" => ctx
            .service_origin
            .or(ctx.service_url)
            .unwrap_or("")
            .to_string(),
        "wsOrigin" => ctx.service_ws_origin.unwrap_or("").to_string(),
        "url" => ctx.service_url.unwrap_or("").to_string(),
        "localUrl" => ctx
            .service_local_url
            .or(ctx.service_url)
            .unwrap_or("")
            .to_string(),
        "publicUrl" => ctx
            .service_public_url
            .or(ctx.service_url)
            .unwrap_or("")
            .to_string(),
        "hostname" => ctx.service_hostname.unwrap_or("").to_string(),
        "port" if ctx.service_port.is_none() && ctx.service_ports.is_some_and(|p| p.len() > 1) => {
            return Err(service_property_unavailable(ctx, other));
        }
        "port" => ctx.service_port.unwrap_or("").to_string(),
        "internalUrl" => ctx.service_internal_url.unwrap_or("").to_string(),
        _ => {
            if let Some(rest_slot) = other.strip_prefix("worktree.slot") {
                let trimmed = rest_slot.trim();
                if let Some(div_str) = trimmed.strip_prefix('%')
                    && let (Ok(slot_num), Ok(divisor)) = (
                        ctx.worktree_slot.parse::<u64>(),
                        div_str.trim().parse::<u64>(),
                    )
                    && divisor > 0
                {
                    return Ok(serde_json::Value::String((slot_num % divisor).to_string()));
                }
            }
            if let Some(port_name) = other.strip_prefix("ports.") {
                if let Some(ports_map) = ctx.service_ports
                    && let Some(val) = ports_map.get(port_name)
                {
                    return Ok(serde_json::Value::String(val.clone()));
                }
                return Ok(serde_json::Value::String(raw_token.to_string()));
            }
            raw_token.to_string()
        }
    };
    Ok(serde_json::Value::String(val))
}

fn eval_term(
    term: &crate::template::CoalesceTerm,
    ctx: &TemplateCtx<'_>,
    is_last: bool,
    raw_token: &str,
) -> RuntreeResult<TermEval> {
    use crate::template::CoalesceTerm;
    match term {
        CoalesceTerm::Literal(s) => Ok(TermEval::Present(serde_json::Value::String(s.clone()))),
        CoalesceTerm::Null => Ok(TermEval::Null),
        CoalesceTerm::ServiceRef(r) => {
            let Some(ep) = ctx.service_endpoints.get(&r.service) else {
                if r.optional {
                    return Ok(TermEval::Absent);
                }
                return Err(service_property_unavailable(ctx, &r.canonical_path()));
            };
            if let Some(export_path) = r.export_key() {
                if let Some(val) = ep.export_value(export_path) {
                    let taint =
                        lookup_export_taint(ctx.service_export_taint, &r.service, export_path);
                    if is_mixed_structured_taint(&taint) {
                        ctx.mark_mixed_json_tainted();
                    } else if taint.is_tainted() {
                        ctx.mark_tainted();
                    }
                    return Ok(TermEval::Present(val.clone()));
                }
                return Err(service_property_unavailable(ctx, &r.canonical_path()));
            }
            if let Some(val) = ep.property(&r.property) {
                return Ok(TermEval::Present(serde_json::Value::String(
                    val.into_owned(),
                )));
            }
            Err(service_property_unavailable(ctx, &r.canonical_path()))
        }
        CoalesceTerm::ContextRef(reference) => ctx
            .contexts
            .lookup(reference)
            .map(TermEval::Present)
            .ok_or_else(|| ctx.missing_context(reference)),
        CoalesceTerm::EnvVar(var_name) => {
            let (found, from_tainted, from_mixed_json) = if let Some(v) = ctx.env_map.get(var_name)
            {
                let key_pat =
                    runtree_protocol::matches_secret_pattern(var_name, ctx.secret_patterns);
                let mixed = !key_pat
                    && ctx
                        .env_json_taints
                        .and_then(|jt| jt.get(var_name))
                        .is_some_and(is_mixed_structured_taint);
                let t = ctx.env_tainted.contains(var_name) || key_pat;
                (Some(v.clone()), t, mixed)
            } else if let Ok(v) = std::env::var(var_name) {
                let t = runtree_protocol::matches_secret_pattern(var_name, ctx.secret_patterns);
                (Some(v), t, false)
            } else {
                (None, false, false)
            };
            if let Some(v) = found {
                if !v.is_empty() || is_last {
                    if from_tainted {
                        if from_mixed_json {
                            ctx.mark_mixed_json_tainted();
                        } else {
                            ctx.mark_tainted();
                            ctx.sensitive.borrow_mut().record_secret(&v);
                        }
                    }
                    return Ok(TermEval::Present(serde_json::Value::String(v)));
                }
                return Ok(TermEval::Absent);
            }
            if is_last {
                Ok(TermEval::Present(serde_json::Value::String(String::new())))
            } else {
                Ok(TermEval::Absent)
            }
        }
        CoalesceTerm::Other(other) => {
            Ok(TermEval::Present(eval_other_term(other, raw_token, ctx)?))
        }
    }
}

fn eval_template_expr(
    inner: &str,
    raw_token: &str,
    ctx: &TemplateCtx<'_>,
    field: &str,
) -> RuntreeResult<ExprEval> {
    use crate::template::{CoalesceTerm, TemplateExpr, parse_expr};
    let expr = parse_expr(inner).map_err(|err| ctx.error(err.into_runtree_error(field)))?;
    match expr {
        TemplateExpr::Single(term) => match eval_term(&term, ctx, true, raw_token)? {
            TermEval::Present(value) => Ok(ExprEval::Value {
                value,
                coalesce: None,
            }),
            TermEval::Null => Ok(ExprEval::Null {
                skipped_peers: Vec::new(),
            }),
            TermEval::Absent => unreachable!("single optional ref rejected by parse_expr"),
        },
        TemplateExpr::Coalesce(terms) => {
            let mut skipped_peers: Vec<String> = Vec::new();
            for (idx, term) in terms.iter().enumerate() {
                let is_last = idx + 1 == terms.len();
                match eval_term(term, ctx, is_last, raw_token)? {
                    TermEval::Absent => {
                        if let CoalesceTerm::ServiceRef(r) = term
                            && !skipped_peers.iter().any(|p| p == &r.service)
                        {
                            skipped_peers.push(r.service.clone());
                        }
                    }
                    TermEval::Null => {
                        return Ok(ExprEval::Null { skipped_peers });
                    }
                    TermEval::Present(value) => {
                        let label = if skipped_peers.is_empty() {
                            term.display_label()
                        } else {
                            format!(
                                "fallback: {} ({} not selected)",
                                term.display_label(),
                                skipped_peers.join(", ")
                            )
                        };
                        return Ok(ExprEval::Value {
                            value,
                            coalesce: Some(CoalesceResolution {
                                label,
                                chosen_term: term.clone(),
                            }),
                        });
                    }
                }
            }
            Ok(ExprEval::Null { skipped_peers })
        }
    }
}

pub(super) fn lookup_export_taint(
    service_export_taint: &ServiceExportTaints,
    service_id: &str,
    export_path: &str,
) -> crate::composition::ExportTaint {
    let Some(taints) = service_export_taint.get(service_id) else {
        return crate::composition::ExportTaint::Clean;
    };
    if let Some(exact) = taints.get(export_path) {
        return exact.clone();
    }
    let mut best: Option<(&str, &crate::composition::ExportTaint)> = None;
    for (k, taint) in taints {
        if export_path.len() > k.len()
            && export_path.starts_with(k.as_str())
            && export_path.as_bytes()[k.len()] == b'.'
            && best.is_none_or(|(bk, _)| k.len() > bk.len())
        {
            best = Some((k.as_str(), taint));
        }
    }
    if let Some((k, taint)) = best {
        return taint.lookup_path(&export_path[k.len() + 1..]);
    }
    crate::composition::ExportTaint::Clean
}

fn term_mixed_json_taint(
    term: &crate::template::CoalesceTerm,
    ctx: &TemplateCtx<'_>,
) -> Option<crate::composition::ExportTaint> {
    match term {
        crate::template::CoalesceTerm::ServiceRef(r) => r.export_key().and_then(|export_path| {
            let t = lookup_export_taint(ctx.service_export_taint, &r.service, export_path);
            is_mixed_structured_taint(&t).then_some(t)
        }),
        crate::template::CoalesceTerm::EnvVar(var_name) => ctx
            .env_json_taints
            .and_then(|jt| jt.get(var_name))
            .filter(|t| is_mixed_structured_taint(t))
            .cloned(),
        _ => None,
    }
}

pub(super) fn interpolate_env_value(
    input: &str,
    ctx: &TemplateCtx<'_>,
    field: &str,
) -> RuntreeResult<EnvEval> {
    let taint = std::cell::Cell::new(TaintSignal::default());
    let tracked = ctx.with_taint(&taint);
    if let Some(inner) = crate::template::exact_standalone_expr(input)
        && let Ok(expr) = crate::template::parse_expr(inner)
    {
        if matches!(
            expr,
            crate::template::TemplateExpr::Coalesce(_)
                | crate::template::TemplateExpr::Single(crate::template::CoalesceTerm::Null)
        ) {
            return match eval_template_expr(inner, input, &tracked, field)? {
                ExprEval::Null { skipped_peers } => Ok(EnvEval::KeepExisting { skipped_peers }),
                ExprEval::Value { value, coalesce } => {
                    let json_taint = coalesce
                        .as_ref()
                        .and_then(|c| term_mixed_json_taint(&c.chosen_term, &tracked));
                    let raw_rendered = export_value_to_string(&value);
                    let expanded = if coalesce.as_ref().is_some_and(|c| {
                        matches!(c.chosen_term, crate::template::CoalesceTerm::Literal(_))
                    }) {
                        let mut out = String::with_capacity(raw_rendered.len());
                        interpolate_string_inner(&raw_rendered, &tracked, 1, false, &mut out)?;
                        out
                    } else {
                        if raw_rendered.len() > MAX_INTERPOLATED_STRING_BYTES {
                            return Err(tracked.error(template_expansion_limit_error(format!(
                                "Template expansion exceeded maximum size of {MAX_INTERPOLATED_STRING_BYTES} bytes"
                            ))));
                        }
                        raw_rendered
                    };
                    let sig = taint.get();
                    Ok(EnvEval::Value {
                        value: expanded,
                        tainted: sig.tainted,
                        mixed_json: sig.mixed_json,
                        json_taint,
                        coalesce,
                    })
                }
            };
        }
        if let crate::template::TemplateExpr::Single(term) = expr {
            let json_taint = term_mixed_json_taint(&term, &tracked);
            let value = interpolate_string(input, &tracked)?;
            let sig = taint.get();
            return Ok(EnvEval::Value {
                value,
                tainted: sig.tainted,
                mixed_json: sig.mixed_json,
                json_taint,
                coalesce: None,
            });
        }
    }
    let standalone_shell_jt = SHELL_VAR_RE
        .captures(input.trim())
        .filter(|caps| caps.get(0).is_some_and(|m| m.as_str() == input.trim()))
        .and_then(|caps| {
            let var = &caps[1];
            ctx.env_json_taints
                .and_then(|jt| jt.get(var))
                .filter(|t| is_mixed_structured_taint(t))
                .cloned()
        });
    let value = interpolate_string(input, &tracked)?;
    let sig = taint.get();
    Ok(EnvEval::Value {
        value,
        tainted: sig.tainted,
        mixed_json: sig.mixed_json,
        json_taint: standalone_shell_jt,
        coalesce: None,
    })
}

fn push_bounded(out: &mut String, piece: &str, ctx: &TemplateCtx<'_>) -> RuntreeResult<()> {
    if out.len().saturating_add(piece.len()) > MAX_INTERPOLATED_STRING_BYTES {
        return Err(ctx.error(template_expansion_limit_error(format!(
            "Template expansion exceeded maximum size of {MAX_INTERPOLATED_STRING_BYTES} bytes"
        ))));
    }
    out.push_str(piece);
    Ok(())
}

struct ShellVarSpan<'a> {
    var: &'a str,
    op: Option<&'a str>,
    arg: Option<&'a str>,
    len: usize,
}

/// Parses `${VAR}`, `${VAR:-default}`, or `${VAR:?message}` starting at byte 0 of `input`,
/// allowing balanced `{{ ... }}` and nested `${ ... }` inside the authored default/message.
fn parse_shell_var_span(input: &str) -> Option<ShellVarSpan<'_>> {
    let bytes = input.as_bytes();
    if bytes.len() < 4 || bytes[0] != b'$' || bytes[1] != b'{' {
        return None;
    }
    if !(bytes[2].is_ascii_alphabetic() || bytes[2] == b'_') {
        return None;
    }
    let mut idx = 3usize;
    while idx < bytes.len() && (bytes[idx].is_ascii_alphanumeric() || bytes[idx] == b'_') {
        idx += 1;
    }
    let var = &input[2..idx];
    if idx >= bytes.len() {
        return None;
    }
    if bytes[idx] == b'}' {
        return Some(ShellVarSpan {
            var,
            op: None,
            arg: None,
            len: idx + 1,
        });
    }
    if bytes[idx] == b':'
        && idx + 1 < bytes.len()
        && (bytes[idx + 1] == b'-' || bytes[idx + 1] == b'?')
    {
        let op = &input[idx..idx + 2];
        let arg_start = idx + 2;
        let mut j = arg_start;
        let mut brace_depth = 0usize;
        while j < bytes.len() {
            if bytes[j] == b'{'
                && j + 1 < bytes.len()
                && bytes[j + 1] == b'{'
                && let Some(span) = crate::template::scan_templates(&input[j..])
                    .into_iter()
                    .next()
                && span.start == 0
            {
                j += span.end;
                continue;
            }
            if bytes[j] == b'$' && j + 1 < bytes.len() && bytes[j + 1] == b'{' {
                brace_depth += 1;
                j += 2;
                continue;
            }
            if bytes[j] == b'}' {
                if brace_depth == 0 {
                    return Some(ShellVarSpan {
                        var,
                        op: Some(op),
                        arg: Some(&input[arg_start..j]),
                        len: j + 1,
                    });
                }
                brace_depth -= 1;
            }
            j += 1;
        }
    }
    None
}

fn interpolate_string_inner(
    input: &str,
    ctx: &TemplateCtx<'_>,
    depth: usize,
    expand_templates: bool,
    out: &mut String,
) -> RuntreeResult<()> {
    if depth > MAX_INTERPOLATE_DEPTH {
        return Err(ctx.error(template_expansion_limit_error(format!(
            "Template expansion exceeded maximum nesting depth of {MAX_INTERPOLATE_DEPTH}"
        ))));
    }
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        // Docker-Compose-style `$${VAR}` -> literal `${VAR}` escape.
        if bytes[i] == b'$' && i + 2 < len && bytes[i + 1] == b'$' && bytes[i + 2] == b'{' {
            push_bounded(out, "${", ctx)?;
            i += 3;
            continue;
        }
        // Author-written `{{ ... }}` template span.
        if expand_templates
            && bytes[i] == b'{'
            && i + 1 < len
            && bytes[i + 1] == b'{'
            && let Some(span) = crate::template::scan_templates(&input[i..])
                .into_iter()
                .next()
            && span.start == 0
        {
            let inner = span.inner.trim();
            match eval_template_expr(inner, span.raw(&input[i..]), ctx, ctx.scope)? {
                ExprEval::Value { value, coalesce } => {
                    let rendered = export_value_to_string(&value);
                    // Only an authored literal fallback in `?? "..."` may contain `${VAR}`
                    // expressions; runtime values are pushed verbatim and never re-scanned.
                    if coalesce.as_ref().is_some_and(|c| {
                        matches!(c.chosen_term, crate::template::CoalesceTerm::Literal(_))
                    }) {
                        interpolate_string_inner(&rendered, ctx, depth + 1, false, out)?;
                    } else {
                        push_bounded(out, &rendered, ctx)?;
                    }
                }
                ExprEval::Null { .. } => {
                    return Err(ctx.error(
                        RuntreeError::new(
                            "TEMPLATE_INVALID",
                            "`?? null` cannot be embedded inside a string value",
                            ExitCode::InvalidArgs,
                        )
                        .with_hint(
                            "Provide a string fallback (for example `?? \"\"` or `?? \"https://fallback.example.test\"`) when embedding inside text or commands.",
                        ),
                    ));
                }
            }
            i += span.end;
            continue;
        }
        // Author-written `${VAR}`, `${VAR:-default}`, or `${VAR:?message}`.
        if bytes[i] == b'$'
            && i + 1 < len
            && bytes[i + 1] == b'{'
            && let Some(span) = parse_shell_var_span(&input[i..])
        {
            let (resolved, is_tainted, is_mixed_json) =
                if let Some(val) = ctx.env_map.get(span.var).filter(|v| !v.is_empty()) {
                    let key_pat =
                        runtree_protocol::matches_secret_pattern(span.var, ctx.secret_patterns);
                    let mixed = !key_pat
                        && ctx
                            .env_json_taints
                            .and_then(|jt| jt.get(span.var))
                            .is_some_and(is_mixed_structured_taint);
                    let tainted = ctx.env_tainted.contains(span.var) || key_pat;
                    (Some(val.clone()), tainted, mixed)
                } else if let Ok(val) = std::env::var(span.var)
                    && !val.is_empty()
                {
                    let tainted =
                        runtree_protocol::matches_secret_pattern(span.var, ctx.secret_patterns);
                    (Some(val), tainted, false)
                } else {
                    (None, false, false)
                };

            if let Some(val) = resolved {
                if is_tainted {
                    if is_mixed_json {
                        ctx.mark_mixed_json_tainted();
                    } else {
                        ctx.mark_tainted();
                        ctx.sensitive.borrow_mut().record_secret(&val);
                    }
                }
                // Runtime environment values are pushed verbatim and never re-scanned.
                push_bounded(out, &val, ctx)?;
            } else if span.op == Some(":?") {
                if let Some(sink) = ctx.missing_required_vars {
                    sink.borrow_mut().insert(span.var.to_string());
                    push_bounded(out, &format!("<UNSET:{}>", span.var), ctx)?;
                } else {
                    let custom = span.arg.map(str::trim).filter(|s| !s.is_empty());
                    let msg = match custom {
                        Some(reason) => format!(
                            "Required environment variable \"{}\" is unset or empty: {reason}",
                            span.var
                        ),
                        None => format!(
                            "Required environment variable \"{}\" is unset or empty",
                            span.var
                        ),
                    };
                    return Err(ctx.error(
                        RuntreeError::new("REQUIRED_ENV_MISSING", msg, ExitCode::InvalidArgs)
                            .with_detail("variable", span.var.into())
                            .with_hint(format!(
                                "Define {} in your environment's envFile (e.g. .env.staging) or pass it in the shell environment. To preview without local secrets, pass `--dry-run --allow-missing-env`.",
                                span.var
                            )),
                    ));
                }
            } else if let Some(default_raw) = span.arg {
                let default_start = out.len();
                interpolate_string_inner(default_raw, ctx, depth + 1, expand_templates, out)?;
                let rendered_default = &out[default_start..];
                if runtree_protocol::matches_secret_pattern(span.var, ctx.secret_patterns)
                    && !rendered_default.is_empty()
                {
                    ctx.mark_tainted();
                    ctx.sensitive.borrow_mut().record_secret(rendered_default);
                }
            }
            i += span.len;
            continue;
        }
        // Advance literal chunk up to the next `$` or `{` (always ASCII UTF-8 boundaries).
        let start = i;
        i += 1;
        while i < len && bytes[i] != b'$' && bytes[i] != b'{' {
            i += 1;
        }
        push_bounded(out, &input[start..i], ctx)?;
    }
    Ok(())
}

pub(super) fn interpolate_string(input: &str, ctx: &TemplateCtx<'_>) -> RuntreeResult<String> {
    let mut out = String::with_capacity(input.len());
    interpolate_string_inner(input, ctx, 0, true, &mut out)?;
    Ok(out)
}

fn lookup_standalone_value(
    input: &str,
    ctx: &TemplateCtx<'_>,
) -> RuntreeResult<Option<(serde_json::Value, crate::composition::ExportTaint)>> {
    let Some(inner) = crate::template::exact_standalone_expr(input) else {
        return Ok(None);
    };
    let expr = crate::template::parse_expr(inner)
        .map_err(|err| ctx.error(err.into_runtree_error(ctx.scope)))?;
    match expr {
        crate::template::TemplateExpr::Coalesce(_)
        | crate::template::TemplateExpr::Single(crate::template::CoalesceTerm::Null) => {
            let flag = std::cell::Cell::new(TaintSignal::default());
            let tracked = ctx.with_taint(&flag);
            match eval_template_expr(inner, input, &tracked, ctx.scope)? {
                ExprEval::Value { value, coalesce } => {
                    let t = if let Some(ref c) = coalesce
                        && let crate::template::CoalesceTerm::ServiceRef(r) = &c.chosen_term
                        && let Some(export_path) = r.export_key()
                    {
                        lookup_export_taint(ctx.service_export_taint, &r.service, export_path)
                    } else if flag.get().tainted {
                        crate::composition::ExportTaint::Tainted
                    } else {
                        crate::composition::ExportTaint::Clean
                    };
                    if is_mixed_structured_taint(&t) {
                        ctx.mark_mixed_json_tainted();
                    } else if t.is_tainted() {
                        ctx.mark_tainted();
                    }
                    Ok(Some((value, t)))
                }
                ExprEval::Null { .. } => Ok(Some((
                    serde_json::Value::Null,
                    crate::composition::ExportTaint::Clean,
                ))),
            }
        }
        crate::template::TemplateExpr::Single(crate::template::CoalesceTerm::ContextRef(r)) => ctx
            .contexts
            .lookup(&r)
            .map(|v| Some((v, crate::composition::ExportTaint::Clean)))
            .ok_or_else(|| ctx.missing_context(&r)),
        crate::template::TemplateExpr::Single(crate::template::CoalesceTerm::ServiceRef(r)) => {
            if let Some(export_path) = r.export_key()
                && let Some(ep) = ctx.service_endpoints.get(&r.service)
            {
                if let Some(val) = ep.export_value(export_path) {
                    let t = lookup_export_taint(ctx.service_export_taint, &r.service, export_path);
                    if is_mixed_structured_taint(&t) {
                        ctx.mark_mixed_json_tainted();
                    } else if t.is_tainted() {
                        ctx.mark_tainted();
                    }
                    return Ok(Some((val.clone(), t)));
                }
                return Err(service_property_unavailable(ctx, &r.canonical_path()));
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

pub(super) fn record_tainted_rendered_string(
    rendered: &str,
    sig: TaintSignal,
    sensitive: &std::cell::RefCell<runtree_protocol::SensitiveValues>,
) {
    if sig.tainted && !(sig.mixed_json && rendered.trim().starts_with(['{', '['])) {
        sensitive.borrow_mut().record_secret(rendered);
    }
}

pub(super) fn interpolate_probe_string(raw: &str, ctx: &TemplateCtx<'_>) -> RuntreeResult<String> {
    let flag = std::cell::Cell::new(TaintSignal::default());
    let rendered = interpolate_string(raw, &ctx.with_taint(&flag))?;
    record_tainted_rendered_string(&rendered, flag.get(), ctx.sensitive);
    Ok(rendered)
}

pub(super) fn interpolate_json_value(
    val: &serde_json::Value,
    ctx: &TemplateCtx<'_>,
) -> RuntreeResult<serde_json::Value> {
    let (rendered, taint) = render_json(val, ctx, false, None)?;
    if taint.is_tainted() {
        taint.record_tainted_values(&rendered, &mut ctx.sensitive.borrow_mut());
    }
    Ok(rendered)
}

pub(super) fn render_json(
    val: &serde_json::Value,
    ctx: &TemplateCtx<'_>,
    render_keys: bool,
    trace: Option<(&mut Vec<serde_json::Value>, String)>,
) -> RuntreeResult<(serde_json::Value, crate::composition::ExportTaint)> {
    render_json_inner(val, ctx, render_keys, trace, 0)
}

fn render_json_inner(
    val: &serde_json::Value,
    ctx: &TemplateCtx<'_>,
    render_keys: bool,
    mut trace: Option<(&mut Vec<serde_json::Value>, String)>,
    depth: usize,
) -> RuntreeResult<(serde_json::Value, crate::composition::ExportTaint)> {
    if depth > MAX_COMPOSED_JSON_DEPTH {
        return Err(ctx.error(json_depth_limit_error()));
    }
    match val {
        serde_json::Value::String(s) => {
            if let Some((structured, taint)) = lookup_standalone_value(s, ctx)? {
                if depth + json_value_depth(&structured) > MAX_COMPOSED_JSON_DEPTH {
                    drop_json_value(structured);
                    return Err(ctx.error(json_depth_limit_error()));
                }
                return Ok((structured, taint));
            }
            let flag = std::cell::Cell::new(TaintSignal::default());
            let rendered = interpolate_string(s, &ctx.with_taint(&flag))?;
            let sig = flag.get();
            let t = if sig.tainted {
                if sig.mixed_json {
                    ctx.mark_mixed_json_tainted();
                } else {
                    ctx.mark_tainted();
                }
                record_tainted_rendered_string(&rendered, sig, ctx.sensitive);
                crate::composition::ExportTaint::Tainted
            } else {
                crate::composition::ExportTaint::Clean
            };
            Ok((serde_json::Value::String(rendered), t))
        }
        serde_json::Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            let mut elem_taints = Vec::with_capacity(arr.len());
            let mut any_tainted = false;
            for (i, v) in arr.iter().enumerate() {
                let child = trace
                    .as_mut()
                    .map(|(changes, path)| (&mut **changes, format!("{path}[{i}]")));
                let (rv, rt) = render_json_inner(v, ctx, render_keys, child, depth + 1)?;
                if rt.is_tainted() {
                    any_tainted = true;
                }
                elem_taints.push(rt);
                out.push(rv);
            }
            let t = if any_tainted {
                crate::composition::ExportTaint::Array(elem_taints)
            } else {
                crate::composition::ExportTaint::Clean
            };
            Ok((serde_json::Value::Array(out), t))
        }
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            let mut tainted_keys = BTreeSet::new();
            let mut taint_map = BTreeMap::new();
            let mut seen = BTreeMap::new();
            for (i, (k, v)) in map.iter().enumerate() {
                let (key, key_tainted) = if render_keys {
                    let kflag = std::cell::Cell::new(TaintSignal::default());
                    let rk = interpolate_string(k, &ctx.with_taint(&kflag))?;
                    let ksig = kflag.get();
                    if ksig.tainted {
                        ctx.mark_tainted();
                        record_tainted_rendered_string(&rk, ksig, ctx.sensitive);
                    }
                    (rk, ksig.tainted)
                } else {
                    (k.clone(), false)
                };
                let child = trace.as_mut().map(|(changes, path)| {
                    if let Some(prior) = seen.insert(key.clone(), i) {
                        changes.push(crate::composition::fields::overwrite(path, prior, i));
                    }
                    (&mut **changes, format!("{path}[{i}]"))
                });
                let (rv, rt) = render_json_inner(v, ctx, render_keys, child, depth + 1)?;
                if key_tainted {
                    tainted_keys.insert(key.clone());
                }
                if rt.is_tainted() {
                    taint_map.insert(key.clone(), rt);
                } else {
                    taint_map.remove(&key);
                }
                out.insert(key, rv);
            }
            let t = if tainted_keys.is_empty() && taint_map.is_empty() {
                crate::composition::ExportTaint::Clean
            } else {
                crate::composition::ExportTaint::Object {
                    tainted_keys,
                    values: taint_map,
                }
            };
            Ok((serde_json::Value::Object(out), t))
        }
        other => Ok((other.clone(), crate::composition::ExportTaint::Clean)),
    }
}

/// Applies RFC 7396 JSON Merge Patch recursively (`null` removes keys; objects merge; scalars/arrays replace),
/// enforcing `MAX_COMPOSED_JSON_DEPTH` to prevent unbounded nesting across chained patches.
pub(crate) fn json_merge_patch(
    target: &mut serde_json::Value,
    patch: serde_json::Value,
) -> RuntreeResult<()> {
    json_merge_patch_bounded(target, patch, 0)
}

fn json_merge_patch_bounded(
    target: &mut serde_json::Value,
    patch: serde_json::Value,
    depth: usize,
) -> RuntreeResult<()> {
    if depth > MAX_COMPOSED_JSON_DEPTH {
        drop_json_value(patch);
        return Err(json_depth_limit_error());
    }
    match patch {
        serde_json::Value::Object(patch_map) => {
            if !target.is_object() {
                let prev =
                    std::mem::replace(target, serde_json::Value::Object(serde_json::Map::new()));
                drop_json_value(prev);
            }
            let target_map = target.as_object_mut().expect("object target");
            for (k, v) in patch_map {
                if v.is_null() {
                    if let Some(removed) = target_map.shift_remove(&k) {
                        drop_json_value(removed);
                    }
                } else if let Some(existing) = target_map.get_mut(&k) {
                    json_merge_patch_bounded(existing, v, depth + 1)?;
                } else {
                    let mut slot = serde_json::Value::Null;
                    json_merge_patch_bounded(&mut slot, v, depth + 1)?;
                    target_map.insert(k, slot);
                }
            }
            Ok(())
        }
        other => {
            if depth + json_value_depth(&other) > MAX_COMPOSED_JSON_DEPTH {
                drop_json_value(other);
                return Err(json_depth_limit_error());
            }
            let prev = std::mem::replace(target, other);
            drop_json_value(prev);
            Ok(())
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_env_json_and_patch(
    env_json: &BTreeMap<String, serde_json::Value>,
    env_json_patch: &BTreeMap<String, serde_json::Value>,
    env_map: &mut BTreeMap<String, String>,
    env_tainted: &mut BTreeSet<String>,
    env_json_taints: &mut BTreeMap<String, crate::composition::ExportTaint>,
    explicit_keys: &mut BTreeSet<String>,
    env_warnings: &mut Vec<String>,
    applied_patches: &mut usize,
    assumed_patch_targets: &mut Vec<String>,
    owner_label: &str,
    base_ctx: &TemplateCtx<'_>,
    mut trace: Option<&mut EnvironmentTrace>,
) -> RuntreeResult<()> {
    let scope_label = base_ctx.scope;
    for (k, raw_val) in env_json {
        let changes = trace.as_deref_mut().map(|t| {
            (
                t.changes
                    .entry(format!("{scope_label}.envJson.{k}"))
                    .or_default(),
                "envJson".into(),
            )
        });
        let (rendered, mut val_taint) = render_json(
            raw_val,
            &base_ctx.with_env_and_json(env_map, env_tainted, env_json_taints),
            true,
            changes,
        )?;
        if runtree_protocol::matches_secret_pattern(k, base_ctx.secret_patterns) {
            val_taint = crate::composition::ExportTaint::Tainted;
        }
        if val_taint.is_tainted() {
            let mut sv = base_ctx.sensitive.borrow_mut();
            val_taint.record_tainted_values(&rendered, &mut sv);
        }
        let serialized = compact_json(rendered);
        if matches!(val_taint, crate::composition::ExportTaint::Tainted) {
            base_ctx.sensitive.borrow_mut().record_secret(&serialized);
        }
        if val_taint.is_tainted() {
            env_tainted.insert(k.clone());
            env_json_taints.insert(k.clone(), val_taint);
        } else {
            env_tainted.remove(k);
            env_json_taints.remove(k);
        }
        env_map.insert(k.clone(), serialized);
        explicit_keys.insert(k.clone());
    }
    for (k, raw_patch) in env_json_patch {
        let mut changes = trace.as_deref_mut().map(|t| {
            t.changes
                .entry(format!("{scope_label}.envJsonPatch.{k}"))
                .or_default()
        });
        let (rendered_patch, patch_taint) = render_json(
            raw_patch,
            &base_ctx.with_env_and_json(env_map, env_tainted, env_json_taints),
            true,
            changes.as_deref_mut().map(|c| (c, "envJsonPatch".into())),
        )?;
        let mut base_val = match env_map.get(k) {
            Some(existing_str) if !existing_str.trim().is_empty() => {
                *applied_patches += 1;
                serde_json::from_str::<serde_json::Value>(existing_str).map_err(|e| {
                    base_ctx.error(RuntreeError::new(
                        "ENV_JSON_PATCH_ERROR",
                        format!(
                            "Cannot apply envJsonPatch to \"{k}\": existing value is not valid JSON ({e})"
                        ),
                        ExitCode::InvalidArgs,
                    ))
                    .with_detail("variable", serde_json::json!(k))
                    .with_hint(format!(
                        "Ensure \"{k}\" in your envFiles/env contains valid JSON, or use `envJson` to define the full JSON value directly."
                    ))
                })?
            }
            _ => {
                env_warnings.push(format!(
                    "envJsonPatch for \"{k}\" ({scope_label}) found no existing value in envFiles/env; initialized a new JSON value from the patch."
                ));
                assumed_patch_targets.push(format!("{owner_label}:{k}"));
                serde_json::Value::Object(serde_json::Map::new())
            }
        };
        let mut base_taint = env_json_taints.get(k).cloned().unwrap_or_else(|| {
            if env_tainted.contains(k) {
                crate::composition::ExportTaint::Tainted
            } else {
                crate::composition::ExportTaint::Clean
            }
        });
        if let Some(changes) = changes {
            crate::composition::fields::patch_changes(
                Some(&base_val),
                &rendered_patch,
                &[],
                changes,
            );
        }
        base_taint.merge_patch(&base_val, &rendered_patch, patch_taint);
        json_merge_patch(&mut base_val, rendered_patch).map_err(|err| base_ctx.error(err))?;
        if runtree_protocol::matches_secret_pattern(k, base_ctx.secret_patterns) {
            base_taint = crate::composition::ExportTaint::Tainted;
        }
        if base_taint.is_tainted() {
            let mut sv = base_ctx.sensitive.borrow_mut();
            base_taint.record_tainted_values(&base_val, &mut sv);
        }
        let serialized = compact_json(base_val);
        if matches!(base_taint, crate::composition::ExportTaint::Tainted) {
            base_ctx.sensitive.borrow_mut().record_secret(&serialized);
        }
        if base_taint.is_tainted() {
            env_tainted.insert(k.clone());
            env_json_taints.insert(k.clone(), base_taint);
        } else {
            env_tainted.remove(k);
            env_json_taints.remove(k);
        }
        env_map.insert(k.clone(), serialized);
        explicit_keys.insert(k.clone());
    }
    Ok(())
}
