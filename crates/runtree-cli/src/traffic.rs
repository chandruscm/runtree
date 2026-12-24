use serde_json::json;

use runtree_daemon::client::DaemonClient;
use runtree_protocol::{
    ExitCode, RpcPushEvent, RunRecord, RuntreeError, RuntreeResult, TrafficQueryRequest,
    TrafficStreamRequest, parse_duration_ms,
};

use crate::output::{self, outln, should_emit_json};

pub(crate) struct TrafficCmdOptions {
    pub(crate) explicit_id: Option<String>,
    pub(crate) service: Option<String>,
    pub(crate) status: Option<String>,
    pub(crate) errors: bool,
    pub(crate) request_id: Option<String>,
    pub(crate) trace_id: Option<String>,
    pub(crate) after: Option<u64>,
    pub(crate) since_mark: Option<String>,
    pub(crate) since: Option<String>,
    pub(crate) include_probes: bool,
    pub(crate) limit: u32,
    pub(crate) follow: bool,
    pub(crate) compact: bool,
    pub(crate) json_flag: bool,
}

pub(crate) async fn handle_traffic_cmd(
    active_run: Option<&RunRecord>,
    opts: TrafficCmdOptions,
) -> RuntreeResult<ExitCode> {
    if let Some(ref spec) = opts.status {
        runtree_daemon::proxy::validate_status_spec(spec)?;
    }
    let since_ms = opts.since.as_deref().map(parse_duration_ms).transpose()?;
    let mut client = DaemonClient::try_connect().await?.ok_or_else(|| {
        RuntreeError::new(
            "DAEMON_NOT_RUNNING",
            "No services are currently running in runtree daemon",
            ExitCode::NotFound,
        )
        .with_hint(
            "Start a selection first with `runtree start -i` or `runtree start service=environment`.",
        )
    })?;
    let json_mode = should_emit_json(opts.json_flag);
    let deployment_id = active_run.map(|r| r.id.clone()).or(opts.explicit_id);
    let key = active_run.map(|r| r.key.clone());

    if opts.follow {
        let req = TrafficStreamRequest {
            key,
            deployment_id,
            service: opts.service,
            status_spec: opts.status,
            errors_only: opts.errors,
            request_id: opts.request_id,
            trace_id: opts.trace_id,
            after_cursor: opts.after,
            since_mark: opts.since_mark,
            since_ms,
            include_probes: opts.include_probes,
            limit: Some(opts.limit),
        };
        let (initial, _next) = client.stream_traffic(req).await?;
        if !json_mode {
            outln!("# traffic follow=true");
        }
        let emit = |rec: &runtree_protocol::TrafficRecord| -> bool {
            if json_mode {
                let line = serde_json::to_string(rec).unwrap_or_default();
                output::writeln_stdout(&line)
            } else {
                output::writeln_stdout(&output::format_traffic_record_text(rec))
            }
        };
        for rec in &initial {
            if !emit(rec) {
                return Ok(ExitCode::Ok);
            }
        }
        while let Some(push) = client.next_event().await? {
            if let RpcPushEvent::Traffic(rec) = push
                && !emit(&rec)
            {
                break;
            }
        }
        return Ok(ExitCode::Ok);
    }

    let req = TrafficQueryRequest {
        key,
        deployment_id,
        service: opts.service,
        status_spec: opts.status,
        errors_only: opts.errors,
        request_id: opts.request_id,
        trace_id: opts.trace_id,
        after_cursor: opts.after,
        since_mark: opts.since_mark,
        since_ms,
        include_probes: opts.include_probes,
        limit: Some(opts.limit),
    };
    let resp = client.query_traffic(req).await?;
    if json_mode {
        output::print_json_ok_compact(
            serde_json::to_value(&resp).unwrap_or_else(|_| json!({})),
            &[],
            opts.compact,
        );
    } else {
        output::print_traffic_query_text(&resp);
    }
    Ok(ExitCode::Ok)
}
