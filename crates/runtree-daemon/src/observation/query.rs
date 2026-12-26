use regex::Regex;
use runtree_core::timestamp::{
    epoch_ms_to_rfc3339, now_utc_ms, now_utc_ms_and_rfc3339, now_utc_rfc3339, parse_rfc3339_ms,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

use runtree_protocol::{
    DeploymentKey, ExitCode, LogMark, LogMatchCount, LogQueryRequest, LogQueryResponse,
    ObservationEvent, RuntreeError, RuntreeResult, TrafficRecord,
};

use super::{
    LiveEvent, ObservationStore, PaneObservationSnapshot, StoredEvent, StoredLogEntry,
    StoredMarkEvent,
};

const DEFAULT_QUERY_LINES: u32 = 200;
const DEFAULT_MAX_BYTES: usize = 16 * 1024;
const DEFAULT_MAX_LINE_BYTES: usize = 2048;

struct TruncationResult {
    events: Vec<(ObservationEvent, u64)>,
    truncated: bool,
    has_more: bool,
    omitted_seq_range: Option<[u64; 2]>,
    omitted_count: Option<u64>,
    hint: Option<String>,
}

/// Returns the current UTC timestamp as `(epoch_ms, rfc3339)`.
pub fn current_utc_timestamp() -> (i64, String) {
    now_utc_ms_and_rfc3339()
}

/// Computes consistent lookback cutoff timestamps (`now - since_ms`) as `(rfc3339_z, epoch_s, epoch_ms)`.
pub fn lookback_utc_timestamps(since_ms: u64) -> (String, i64, i64) {
    runtree_core::timestamp::lookback_utc_timestamps(since_ms)
}

/// If `raw` is a W3C `traceparent` (`version-traceId-parentId-flags`, e.g. from `Server-Timing: trace;desc`),
/// extracts the 32-hex `traceId`.
pub fn extract_traceparent_trace_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let mut parts = trimmed.split('-');
    let version = parts.next()?;
    let trace_id = parts.next()?;
    let parent_id = parts.next()?;
    let flags = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let is_hex = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    if version.len() != 2
        || version == "ff"
        || !is_hex(version)
        || trace_id.len() != 32
        || !is_hex(trace_id)
        || trace_id.bytes().all(|b| b == b'0')
        || parent_id.len() != 16
        || !is_hex(parent_id)
        || parent_id.bytes().all(|b| b == b'0')
        || flags.len() != 2
        || !is_hex(flags)
    {
        return None;
    }
    Some(trace_id.to_string())
}

impl ObservationStore {
    #[allow(clippy::too_many_arguments)]
    pub fn query_logs(
        &self,
        req: &LogQueryRequest,
        active_run_id: Option<String>,
        panes: Vec<PaneObservationSnapshot>,
        proxy_records: Vec<TrafficRecord>,
        service_keys: &BTreeMap<String, DeploymentKey>,
        no_hoist_service: bool,
    ) -> RuntreeResult<LogQueryResponse> {
        self.query_logs_at_cursor(
            req,
            active_run_id,
            panes,
            proxy_records,
            service_keys,
            no_hoist_service,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn query_logs_at_cursor(
        &self,
        req: &LogQueryRequest,
        active_run_id: Option<String>,
        panes: Vec<PaneObservationSnapshot>,
        proxy_records: Vec<TrafficRecord>,
        service_keys: &BTreeMap<String, DeploymentKey>,
        no_hoist_service: bool,
        snapshot_cursor: Option<u64>,
    ) -> RuntreeResult<LogQueryResponse> {
        let mut pane_generations: BTreeMap<String, u32> = BTreeMap::new();
        let (
            run_id,
            retained_after_rollback,
            mut events,
            marks,
            last_evicted_seqs,
            current_cursor,
            archived_proxy_records,
        ) = if let Some(rid) = active_run_id {
            let mut all: Vec<StoredEvent> = Vec::new();
            let mut evicted_seqs: Vec<Option<u64>> = Vec::new();
            let service_filter: BTreeSet<&str> = req.services.iter().map(String::as_str).collect();
            for p in panes {
                if !service_filter.is_empty() && !service_filter.contains(p.service_id.as_str()) {
                    continue;
                }
                if let Some(ref want_pane) = req.pane_name
                    && &p.pane_name != want_pane
                {
                    continue;
                }
                pane_generations
                    .entry(p.service_id.clone())
                    .and_modify(|g| *g = (*g).max(p.generation))
                    .or_insert(p.generation);
                evicted_seqs.push(p.last_evicted_seq);
                for e in p.entries {
                    all.push(StoredEvent::Log(e));
                }
            }
            let mut seen_lc_seqs: BTreeSet<u64> = BTreeSet::new();
            let marks = if let Ok(map) = self.timelines.lock() {
                if req.include_lifecycle {
                    if let Some(tl) = map.get(&req.key) {
                        for lc in &tl.lifecycle {
                            if (service_filter.is_empty()
                                || lc
                                    .service
                                    .as_deref()
                                    .is_none_or(|s| service_filter.contains(s)))
                                && seen_lc_seqs.insert(lc.seq)
                            {
                                all.push(StoredEvent::Lifecycle(lc.clone()));
                            }
                        }
                        for m in &tl.marks {
                            let ts_ms = parse_rfc3339_ms(&m.ts).unwrap_or_else(|_| now_utc_ms());
                            all.push(StoredEvent::Mark(StoredMarkEvent {
                                seq: m.cursor,
                                ts_ms,
                                name: m.name.clone(),
                                auto: m.auto,
                                note: m.note.clone(),
                            }));
                        }
                    }
                    // Include lifecycle events recorded on shared-service (`worktree`/`repository`) timelines.
                    for (svc_id, svc_key) in service_keys {
                        if svc_key == &req.key {
                            continue;
                        }
                        if !service_filter.is_empty() && !service_filter.contains(svc_id.as_str()) {
                            continue;
                        }
                        if let Some(tl) = map.get(svc_key) {
                            for lc in &tl.lifecycle {
                                if lc.service.as_deref() == Some(svc_id.as_str())
                                    && seen_lc_seqs.insert(lc.seq)
                                {
                                    all.push(StoredEvent::Lifecycle(lc.clone()));
                                }
                            }
                        }
                    }
                }
                map.get(&req.key)
                    .map(|tl| tl.marks.iter().cloned().collect::<Vec<_>>())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            if req.include_proxy {
                for rec in &proxy_records {
                    if service_filter.is_empty()
                        || rec
                            .service
                            .as_deref()
                            .is_some_and(|s| service_filter.contains(s))
                    {
                        all.push(StoredEvent::Proxy(rec.clone()));
                    }
                }
            }
            (
                rid,
                false,
                all,
                marks,
                evicted_seqs,
                snapshot_cursor.unwrap_or_else(|| self.current_cursor()),
                Vec::new(),
            )
        } else if let Some(archived) = self
            .rollback_archive
            .lock()
            .ok()
            .and_then(|mut a| a.find(&req.key, req.run_id.as_deref()))
        {
            let service_filter: BTreeSet<&str> = req.services.iter().map(String::as_str).collect();
            if !service_filter.is_empty() && !archived.service_summaries.is_empty() {
                let known: BTreeSet<&str> = archived
                    .service_summaries
                    .iter()
                    .map(|s| s.service.as_str())
                    .collect();
                for want in &service_filter {
                    if !known.contains(want) {
                        return Err(RuntreeError::new(
                            "SERVICE_NOT_FOUND",
                            format!("Service \"{want}\" not found in run {}", archived.run_id),
                            ExitCode::NotFound,
                        )
                        .with_hint(format!(
                            "Run `runtree logs --summary --id {}` to list services captured in this run.",
                            archived.run_id
                        )));
                    }
                }
            }
            for s in &archived.service_summaries {
                pane_generations
                    .entry(s.service.clone())
                    .and_modify(|g| *g = (*g).max(s.generation))
                    .or_insert(s.generation);
            }
            let mut archived_proxies = Vec::new();
            let mut filtered = Vec::new();
            for ev in archived.events {
                if let StoredEvent::Proxy(ref r) = ev {
                    archived_proxies.push(r.clone());
                }
                let keep = match &ev {
                    StoredEvent::Log(e) => {
                        (service_filter.is_empty() || service_filter.contains(e.service.as_str()))
                            && req
                                .pane_name
                                .as_deref()
                                .is_none_or(|p| p == e.pane.as_str())
                    }
                    StoredEvent::Lifecycle(e) => {
                        req.include_lifecycle
                            && (service_filter.is_empty()
                                || e.service
                                    .as_deref()
                                    .is_none_or(|s| service_filter.contains(s)))
                    }
                    StoredEvent::Mark(_) => req.include_lifecycle,
                    StoredEvent::Proxy(r) => {
                        req.include_proxy
                            && (service_filter.is_empty()
                                || r.service
                                    .as_deref()
                                    .is_some_and(|s| service_filter.contains(s)))
                    }
                };
                if keep {
                    filtered.push(ev);
                }
            }
            (
                archived.run_id,
                true,
                filtered,
                archived.marks,
                archived.last_evicted_seqs,
                archived.cursor,
                archived_proxies,
            )
        } else {
            return Err(RuntreeError::new(
                "RUN_NOT_FOUND",
                "No active or recently rolled-back run found for log query",
                ExitCode::NotFound,
            )
            .with_hint("Run `runtree status --active --compact --json` to list active runs."));
        };

        let effective_proxy_records: &[TrafficRecord] = if proxy_records.is_empty() {
            &archived_proxy_records
        } else {
            &proxy_records
        };

        events.sort_by_key(StoredEvent::seq);

        // Compile regexes early so invalid patterns fail with a crisp INVALID_REGEX error.
        let grep_regexes = compile_regexes(&req.grep, "--grep")?;
        let exclude_regexes = compile_regexes(&req.exclude, "--exclude")?;

        // Step 2: Resolve slicing bounds
        let mut min_seq_bound: Option<u64> = req.after_cursor.map(|c| c.saturating_add(1));
        let mut max_seq_bound: Option<u64> = req.before_cursor.map(|c| c.saturating_sub(1));

        if let Some(ref mark_name) = req.since_mark {
            let cursor = resolve_mark_or_seq(&marks, mark_name)?;
            min_seq_bound = Some(min_seq_bound.map_or(cursor, |a| a.max(cursor)));
        }
        if let Some(ref mark_name) = req.until_mark {
            let cursor = resolve_mark_or_seq(&marks, mark_name)?;
            max_seq_bound = Some(max_seq_bound.map_or(cursor, |b| b.min(cursor)));
        }
        if let Some((ref start_spec, ref end_spec)) = req.between {
            let a = resolve_mark_or_seq(&marks, start_spec)?;
            let b = resolve_mark_or_seq(&marks, end_spec)?;
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            min_seq_bound = Some(min_seq_bound.map_or(lo, |cur| cur.max(lo)));
            max_seq_bound = Some(max_seq_bound.map_or(hi, |cur| cur.min(hi)));
        }

        let dropped_before_cursor = req.after_cursor.is_some_and(|cursor| {
            last_evicted_seqs
                .iter()
                .any(|ev| ev.is_some_and(|last_ev| last_ev > cursor))
        });

        if let Some(lo) = min_seq_bound {
            events.retain(|e| e.seq() >= lo);
        }
        if let Some(hi) = max_seq_bound {
            events.retain(|e| e.seq() <= hi);
        }

        if req.since_restart {
            let mut max_gen_by_svc = pane_generations;
            for ev in &events {
                if let StoredEvent::Log(l) = ev {
                    max_gen_by_svc
                        .entry(l.service.clone())
                        .and_modify(|g| *g = (*g).max(l.generation))
                        .or_insert(l.generation);
                }
            }
            events.retain(|ev| match ev {
                StoredEvent::Log(l) => max_gen_by_svc.get(&l.service) == Some(&l.generation),
                StoredEvent::Lifecycle(lc) => match (lc.service.as_deref(), lc.generation) {
                    (Some(svc), Some(g)) => max_gen_by_svc.get(svc).is_none_or(|max_g| g >= *max_g),
                    _ => true,
                },
                _ => true,
            });
        }

        if let Some(since_ms) = req.since_ms {
            let delta = i64::try_from(since_ms).unwrap_or(i64::MAX);
            let cutoff = now_utc_ms().saturating_sub(delta);
            events.retain(|e| e.ts_ms() >= cutoff);
        }

        let mut center_anchor_seq: Option<u64> = None;
        let mut center_anchor_ts: Option<i64> = None;

        if let Some(around_seq) = req.around_seq {
            center_anchor_seq = Some(around_seq);
            if let Some(win_ms) = req.window_ms {
                let anchor_ts = events
                    .iter()
                    .find(|e| e.seq() == around_seq)
                    .map(StoredEvent::ts_ms)
                    .or_else(|| {
                        effective_proxy_records
                            .iter()
                            .find(|r| r.seq == around_seq)
                            .and_then(|r| parse_rfc3339_ms(&r.ts).ok())
                    })
                    .or_else(|| {
                        events
                            .iter()
                            .min_by_key(|e| e.seq().abs_diff(around_seq))
                            .map(StoredEvent::ts_ms)
                    });
                if let Some(anchor_ts) = anchor_ts {
                    let win = i64::try_from(win_ms).unwrap_or(i64::MAX);
                    let lo = anchor_ts.saturating_sub(win);
                    let hi = anchor_ts.saturating_add(win);
                    events.retain(|e| {
                        let t = e.ts_ms();
                        t >= lo && t <= hi
                    });
                }
            }
        }

        if let Some(ref around_ts_raw) = req.around_ts {
            let anchor_ms = parse_timestamp_ms(around_ts_raw)?;
            center_anchor_ts = Some(anchor_ms);
            let win = i64::try_from(req.window_ms.unwrap_or(2_000)).unwrap_or(i64::MAX);
            let lo = anchor_ms.saturating_sub(win);
            let hi = anchor_ms.saturating_add(win);
            events.retain(|e| {
                let t = e.ts_ms();
                t >= lo && t <= hi
            });
        }

        // Dual correlation for `--request-id`: exact ID/traceId (or W3C traceparent) match OR factual `[startTs - Δ, endTs + Δ]` window
        if let Some(ref rid) = req.request_id {
            let extracted_tid = extract_traceparent_trace_id(rid);
            let id_matches_proxy = |r: &TrafficRecord| {
                r.request_id == *rid
                    || r.trace_id == *rid
                    || extracted_tid.as_deref() == Some(r.trace_id.as_str())
            };
            let matching_traffic: Vec<&TrafficRecord> = effective_proxy_records
                .iter()
                .filter(|r| id_matches_proxy(r))
                .collect();
            let mut correlated_ids: BTreeSet<&str> = BTreeSet::new();
            for r in &matching_traffic {
                if !r.trace_id.is_empty() {
                    correlated_ids.insert(r.trace_id.as_str());
                }
                if !r.request_id.is_empty() {
                    correlated_ids.insert(r.request_id.as_str());
                }
            }
            if let Some(ref tid) = extracted_tid {
                correlated_ids.insert(tid.as_str());
            }
            let win_ms = i64::try_from(req.window_ms.unwrap_or(250)).unwrap_or(i64::MAX);
            let windows: Vec<(Option<&str>, i64, i64)> = matching_traffic
                .iter()
                .filter_map(|r| {
                    let end_ms = parse_rfc3339_ms(&r.ts).ok()?;
                    let ttfb = i64::try_from(r.ttfb_ms).unwrap_or(i64::MAX);
                    let start_ms = end_ms.saturating_sub(ttfb);
                    Some((
                        r.service.as_deref(),
                        start_ms.saturating_sub(win_ms),
                        end_ms.saturating_add(win_ms),
                    ))
                })
                .collect();

            events.retain(|ev| match ev {
                StoredEvent::Proxy(r) => id_matches_proxy(r),
                StoredEvent::Log(l) => {
                    let text = l.payload.as_searchable_string();
                    if text.contains(rid.as_str())
                        || correlated_ids.iter().any(|cid| text.contains(*cid))
                    {
                        return true;
                    }
                    windows.iter().any(|(svc, lo, hi)| {
                        svc.is_none_or(|s| s == l.service.as_str())
                            && l.ts_ms >= *lo
                            && l.ts_ms <= *hi
                    })
                }
                _ => false,
            });
        }

        finalize_log_query(
            req,
            run_id,
            events,
            &grep_regexes,
            &exclude_regexes,
            no_hoist_service,
            current_cursor,
            dropped_before_cursor,
            retained_after_rollback,
            None,
            center_anchor_seq,
            center_anchor_ts,
        )
    }
}

/// Applies the shared observation filter, collapse, and smart-truncation pipeline to
/// ephemeral on-demand log entries fetched from a declared `url:` service's `logs.command`.
pub fn query_ephemeral_logs(
    req: &LogQueryRequest,
    run_id: String,
    entries: Vec<StoredLogEntry>,
    proxy_records: &[TrafficRecord],
    no_hoist_service: bool,
) -> RuntreeResult<LogQueryResponse> {
    let grep_regexes = compile_regexes(&req.grep, "--grep")?;
    let exclude_regexes = compile_regexes(&req.exclude, "--exclude")?;

    let mut events: Vec<StoredEvent> = entries.into_iter().map(StoredEvent::Log).collect();
    events.sort_by_key(StoredEvent::seq);

    if let Some(ref rid) = req.request_id {
        let extracted_tid = extract_traceparent_trace_id(rid);
        let mut correlated_ids: BTreeSet<&str> = BTreeSet::new();
        for r in proxy_records.iter().filter(|r| {
            r.request_id == *rid
                || r.trace_id == *rid
                || extracted_tid.as_deref() == Some(r.trace_id.as_str())
        }) {
            if !r.trace_id.is_empty() {
                correlated_ids.insert(r.trace_id.as_str());
            }
            if !r.request_id.is_empty() {
                correlated_ids.insert(r.request_id.as_str());
            }
        }
        if let Some(ref tid) = extracted_tid {
            correlated_ids.insert(tid.as_str());
        }
        events.retain(|ev| match ev {
            StoredEvent::Log(l) => {
                let text = l.payload.as_searchable_string();
                text.contains(rid.as_str()) || correlated_ids.iter().any(|cid| text.contains(*cid))
            }
            _ => false,
        });
    }

    let mut resp = finalize_log_query(
        req,
        run_id,
        events,
        &grep_regexes,
        &exclude_regexes,
        no_hoist_service,
        0,
        false,
        false,
        Some("on-demand".to_string()),
        None,
        None,
    )?;
    resp.next_cursor = 0;
    Ok(resp)
}

#[allow(clippy::too_many_arguments)]
fn finalize_log_query(
    req: &LogQueryRequest,
    run_id: String,
    mut events: Vec<StoredEvent>,
    grep_regexes: &[Regex],
    exclude_regexes: &[Regex],
    no_hoist_service: bool,
    current_cursor: u64,
    dropped_before_cursor: bool,
    retained_after_rollback: bool,
    source: Option<String>,
    center_anchor_seq: Option<u64>,
    center_anchor_ts: Option<i64>,
) -> RuntreeResult<LogQueryResponse> {
    // Step 3: Repeatable `--exclude` applied BEFORE `-n` tail cap
    let mut excluded_count: u64 = 0;
    if !exclude_regexes.is_empty() {
        let before_len = events.len();
        events.retain(|ev| {
            let text = event_searchable_text(ev);
            !exclude_regexes.iter().any(|re| re.is_match(&text))
        });
        excluded_count = (before_len - events.len()) as u64;
    }

    // Step 4: Repeatable `--grep` (OR semantics) + `-B`/`-A`/`-C` context OR `--count`
    if !grep_regexes.is_empty() {
        let mut matched_indices = Vec::new();
        for (idx, ev) in events.iter().enumerate() {
            let text = event_searchable_text(ev);
            if grep_regexes.iter().any(|re| re.is_match(&text)) {
                matched_indices.push(idx);
            }
        }
        if req.count_only {
            let counts = aggregate_counts(matched_indices.iter().map(|&i| &events[i]));
            let next_cursor = events
                .last()
                .map(StoredEvent::seq)
                .unwrap_or(current_cursor)
                .max(req.after_cursor.unwrap_or(0));
            return Ok(LogQueryResponse {
                run_id,
                service: (!no_hoist_service && req.services.len() == 1)
                    .then(|| req.services[0].clone()),
                base_ts: now_utc_rfc3339(),
                seq_range: match (events.first(), events.last()) {
                    (Some(f), Some(l)) => Some([f.seq(), l.seq()]),
                    _ => None,
                },
                events: Vec::new(),
                counts,
                next_cursor,
                has_more: false,
                truncated: false,
                omitted_seq_range: None,
                omitted_count: None,
                excluded_count: (excluded_count > 0).then_some(excluded_count),
                hint: None,
                dropped_before_cursor,
                retained_after_rollback,
                settled: None,
                settle_wait_ms: None,
                source,
            });
        }
        let before = req.before_context as usize;
        let after = req.after_context as usize;
        let n = events.len();
        let mut diff = vec![0isize; n + 1];
        for &idx in &matched_indices {
            let start = idx.saturating_sub(before);
            let end = idx.saturating_add(after).saturating_add(1).min(n);
            if start < end {
                diff[start] += 1;
                diff[end] -= 1;
            }
        }
        let mut active = 0isize;
        let mut kept = Vec::with_capacity(n);
        for (i, e) in events.into_iter().enumerate() {
            active += diff[i];
            if active > 0 {
                kept.push(e);
            }
        }
        events = kept;
    } else if req.count_only {
        let counts = aggregate_counts(events.iter());
        let next_cursor = events
            .last()
            .map(StoredEvent::seq)
            .unwrap_or(current_cursor)
            .max(req.after_cursor.unwrap_or(0));
        return Ok(LogQueryResponse {
            run_id,
            service: (req.services.len() == 1).then(|| req.services[0].clone()),
            base_ts: now_utc_rfc3339(),
            seq_range: match (events.first(), events.last()) {
                (Some(f), Some(l)) => Some([f.seq(), l.seq()]),
                _ => None,
            },
            events: Vec::new(),
            counts,
            next_cursor,
            has_more: false,
            truncated: false,
            omitted_seq_range: None,
            omitted_count: None,
            excluded_count: (excluded_count > 0).then_some(excluded_count),
            hint: None,
            dropped_before_cursor,
            retained_after_rollback,
            settled: None,
            settle_wait_ms: None,
            source,
        });
    }

    // Determine single-service hoisting
    let distinct_services: BTreeSet<&str> =
        events.iter().filter_map(StoredEvent::service).collect();
    let hoisted_service: Option<String> = if no_hoist_service {
        None
    } else if req.services.len() == 1 && !req.include_proxy && distinct_services.len() <= 1 {
        Some(req.services[0].clone())
    } else if distinct_services.len() == 1 && !req.include_proxy {
        distinct_services.into_iter().next().map(str::to_string)
    } else {
        None
    };

    let base_ts_ms = events
        .first()
        .map(StoredEvent::ts_ms)
        .unwrap_or_else(now_utc_ms);
    let base_ts = epoch_ms_to_rfc3339(base_ts_ms);

    let effective_line_cap = match req.max_line_bytes {
        Some(0) => None,
        Some(n) => Some(n),
        None => Some(DEFAULT_MAX_LINE_BYTES),
    };

    // Step 5 & 6: Convert to ObservationEvent, cap long lines, and optionally collapse consecutive duplicates.
    // Track `(event, last_seq, ts_ms)` per entry so collapsed spans advance `next_cursor` and `seq_range[1]` to the last seq.
    let mut obs: Vec<(ObservationEvent, u64)> = Vec::with_capacity(events.len());
    let mut obs_ts: Vec<i64> = Vec::with_capacity(events.len());
    type CollapseKey = (
        Option<String>,
        Option<String>,
        Option<u32>,
        Option<String>,
        Option<Map<String, Value>>,
    );
    let mut last_log_key: Option<CollapseKey> = None;
    for ev in &events {
        let ev_seq = ev.seq();
        let ev_ts = ev.ts_ms();
        let item =
            ev.to_observation_event(base_ts_ms, hoisted_service.as_deref(), effective_line_cap);
        if req.collapse {
            if let ObservationEvent::Log {
                dt_ms,
                ref service,
                ref pane,
                generation,
                ref text,
                ref json,
                ..
            } = item
            {
                let key = (
                    service.clone(),
                    pane.clone(),
                    generation,
                    text.clone(),
                    json.clone(),
                );
                if last_log_key.as_ref() == Some(&key)
                    && let Some((
                        ObservationEvent::Log {
                            repeat, last_dt_ms, ..
                        },
                        last_seq,
                    )) = obs.last_mut()
                {
                    *repeat = Some(repeat.unwrap_or(1).saturating_add(1));
                    *last_dt_ms = Some(dt_ms);
                    *last_seq = ev_seq;
                    continue;
                }
                last_log_key = Some(key);
            } else {
                last_log_key = None;
            }
        }
        obs.push((item, ev_seq));
        obs_ts.push(ev_ts);
    }

    // Step 7: Smart truncation against `lines` and `max_bytes`
    let max_lines = req.lines.unwrap_or(DEFAULT_QUERY_LINES) as usize;
    let max_bytes = if req.max_bytes == 0 {
        DEFAULT_MAX_BYTES
    } else {
        req.max_bytes
    };
    let is_bounded_window = req.between.is_some()
        || req.around_seq.is_some()
        || req.around_ts.is_some()
        || req.request_id.is_some()
        || !req.grep.is_empty()
        || (req.after_cursor.is_some() && req.before_cursor.is_some())
        || (req.since_mark.is_some() && req.until_mark.is_some());

    let center_anchor_idx = if obs.is_empty() {
        None
    } else if let Some(target_seq) = center_anchor_seq {
        // Prefer exact match (including collapsed spans `first_seq..=last_seq`), else nearest neighbor.
        if let Some(pos) = obs
            .iter()
            .position(|(ev, last_seq)| ev.seq() <= target_seq && target_seq <= *last_seq)
        {
            Some(pos)
        } else {
            obs.iter()
                .enumerate()
                .min_by_key(|(_, (ev, last_seq))| {
                    ev.seq()
                        .abs_diff(target_seq)
                        .min(last_seq.abs_diff(target_seq))
                })
                .map(|(idx, _)| idx)
        }
    } else if let Some(target_ts) = center_anchor_ts {
        obs_ts
            .iter()
            .enumerate()
            .min_by_key(|(_, ts)| ts.abs_diff(target_ts))
            .map(|(idx, _)| idx)
    } else {
        None
    };

    let is_on_demand = source.as_deref() == Some("on-demand");
    let trunc = apply_truncation(
        obs,
        max_lines,
        max_bytes,
        is_bounded_window,
        center_anchor_idx,
        is_on_demand,
    );

    let seq_range = match (trunc.events.first(), trunc.events.last()) {
        (Some((f, _)), Some((_, last_seq))) => Some([f.seq(), *last_seq]),
        _ => None,
    };
    let next_cursor = trunc
        .events
        .last()
        .map(|(_, last_seq)| *last_seq)
        .unwrap_or(current_cursor)
        .max(req.after_cursor.unwrap_or(0));
    let final_events: Vec<ObservationEvent> = trunc.events.into_iter().map(|(ev, _)| ev).collect();

    Ok(LogQueryResponse {
        run_id,
        service: hoisted_service,
        base_ts,
        seq_range,
        events: final_events,
        counts: Vec::new(),
        next_cursor,
        has_more: trunc.has_more,
        truncated: trunc.truncated,
        omitted_seq_range: trunc.omitted_seq_range,
        omitted_count: trunc.omitted_count,
        excluded_count: (excluded_count > 0).then_some(excluded_count),
        hint: trunc.hint,
        dropped_before_cursor,
        retained_after_rollback,
        settled: None,
        settle_wait_ms: None,
        source,
    })
}

fn aggregate_counts<'a>(events: impl Iterator<Item = &'a StoredEvent>) -> Vec<LogMatchCount> {
    let mut per_svc: BTreeMap<String, LogMatchCount> = BTreeMap::new();
    for ev in events {
        let svc = ev.service().unwrap_or("run").to_string();
        let seq = ev.seq();
        per_svc
            .entry(svc.clone())
            .and_modify(|c| {
                c.count += 1;
                c.first_seq = Some(c.first_seq.map_or(seq, |f| f.min(seq)));
                c.last_seq = Some(c.last_seq.map_or(seq, |l| l.max(seq)));
            })
            .or_insert(LogMatchCount {
                service: svc,
                count: 1,
                first_seq: Some(seq),
                last_seq: Some(seq),
            });
    }
    per_svc.into_values().collect()
}

/// Waits bounded by `timeout_ms` for a regex match (`--wait-for`) and/or output quiescence
/// (`--wait-quiet`) on a pre-subscribed live event stream, returning `(settled, wait_ms)`.
///
/// When both `wait_for` and `wait_quiet_ms` are supplied, runs two sequential phases sharing
/// one overall deadline: wait until `wait_for` matches (or `already_matched`), then wait for
/// `wait_quiet_ms` of quiet output.
#[allow(clippy::too_many_arguments)]
pub async fn wait_for_observation(
    rx: broadcast::Receiver<LiveEvent>,
    allowed_panes: &BTreeSet<String>,
    allowed_services: &BTreeSet<String>,
    service_keys: &BTreeMap<String, DeploymentKey>,
    running_services: BTreeSet<String>,
    wait_for: Option<&Regex>,
    already_matched: bool,
    wait_quiet_ms: Option<u64>,
    timeout_ms: u64,
) -> (bool, u64) {
    wait_for_observation_with_rescan(
        rx,
        allowed_panes,
        allowed_services,
        service_keys,
        running_services,
        wait_for,
        already_matched,
        wait_quiet_ms,
        timeout_ms,
        false,
        || false,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn wait_for_observation_with_rescan<F>(
    mut rx: broadcast::Receiver<LiveEvent>,
    allowed_panes: &BTreeSet<String>,
    allowed_services: &BTreeSet<String>,
    service_keys: &BTreeMap<String, DeploymentKey>,
    mut running_services: BTreeSet<String>,
    wait_for: Option<&Regex>,
    already_matched: bool,
    wait_quiet_ms: Option<u64>,
    timeout_ms: u64,
    include_proxy: bool,
    rescan_on_lag: F,
) -> (bool, u64)
where
    F: Fn() -> bool,
{
    let mut matched = wait_for.is_none() || already_matched;
    if allowed_panes.is_empty() || running_services.is_empty() {
        return (matched, 0);
    }
    const MAX_WAIT_MS: u64 = 365 * 24 * 60 * 60 * 1_000;
    let bounded_after = |dur: Duration| {
        tokio::time::Instant::now()
            .checked_add(dur.min(Duration::from_millis(MAX_WAIT_MS)))
            .unwrap_or_else(tokio::time::Instant::now)
    };
    let start = Instant::now();
    let deadline = bounded_after(Duration::from_millis(timeout_ms.clamp(1, MAX_WAIT_MS)));
    let quiet_dur = wait_quiet_ms.map(|ms| Duration::from_millis(ms.min(MAX_WAIT_MS)));
    if matched && quiet_dur.is_none() {
        return (true, 0);
    }
    let mut quiet_deadline = if matched {
        quiet_dur.map(bounded_after)
    } else {
        None
    };

    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return (false, start.elapsed().as_millis() as u64);
        }
        let next_wake = match quiet_deadline {
            Some(qd) if qd < deadline => qd,
            _ => deadline,
        };
        let remaining = next_wake.saturating_duration_since(now);
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Ok(live)) => {
                if let StoredEvent::Lifecycle(ref lc) = live.event
                    && lc.event == "exited"
                    && let Some(ref svc) = lc.service
                    && live.key.as_ref() == service_keys.get(svc)
                {
                    running_services.remove(svc);
                    if running_services.is_empty() {
                        return (matched, start.elapsed().as_millis() as u64);
                    }
                    continue;
                }
                if matches!(live.event, StoredEvent::Proxy(_)) && !include_proxy {
                    continue;
                }
                let pane_ok = live
                    .pane_id
                    .as_deref()
                    .is_some_and(|p| allowed_panes.contains(p));
                let svc_ok = allowed_services.is_empty()
                    || live
                        .service_id
                        .as_deref()
                        .is_some_and(|s| allowed_services.contains(s));
                if !(pane_ok && svc_ok) {
                    continue;
                }
                if !matched {
                    if let Some(re) = wait_for {
                        let text = event_searchable_text(&live.event);
                        if re.is_match(&text) {
                            matched = true;
                            if let Some(qd) = quiet_dur {
                                quiet_deadline = Some(bounded_after(qd));
                            } else {
                                return (true, start.elapsed().as_millis() as u64);
                            }
                        }
                    }
                } else if let Some(qd) = quiet_dur {
                    quiet_deadline = Some(bounded_after(qd));
                }
            }
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => {
                if !matched && rescan_on_lag() {
                    matched = true;
                    if let Some(qd) = quiet_dur {
                        quiet_deadline = Some(bounded_after(qd));
                    } else {
                        return (true, start.elapsed().as_millis() as u64);
                    }
                } else if matched && let Some(qd) = quiet_dur {
                    quiet_deadline = Some(bounded_after(qd));
                }
            }
            Ok(Err(broadcast::error::RecvError::Closed)) => {
                return (
                    matched && quiet_dur.is_none(),
                    start.elapsed().as_millis() as u64,
                );
            }
            Err(_) => {
                let now = tokio::time::Instant::now();
                if matched
                    && let Some(qd) = quiet_deadline
                    && now >= qd
                {
                    return (true, start.elapsed().as_millis() as u64);
                }
                if now >= deadline {
                    return (false, start.elapsed().as_millis() as u64);
                }
            }
        }
    }
}

fn has_unescaped_slash(s: &str) -> bool {
    let mut escaped = false;
    for ch in s.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == '/' {
            return true;
        }
    }
    false
}

const MAX_REGEX_PATTERNS: usize = 64;
const MAX_REGEX_SIZE_BYTES: usize = 2 * 1024 * 1024;

pub fn compile_regexes(patterns: &[String], flag: &str) -> RuntreeResult<Vec<Regex>> {
    if patterns.len() > MAX_REGEX_PATTERNS {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!("Too many `{flag}` patterns (maximum {MAX_REGEX_PATTERNS})"),
            ExitCode::InvalidArgs,
        )
        .with_hint(format!(
            "Combine patterns with `|` or supply at most {MAX_REGEX_PATTERNS} `{flag}` flags."
        )));
    }
    let mut out = Vec::with_capacity(patterns.len());
    for pat in patterns {
        let trimmed = pat.trim();
        let case_insensitive;
        let mut multi_line = false;
        let mut dot_matches_new_line = false;
        let mut ignore_whitespace = false;
        let body = if trimmed.len() >= 2
            && trimmed.starts_with('/')
            && let Some(last_slash) = trimmed[1..].rfind('/')
            && last_slash > 0
        {
            let candidate = &trimmed[1..=last_slash];
            let flags = &trimmed[last_slash + 2..];
            if !has_unescaped_slash(candidate)
                && flags.chars().all(|c| matches!(c, 'i' | 'm' | 's' | 'x'))
            {
                case_insensitive = flags.contains('i');
                multi_line = flags.contains('m');
                dot_matches_new_line = flags.contains('s');
                ignore_whitespace = flags.contains('x');
                candidate
            } else {
                case_insensitive = !trimmed.contains("(?");
                trimmed
            }
        } else {
            case_insensitive = !trimmed.contains("(?");
            trimmed
        };
        let mut builder = regex::RegexBuilder::new(body);
        builder
            .case_insensitive(case_insensitive)
            .multi_line(multi_line)
            .dot_matches_new_line(dot_matches_new_line)
            .ignore_whitespace(ignore_whitespace)
            .size_limit(MAX_REGEX_SIZE_BYTES)
            .dfa_size_limit(MAX_REGEX_SIZE_BYTES);
        let re = builder.build().map_err(|e| {
            RuntreeError::new(
                "INVALID_REGEX",
                format!("Invalid regular expression for {flag} \"{pat}\": {e}"),
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Use a valid Rust regular expression (or `/pattern/i`), or escape metacharacters.",
            )
        })?;
        out.push(re);
    }
    Ok(out)
}

fn resolve_mark_or_seq(marks: &[LogMark], spec: &str) -> RuntreeResult<u64> {
    let trimmed = spec.trim();
    if let Ok(seq) = trimmed.parse::<u64>() {
        return Ok(seq);
    }
    marks
        .iter()
        .rev()
        .find(|m| m.name == trimmed)
        .map(|m| m.cursor)
        .ok_or_else(|| {
            RuntreeError::new(
                "MARK_NOT_FOUND",
                format!("Log mark \"{trimmed}\" not found"),
                ExitCode::NotFound,
            )
            .with_hint(
                "Run `runtree logs marks` to list available checkpoints, or pass a numeric sequence cursor.",
            )
        })
}

fn parse_timestamp_ms(raw: &str) -> RuntreeResult<i64> {
    let trimmed = raw.trim();
    if let Ok(ms) = trimmed.parse::<i64>() {
        return Ok(ms);
    }
    parse_rfc3339_ms(trimmed).map_err(|e| {
        RuntreeError::new(
            "INVALID_TIMESTAMP",
            format!("Invalid timestamp \"{trimmed}\": {e}"),
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Pass an RFC3339 timestamp (e.g. `2026-12-24T12:00:00Z`) or Unix epoch milliseconds.",
        )
    })
}

pub fn event_searchable_text(ev: &StoredEvent) -> std::borrow::Cow<'_, str> {
    match ev {
        StoredEvent::Log(l) => l.payload.as_searchable_string(),
        StoredEvent::Lifecycle(lc) => std::borrow::Cow::Owned(format!(
            "{} {} {}",
            lc.service.as_deref().unwrap_or(""),
            lc.event,
            lc.detail.as_deref().unwrap_or("")
        )),
        StoredEvent::Proxy(r) => std::borrow::Cow::Owned(format!(
            "{} {} {} {} {} {}",
            r.method, r.host, r.path, r.status, r.request_id, r.trace_id
        )),
        StoredEvent::Mark(m) => {
            std::borrow::Cow::Owned(format!("{} {}", m.name, m.note.as_deref().unwrap_or("")))
        }
    }
}

pub(super) fn truncate_text_line(s: &str, max_bytes: Option<usize>) -> String {
    let Some(limit) = max_bytes else {
        return s.to_string();
    };
    if s.len() <= limit {
        return s.to_string();
    }
    let mut end = limit;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    let omitted_chars = s[end..].chars().count();
    format!("{}... (+{} chars)", &s[..end], omitted_chars)
}

pub(super) fn truncate_json_map(
    map: &Map<String, Value>,
    max_bytes: Option<usize>,
) -> Map<String, Value> {
    let Some(limit) = max_bytes else {
        return map.clone();
    };
    let serialized_len = serde_json::to_string(map).map(|s| s.len()).unwrap_or(0);
    if serialized_len <= limit {
        return map.clone();
    }
    let field_limit = (limit / 2).max(128);
    let mut cloned = Value::Object(map.clone());
    truncate_json_strings(&mut cloned, field_limit);
    match cloned {
        Value::Object(m) => m,
        _ => map.clone(),
    }
}

fn truncate_json_strings(val: &mut Value, field_limit: usize) {
    match val {
        Value::String(s) if s.len() > field_limit => {
            *s = truncate_text_line(s, Some(field_limit));
        }
        Value::Array(arr) => {
            for item in arr {
                truncate_json_strings(item, field_limit);
            }
        }
        Value::Object(map) => {
            for v in map.values_mut() {
                truncate_json_strings(v, field_limit);
            }
        }
        _ => {}
    }
}

fn estimate_event_bytes(ev: &ObservationEvent) -> usize {
    serde_json::to_string(ev).map(|s| s.len() + 2).unwrap_or(64)
}

fn apply_truncation(
    obs: Vec<(ObservationEvent, u64)>,
    max_lines: usize,
    max_bytes: usize,
    bounded_window: bool,
    center_anchor_idx: Option<usize>,
    is_on_demand: bool,
) -> TruncationResult {
    if obs.is_empty() {
        return TruncationResult {
            events: obs,
            truncated: false,
            has_more: false,
            omitted_seq_range: None,
            omitted_count: None,
            hint: None,
        };
    }
    if max_lines == 0 {
        let first_omitted = obs[0].0.seq();
        let last_omitted = obs[obs.len() - 1].1;
        let omitted_count = obs.len() as u64;
        let hint = if is_on_demand {
            "0 lines requested; omit `-n 0` or pass `-n <count>` to show lines".to_string()
        } else {
            format!(
                "0 lines requested; inspect lines with `runtree logs --between {first_omitted}..{last_omitted}`"
            )
        };
        return TruncationResult {
            events: Vec::new(),
            truncated: true,
            has_more: false,
            omitted_seq_range: Some([first_omitted, last_omitted]),
            omitted_count: Some(omitted_count),
            hint: Some(hint),
        };
    }
    let sizes: Vec<usize> = obs.iter().map(|(e, _)| estimate_event_bytes(e)).collect();
    let total_bytes: usize = sizes.iter().sum();
    if obs.len() <= max_lines && total_bytes <= max_bytes {
        return TruncationResult {
            events: obs,
            truncated: false,
            has_more: false,
            omitted_seq_range: None,
            omitted_count: None,
            hint: None,
        };
    }

    // Center-anchored truncation (`--around-seq` / `--around-ts`): expand outward from the
    // anchor event within `max_lines` and `max_bytes` so the anchor itself is never dropped.
    if let Some(anchor) = center_anchor_idx {
        let anchor = anchor.min(obs.len() - 1);
        let mut lo = anchor;
        let mut hi = anchor;
        let mut bytes = sizes[anchor];
        loop {
            let mut expanded = false;
            if lo > 0 && (hi - lo + 1) < max_lines && bytes + sizes[lo - 1] <= max_bytes {
                lo -= 1;
                bytes += sizes[lo];
                expanded = true;
            }
            if hi + 1 < obs.len() && (hi - lo + 1) < max_lines && bytes + sizes[hi + 1] <= max_bytes
            {
                hi += 1;
                bytes += sizes[hi];
                expanded = true;
            }
            if !expanded {
                break;
            }
        }
        let omitted_before = lo;
        let omitted_after = obs.len().saturating_sub(hi + 1);
        let omitted_total = omitted_before + omitted_after;
        if omitted_total == 0 {
            return TruncationResult {
                events: obs,
                truncated: false,
                has_more: false,
                omitted_seq_range: None,
                omitted_count: None,
                hint: None,
            };
        }
        let (first_omitted, last_omitted) = if omitted_before > 0 {
            (obs[0].0.seq(), obs[lo - 1].1)
        } else {
            (obs[hi + 1].0.seq(), obs[obs.len() - 1].1)
        };
        let kept = obs[lo..=hi].to_vec();
        let hint = if is_on_demand {
            "showing lines centered around target; increase `-n` or `--max-bytes` to see more"
                .to_string()
        } else {
            format!(
                "showing lines centered around anchor; inspect adjacent lines with `runtree logs --between {first_omitted}..{last_omitted}`"
            )
        };
        return TruncationResult {
            events: kept,
            truncated: true,
            has_more: omitted_after > 0,
            omitted_seq_range: Some([first_omitted, last_omitted]),
            omitted_count: Some(omitted_total as u64),
            hint: Some(hint),
        };
    }

    if !bounded_window || max_lines <= 1 {
        // Keep newest events fitting both `max_lines` and `max_bytes`.
        let mut keep_count = 0usize;
        let mut bytes = 0usize;
        for &sz in sizes.iter().rev() {
            if keep_count >= max_lines {
                break;
            }
            if keep_count > 0 && bytes + sz > max_bytes {
                break;
            }
            bytes += sz;
            keep_count += 1;
        }
        let drop_count = obs.len().saturating_sub(keep_count);
        if drop_count == 0 {
            return TruncationResult {
                events: obs,
                truncated: false,
                has_more: false,
                omitted_seq_range: None,
                omitted_count: None,
                hint: None,
            };
        }
        let first_omitted = obs[0].0.seq();
        let last_omitted = obs[drop_count - 1].1;
        let kept = obs.into_iter().skip(drop_count).collect();
        let hint = if is_on_demand {
            "showing newest lines; pass a larger `-n` / `--max-bytes`, or narrow with `--since`, `--grep`, or `--exclude`"
                .to_string()
        } else {
            format!(
                "showing newest lines; inspect earlier lines with `runtree logs --between {first_omitted}..{last_omitted}`"
            )
        };
        return TruncationResult {
            events: kept,
            truncated: true,
            has_more: false,
            omitted_seq_range: Some([first_omitted, last_omitted]),
            omitted_count: Some(drop_count as u64),
            hint: Some(hint),
        };
    }

    // Bounded causal window: head (35%) + tail (65%) with exact `omittedSeqRange` & steering hint.
    let head_line_budget = (((max_lines as u128) * 35) / 100)
        .min(usize::MAX as u128)
        .max(1) as usize;
    let head_line_budget = head_line_budget.min(max_lines.saturating_sub(1).max(1));
    let head_byte_budget = ((((max_bytes as u128) * 35) / 100).min(usize::MAX as u128)) as usize;
    let mut head_count = 0usize;
    let mut head_bytes = 0usize;
    for &sz in &sizes {
        if head_count >= head_line_budget || head_count >= obs.len() {
            break;
        }
        if head_count > 0 && head_bytes + sz > head_byte_budget {
            break;
        }
        head_bytes += sz;
        head_count += 1;
    }

    let tail_line_budget = max_lines.saturating_sub(head_count);
    let tail_byte_budget = max_bytes.saturating_sub(head_bytes);
    let mut tail_count = 0usize;
    let mut tail_bytes = 0usize;
    for &sz in sizes[head_count..].iter().rev() {
        if tail_count >= tail_line_budget {
            break;
        }
        if tail_count > 0 && tail_bytes + sz > tail_byte_budget {
            break;
        }
        if tail_count == 0 && head_count > 0 && head_bytes + sz > max_bytes {
            break;
        }
        tail_bytes += sz;
        tail_count += 1;
    }

    if head_count + tail_count >= obs.len() {
        return TruncationResult {
            events: obs,
            truncated: false,
            has_more: false,
            omitted_seq_range: None,
            omitted_count: None,
            hint: None,
        };
    }

    let omit_start = head_count;
    let omit_end = obs.len() - tail_count;
    let first_omitted = obs[omit_start].0.seq();
    let last_omitted = obs[omit_end - 1].1;
    let omitted_count = (omit_end - omit_start) as u64;
    // `has_more` is true only if events after the last returned event were omitted (tail_count == 0).
    let has_more = tail_count == 0;

    let mut kept = Vec::with_capacity(head_count + tail_count);
    kept.extend(obs[..head_count].iter().cloned());
    kept.extend(obs[omit_end..].iter().cloned());

    let hint = if is_on_demand {
        "middle lines omitted; pass a larger `-n` / `--max-bytes`, or narrow with `--since`, `--grep`, or `--exclude`"
            .to_string()
    } else {
        format!(
            "inspect omitted lines with `runtree logs --between {first_omitted}..{last_omitted}`"
        )
    };
    TruncationResult {
        events: kept,
        truncated: true,
        has_more,
        omitted_seq_range: Some([first_omitted, last_omitted]),
        omitted_count: Some(omitted_count),
        hint: Some(hint),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtree_protocol::LogQueryRequest;

    #[test]
    fn compile_regexes_rejects_excessive_pattern_count() {
        let too_many: Vec<String> = (0..65).map(|i| format!("pat_{i}")).collect();
        let err = compile_regexes(&too_many, "--grep").unwrap_err();
        assert_eq!(err.code, "INVALID_ARGS");
    }

    #[test]
    fn finalize_log_query_handles_extreme_context_and_byte_budgets_without_overflow() {
        let now = Instant::now();
        let events: Vec<StoredEvent> = (1u64..=10)
            .map(|seq| {
                let text = if seq == 5 {
                    "needle match".to_string()
                } else {
                    format!("line {seq}")
                };
                let approx_bytes = text.len();
                StoredEvent::Log(crate::observation::StoredLogEntry {
                    seq,
                    ts_ms: 1_700_000_000_000 + seq as i64,
                    instant: now,
                    service: "api".into(),
                    pane: "api".into(),
                    pane_id: "pane-1".into(),
                    generation: 1,
                    approx_bytes,
                    payload: crate::observation::LogPayload::Text(text),
                })
            })
            .collect();
        let req = LogQueryRequest {
            before_context: u32::MAX,
            after_context: u32::MAX,
            max_bytes: usize::MAX,
            ..Default::default()
        };
        let grep = compile_regexes(&["needle".into()], "--grep").unwrap();
        let resp = finalize_log_query(
            &req,
            "run-1".into(),
            events,
            &grep,
            &[],
            false,
            10,
            false,
            false,
            None,
            None,
            None,
        )
        .expect("extreme context and max_bytes must not overflow");
        assert_eq!(resp.events.len(), 10);
    }
}
