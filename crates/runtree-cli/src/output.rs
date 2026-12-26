use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use runtree_core::worktrees::WorktreeHydrateResult;
use runtree_daemon::orchestrator::{StartDeploymentResult, StopDeploymentResult};
use runtree_protocol::{
    EnvironmentConfig, ExitCode, RouteMode, RouteProtocol, RuntreeConfig, RuntreeError,
    ServiceRouteConfig,
};

static FORCE_TEXT: AtomicBool = AtomicBool::new(false);

pub fn set_force_text(enabled: bool) {
    FORCE_TEXT.store(enabled, Ordering::Relaxed);
}

pub fn is_force_text() -> bool {
    FORCE_TEXT.load(Ordering::Relaxed)
}

pub fn should_emit_json(json_flag: bool) -> bool {
    json_flag || (!FORCE_TEXT.load(Ordering::Relaxed) && !std::io::stdout().is_terminal())
}

pub fn print_json_ok_compact(mut payload: Value, next_actions: &[String], compact: bool) {
    if let Value::Object(ref mut map) = payload {
        map.insert("ok".to_string(), Value::Bool(true));
        if !next_actions.is_empty() {
            map.insert("nextActions".to_string(), json!(next_actions));
        }
        if compact {
            writeln_stdout(&format!("{payload}"));
        } else {
            writeln_stdout(&format!("{payload:#}"));
        }
    } else {
        print_json_status(true, payload, next_actions);
    }
}

pub fn format_observation_event_text(ev: &runtree_protocol::ObservationEvent) -> String {
    match ev {
        runtree_protocol::ObservationEvent::Log {
            seq,
            dt_ms,
            service,
            pane,
            text,
            json,
            repeat,
            last_dt_ms,
            ..
        } => {
            let mut line = format!("{seq} {dt_ms:+}ms");
            if let Some(svc) = service {
                line.push_str(&format!(" [{svc}]"));
            }
            if let Some(p) = pane {
                line.push_str(&format!(" ({p})"));
            }
            line.push(' ');
            if let Some(t) = text {
                line.push_str(t);
            } else if let Some(m) = json {
                line.push_str(&serde_json::to_string(m).unwrap_or_default());
            }
            if let Some(rep) = repeat
                && *rep > 1
            {
                if let Some(last_dt) = last_dt_ms {
                    line.push_str(&format!(" (x{rep}, {last_dt:+}ms)"));
                } else {
                    line.push_str(&format!(" (x{rep})"));
                }
            }
            line
        }
        runtree_protocol::ObservationEvent::Lifecycle {
            seq,
            dt_ms,
            service,
            event,
            exit_code,
            detail,
            ..
        } => {
            let svc_part = service
                .as_deref()
                .map(|s| format!(":{s}"))
                .unwrap_or_default();
            let code_part = exit_code.map(|c| format!(" exit={c}")).unwrap_or_default();
            let detail_part = detail
                .as_deref()
                .map(|d| format!(" {d}"))
                .unwrap_or_default();
            format!("{seq} {dt_ms:+}ms [lifecycle{svc_part}] {event}{code_part}{detail_part}")
        }
        runtree_protocol::ObservationEvent::Mark {
            seq,
            dt_ms,
            name,
            auto,
            note,
        } => {
            let kind = if *auto { "mark:auto" } else { "mark" };
            let note_part = note.as_deref().map(|n| format!(" {n}")).unwrap_or_default();
            format!("{seq} {dt_ms:+}ms [{kind}] {name}{note_part}")
        }
        runtree_protocol::ObservationEvent::Proxy(r) => {
            let svc_part = r
                .service
                .as_deref()
                .map(|s| format!(":{s}"))
                .unwrap_or_default();
            let err_part = r
                .upstream_error
                .as_deref()
                .map(|e| format!(" err={e}"))
                .unwrap_or_default();
            format!(
                "{} [proxy{svc_part}] {} {}{} -> {} ({}ms) req={}{err_part}",
                r.seq, r.method, r.host, r.path, r.status, r.ttfb_ms, r.request_id
            )
        }
    }
}

pub fn format_observation_event_plain_lines(
    ev: &runtree_protocol::ObservationEvent,
) -> Vec<String> {
    match ev {
        runtree_protocol::ObservationEvent::Log { text, json, .. } => {
            let line = if let Some(t) = text {
                Some(t.clone())
            } else {
                json.as_ref()
                    .map(|m| serde_json::to_string(m).unwrap_or_default())
            };
            match line {
                Some(l) => vec![l],
                None => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

pub fn print_log_summary_text(summary: &runtree_protocol::LogSummaryResponse) {
    let rb = if summary.retained_after_rollback {
        " rolled-back"
    } else {
        ""
    };
    outln!("# run={} cursor={}{rb}", summary.run_id, summary.cursor);
    for svc in &summary.services {
        let state = format!("{:?}", svc.state).to_ascii_lowercase();
        if let Some(cap) = svc.on_demand_logs {
            let modes = match (cap.pull, cap.stream) {
                (true, true) => "pull,stream",
                (true, false) => "pull",
                (false, true) => "stream",
                (false, false) => "none",
            };
            outln!("{}  state={state}  logs=on-demand ({modes})", svc.service);
            continue;
        }
        let exit_part = svc
            .exit_code
            .map(|c| format!(" exit={c}"))
            .unwrap_or_default();
        let health_part = svc
            .health
            .map(|h| format!(" health={}", format!("{h:?}").to_ascii_lowercase()))
            .unwrap_or_default();
        let idle_part = svc
            .last_output_ago_ms
            .map(|ms| format!("{ms}ms"))
            .unwrap_or_else(|| "-".into());
        let range_part = svc
            .seq_range
            .map(|[a, b]| format!(" seq={a}..{b}"))
            .unwrap_or_default();
        outln!(
            "{}  state={state}{exit_part} gen={} lines={} evicted={} last10s={} idle={idle_part}{range_part}{health_part}",
            svc.service,
            svc.generation,
            svc.buffered_lines,
            svc.evicted_lines,
            svc.lines_last_10s
        );
    }
    let c = &summary.proxy.counts;
    if c.s2xx + c.s3xx + c.s4xx + c.s5xx + c.errors > 0 {
        outln!(
            "proxy  2xx={} 3xx={} 4xx={} 5xx={} errors={}",
            c.s2xx,
            c.s3xx,
            c.s4xx,
            c.s5xx,
            c.errors
        );
        for err in &summary.proxy.recent_errors {
            let svc = err.service.as_deref().unwrap_or("-");
            outln!(
                "  {} [{}] {}{} -> {} ({}ms) req={}",
                err.method,
                svc,
                err.host,
                err.path,
                err.status,
                err.ttfb_ms,
                err.request_id
            );
        }
    }
}

pub fn format_log_query_text_lines(
    resp: &runtree_protocol::LogQueryResponse,
    count_only: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    let mut header = format!("# run={}", resp.run_id);
    if let Some(ref svc) = resp.service {
        header.push_str(&format!(" service={svc}"));
    }
    header.push_str(&format!(" base={}", resp.base_ts));
    if let Some(ref src) = resp.source {
        header.push_str(&format!(" source={src}"));
    }
    if let Some([a, b]) = resp.seq_range {
        header.push_str(&format!(" showing={a}..{b}"));
    }
    header.push_str(&format!(" next={}", resp.next_cursor));
    if let Some(ex) = resp.excluded_count {
        header.push_str(&format!(" excluded={ex}"));
    }
    if let Some(om) = resp.omitted_count {
        header.push_str(&format!(" omitted={om}"));
    }
    if resp.dropped_before_cursor {
        header.push_str(" dropped-before-cursor");
    }
    if resp.retained_after_rollback {
        header.push_str(" rolled-back");
    }
    if let Some(settled) = resp.settled {
        let ms = resp.settle_wait_ms.unwrap_or(0);
        header.push_str(&format!(" settled={settled}({ms}ms)"));
    }
    lines.push(header);

    if count_only || !resp.counts.is_empty() {
        if resp.counts.is_empty() {
            lines.push("# 0 matches".into());
        } else {
            for c in &resp.counts {
                let range = match (c.first_seq, c.last_seq) {
                    (Some(a), Some(b)) => format!(" seq={a}..{b}"),
                    _ => String::new(),
                };
                lines.push(format!("{}\tcount={}{range}", c.service, c.count));
            }
        }
        return lines;
    }

    let first_ev_seq = resp
        .events
        .first()
        .map(runtree_protocol::ObservationEvent::seq);
    let head_omitted = resp
        .omitted_seq_range
        .zip(first_ev_seq)
        .is_some_and(|([_, ob], first)| ob < first);

    let mut emitted_omitted = false;
    if head_omitted && let Some(ref hint) = resp.hint {
        lines.push(format!("# {hint}"));
        emitted_omitted = true;
    }
    for ev in &resp.events {
        if !emitted_omitted
            && let Some([oa, ob]) = resp.omitted_seq_range
            && ev.seq() > ob
        {
            let count = resp.omitted_count.unwrap_or(0);
            if resp.source.as_deref() == Some("on-demand") {
                let hint_part = resp.hint.as_deref().unwrap_or(
                    "pass a larger `-n` / `--max-bytes`, or narrow `--since` / `--grep`",
                );
                lines.push(format!("# {count} lines omitted -- {hint_part}"));
            } else {
                lines.push(format!(
                    "# {count} lines omitted (seq {oa}..{ob}) -- inspect with: runtree logs --between {oa}..{ob}"
                ));
            }
            emitted_omitted = true;
        }
        lines.push(format_observation_event_text(ev));
    }
    if !emitted_omitted && let Some(ref hint) = resp.hint {
        lines.push(format!("# {hint}"));
    }
    lines
}

pub fn print_log_query_text(resp: &runtree_protocol::LogQueryResponse, count_only: bool) {
    for line in format_log_query_text_lines(resp, count_only) {
        if !writeln_stdout(&line) {
            break;
        }
    }
}

pub fn print_log_query_stderr(resp: &runtree_protocol::LogQueryResponse) {
    if !writeln_stderr("# captured-logs") {
        return;
    }
    for line in format_log_query_text_lines(resp, false) {
        if !writeln_stderr(&line) {
            break;
        }
    }
}

pub fn format_traffic_record_text(rec: &runtree_protocol::TrafficRecord) -> String {
    let svc = rec.service.as_deref().unwrap_or("-");
    let src = match rec.source {
        runtree_protocol::TrafficSource::Traffic => "",
        runtree_protocol::TrafficSource::Verify => " [verify]",
        runtree_protocol::TrafficSource::Ready => " [ready]",
        runtree_protocol::TrafficSource::Health => " [health]",
    };
    let err_part = rec
        .upstream_error
        .as_deref()
        .map(|e| format!(" err={e}"))
        .unwrap_or_default();
    format!(
        "{} {} [{}]{src} {} {}{} -> {} ({}ms) req={} trace={}{err_part}",
        rec.seq,
        rec.ts,
        svc,
        rec.method,
        rec.host,
        rec.path,
        rec.status,
        rec.ttfb_ms,
        rec.request_id,
        rec.trace_id
    )
}

pub fn print_traffic_query_text(resp: &runtree_protocol::TrafficQueryResponse) {
    let trunc = if resp.truncated { " truncated" } else { "" };
    outln!(
        "# traffic records={} matched={} next={}{trunc}",
        resp.records.len(),
        resp.total_matched,
        resp.next_cursor
    );
    for rec in &resp.records {
        outln!("{}", format_traffic_record_text(rec));
    }
    if let Some(err_req_id) = resp
        .records
        .iter()
        .find(|r| r.status >= 400 || r.upstream_error.is_some())
        .and_then(|r| (!r.request_id.is_empty()).then_some(r.request_id.as_str()))
    {
        outln!("# tip: correlate logs with `runtree logs --request-id {err_req_id} --text`");
    }
}

/// Write to stdout without panicking when a downstream pipe reader (`head`, `jq`, etc.) closes early.
pub fn write_stdout(text: &str) -> bool {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|_| out.flush()) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => false,
        Err(e) => {
            let _ = writeln!(io::stderr(), "Error writing stdout: {e}");
            false
        }
    }
}

pub fn writeln_stdout(text: &str) -> bool {
    let mut out = io::stdout().lock();
    match out
        .write_all(text.as_bytes())
        .and_then(|_| out.write_all(b"\n"))
        .and_then(|_| out.flush())
    {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => false,
        Err(e) => {
            let _ = writeln!(io::stderr(), "Error writing stdout: {e}");
            false
        }
    }
}

#[allow(unused_macros)]
macro_rules! out {
    ($($arg:tt)*) => {{
        let _ = crate::output::write_stdout(&format!($($arg)*));
    }};
}

macro_rules! outln {
    () => {{
        let _ = crate::output::writeln_stdout("");
    }};
    ($($arg:tt)*) => {{
        let _ = crate::output::writeln_stdout(&format!($($arg)*));
    }};
}

/// Write to stderr without panicking when a downstream pipe reader (`2>&1 | head`) closes early.
pub fn write_stderr(text: &str) -> bool {
    let mut err = io::stderr().lock();
    match err.write_all(text.as_bytes()).and_then(|_| err.flush()) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => false,
        Err(_) => false,
    }
}

pub fn writeln_stderr(text: &str) -> bool {
    let mut err = io::stderr().lock();
    match err
        .write_all(text.as_bytes())
        .and_then(|_| err.write_all(b"\n"))
        .and_then(|_| err.flush())
    {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => false,
        Err(_) => false,
    }
}

macro_rules! err_outln {
    () => {{
        let _ = crate::output::writeln_stderr("");
    }};
    ($($arg:tt)*) => {{
        let _ = crate::output::writeln_stderr(&format!($($arg)*));
    }};
}

pub(crate) use err_outln;
#[allow(unused_imports)]
pub(crate) use out;
pub(crate) use outln;

/// Builds a `ProgressSink` that forwards library progress lines and hook output to `stderr`
/// using `BrokenPipe`-safe writers when `enabled` is true, or a silent no-op sink otherwise.
pub fn stderr_progress_sink(enabled: bool) -> runtree_core::worktrees::ProgressSink {
    if !enabled {
        return runtree_core::worktrees::ProgressSink::default();
    }
    runtree_core::worktrees::ProgressSink::new(
        |line| {
            let _ = writeln_stderr(line);
        },
        |chunk| {
            let mut err = io::stderr().lock();
            let _ = err.write_all(chunk).and_then(|_| err.flush());
        },
    )
}

pub fn print_json_status(ok: bool, mut payload: Value, next_actions: &[String]) {
    if let Value::Object(ref mut map) = payload {
        map.insert("ok".to_string(), Value::Bool(ok));
        if !next_actions.is_empty() {
            map.insert("nextActions".to_string(), json!(next_actions));
        }
        if payload["compact"] == true {
            writeln_stdout(&format!("{payload}"));
        } else {
            writeln_stdout(&format!("{payload:#}"));
        }
    } else {
        let mut obj = Map::new();
        obj.insert("ok".into(), Value::Bool(ok));
        obj.insert("data".into(), payload);
        if !next_actions.is_empty() {
            obj.insert("nextActions".into(), json!(next_actions));
        }
        writeln_stdout(&serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default());
    }
}

pub fn print_json_ok(payload: Value, next_actions: &[String]) {
    print_json_status(true, payload, next_actions);
}

#[derive(serde::Serialize)]
pub struct DoctorIssue {
    code: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<std::collections::BTreeMap<String, Value>>,
}

#[derive(Default)]
pub struct DoctorSummary {
    failures: Vec<DoctorIssue>,
    warnings: Vec<DoctorIssue>,
}

impl DoctorSummary {
    pub fn failure(&mut self, code: &str, message: &str, hint: Option<&str>) {
        self.issue(true, code, message, hint);
    }

    pub fn issue(
        &mut self,
        blocking: bool,
        code: &str,
        message: &str,
        hint: Option<&str>,
    ) -> &mut DoctorIssue {
        let issues = if blocking {
            &mut self.failures
        } else {
            &mut self.warnings
        };
        issues.push(DoctorIssue {
            code: code.into(),
            message: message.into(),
            hint: hint.map(str::to_string),
            check: None,
            selection: None,
            details: None,
        });
        issues.last_mut().unwrap()
    }

    pub fn print(&self, worktree: &str, target: &str, presets: usize, healthy: bool, json: bool) {
        if json {
            let mut actions = vec![];
            for hint in self
                .failures
                .iter()
                .chain(&self.warnings)
                .filter_map(|issue| issue.hint.as_ref())
            {
                if !actions.contains(hint) {
                    actions.push(hint.clone());
                }
            }
            print_json_status(
                healthy,
                json!({
                    "compact": true, "worktree": worktree, "target": target,
                    "healthy": healthy, "validPresets": presets,
                    "failures": self.failures, "warnings": self.warnings,
                }),
                &actions,
            );
        } else {
            let status = if healthy {
                "✓ checks passed"
            } else {
                "✖ checks failed"
            };
            let target = if target.is_empty() {
                "repository"
            } else {
                target
            };
            outln!("{worktree} · {target} · Valid presets: {presets} · {status}");
            for (icon, issues) in [("✖", &self.failures), ("!", &self.warnings)] {
                for issue in issues {
                    outln!("  {icon} {}", issue.message);
                    if let Some(hint) = &issue.hint {
                        outln!("    → {hint}");
                    }
                }
            }
        }
    }
}

pub fn print_contexts(plan: &runtree_core::composition::Composition) {
    for (id, binding) in &plan.contexts {
        outln!(
            "Context {id}: {} (from {})",
            binding.name,
            binding.bound_by.join(", ")
        );
    }
}

fn describe_endpoint(
    config: &RuntreeConfig,
    plan: &runtree_core::composition::Composition,
    service: &str,
    env: &EnvironmentConfig,
    effective_https: bool,
) -> String {
    if let Some(url) = plan.resolved_endpoint(service).or(env.url.as_deref()) {
        return url.to_string();
    }
    if let Some(route) = &env.route {
        match route {
            ServiceRouteConfig::Enabled(false) => {}
            ServiceRouteConfig::Enabled(true) => {
                if config.routing.mode == RouteMode::Direct || config.routing.enabled {
                    let mode = match config.routing.mode {
                        RouteMode::Proxy => "proxy",
                        RouteMode::Direct => "direct",
                    };
                    let https = match config.routing.mode {
                        RouteMode::Proxy => effective_https,
                        RouteMode::Direct => config.routing.https,
                    };
                    let scheme = if https { " https" } else { "" };
                    return format!("{mode}{scheme} :auto");
                }
            }
            ServiceRouteConfig::Detailed(obj) => {
                let effective_mode = obj.mode.unwrap_or(config.routing.mode);
                if effective_mode == RouteMode::Direct || config.routing.enabled {
                    let mode = match effective_mode {
                        RouteMode::Proxy => "proxy",
                        RouteMode::Direct => "direct",
                    };
                    let https = match effective_mode {
                        RouteMode::Proxy => effective_https,
                        RouteMode::Direct => match obj.protocol {
                            Some(RouteProtocol::Https) => true,
                            Some(RouteProtocol::Http) => false,
                            None => config.routing.https,
                        },
                    };
                    let scheme = if https { " https" } else { "" };
                    let port = obj
                        .app_port
                        .map(|p| format!(":{p}"))
                        .unwrap_or_else(|| ":auto".into());
                    return format!("{mode}{scheme} {port}");
                }
            }
        }
    }
    if let Some(ports) = &env.ports {
        let entries: Vec<String> = ports
            .normalized_entries()
            .into_iter()
            .map(|(name, port)| match port {
                None => format!("{name}:auto"),
                Some(p) => format!("{name}:{p}"),
            })
            .collect();
        if !entries.is_empty() {
            return format!("ports {}", entries.join(", "));
        }
    }
    if env.command.trim().is_empty() && !env.exports.is_empty() {
        let keys: Vec<&str> = env.exports.keys().map(String::as_str).collect();
        return format!("exports {}", keys.join(", "));
    }
    "—".into()
}

pub fn print_explanation(
    worktree: &str,
    id: &str,
    config: &RuntreeConfig,
    plan: &runtree_core::composition::Composition,
    verbose: bool,
    effective_https: bool,
) {
    fn names(ids: &BTreeSet<String>) -> String {
        if ids.is_empty() {
            "—".into()
        } else {
            ids.iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        }
    }
    outln!(
        "{worktree} · {} · {id}\n",
        plan.preset.as_deref().unwrap_or("Custom")
    );
    print_contexts(plan);
    if !plan.contexts.is_empty() {
        outln!();
    }
    let mut rows = vec![
        [
            "Service",
            "Environment",
            "Provider",
            "Endpoint",
            "Waits for",
            "Reads from",
        ]
        .map(String::from),
    ];
    for service in &plan.startup_order {
        let s = &plan.services[service];
        let env = plan.environment(&config.services, service);
        rows.push([
            service.clone(),
            plan.selections[service].clone(),
            match s.ownership {
                "shared" | "managed" => format!("{} · {:?}", s.ownership, s.scope).to_lowercase(),
                other => other.into(),
            },
            describe_endpoint(config, plan, service, env, effective_https),
            names(&s.waits_for),
            names(&s.reads_from),
        ]);
    }
    let widths = std::array::from_fn::<_, 6, _>(|i| {
        rows.iter().map(|row| row[i].chars().count()).max().unwrap()
    });
    for row in rows {
        let mut line = String::new();
        for (field, width) in row.iter().zip(widths).take(5) {
            line.push_str(&format!("{field:<width$}  "));
        }
        line.push_str(&row[5]);
        outln!("{line}");
    }
    outln!("\nStartup order: {}", plan.format_launch_waves());
    let non_proc = plan.non_process_services();
    if !non_proc.is_empty() {
        let items: Vec<String> = non_proc
            .into_iter()
            .map(|(id, kind)| format!("{id} ({kind})"))
            .collect();
        outln!("No process to start: {}", items.join(", "));
    }
    if plan.services.values().any(|s| !s.export_inputs.is_empty()) {
        outln!("Value order:   {}", plan.value_order.join(" → "));
    }
    // Generic export/patch flow (who publishes exports and which peers consume them).
    let mut export_consumers: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    for (consumer, s) in &plan.services {
        for (provider, prop) in s.export_reads().keys().chain(
            s.optional_export_reads()
                .keys()
                .filter(|(provider, _)| plan.selections.contains_key(provider.as_str())),
        ) {
            let root_key = prop.split('.').next().unwrap_or(prop.as_str());
            export_consumers
                .entry((provider.as_str(), root_key))
                .or_default()
                .insert(consumer.as_str());
        }
    }
    let mut flow_lines = Vec::new();
    for service in &plan.startup_order {
        let s = &plan.services[service];
        let env = plan.environment(&config.services, service);
        let read_contexts: BTreeSet<&str> = s
            .context_reads
            .keys()
            .filter_map(|r| r.split('.').nth(1))
            .collect();
        if !s.requires.is_empty() {
            flow_lines.push(format!(
                "{service} requires: {} (selection only)",
                names(&s.requires)
            ));
        }
        if !s.optional_reads.is_empty() {
            let items: Vec<String> = s
                .optional_reads
                .iter()
                .map(|peer| {
                    if plan.selections.contains_key(peer) {
                        format!("{peer} (selected)")
                    } else {
                        format!("{peer} (not selected; fallback active)")
                    }
                })
                .collect();
            flow_lines.push(format!("{service} optionally reads: {}", items.join(", ")));
        }
        if !read_contexts.is_empty() {
            let list: Vec<&str> = read_contexts.into_iter().collect();
            flow_lines.push(format!("{service} reads context: {}", list.join(", ")));
        }
        if !env.exports.is_empty() {
            for key in env.exports.keys() {
                let patched = if env.exports_patch.contains_key(key) {
                    " (patched)"
                } else {
                    ""
                };
                if let Some(consumers) = export_consumers.get(&(service.as_str(), key.as_str())) {
                    let list: Vec<&str> = consumers.iter().copied().collect();
                    flow_lines.push(format!(
                        "{service} exports {key}{patched} → read by {}",
                        list.join(", ")
                    ));
                }
            }
        }
        if s.reuse_external_declared {
            flow_lines.push(format!(
                "{service}: external reuse declared; checked at launch"
            ));
        }
    }
    for line in flow_lines {
        outln!("{line}");
    }
    if verbose {
        for (service, s) in &plan.services {
            for (peer, fields) in &s.requirements {
                for (relation, paths) in [
                    ("waits for", &fields.waits_for),
                    ("requires", &fields.requires),
                    ("reads from", &fields.reads_from),
                    ("tasks require", &fields.task_requires),
                ] {
                    if !paths.is_empty() {
                        outln!("{service} {relation} {peer}: {}", names(paths));
                    }
                }
            }
            for (peer, paths) in s.optional_read_sites() {
                if !paths.is_empty() {
                    outln!("{service} optionally reads {peer}: {}", names(paths));
                }
            }
        }
    }
    let compat_rows: Vec<(String, String)> = plan
        .services
        .iter()
        .filter(|(_, s)| !s.compatible_with.is_empty())
        .map(|(service, s)| {
            let env = &plan.selections[service];
            let rules = s
                .compatible_with
                .iter()
                .map(|(target, allowed)| format!("{target}: {}", allowed.join(", ")))
                .collect::<Vec<_>>()
                .join("; ");
            (format!("{service}={env}"), rules)
        })
        .collect();
    if !compat_rows.is_empty() {
        outln!("Compatibility:");
        let width = compat_rows
            .iter()
            .map(|(lhs, _)| lhs.chars().count())
            .max()
            .unwrap_or(0);
        for (lhs, rules) in compat_rows {
            outln!("  {lhs:<width$}  → {rules}");
        }
    }
    if !plan.protected.is_empty() {
        let cat = runtree_core::composition::catalog(config);
        let labels: Vec<String> = plan
            .protected
            .iter()
            .map(|pair| {
                if let Some((svc, _)) = pair.split_once('=') {
                    let env = plan.environment(&config.services, svc);
                    let sources = cat.protection_sources(env);
                    let extra: Vec<&str> = sources
                        .iter()
                        .map(String::as_str)
                        .filter(|s| *s != "environment")
                        .collect();
                    if !extra.is_empty() {
                        return format!("{pair} ({})", extra.join(", "));
                    }
                }
                pair.clone()
            })
            .collect();
        outln!("Requires confirmation: {}", labels.join(", "));
    }
}

pub fn print_design_inspection(report: &runtree_core::inspect::DesignInspection) {
    let process_split = if report.coverage.process_free_compositions > 0 {
        format!(
            "; start processes: {}, use only settings or existing services: {}",
            report.coverage.process_running_compositions, report.coverage.process_free_compositions
        )
    } else {
        String::new()
    };
    let completeness = if report.coverage.exhaustive {
        format!(
            "{} valid selections (requires confirmation: {}{process_split})",
            report.coverage.valid_compositions, report.coverage.protected_compositions
        )
    } else {
        let space = report
            .coverage
            .search_space
            .map(|n| format!("; selection space {n}"))
            .unwrap_or_default();
        format!(
            "at least {} valid selections (requires confirmation: at least {}; partial search{space}{process_split})",
            report.coverage.valid_compositions, report.coverage.protected_compositions
        )
    };
    outln!(
        "{} · Services: {} · Environments: {} · Presets: {} · {completeness}",
        report.project,
        report.coverage.service_count,
        report.coverage.environment_count,
        report.coverage.preset_count,
    );

    if !report.contexts.is_empty() {
        outln!("\nContexts");
        for (ctx_id, ctx) in &report.contexts {
            let names: Vec<&str> = ctx.records.keys().map(String::as_str).collect();
            outln!("  {ctx_id}: {}", names.join(" | "));
            outln!("    Establishes {ctx_id}:");
            for (rec_name, rec) in &ctx.records {
                let binders = if rec.bound_by.is_empty() {
                    "(unbound)".to_string()
                } else {
                    rec.bound_by.join(", ")
                };
                let flags = match (rec.confirm, rec.mixed_protection) {
                    (true, _) => " [Requires confirmation]",
                    (false, true) => " [Some choices require confirmation]",
                    _ => "",
                };
                outln!("      {rec_name}: {binders}{flags}");
            }
            if !ctx.unbound_siblings.is_empty() {
                outln!(
                    "    Independent (bind: null): {}",
                    ctx.unbound_siblings.join(", ")
                );
            }
            if !ctx.consumers_only.is_empty() {
                outln!(
                    "    Consumes {ctx_id} (without binding): {}",
                    ctx.consumers_only.join(", ")
                );
            } else if !ctx.readers.is_empty() {
                outln!("    Read by: {}", ctx.readers.join(", "));
            }
        }
    }

    outln!("\nServices & choices");
    for (svc_id, svc) in &report.services {
        let envs: Vec<String> = svc
            .environments
            .iter()
            .map(|(name, e)| {
                let mut tags = vec![e.ownership.to_string()];
                let concrete_binds: Vec<String> = e
                    .binds
                    .iter()
                    .filter_map(|(k, v)| v.as_ref().map(|rec| format!("{k}={rec}")))
                    .collect();
                if !concrete_binds.is_empty() {
                    tags.push(format!("binds {}", concrete_binds.join(", ")));
                } else if !e.reads_contexts.is_empty() {
                    tags.push(format!("reads {}", e.reads_contexts.join(", ")));
                }
                if !e.optional_reads.is_empty() {
                    tags.push(format!("optional {}", e.optional_reads.join(", ")));
                }
                if e.protected {
                    tags.push("Requires confirmation".into());
                } else if e.transitively_protected {
                    tags.push("Every valid selection requires confirmation".into());
                }
                if !e.reachable {
                    tags.push("unreachable".into());
                }
                format!("{name} ({})", tags.join(", "))
            })
            .collect();
        outln!("  {svc_id}: {}", envs.join(" | "));
        for (name, e) in &svc.environments {
            if !e.always_requires.is_empty() {
                outln!(
                    "    {svc_id}={name} always requires: {}",
                    e.always_requires.join(", ")
                );
            }
        }
    }

    if !report.sharing.worktree_scoped.is_empty()
        || !report.sharing.repository_scoped.is_empty()
        || !report.sharing.external_reuse_declared.is_empty()
    {
        outln!("\nSharing");
        if !report.sharing.repository_scoped.is_empty() {
            outln!(
                "  repository: {}",
                report.sharing.repository_scoped.join(", ")
            );
        }
        if !report.sharing.worktree_scoped.is_empty() {
            outln!(
                "  worktree:   {}",
                report.sharing.worktree_scoped.join(", ")
            );
        }
        if !report.sharing.external_reuse_declared.is_empty() {
            outln!(
                "  external reuse declared: {}",
                report.sharing.external_reuse_declared.join(", ")
            );
        }
    }

    if !report.coverage.representative_compositions.is_empty() {
        outln!("\nRepresentative valid commands");
        for rep in &report.coverage.representative_compositions {
            let prot = if rep.protected.is_empty() {
                ""
            } else {
                "  [Requires confirmation]"
            };
            outln!("  {}{prot}", rep.command);
        }
    }

    if !report.coverage.unattached_tasks.is_empty() {
        outln!(
            "\nManual / unattached tasks: {}",
            report.coverage.unattached_tasks.join(", ")
        );
    }

    if !report.observations.is_empty() {
        outln!("\nReview observations");
        for obs in &report.observations {
            outln!("  - [{}] {}", obs.kind, obs.message);
        }
    }
}

pub fn print_selection_diff(diff: &runtree_core::diff::SelectionDiff, include_all: bool) {
    let left_label =
        runtree_core::composition::selection_key(&diff.left.selections).replace(',', " ");
    let right_label =
        runtree_core::composition::selection_key(&diff.right.selections).replace(',', " ");
    let left_prot = if diff.left.protected.is_empty() {
        ""
    } else {
        " [Requires confirmation]"
    };
    let right_prot = if diff.right.protected.is_empty() {
        ""
    } else {
        " [Requires confirmation]"
    };
    let mode_tag = if diff.configured {
        " · configured (pre-override)"
    } else {
        " · effective"
    };
    outln!("Diff ({}{mode_tag})", diff.worktree);
    outln!("  Left:  {left_label} [{}]{left_prot}", diff.left.id);
    outln!("  Right: {right_label} [{}]{right_prot}", diff.right.id);

    if !diff.contexts.is_empty() {
        outln!("\nContexts");
        for ctx in &diff.contexts {
            let l = ctx.left.as_deref().unwrap_or("—");
            let r = ctx.right.as_deref().unwrap_or("—");
            let lp = if ctx.left_protected {
                " [Requires confirmation]"
            } else {
                ""
            };
            let rp = if ctx.right_protected {
                " [Requires confirmation]"
            } else {
                ""
            };
            if ctx.status == "unchanged" {
                outln!("  {}: {l}{lp} (unchanged)", ctx.context);
            } else {
                outln!("  {}: {l}{lp} → {r}{rp}", ctx.context);
            }
        }
    }

    for (svc_id, svc) in &diff.services {
        let env_hdr = match (&svc.left_environment, &svc.right_environment) {
            (Some(l), Some(r)) if l == r => format!("{svc_id}={l}"),
            (Some(l), Some(r)) => format!("{svc_id}: {l} → {r}"),
            (None, Some(r)) => format!("{svc_id}: (absent) → {r}"),
            (Some(l), None) => format!("{svc_id}: {l} → (absent)"),
            (None, None) => svc_id.clone(),
        };
        outln!("\n{env_hdr} ({})", svc.status);

        if let Some(cmd) = &svc.command {
            let note = if cmd.left == cmd.right {
                " (redacted values differ)"
            } else {
                ""
            };
            outln!("  command: `{}` → `{}`{note}", cmd.left, cmd.right);
        }
        if let Some(url) = &svc.url {
            let note = if url.left == url.right {
                " (redacted values differ)"
            } else {
                ""
            };
            outln!(
                "  url:     {} → {}{note}",
                url.left.as_deref().unwrap_or("—"),
                url.right.as_deref().unwrap_or("—")
            );
        }
        if let Some(origin) = &svc.origin_url {
            let note = if origin.left == origin.right {
                " (redacted values differ)"
            } else {
                ""
            };
            outln!(
                "  origin:  {} → {}{note}",
                origin.left.as_deref().unwrap_or("—"),
                origin.right.as_deref().unwrap_or("—")
            );
        }
        if let Some(ports) = &svc.ports {
            let fmt_ports = |m: &BTreeMap<String, Option<u16>>| {
                if m.is_empty() {
                    "—".into()
                } else {
                    m.iter()
                        .map(|(k, v)| match v {
                            Some(p) => format!("{k}={p}"),
                            None => format!("{k}=auto"),
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            };
            outln!(
                "  ports:   {} → {}",
                fmt_ports(&ports.left),
                fmt_ports(&ports.right)
            );
        }
        if !svc.env_files_left.is_empty() || !svc.env_files_right.is_empty() {
            if svc.env_files_left == svc.env_files_right {
                outln!("  envFiles: {}", svc.env_files_left.join(", "));
            } else {
                outln!(
                    "  envFiles: [{}] → [{}]",
                    svc.env_files_left.join(", "),
                    svc.env_files_right.join(", ")
                );
            }
        }

        let fmt_json = |v: &Value| match v {
            Value::String(s) => s.clone(),
            other => serde_json::to_string(other).unwrap_or_default(),
        };
        if svc.exports.has_differences() {
            outln!("  exports:");
            for (k, v) in &svc.exports.added {
                outln!("    + {k}={}", fmt_json(v));
            }
            for (k, v) in &svc.exports.removed {
                outln!("    - {k}={}", fmt_json(v));
            }
            for (k, ch) in &svc.exports.changed {
                let note = if ch.left == ch.right {
                    " (redacted values differ)"
                } else {
                    ""
                };
                outln!(
                    "    ~ {k}: {} → {}{note}",
                    fmt_json(&ch.left),
                    fmt_json(&ch.right)
                );
            }
        }

        if svc.env.has_differences() {
            outln!("  env changes:");
            for ch in &svc.env.changed {
                let ls = ch
                    .left_source
                    .as_deref()
                    .map(|s| format!(" [{s}]"))
                    .unwrap_or_default();
                let rs = ch
                    .right_source
                    .as_deref()
                    .map(|s| format!(" [{s}]"))
                    .unwrap_or_default();
                let redacted_note = if ch.redacted_difference {
                    " (redacted values differ)"
                } else {
                    ""
                };
                outln!(
                    "    ~ {}: {}{ls} → {}{rs}{redacted_note}",
                    ch.key,
                    ch.left_value,
                    ch.right_value
                );
            }
            for a in &svc.env.added {
                let src = a
                    .source
                    .as_deref()
                    .map(|s| format!(" [{s}]"))
                    .unwrap_or_default();
                outln!("    + {}={}{src}", a.key, a.value);
            }
            for r in &svc.env.removed {
                let src = r
                    .source
                    .as_deref()
                    .map(|s| format!(" [{s}]"))
                    .unwrap_or_default();
                outln!("    - {}={}{src}", r.key, r.value);
            }
        }

        if !svc.env.unchanged_by_source.is_empty() {
            let suffix = if include_all {
                ""
            } else {
                " (pass --all for values)"
            };
            outln!("  env unchanged by source{suffix}:");
            for (source, entries) in &svc.env.unchanged_by_source {
                if include_all {
                    outln!("    [{source}]");
                    for e in entries {
                        let val = e.value.as_deref().unwrap_or("");
                        outln!("      {}={val}", e.key);
                    }
                } else {
                    let keys: Vec<&str> = entries.iter().map(|e| e.key.as_str()).collect();
                    outln!("    [{source}]: {}", keys.join(", "));
                }
            }
        }
        if svc.env.unchanged_injected_count > 0 {
            outln!(
                "  (+{} unchanged RUNTREE_* auto-injected vars)",
                svc.env.unchanged_injected_count
            );
        }
    }

    outln!("\nBoundary: {}", diff.boundary_note);
}

pub fn compact_service_fields(
    port: Option<u16>,
    ports: &BTreeMap<String, impl serde::Serialize>,
    url: Option<&str>,
    origin_url: Option<&str>,
    pid: Option<u32>,
) -> Map<String, Value> {
    let mut fields = Map::new();
    if let Some(port) = port {
        fields.insert("port".into(), json!(port));
    }
    if !ports.is_empty() {
        fields.insert("ports".into(), json!(ports));
    }
    if let Some(url) = url {
        fields.insert("url".into(), json!(url));
    }
    if origin_url.is_some() && origin_url != url {
        fields.insert("originUrl".into(), json!(origin_url));
    }
    if let Some(pid) = pid {
        fields.insert("pid".into(), json!(pid));
    }
    fields
}

// Project full runtime records at the CLI boundary. Keep ordered vectors and
// internal field names in the daemon, but let clients address services by ID.
pub fn deployment_json(mut deployment: Value) -> Value {
    let Some(fields) = deployment.as_object_mut() else {
        return deployment;
    };
    for (from, to) in [
        ("deploymentId", "id"),
        ("worktreeSlug", "worktree"),
        ("envName", "env"),
    ] {
        if let Some(value) = fields.remove(from) {
            fields.insert(to.into(), value);
        }
    }
    let Some(rows) = fields.get_mut("services").and_then(Value::as_array_mut) else {
        return deployment;
    };
    let mut services = Map::new();
    for mut row in std::mem::take(rows) {
        let Some(svc) = row.as_object_mut() else {
            continue;
        };
        let Some(id_str) = svc
            .remove("serviceId")
            .or_else(|| svc.remove("id"))
            .and_then(|v| v.as_str().map(str::to_owned))
        else {
            continue;
        };
        for (from, to) in [("allocatedPort", "port"), ("allocatedPorts", "ports")] {
            if let Some(value) = svc.remove(from) {
                svc.insert(to.into(), value);
            }
        }
        services.insert(id_str, row);
    }
    fields.insert("services".into(), services.into());
    deployment
}

fn parse_selection_pairs(env_name: &str) -> BTreeMap<String, String> {
    env_name
        .split(',')
        .filter_map(|part| part.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect()
}

pub fn stop_json(result: &StopDeploymentResult) -> Value {
    let selections = parse_selection_pairs(&result.env_name);
    let mut payload = deployment_json(json!(result));
    if !selections.is_empty() {
        payload["selections"] = json!(selections);
    }
    if let Some(services) = payload.get_mut("services").and_then(Value::as_object_mut) {
        for svc in &result.services {
            if let Some(row) = services
                .get_mut(&svc.service_id)
                .and_then(Value::as_object_mut)
            {
                if let Some(env) = selections.get(&svc.service_id) {
                    row.insert("environment".into(), json!(env));
                }
                if let Some(origin) = svc.origin {
                    row.insert("ownership".into(), json!(origin.ownership(svc.scope)));
                }
            }
        }
    }
    payload
}

fn compact_stop_entry(result: &StopDeploymentResult) -> Map<String, Value> {
    let selections = parse_selection_pairs(&result.env_name);
    let mut services = Map::new();
    for svc in &result.services {
        let mut entry = Map::new();
        entry.insert("action".into(), json!(svc.action));
        entry.insert("scope".into(), json!(svc.scope));
        if let Some(env) = selections.get(&svc.service_id) {
            entry.insert("environment".into(), json!(env));
        }
        if let Some(origin) = svc.origin {
            entry.insert("ownership".into(), json!(origin.ownership(svc.scope)));
        }
        if let Some(ref note) = svc.note {
            entry.insert("note".into(), json!(note));
        }
        services.insert(svc.service_id.clone(), Value::Object(entry));
    }
    let mut obj = Map::new();
    obj.insert("id".into(), json!(result.deployment_id));
    obj.insert("worktree".into(), json!(result.worktree_slug));
    if !selections.is_empty() {
        obj.insert("selections".into(), json!(selections));
    } else if !result.env_name.is_empty() {
        obj.insert("env".into(), json!(result.env_name));
    }
    if result.cleaned_panes > 0 {
        obj.insert("cleanedPanes".into(), json!(result.cleaned_panes));
    }
    obj.insert("services".into(), Value::Object(services));
    obj
}

pub fn compact_stop_json(result: &StopDeploymentResult) -> Value {
    let mut obj = compact_stop_entry(result);
    obj.insert("compact".into(), json!(true));
    Value::Object(obj)
}

pub fn compact_stop_all_json(results: &[StopDeploymentResult]) -> Value {
    json!({
        "compact": true,
        "stopped": results
            .iter()
            .map(|r| Value::Object(compact_stop_entry(r)))
            .collect::<Vec<_>>(),
    })
}

pub fn compact_setup(setup: &WorktreeHydrateResult) -> Value {
    let mut summary = json!({"status": setup.status});
    if setup.status == "dry-run" {
        let files = setup.would_copy.len()
            + setup.would_clone.len()
            + setup.would_symlink.len()
            + setup.would_init_from_example.len();
        summary["pendingFiles"] = json!(files);
    } else {
        summary["durationMs"] = json!(setup.duration_ms);
    }
    if !setup.warnings.is_empty() {
        summary["warnings"] = json!(setup.warnings);
    }
    if !setup.git_visibility.is_empty() {
        summary["gitVisibility"] = json!(setup.git_visibility);
    }
    if !setup.missing_sources.is_empty() {
        summary["missingSources"] = json!(setup.missing_sources);
    }
    summary
}

/// Project successful starts and restarts without serializing large task output
/// in compact mode. Errors always use the full diagnostic envelope below.
pub fn lifecycle_json(
    result: &StartDeploymentResult,
    setup: Option<&WorktreeHydrateResult>,
    config: &RuntreeConfig,
    compact: bool,
) -> Value {
    let plan = runtree_core::composition::catalog(config)
        .resolve(&result.env_name)
        .expect("successful start has a validated composition");
    let verify = if !result.verify_results.is_empty() {
        json!({ "status": "passed", "passed": result.verify_results.len(), "failed": 0 })
    } else if !config.verify.is_empty()
        || plan
            .selections
            .keys()
            .any(|id| !plan.environment(&config.services, id).verify.is_empty())
    {
        json!({ "status": "skipped" })
    } else {
        json!({ "status": "not-configured" })
    };
    if !compact {
        let mut payload = json!(result);
        payload["verify"] = verify;
        payload["selections"] = json!(plan.selections);
        for (row, svc) in payload["services"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip(&result.services)
        {
            row["environment"] = json!(plan.selections[&svc.service_id]);
            row["ownership"] = json!(svc.origin.map(|o| o.ownership(svc.scope)));
        }
        if let Some(setup) = setup {
            payload["worktreeSetup"] = json!(setup);
        }
        return deployment_json(payload);
    }

    let mut services = Map::new();
    for svc in &result.services {
        let mut entry = compact_service_fields(
            svc.allocated_port,
            &svc.allocated_ports,
            svc.url.as_deref(),
            svc.origin_url.as_deref(),
            svc.pid,
        );
        entry.insert("action".into(), json!(svc.action));
        if let Value::Object(observation) = json!(svc.observation) {
            entry.extend(observation);
        }
        entry.insert("scope".into(), json!(svc.scope));
        entry.insert(
            "environment".into(),
            json!(plan.selections[&svc.service_id]),
        );
        entry.insert(
            "ownership".into(),
            json!(svc.origin.map(|o| o.ownership(svc.scope))),
        );
        services.insert(svc.service_id.clone(), Value::Object(entry));
    }
    let mut tasks = Map::new();
    for task in &result.tasks_ran {
        tasks.insert(
            task.task_id.clone(),
            json!({ "status": task.status, "exitCode": task.exit_code, "durationMs": task.duration_ms }),
        );
    }
    let mut payload = json!({
        "compact": true,
        "id": result.deployment_id,
        "selections": plan.selections,
        "worktree": result.worktree_slug,
        "services": services,
        "tasks": tasks,
        "verify": verify,
    });
    if let Some(setup) = setup {
        payload["setup"] = compact_setup(setup);
    }
    if let Some(cursor) = result.cursor {
        payload["cursor"] = json!(cursor);
    }
    payload
}

pub fn print_error(err: &RuntreeError, json_mode: bool) -> i32 {
    if json_mode {
        let mut obj = Map::new();
        obj.insert("ok".into(), Value::Bool(false));
        obj.insert(
            "error".into(),
            json!({
                "code": err.code,
                "message": err.message,
                "exitCode": err.exit_code,
                "hint": err.hint,
                "details": err.details,
            }),
        );
        writeln_stdout(&serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default());
    } else {
        err_outln!("Error [{}]: {}", err.code, err.message);
        if let Some(field) = err
            .details
            .as_ref()
            .and_then(|d| d.get("field"))
            .and_then(|v| v.as_str())
            && !err.message.contains(field)
        {
            err_outln!("Field: {field}");
        }
        if let Some(ref hint) = err.hint {
            err_outln!("Hint: {hint}");
        }
        let context = err.diagnostic_output();
        if !context.is_empty() {
            err_outln!("\n{context}");
        }
    }
    if err.exit_code == 0 {
        ExitCode::GeneralError.as_i32()
    } else {
        err.exit_code
    }
}
