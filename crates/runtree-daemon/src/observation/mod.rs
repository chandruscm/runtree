mod framing;
mod query;
mod ring;

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::broadcast;

use runtree_protocol::{
    DeploymentKey, ExitCode, LogMark, LogSummaryResponse, ObservationEvent, OnDemandLogsCapability,
    ProxySummary, RuntreeError, RuntreeResult, ServiceHealthState, ServiceLogSummary, ServiceState,
    TrafficRecord,
};

pub use framing::LineFramingProcessor;
pub use query::{
    compile_regexes, current_utc_timestamp, event_searchable_text, extract_traceparent_trace_id,
    lookback_utc_timestamps, query_ephemeral_logs, wait_for_observation,
    wait_for_observation_with_rescan,
};
pub use ring::{MAX_RING_BYTES, MAX_RING_ENTRIES, PaneEventRing};

use query::{truncate_json_map, truncate_text_line};
use ring::{ArchivedRun, RollbackArchive, RunTimeline};

/// Daemon-global monotonic sequence clock shared across PTY logs, lifecycle events, marks, and proxy records.
#[derive(Debug, Default)]
pub struct EventClock {
    next: AtomicU64,
}

impl EventClock {
    pub fn new() -> Self {
        Self {
            next: AtomicU64::new(1),
        }
    }

    pub fn next(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Returns the most recently assigned sequence number (`0` before any event has occurred).
    pub fn current(&self) -> u64 {
        self.next.load(Ordering::Relaxed).saturating_sub(1)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LogPayload {
    Text(String),
    Json(Map<String, Value>),
}

impl LogPayload {
    pub fn approx_bytes(&self) -> usize {
        match self {
            Self::Text(s) => s.len(),
            Self::Json(m) => serde_json::to_string(m).map(|s| s.len()).unwrap_or(64),
        }
    }

    pub fn as_searchable_string(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Self::Text(s) => std::borrow::Cow::Borrowed(s.as_str()),
            Self::Json(m) => std::borrow::Cow::Owned(serde_json::to_string(m).unwrap_or_default()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StoredLogEntry {
    pub seq: u64,
    pub ts_ms: i64,
    pub instant: Instant,
    pub service: String,
    pub pane: String,
    pub pane_id: String,
    pub generation: u32,
    pub approx_bytes: usize,
    pub payload: LogPayload,
}

#[derive(Debug, Clone)]
pub struct StoredLifecycleEvent {
    pub seq: u64,
    pub ts_ms: i64,
    pub service: Option<String>,
    pub generation: Option<u32>,
    pub event: String,
    pub exit_code: Option<i32>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone)]
pub struct StoredMarkEvent {
    pub seq: u64,
    pub ts_ms: i64,
    pub name: String,
    pub auto: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
pub enum StoredEvent {
    Log(StoredLogEntry),
    Lifecycle(StoredLifecycleEvent),
    Proxy(TrafficRecord),
    Mark(StoredMarkEvent),
}

impl StoredEvent {
    pub fn seq(&self) -> u64 {
        match self {
            Self::Log(e) => e.seq,
            Self::Lifecycle(e) => e.seq,
            Self::Proxy(r) => r.seq,
            Self::Mark(e) => e.seq,
        }
    }

    pub fn ts_ms(&self) -> i64 {
        match self {
            Self::Log(e) => e.ts_ms,
            Self::Lifecycle(e) => e.ts_ms,
            Self::Proxy(r) => DateTime::parse_from_rfc3339(&r.ts)
                .map(|dt| dt.timestamp_millis())
                .unwrap_or_else(|_| Utc::now().timestamp_millis()),
            Self::Mark(e) => e.ts_ms,
        }
    }

    pub fn service(&self) -> Option<&str> {
        match self {
            Self::Log(e) => Some(&e.service),
            Self::Lifecycle(e) => e.service.as_deref(),
            Self::Proxy(r) => r.service.as_deref(),
            Self::Mark(_) => None,
        }
    }

    pub fn to_observation_event(
        &self,
        base_ts_ms: i64,
        hoisted_service: Option<&str>,
        max_line_bytes: Option<usize>,
    ) -> ObservationEvent {
        match self {
            Self::Log(e) => {
                let service = match hoisted_service {
                    Some(h) if h == e.service => None,
                    _ => Some(e.service.clone()),
                };
                let pane = (e.pane != "runner").then(|| e.pane.clone());
                let (text, json) = match &e.payload {
                    LogPayload::Text(s) => (Some(truncate_text_line(s, max_line_bytes)), None),
                    LogPayload::Json(m) => (None, Some(truncate_json_map(m, max_line_bytes))),
                };
                ObservationEvent::Log {
                    seq: e.seq,
                    dt_ms: e.ts_ms - base_ts_ms,
                    service,
                    pane,
                    generation: (e.generation > 0).then_some(e.generation),
                    text,
                    json,
                    repeat: None,
                    last_dt_ms: None,
                }
            }
            Self::Lifecycle(e) => ObservationEvent::Lifecycle {
                seq: e.seq,
                dt_ms: e.ts_ms - base_ts_ms,
                service: e.service.clone(),
                generation: e.generation,
                event: e.event.clone(),
                exit_code: e.exit_code,
                detail: e.detail.clone(),
            },
            Self::Proxy(r) => ObservationEvent::Proxy(r.clone()),
            Self::Mark(e) => ObservationEvent::Mark {
                seq: e.seq,
                dt_ms: e.ts_ms - base_ts_ms,
                name: e.name.clone(),
                auto: e.auto,
                note: e.note.clone(),
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct LiveEvent {
    pub key: Option<DeploymentKey>,
    pub pane_id: Option<String>,
    pub service_id: Option<String>,
    pub event: StoredEvent,
}

/// Snapshot of a single pane's observation data passed from `PtyManager` into `ObservationStore`.
#[derive(Debug, Clone)]
pub struct PaneObservationSnapshot {
    pub service_id: String,
    pub pane_name: String,
    pub state: ServiceState,
    pub exit_code: Option<i32>,
    pub health: Option<ServiceHealthState>,
    pub generation: u32,
    pub min_seq: Option<u64>,
    pub last_evicted_seq: Option<u64>,
    pub evicted_lines: u64,
    pub entries: Vec<StoredLogEntry>,
    pub summary: ServiceLogSummary,
}

/// Central daemon RAM-only observation store: shared clock, per-run timelines & marks,
/// rollback archive, and live event broadcast channel.
pub struct ObservationStore {
    clock: Arc<EventClock>,
    timelines: Mutex<BTreeMap<DeploymentKey, RunTimeline>>,
    rollback_archive: Mutex<RollbackArchive>,
    live_tx: broadcast::Sender<LiveEvent>,
}

impl Default for ObservationStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ObservationStore {
    pub fn new() -> Self {
        let (live_tx, _) = broadcast::channel(2048);
        Self {
            clock: Arc::new(EventClock::new()),
            timelines: Mutex::new(BTreeMap::new()),
            rollback_archive: Mutex::new(RollbackArchive::default()),
            live_tx,
        }
    }

    pub fn clock(&self) -> Arc<EventClock> {
        Arc::clone(&self.clock)
    }

    pub fn current_cursor(&self) -> u64 {
        self.clock.current()
    }

    pub fn next_seq(&self) -> u64 {
        self.clock.next()
    }

    pub fn subscribe_live(&self) -> broadcast::Receiver<LiveEvent> {
        self.live_tx.subscribe()
    }

    pub fn has_live_subscribers(&self) -> bool {
        self.live_tx.receiver_count() > 0
    }

    pub fn publish_live(&self, event: LiveEvent) {
        if self.live_tx.receiver_count() > 0 {
            let _ = self.live_tx.send(event);
        }
    }

    pub fn record_lifecycle(
        &self,
        key: &DeploymentKey,
        service: Option<String>,
        generation: Option<u32>,
        event: String,
        exit_code: Option<i32>,
        detail: Option<String>,
    ) -> u64 {
        let seq = self.clock.next();
        let ts_ms = Utc::now().timestamp_millis();
        let stored = StoredLifecycleEvent {
            seq,
            ts_ms,
            service: service.clone(),
            generation,
            event,
            exit_code,
            detail,
        };
        if let Ok(mut map) = self.timelines.lock() {
            map.entry(key.clone())
                .or_default()
                .push_lifecycle(stored.clone());
        }
        self.publish_live(LiveEvent {
            key: Some(key.clone()),
            pane_id: None,
            service_id: service,
            event: StoredEvent::Lifecycle(stored),
        });
        seq
    }

    pub fn set_mark(
        &self,
        key: &DeploymentKey,
        name: String,
        note: Option<String>,
        auto: bool,
    ) -> LogMark {
        let seq = self.clock.next();
        let now = Utc::now();
        let ts_ms = now.timestamp_millis();
        let mark = LogMark {
            name: name.clone(),
            cursor: seq,
            ts: now.to_rfc3339(),
            auto,
            note: note.clone(),
        };
        let stored = if let Ok(mut map) = self.timelines.lock() {
            map.entry(key.clone()).or_default().set_mark(mark)
        } else {
            mark
        };
        self.publish_live(LiveEvent {
            key: Some(key.clone()),
            pane_id: None,
            service_id: None,
            event: StoredEvent::Mark(StoredMarkEvent {
                seq,
                ts_ms,
                name,
                auto,
                note,
            }),
        });
        stored
    }

    pub fn list_marks(
        &self,
        key: &DeploymentKey,
        run_id: Option<&str>,
        active_run_id: Option<&str>,
    ) -> Option<Vec<LogMark>> {
        // When the caller explicitly asked for a specific `run_id` that is NOT the active run,
        // look strictly in the rollback archive rather than returning another run's marks.
        let want_archived = run_id.is_some_and(|want| active_run_id != Some(want));
        if !want_archived && active_run_id.is_some() {
            let active = self
                .timelines
                .lock()
                .ok()
                .and_then(|m| {
                    m.get(key)
                        .map(|t| t.marks.iter().cloned().collect::<Vec<_>>())
                })
                .unwrap_or_default();
            return Some(active);
        }
        if let Some(archived) = self
            .rollback_archive
            .lock()
            .ok()
            .and_then(|mut a| a.find(key, run_id))
        {
            return Some(archived.marks);
        }
        if !want_archived
            && let Some(active) = self.timelines.lock().ok().and_then(|m| {
                m.get(key)
                    .map(|t| t.marks.iter().cloned().collect::<Vec<_>>())
            })
        {
            return Some(active);
        }
        None
    }

    pub fn archived_run_exists(&self, key: &DeploymentKey, run_id: Option<&str>) -> bool {
        self.rollback_archive
            .lock()
            .ok()
            .and_then(|mut a| a.find(key, run_id))
            .is_some()
    }

    pub fn archived_proxy_records(
        &self,
        key: &DeploymentKey,
        run_id: Option<&str>,
    ) -> Option<Vec<TrafficRecord>> {
        self.rollback_archive
            .lock()
            .ok()
            .and_then(|mut a| a.find(key, run_id))
            .map(|archived| {
                archived
                    .events
                    .into_iter()
                    .filter_map(|ev| match ev {
                        StoredEvent::Proxy(r) => Some(r),
                        _ => None,
                    })
                    .collect()
            })
    }

    pub fn clear_rollback_archive(&self, key: &DeploymentKey, run_id: Option<&str>) {
        if let Ok(mut archive) = self.rollback_archive.lock() {
            archive.remove(key, run_id);
        }
    }

    pub fn forget_timeline(&self, key: &DeploymentKey) {
        if let Ok(mut map) = self.timelines.lock() {
            map.remove(key);
        }
    }

    pub fn clear_all(&self) {
        if let Ok(mut map) = self.timelines.lock() {
            map.clear();
        }
        if let Ok(mut archive) = self.rollback_archive.lock() {
            *archive = RollbackArchive::default();
        }
    }

    pub fn archive_rollback(
        &self,
        key: DeploymentKey,
        run_id: String,
        panes: Vec<PaneObservationSnapshot>,
        proxy_records: Vec<TrafficRecord>,
        proxy_summary: ProxySummary,
        reason: Option<String>,
    ) {
        let seq = self.record_lifecycle(&key, None, None, "rolledBack".into(), None, reason);
        let mut events: Vec<StoredEvent> = Vec::new();
        let mut summaries = Vec::new();
        let mut last_evicted_seqs = Vec::new();
        for p in panes {
            last_evicted_seqs.push(p.last_evicted_seq);
            summaries.push(p.summary);
            for e in p.entries {
                events.push(StoredEvent::Log(e));
            }
        }
        summaries.sort_by(|a, b| a.service.cmp(&b.service));
        for rec in proxy_records {
            events.push(StoredEvent::Proxy(rec));
        }
        let marks = if let Ok(mut map) = self.timelines.lock() {
            if let Some(tl) = map.remove(&key) {
                for lc in tl.lifecycle {
                    events.push(StoredEvent::Lifecycle(lc));
                }
                for m in &tl.marks {
                    let ts_ms = DateTime::parse_from_rfc3339(&m.ts)
                        .map(|dt| dt.timestamp_millis())
                        .unwrap_or_else(|_| Utc::now().timestamp_millis());
                    events.push(StoredEvent::Mark(StoredMarkEvent {
                        seq: m.cursor,
                        ts_ms,
                        name: m.name.clone(),
                        auto: m.auto,
                        note: m.note.clone(),
                    }));
                }
                tl.marks.into_iter().collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        events.sort_by_key(StoredEvent::seq);
        if let Ok(mut archive) = self.rollback_archive.lock() {
            archive.insert(ArchivedRun {
                run_id,
                key,
                archived_at: Instant::now(),
                events,
                service_summaries: summaries,
                proxy_summary,
                marks,
                last_evicted_seqs,
                cursor: seq,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn summarize_run(
        &self,
        key: &DeploymentKey,
        run_id: Option<&str>,
        active_run_id: Option<String>,
        panes: Vec<PaneObservationSnapshot>,
        proxy: ProxySummary,
        on_demand_logs: &BTreeMap<String, OnDemandLogsCapability>,
        snapshot_cursor: Option<u64>,
    ) -> RuntreeResult<LogSummaryResponse> {
        if let Some(rid) = active_run_id {
            let max_pane_seq = panes
                .iter()
                .filter_map(|p| p.summary.seq_range.map(|r| r[1]))
                .max()
                .unwrap_or(0);
            let mut services: Vec<ServiceLogSummary> =
                panes.into_iter().map(|p| p.summary).collect();
            let existing: std::collections::BTreeSet<String> =
                services.iter().map(|s| s.service.clone()).collect();
            for (svc_id, cap) in on_demand_logs {
                if !existing.contains(svc_id) {
                    services.push(ServiceLogSummary {
                        service: svc_id.clone(),
                        state: ServiceState::Configured,
                        exit_code: None,
                        generation: 0,
                        buffered_lines: 0,
                        seq_range: None,
                        evicted_lines: 0,
                        lines_last_10s: 0,
                        last_output_ago_ms: None,
                        health: None,
                        on_demand_logs: Some(*cap),
                    });
                }
            }
            services.sort_by(|a, b| a.service.cmp(&b.service));
            let cursor = snapshot_cursor
                .unwrap_or_else(|| self.current_cursor())
                .max(max_pane_seq);
            return Ok(LogSummaryResponse {
                run_id: rid,
                cursor,
                retained_after_rollback: false,
                services,
                proxy,
            });
        }
        if let Some(archived) = self
            .rollback_archive
            .lock()
            .ok()
            .and_then(|mut a| a.find(key, run_id))
        {
            return Ok(LogSummaryResponse {
                run_id: archived.run_id,
                cursor: archived.cursor,
                retained_after_rollback: true,
                services: archived.service_summaries,
                proxy: archived.proxy_summary,
            });
        }
        Err(RuntreeError::new(
            "RUN_NOT_FOUND",
            "No active or recently rolled-back run found for log summary",
            ExitCode::NotFound,
        )
        .with_hint("Run `runtree status --active --compact --json` to list active runs."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtree_protocol::{LogQueryRequest, SensitiveValues};

    #[test]
    fn line_framing_settles_cr_preserves_long_json_and_redacts_secrets() {
        let clock = EventClock::new();
        let mut sensitive = SensitiveValues::default();
        sensitive.record_secret("super-secret-token-42");

        let mut proc =
            LineFramingProcessor::new(sensitive, "api".into(), "runner".into(), "p1".into(), 1);

        // 1. Spinner `\r` overwrites + ANSI colors settle into one clean line without 80-col wrap.
        let spinner = b"\x1b[32mbooting 10%\rbooting 100% done with super-secret-token-42\x1b[0m\n";
        let entries = proc.push(spinner, &clock);
        assert_eq!(entries.len(), 1);
        match &entries[0].payload {
            LogPayload::Text(s) => {
                assert!(s.starts_with("booting 100% done with "));
                assert!(s.contains("***REDACTED***"));
                assert!(!s.contains("super-secret-token-42"));
                assert!(!s.contains('\x1b'));
            }
            other => panic!("expected text payload, got {other:?}"),
        }

        // 2. Long >120-char structured JSON line stays unsplit, parsed natively, and recursively redacted.
        let long_json = format!(
            "{{\"level\":\"error\",\"msg\":\"{}\",\"auth\":\"Bearer super-secret-token-42\"}}\n",
            "x".repeat(160)
        );
        let entries = proc.push(long_json.as_bytes(), &clock);
        assert_eq!(entries.len(), 1);
        match &entries[0].payload {
            LogPayload::Json(map) => {
                assert_eq!(map.get("level").and_then(Value::as_str), Some("error"));
                assert_eq!(
                    map.get("msg").and_then(Value::as_str).map(str::len),
                    Some(160)
                );
                assert_eq!(
                    map.get("auth").and_then(Value::as_str),
                    Some("Bearer ***REDACTED***")
                );
            }
            other => panic!("expected native JSON payload, got {other:?}"),
        }
    }

    #[test]
    fn query_applies_exclude_before_tail_collapse_and_head_tail_truncation() {
        let store = ObservationStore::new();
        let key = DeploymentKey::new(
            "/repo",
            "api=dev",
            "/repo",
            runtree_protocol::ServiceScope::Run,
        );
        let mut ring = PaneEventRing::new(1);
        for i in 1..=20 {
            let text = if i % 2 == 0 {
                "GET /health 200".to_string()
            } else {
                format!("event line {i}")
            };
            let approx_bytes = text.len();
            ring.push(StoredLogEntry {
                seq: store.next_seq(),
                ts_ms: 1_700_000_000_000 + i * 10,
                instant: Instant::now(),
                service: "api".into(),
                pane: "runner".into(),
                pane_id: "p1".into(),
                generation: 1,
                approx_bytes,
                payload: LogPayload::Text(text),
            });
        }
        let snap = PaneObservationSnapshot {
            service_id: "api".into(),
            pane_name: "runner".into(),
            state: ServiceState::Running,
            exit_code: None,
            health: None,
            generation: 1,
            min_seq: ring.min_seq(),
            last_evicted_seq: ring.last_evicted_seq(),
            evicted_lines: ring.evicted_lines(),
            entries: ring.entries().iter().cloned().collect(),
            summary: ring.summary("api".into(), ServiceState::Running, None, None),
        };

        // `--exclude` runs BEFORE `-n 5`, so we get 5 non-health lines and excludedCount == 10.
        let req = LogQueryRequest {
            key: key.clone(),
            services: vec!["api".into()],
            exclude: vec!["/health".into()],
            lines: Some(5),
            collapse: true,
            ..Default::default()
        };
        let empty_keys = BTreeMap::new();
        let resp = store
            .query_logs(
                &req,
                Some("run-1".into()),
                vec![snap.clone()],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert_eq!(resp.service.as_deref(), Some("api"));
        assert_eq!(resp.excluded_count, Some(10));
        assert_eq!(resp.events.len(), 5);
        assert!(resp.truncated);

        // Bounded window (`--between 1..20`) with `lines: 6` uses head+tail (35%/65%) and sets `omittedSeqRange`.
        let bounded = LogQueryRequest {
            key,
            services: vec!["api".into()],
            between: Some(("1".into(), "20".into())),
            lines: Some(6),
            collapse: false,
            ..Default::default()
        };
        let bresp = store
            .query_logs(
                &bounded,
                Some("run-1".into()),
                vec![snap],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert!(bresp.truncated);
        assert_eq!(bresp.events.len(), 6);
        assert_eq!(bresp.events.first().unwrap().seq(), 1);
        assert_eq!(bresp.events.last().unwrap().seq(), 20);
        let omitted = bresp.omitted_seq_range.expect("expected omitted seq range");
        assert!(omitted[0] > 1 && omitted[1] < 20);
        assert!(bresp.hint.as_deref().unwrap_or("").contains("--between"));
    }

    #[test]
    fn marks_grep_context_count_since_restart_and_rollback_archive() {
        let store = ObservationStore::new();
        let key = DeploymentKey::new(
            "/repo",
            "api=dev",
            "/repo",
            runtree_protocol::ServiceScope::Run,
        );
        let mut ring = PaneEventRing::new(1);
        ring.push(StoredLogEntry {
            seq: store.next_seq(),
            ts_ms: 1_700_000_000_000,
            instant: Instant::now(),
            service: "api".into(),
            pane: "runner".into(),
            pane_id: "p1".into(),
            generation: 1,
            approx_bytes: "gen1 old boot".len(),
            payload: LogPayload::Text("gen1 old boot".into()),
        });
        let mark = store.set_mark(&key, "repro-1".into(), Some("before trigger".into()), false);
        assert_eq!(mark.name, "repro-1");

        ring.bump_generation();
        for (i, line) in [
            "gen2 boot ok",
            "context before",
            "ERROR: connection refused",
            "context after",
            "context after",
            "trailing ok",
        ]
        .iter()
        .enumerate()
        {
            ring.push(StoredLogEntry {
                seq: store.next_seq(),
                ts_ms: 1_700_000_001_000 + (i as i64) * 50,
                instant: Instant::now(),
                service: "api".into(),
                pane: "runner".into(),
                pane_id: "p1".into(),
                generation: 2,
                approx_bytes: line.len(),
                payload: LogPayload::Text((*line).into()),
            });
        }

        let snap = PaneObservationSnapshot {
            service_id: "api".into(),
            pane_name: "runner".into(),
            state: ServiceState::Running,
            exit_code: None,
            health: None,
            generation: 2,
            min_seq: ring.min_seq(),
            last_evicted_seq: ring.last_evicted_seq(),
            evicted_lines: ring.evicted_lines(),
            entries: ring.entries().iter().cloned().collect(),
            summary: ring.summary("api".into(), ServiceState::Running, None, None),
        };
        let empty_keys = BTreeMap::new();

        // 1. `--since-restart` drops gen 1
        let r1 = store
            .query_logs(
                &LogQueryRequest {
                    key: key.clone(),
                    since_restart: true,
                    collapse: true,
                    ..Default::default()
                },
                Some("run-1".into()),
                vec![snap.clone()],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert_eq!(r1.events.len(), 5); // "context after" collapsed with repeat=2
        assert!(r1.events.iter().any(|e| matches!(
            e,
            ObservationEvent::Log {
                repeat: Some(2),
                ..
            }
        )));

        // 2. `--grep ERROR -B 1 -A 1` keeps surrounding context
        let r2 = store
            .query_logs(
                &LogQueryRequest {
                    key: key.clone(),
                    since_mark: Some("repro-1".into()),
                    grep: vec!["ERROR".into()],
                    before_context: 1,
                    after_context: 1,
                    collapse: false,
                    ..Default::default()
                },
                Some("run-1".into()),
                vec![snap.clone()],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert_eq!(r2.events.len(), 3);

        // 3. `--count` returns per-service counts without dumping lines
        let r3 = store
            .query_logs(
                &LogQueryRequest {
                    key: key.clone(),
                    grep: vec!["context".into()],
                    count_only: true,
                    ..Default::default()
                },
                Some("run-1".into()),
                vec![snap.clone()],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert!(r3.events.is_empty());
        assert_eq!(r3.counts.len(), 1);
        assert_eq!(r3.counts[0].service, "api");
        assert_eq!(r3.counts[0].count, 3);

        // 4. Rollback archive serves queries and summaries after active run disappears
        store.archive_rollback(
            key.clone(),
            "run-failed-1".into(),
            vec![snap],
            vec![],
            ProxySummary::default(),
            Some("probe failed".into()),
        );
        let archived_summary = store
            .summarize_run(
                &key,
                Some("run-failed-1"),
                None,
                vec![],
                ProxySummary::default(),
                &BTreeMap::new(),
                None,
            )
            .unwrap();
        assert!(archived_summary.retained_after_rollback);
        assert_eq!(archived_summary.services.len(), 1);

        let archived_logs = store
            .query_logs(
                &LogQueryRequest {
                    key,
                    run_id: Some("run-failed-1".into()),
                    include_lifecycle: true,
                    ..Default::default()
                },
                None,
                vec![],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert!(archived_logs.retained_after_rollback);
        assert!(archived_logs.events.iter().any(|e| matches!(
            e,
            ObservationEvent::Lifecycle { event, .. } if event == "rolledBack"
        )));
    }

    #[test]
    fn query_collapse_cursor_around_seq_truncation_since_restart_and_traceparent() {
        let store = ObservationStore::new();
        let key = DeploymentKey::new(
            "/repo",
            "api=dev",
            "/repo",
            runtree_protocol::ServiceScope::Run,
        );
        let mut ring = PaneEventRing::new(1);

        // 1. Repeated identical lines (seq 1..=5) collapse -> `next_cursor` advances to 5 (no N-step loop).
        for i in 0..5 {
            ring.push(StoredLogEntry {
                seq: store.next_seq(),
                ts_ms: 1_700_000_000_000 + i * 10,
                instant: Instant::now(),
                service: "api".into(),
                pane: "runner".into(),
                pane_id: "p1".into(),
                generation: 1,
                approx_bytes: 9,
                payload: LogPayload::Text("duplicate".into()),
            });
        }
        let snap = PaneObservationSnapshot {
            service_id: "api".into(),
            pane_name: "runner".into(),
            state: ServiceState::Running,
            exit_code: None,
            health: None,
            generation: 1,
            min_seq: ring.min_seq(),
            last_evicted_seq: ring.last_evicted_seq(),
            evicted_lines: ring.evicted_lines(),
            entries: ring.entries().iter().cloned().collect(),
            summary: ring.summary("api".into(), ServiceState::Running, None, None),
        };
        let empty_keys = BTreeMap::new();
        let first = store
            .query_logs(
                &LogQueryRequest {
                    key: key.clone(),
                    collapse: true,
                    ..Default::default()
                },
                Some("run-1".into()),
                vec![snap.clone()],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert_eq!(first.events.len(), 1);
        assert_eq!(first.next_cursor, 5);
        assert_eq!(first.seq_range, Some([1, 5]));

        let second = store
            .query_logs(
                &LogQueryRequest {
                    key: key.clone(),
                    after_cursor: Some(first.next_cursor),
                    collapse: true,
                    ..Default::default()
                },
                Some("run-1".into()),
                vec![snap.clone()],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert!(
            second.events.is_empty(),
            "collapsed cursor must not re-deliver"
        );

        // 2. `--since-restart` after `bump_generation()` with 0 new-gen lines returns 0 old-gen lines.
        ring.bump_generation();
        let post_restart_snap = PaneObservationSnapshot {
            generation: ring.generation(),
            entries: ring.entries().iter().cloned().collect(),
            ..snap
        };
        let after_restart = store
            .query_logs(
                &LogQueryRequest {
                    key: key.clone(),
                    since_restart: true,
                    ..Default::default()
                },
                Some("run-1".into()),
                vec![post_restart_snap],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert!(after_restart.events.is_empty());

        // 3. `--around-seq` with `-n 20` keeps the anchor sequence (does not drop it into omittedSeqRange).
        let mut big_ring = PaneEventRing::new(1);
        for i in 1..=250 {
            let line = format!("line-{i}");
            big_ring.push(StoredLogEntry {
                seq: i,
                ts_ms: 1_700_000_000_000 + (i as i64) * 5,
                instant: Instant::now(),
                service: "api".into(),
                pane: "runner".into(),
                pane_id: "p1".into(),
                generation: 1,
                approx_bytes: line.len(),
                payload: LogPayload::Text(line),
            });
        }
        let big_snap = PaneObservationSnapshot {
            service_id: "api".into(),
            pane_name: "runner".into(),
            state: ServiceState::Running,
            exit_code: None,
            health: None,
            generation: 1,
            min_seq: big_ring.min_seq(),
            last_evicted_seq: big_ring.last_evicted_seq(),
            evicted_lines: big_ring.evicted_lines(),
            entries: big_ring.entries().iter().cloned().collect(),
            summary: big_ring.summary("api".into(), ServiceState::Running, None, None),
        };
        let around = store
            .query_logs(
                &LogQueryRequest {
                    key: key.clone(),
                    around_seq: Some(125),
                    lines: Some(20),
                    collapse: false,
                    ..Default::default()
                },
                Some("run-1".into()),
                vec![big_snap.clone()],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert_eq!(around.events.len(), 20);
        assert!(
            around.events.iter().any(|e| e.seq() == 125),
            "anchor seq 125 must be retained"
        );

        // 4. `max_lines == 1` returns at most 1 event and unbounded tail has `has_more == false`.
        let one = store
            .query_logs(
                &LogQueryRequest {
                    key: key.clone(),
                    between: Some(("1".into(), "250".into())),
                    lines: Some(1),
                    collapse: false,
                    ..Default::default()
                },
                Some("run-1".into()),
                vec![big_snap],
                vec![],
                &empty_keys,
                false,
            )
            .unwrap();
        assert_eq!(one.events.len(), 1);
        assert!(!one.has_more);

        // 5. Full W3C traceparent extraction & `/pat/msx` flags.
        let tid = "4bf92f3577b34da6a3ce929d0e0e4736";
        assert_eq!(
            extract_traceparent_trace_id(&format!("00-{tid}-00f067aa0ba902b7-01")).as_deref(),
            Some(tid)
        );
        let res = compile_regexes(&["/foo  bar/x".into()], "--grep").unwrap();
        assert!(res[0].is_match("foobar"));

        // 6. `peek_pending_line` withholds partial secret prefix.
        let mut sv = SensitiveValues::default();
        sv.record_secret("super-secret-token-42");
        let mut proc = LineFramingProcessor::new(sv, "api".into(), "runner".into(), "p1".into(), 1);
        let clock = EventClock::new();
        proc.push(b"TOKEN=super-secret-", &clock);
        let peek = proc.peek_pending_line().unwrap_or_default();
        assert!(
            !peek.contains("super-secret"),
            "partial secret prefix leaked in peek_pending_line: {peek}"
        );
    }

    #[tokio::test]
    async fn wait_for_observation_handles_wait_for_plus_wait_quiet_and_pane_exit() {
        use std::collections::BTreeSet;
        let store = Arc::new(ObservationStore::new());
        let key = DeploymentKey::new(
            "/repo",
            "api=dev",
            "/repo",
            runtree_protocol::ServiceScope::Run,
        );
        let rx = store.subscribe_live();
        let allowed_panes = BTreeSet::from(["p1".to_string()]);
        let allowed_services = BTreeSet::from(["api".to_string()]);
        let svc_keys = BTreeMap::from([("api".to_string(), key.clone())]);
        let running = BTreeSet::from(["api".to_string()]);
        let re = compile_regexes(&["READY".into()], "--wait-for").unwrap();

        let producer = Arc::clone(&store);
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            producer.publish_live(LiveEvent {
                key: Some(key),
                pane_id: Some("p1".into()),
                service_id: Some("api".into()),
                event: StoredEvent::Log(StoredLogEntry {
                    seq: producer.next_seq(),
                    ts_ms: Utc::now().timestamp_millis(),
                    instant: Instant::now(),
                    service: "api".into(),
                    pane: "runner".into(),
                    pane_id: "p1".into(),
                    generation: 1,
                    approx_bytes: 5,
                    payload: LogPayload::Text("READY".into()),
                }),
            });
        });

        let (settled, waited_ms) = wait_for_observation(
            rx,
            &allowed_panes,
            &allowed_services,
            &svc_keys,
            running,
            Some(&re[0]),
            false,
            Some(40),
            1_500,
        )
        .await;
        assert!(settled, "two-phase wait-for + wait-quiet should settle");
        assert!(
            (90..1_000).contains(&waited_ms),
            "unexpected wait duration: {waited_ms}ms"
        );
    }

    #[test]
    fn summarize_run_and_query_ephemeral_logs_handle_on_demand_providers() {
        let store = ObservationStore::new();
        let key = DeploymentKey::new(
            "/repo",
            "api=remote,web=local",
            "/repo",
            runtree_protocol::ServiceScope::Run,
        );
        let on_demand = BTreeMap::from([(
            "api".to_string(),
            OnDemandLogsCapability {
                pull: true,
                stream: true,
            },
        )]);
        let web_snap = PaneObservationSnapshot {
            service_id: "web".into(),
            pane_name: "runner".into(),
            state: ServiceState::Running,
            exit_code: None,
            health: None,
            generation: 1,
            min_seq: Some(1),
            last_evicted_seq: None,
            evicted_lines: 0,
            entries: vec![],
            summary: ServiceLogSummary {
                service: "web".into(),
                state: ServiceState::Running,
                exit_code: None,
                generation: 1,
                buffered_lines: 3,
                seq_range: Some([1, 3]),
                evicted_lines: 0,
                lines_last_10s: 3,
                last_output_ago_ms: Some(10),
                health: None,
                on_demand_logs: None,
            },
        };
        let summary = store
            .summarize_run(
                &key,
                Some("run-mix"),
                Some("run-mix".into()),
                vec![web_snap],
                ProxySummary::default(),
                &on_demand,
                None,
            )
            .unwrap();
        assert_eq!(summary.services.len(), 2);
        assert_eq!(summary.services[0].service, "api");
        assert_eq!(summary.services[0].state, ServiceState::Configured);
        assert_eq!(
            summary.services[0].on_demand_logs,
            Some(OnDemandLogsCapability {
                pull: true,
                stream: true,
            })
        );
        assert_eq!(summary.services[1].service, "web");
        assert!(summary.services[1].on_demand_logs.is_none());

        // `query_ephemeral_logs`: filtering, collapse, context, count, traceparent, and source tagging.
        let clock = EventClock::new();
        let mut framer = LineFramingProcessor::new(
            SensitiveValues::default(),
            "api".into(),
            "runner".into(),
            "remote:api".into(),
            0,
        );
        let raw = concat!(
            "noise heartbeat\n",
            "before context line\n",
            "ERR trace=4bf92f3577b34da6a3ce929d0e0e4736 boom\n",
            "after context line\n",
            "dup line\n",
            "dup line\n",
        );
        let mut entries = framer.push(raw.as_bytes(), &clock);
        entries.extend(framer.finish(&clock));

        let req_grep = LogQueryRequest {
            key: key.clone(),
            run_id: Some("run-mix".into()),
            services: vec!["api".into()],
            exclude: vec!["heartbeat".into()],
            grep: vec!["ERR".into()],
            before_context: 1,
            after_context: 1,
            ..Default::default()
        };
        let resp =
            query_ephemeral_logs(&req_grep, "run-mix".into(), entries.clone(), &[], false).unwrap();
        assert_eq!(resp.source.as_deref(), Some("on-demand"));
        assert_eq!(resp.next_cursor, 0);
        assert_eq!(resp.excluded_count, Some(1));
        assert_eq!(resp.events.len(), 3);

        let req_tp = LogQueryRequest {
            key: key.clone(),
            run_id: Some("run-mix".into()),
            services: vec!["api".into()],
            request_id: Some("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01".into()),
            ..Default::default()
        };
        let resp_tp =
            query_ephemeral_logs(&req_tp, "run-mix".into(), entries.clone(), &[], false).unwrap();
        assert_eq!(resp_tp.events.len(), 1);
        assert_eq!(resp_tp.source.as_deref(), Some("on-demand"));

        let req_count = LogQueryRequest {
            key,
            run_id: Some("run-mix".into()),
            services: vec!["api".into()],
            grep: vec!["dup".into()],
            count_only: true,
            ..Default::default()
        };
        let resp_count =
            query_ephemeral_logs(&req_count, "run-mix".into(), entries, &[], false).unwrap();
        assert_eq!(resp_count.source.as_deref(), Some("on-demand"));
        assert_eq!(resp_count.counts.len(), 1);
        assert_eq!(resp_count.counts[0].count, 2);
    }

    #[tokio::test]
    async fn whole_json_secret_framing_around_seq_dual_id_zero_lines_and_wait_regressions() {
        // 1. Whole-JSON-object secret with short leaves (< 8 chars) cannot bypass framing redaction!
        let mut sv = SensitiveValues::default();
        sv.record_secret(r#"{"k":"a","v":"b"}"#);
        let clock = EventClock::new();
        let mut framer =
            LineFramingProcessor::new(sv, "api".into(), "runner".into(), "pane-json".into(), 1);
        let framed = framer.push(b"{\"k\":\"a\",\"v\":\"b\"}\n", &clock);
        assert_eq!(framed.len(), 1);
        let rendered = framed[0].payload.as_searchable_string();
        assert!(
            rendered.contains(runtree_protocol::REDACTED) && !rendered.contains(r#""k":"a""#),
            "whole JSON secret bypassed framing: {rendered}"
        );

        // 2. `--around-seq` preserves the anchor under tight `--max-bytes`, `lines: Some(0)` returns 0,
        //    and `--request-id <traceparent>` matches logs containing proxy `request_id`.
        let store = ObservationStore::new();
        let key = DeploymentKey::new("/repo", "dev", "/repo", runtree_protocol::ServiceScope::Run);
        let mut ring = PaneEventRing::new(1);
        let mut anchor_seq = 0u64;
        for i in 1..=120 {
            let seq = store.clock().next();
            if i == 60 {
                anchor_seq = seq;
            }
            let body = if i == 60 {
                format!("ANCHOR_LINE req=rt_dual_99 {}", "x".repeat(120))
            } else {
                format!("line_{i} {}", "y".repeat(120))
            };
            ring.push(StoredLogEntry {
                seq,
                ts_ms: 1_700_000_000_000 + i as i64 * 10,
                instant: Instant::now(),
                service: "api".into(),
                pane: "runner".into(),
                pane_id: "p1".into(),
                generation: 1,
                approx_bytes: body.len(),
                payload: LogPayload::Text(body),
            });
        }
        let entries: Vec<StoredLogEntry> = ring.entries().iter().cloned().collect();
        let snap = vec![PaneObservationSnapshot {
            service_id: "api".into(),
            pane_name: "runner".into(),
            state: ServiceState::Running,
            exit_code: None,
            health: None,
            generation: 1,
            min_seq: entries.first().map(|e| e.seq),
            last_evicted_seq: None,
            evicted_lines: 0,
            entries,
            summary: ServiceLogSummary {
                service: "api".into(),
                state: ServiceState::Running,
                exit_code: None,
                generation: 1,
                buffered_lines: 120,
                seq_range: Some([1, 120]),
                evicted_lines: 0,
                lines_last_10s: 120,
                last_output_ago_ms: Some(1),
                health: None,
                on_demand_logs: None,
            },
        }];
        let req_around = LogQueryRequest {
            key: key.clone(),
            run_id: Some("run-1".into()),
            around_seq: Some(anchor_seq),
            lines: Some(200),
            max_bytes: 900,
            ..Default::default()
        };
        let resp_around = store
            .query_logs(
                &req_around,
                Some("run-1".into()),
                snap.clone(),
                vec![],
                &BTreeMap::new(),
                false,
            )
            .unwrap();
        assert!(
            resp_around.events.iter().any(|ev| match ev {
                ObservationEvent::Log { seq, .. } => *seq == anchor_seq,
                _ => false,
            }),
            "anchor seq {anchor_seq} dropped under --around-seq truncation: {:?}",
            resp_around.events
        );

        let req_zero = LogQueryRequest {
            key: key.clone(),
            run_id: Some("run-1".into()),
            lines: Some(0),
            ..Default::default()
        };
        let resp_zero = store
            .query_logs(
                &req_zero,
                Some("run-1".into()),
                snap.clone(),
                vec![],
                &BTreeMap::new(),
                false,
            )
            .unwrap();
        assert!(resp_zero.events.is_empty());

        let proxy_rec = TrafficRecord {
            seq: store.clock().next(),
            ts: "2026-01-01T00:00:00Z".into(),
            request_id: "rt_dual_99".into(),
            trace_id: "4bf92f3577b34da6a3ce929d0e0e4736".into(),
            source: runtree_protocol::TrafficSource::Traffic,
            deployment_id: Some("run-1".into()),
            service: Some("api".into()),
            pane_id: Some("p1".into()),
            method: "GET".into(),
            host: "api.localhost".into(),
            path: "/test".into(),
            status: 500,
            ttfb_ms: 5,
            upstream_error: None,
        };
        let req_dual = LogQueryRequest {
            key: key.clone(),
            run_id: Some("run-1".into()),
            request_id: Some("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01".into()),
            ..Default::default()
        };
        let resp_dual = store
            .query_logs(
                &req_dual,
                Some("run-1".into()),
                snap,
                vec![proxy_rec],
                &BTreeMap::new(),
                false,
            )
            .unwrap();
        assert!(
            resp_dual.events.iter().any(|ev| match ev {
                ObservationEvent::Log { text: Some(t), .. } => t.contains("ANCHOR_LINE"),
                _ => false,
            }),
            "traceparent did not correlate to proxy request_id logs: {:?}",
            resp_dual.events
        );

        // 3. `lookback_utc_timestamps(u64::MAX)` clamps safely without panicking.
        let (rfc, epoch_s, epoch_ms) = lookback_utc_timestamps(u64::MAX);
        assert_eq!(epoch_s, 0);
        assert_eq!(epoch_ms, 0);
        assert!(rfc.starts_with("1970-01-01T00:00:00"));

        // 4. `clear_rollback_archive` removes archived runs cleanly.
        store.archive_rollback(
            key.clone(),
            "run-rb".into(),
            vec![],
            vec![],
            ProxySummary::default(),
            None,
        );
        let no_remote = BTreeMap::new();
        assert!(
            store
                .summarize_run(
                    &key,
                    Some("run-rb"),
                    None,
                    vec![],
                    ProxySummary::default(),
                    &no_remote,
                    None,
                )
                .is_ok()
        );
        store.clear_rollback_archive(&key, Some("run-rb"));
        assert!(
            store
                .summarize_run(
                    &key,
                    Some("run-rb"),
                    None,
                    vec![],
                    ProxySummary::default(),
                    &no_remote,
                    None,
                )
                .is_err()
        );

        // 5. `wait_for_observation_with_rescan` returns settled=true when wait_for is None and no panes remain.
        let rx = store.subscribe_live();
        let empty_set = std::collections::BTreeSet::new();
        let empty_map = BTreeMap::new();
        let (settled, _waited) = wait_for_observation_with_rescan(
            rx,
            &empty_set,
            &empty_set,
            &empty_map,
            std::collections::BTreeSet::new(),
            None,
            false,
            Some(50),
            200,
            false,
            || false,
        )
        .await;
        assert!(settled);
    }
}
