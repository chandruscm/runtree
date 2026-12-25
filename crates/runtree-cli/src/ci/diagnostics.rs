//! Pre-teardown redacted diagnostic artifact collection and failing proxy traffic lookup.

use std::path::Path;

use serde_json::json;

use runtree_daemon::client::DaemonClient;
use runtree_protocol::{
    DeploymentKey, LogQueryRequest, ProxyStatusCounts, SensitiveValues, TrafficQueryRequest,
    TrafficRecord,
};

use crate::output::format_observation_event_plain_lines;

use super::{CiReport, FailingRequestSummary};

pub(super) struct DiagnosticsCollection {
    pub(super) failing_requests: Vec<FailingRequestSummary>,
    pub(super) written_dir: Option<String>,
}

pub(super) async fn query_failing_requests(
    client: &mut DaemonClient,
    run_key: &DeploymentKey,
    run_id: &str,
    sensitive: &SensitiveValues,
) -> (Vec<FailingRequestSummary>, Vec<TrafficRecord>) {
    let mut failing_requests = Vec::new();
    let mut traffic_records = Vec::new();

    if let Ok(resp) = client
        .query_traffic(TrafficQueryRequest {
            key: Some(run_key.clone()),
            deployment_id: Some(run_id.to_string()),
            errors_only: true,
            include_probes: true,
            limit: Some(200),
            ..Default::default()
        })
        .await
    {
        for rec in &resp.records {
            failing_requests.push(FailingRequestSummary {
                request_id: sensitive.redact(&rec.request_id),
                method: sensitive.redact(&rec.method),
                host: sensitive.redact(&rec.host),
                path: sensitive.redact(&rec.path),
                status: rec.status,
                service: rec.service.clone(),
                ttfb_ms: rec.ttfb_ms,
            });
        }
        traffic_records = resp.records;
    }

    (failing_requests, traffic_records)
}

pub(super) async fn collect_pre_teardown_diagnostics(
    run_key: &DeploymentKey,
    run_id: &str,
    managed_services: &[(String, Option<String>)],
    diagnostics_dir: Option<&Path>,
    report: &mut CiReport,
    sensitive: &SensitiveValues,
) -> DiagnosticsCollection {
    let Ok(Some(mut client)) = DaemonClient::try_connect().await else {
        return DiagnosticsCollection {
            failing_requests: Vec::new(),
            written_dir: None,
        };
    };

    let (failing_requests, traffic_records) =
        query_failing_requests(&mut client, run_key, run_id, sensitive).await;

    let mut traffic_counts = ProxyStatusCounts::default();
    if let Ok(summary) = client
        .summarize_logs(run_key.clone(), Some(run_id.to_string()), None)
        .await
    {
        traffic_counts = summary.proxy.counts;
    }

    let Some(dir) = diagnostics_dir else {
        return DiagnosticsCollection {
            failing_requests,
            written_dir: None,
        };
    };

    let logs_dir = dir.join("logs");
    if tokio::fs::create_dir_all(&logs_dir).await.is_err() {
        return DiagnosticsCollection {
            failing_requests,
            written_dir: None,
        };
    }

    for (svc_id, pane_id_opt) in managed_services {
        let mut lines = Vec::new();
        if let Ok(log_resp) = client
            .query_logs(LogQueryRequest {
                key: run_key.clone(),
                run_id: Some(run_id.to_string()),
                services: vec![svc_id.clone()],
                lines: Some(2_000),
                max_bytes: 512 * 1024,
                include_proxy: false,
                ..Default::default()
            })
            .await
        {
            for ev in &log_resp.events {
                for line in format_observation_event_plain_lines(ev) {
                    lines.push(sensitive.redact(&line));
                }
            }
        }
        if lines.is_empty()
            && let Some(pane_id) = pane_id_opt
            && let Ok(raw) = client.read_logs(pane_id, 2_000, true).await
            && !raw.is_empty()
        {
            lines.push(sensitive.redact(&raw));
        }
        let log_path = logs_dir.join(format!("{svc_id}.log"));
        let content = if lines.is_empty() {
            String::new()
        } else {
            format!("{}\n", lines.join("\n"))
        };
        let _ = tokio::fs::write(log_path, content).await;
    }

    let mut traffic_val = json!({
        "counts": traffic_counts,
        "errors": traffic_records,
    });
    sensitive.redact_json_value(&mut traffic_val);
    if let Ok(traffic_json) = serde_json::to_string_pretty(&traffic_val) {
        let _ = tokio::fs::write(dir.join("traffic.json"), traffic_json).await;
    }

    report.failing_requests = failing_requests.clone();
    let mut summary_val = serde_json::to_value(&*report).unwrap_or_else(|_| json!({}));
    sensitive.redact_json_value(&mut summary_val);
    if let Ok(summary_json) = serde_json::to_string_pretty(&summary_val) {
        let _ = tokio::fs::write(dir.join("summary.json"), summary_json).await;
    }

    DiagnosticsCollection {
        failing_requests,
        written_dir: Some(dir.to_string_lossy().to_string()),
    }
}
