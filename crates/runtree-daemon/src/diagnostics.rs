use runtree_protocol::RuntreeError;
use std::collections::{BTreeMap, BTreeSet};

/// Attribute checks by their declarations and template references only.
/// A project check with no service references has no associated runner.
pub async fn verification_logs(
    plan: &runtree_protocol::ResolvedDeployment,
    checks: &[crate::probes::VerifyCheckResult],
) -> BTreeMap<String, runtree_protocol::LogExcerpt> {
    verification_logs_since(plan, checks, None).await
}

/// Captures redacted log excerpts for services related to failed verify checks.
/// When `since_cursor` is provided, captures strictly the bracketed `[since_cursor..]` delta
/// emitted during the verify check (falling back to trailing `recent_logs` if the service
/// emitted nothing during verify, e.g. if it exited earlier).
pub async fn verification_logs_since(
    plan: &runtree_protocol::ResolvedDeployment,
    checks: &[crate::probes::VerifyCheckResult],
    since_cursor: Option<u64>,
) -> BTreeMap<String, runtree_protocol::LogExcerpt> {
    let mut logs = BTreeMap::new();
    let related: BTreeSet<_> = plan
        .verify
        .iter()
        .filter(|c| checks.iter().any(|r| r.id == c.id && !r.ok))
        .flat_map(|c| &c.related_services)
        .collect();
    if related.is_empty() {
        return logs;
    }
    let Ok(Some(mut client)) = crate::client::DaemonClient::try_connect().await else {
        return logs;
    };
    let Ok(info) = client.ping().await else {
        return logs;
    };
    let key = plan.run_record().key;
    let Some(run) = info.runs.iter().find(|r| r.key == key) else {
        return logs;
    };
    let Ok(panes) = client.list_panes().await else {
        return logs;
    };
    for id in related {
        if run.origins.get(id) != Some(&runtree_protocol::ServiceOrigin::Runtree) {
            continue;
        }
        if let Some(cursor) = since_cursor
            && let Ok(resp) = client
                .query_logs(runtree_protocol::LogQueryRequest {
                    key: key.clone(),
                    run_id: Some(run.id.clone()),
                    services: vec![id.clone()],
                    after_cursor: Some(cursor),
                    lines: Some(FAILURE_LINES as u32),
                    collapse: true,
                    ..Default::default()
                })
                .await
            && !resp.events.is_empty()
        {
            let lines: Vec<String> = resp
                .events
                .into_iter()
                .filter_map(|ev| match ev {
                    runtree_protocol::ObservationEvent::Log {
                        text: Some(t),
                        repeat,
                        ..
                    } => Some(match repeat {
                        Some(n) if n > 1 => format!("{t} (x{n})"),
                        _ => t,
                    }),
                    runtree_protocol::ObservationEvent::Log {
                        json: Some(j),
                        repeat,
                        ..
                    } => serde_json::to_string(&j).ok().map(|s| match repeat {
                        Some(n) if n > 1 => format!("{s} (x{n})"),
                        _ => s,
                    }),
                    _ => None,
                })
                .collect();
            if !lines.is_empty() {
                logs.insert(
                    id.clone(),
                    runtree_protocol::LogExcerpt {
                        recent_logs: lines,
                        logs_truncated: resp.truncated || resp.dropped_before_cursor,
                    },
                );
                continue;
            }
        }
        if let Some(pane) = panes.iter().find(|p| {
            p.kind == runtree_protocol::PaneKind::Runner
                && p.service_id == *id
                && p.deployment_key() == run.service_key(id)
        }) && let Some(excerpt) = client.recent_logs(&pane.pane_id, FAILURE_LINES).await
        {
            logs.insert(id.clone(), excerpt);
        }
    }
    logs
}

const BYTE_LIMIT: usize = 8192;
pub const FAILURE_LINES: usize = 25;

/// Use complete logical lines, not terminal rows: a credential may cross a
/// screen wrap or arrive in several PTY writes.
pub(crate) fn runner_excerpt(
    bytes: &[u8],
    wrapped: bool,
    running: bool,
    sensitive: &runtree_protocol::SensitiveValues,
    lines: usize,
) -> runtree_protocol::LogExcerpt {
    let text = String::from_utf8_lossy(bytes);
    let mut clean = runtree_protocol::strip_ansi_escapes(&text);
    clean.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    let redacted = sensitive.redact(&clean);
    let mut complete = redacted.as_str();
    if wrapped {
        complete = complete.split_once('\n').map_or("", |(_, rest)| rest);
    }
    if running && !complete.ends_with('\n') {
        complete = complete.rsplit_once('\n').map_or("", |(rest, _)| rest);
    }
    let (excerpt, truncated) = tail(complete, lines.max(1));
    runtree_protocol::LogExcerpt {
        recent_logs: excerpt.lines().map(str::to_owned).collect(),
        logs_truncated: wrapped || truncated,
    }
}

/// Bound the excerpt *after* stripping terminal formatting and redacting
/// credentials. Cutting the text first can expose a fragment of a secret.
pub(crate) fn tail(text: &str, lines: usize) -> (&str, bool) {
    let text = text.trim_end();
    let mut start = text
        .rmatch_indices('\n')
        .nth(lines.saturating_sub(1))
        .map_or(0, |(i, _)| i + 1)
        .max(text.len().saturating_sub(BYTE_LIMIT));
    while !text.is_char_boundary(start) {
        start += 1;
    }
    (&text[start..], start != 0)
}

pub(crate) fn task_output(err: RuntreeError, text: &str) -> RuntreeError {
    let (excerpt, truncated) = tail(text, FAILURE_LINES);
    let err = err.with_detail("output", excerpt.into());
    if truncated {
        err.with_detail("outputTruncated", true.into())
    } else {
        err
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_omit_partial_lines_and_scrub_before_cutting() {
        let mut sensitive = runtree_protocol::SensitiveValues::default();
        sensitive.record_secret("example-secret-1");
        let bytes = b"fragment\r\nold\r\nTOKEN=\x1b[31mexample-secret-1\x1b[0m\r\npending";
        let excerpt = runner_excerpt(bytes, true, true, &sensitive, 1);
        assert_eq!(excerpt.recent_logs, ["TOKEN=***REDACTED***"]);
        assert!(excerpt.logs_truncated);
        let exited = runner_excerpt(bytes, true, false, &sensitive, 25);
        assert_eq!(
            exited.recent_logs,
            ["old", "TOKEN=***REDACTED***", "pending"]
        );
    }

    #[test]
    fn excerpt_limits_lines_and_bytes_at_character_boundaries() {
        assert_eq!(tail("old\none\ntwo\n", 2), ("one\ntwo", true));
        assert_eq!(tail("one\ntwo\n", 2), ("one\ntwo", false));
        let large = format!("{}end", "界".repeat(BYTE_LIMIT));
        let (excerpt, truncated) = tail(&large, 2);
        assert!(truncated && excerpt.len() <= BYTE_LIMIT && excerpt.ends_with("end"));
    }
}
