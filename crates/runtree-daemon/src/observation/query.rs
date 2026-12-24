use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use regex::Regex;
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
    let now = Utc::now();
    (now.timestamp_millis(), now.to_rfc3339())
}

/// Computes consistent lookback cutoff timestamps (`now - since_ms`) as `(rfc3339_z, epoch_s, epoch_ms)`.
pub fn lookback_utc_timestamps(since_ms: u64) -> (String, i64, i64) {
    let now = Utc::now();
    let cutoff = now - chrono::Duration::milliseconds(since_ms as i64);
    (
        cutoff.to_rfc3339_opts(SecondsFormat::Secs, true),
        cutoff.timestamp(),
        cutoff.timestamp_millis(),
    )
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
            let service_filter: BTreeSet<&str> =
                req.services.iter().map(String::as_str).collect();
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
                            let ts_ms = DateTime::parse_from_rfc3339(&m.ts)
                                .map(|dt| dt.timestamp_millis())
                                .unwrap_or_else(|_| Utc::now().timestamp_millis());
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
            (rid, false, all, marks, evicted_seqs, self.current_cursor(), Vec::new())
        } else if let Some(archived) = self
            .rollback_archive
            .lock()
            .ok()
            .and_then(|mut a| a.find(&req.key, req.run_id.as_deref()))
        {
            let service_filter: BTreeSet<&str> =
                req.services.iter().map(String::as_str).collect();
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
                        ));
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
                Vec::new(),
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
            let cutoff = Utc::now().timestamp_millis() - since_ms as i64;
            events.retain(|e| e.ts_ms() >= cutoff);
        }

        if let Some(around_seq) = req.around_seq {
            if let Some(win_ms) = req.window_ms {
                let anchor_ts = events
                    .iter()
                    .find(|e| e.seq() == around_seq)
                    .map(StoredEvent::ts_ms)
                    .or_else(|| {
                        effective_proxy_records
                            .iter()
                            .find(|r| r.seq == around_seq)
                            .and_then(|r| DateTime::parse_from_rfc3339(&r.ts).ok())
                            .map(|dt| dt.timestamp_millis())
                    })
                    .or_else(|| {
                        events
                            .iter()
                            .min_by_key(|e| e.seq().abs_diff(around_seq))
                            .map(StoredEvent::ts_ms)
                    });
                if let Some(anchor_ts) = anchor_ts {
                    let lo = anchor_ts - win_ms as i64;
                    let hi = anchor_ts + win_ms as i64;
                    events.retain(|e| {
                        let t = e.ts_ms();
                        t >= lo && t <= hi
                    });
                }
            } else if !events.is_empty() {
                let effective_lines = if req.lines == 0 {
                    DEFAULT_QUERY_LINES as usize
                } else {
                    req.lines as usize
                };
                let idx = events
                    .binary_search_by_key(&around_seq, StoredEvent::seq)
                    .unwrap_or_else(|i| i.min(events.len().saturating_sub(1)));
                let mut start = idx.saturating_sub(effective_lines / 2);
                let end = (start + effective_lines).min(events.len());
                start = end.saturating_sub(effective_lines);
                events = events[start..end].to_vec();
            }
        }

        if let Some(ref around_ts_raw) = req.around_ts {
            let anchor_ms = parse_timestamp_ms(around_ts_raw)?;
            let win_ms = req.window_ms.unwrap_or(2_000) as i64;
            let lo = anchor_ms - win_ms;
            let hi = anchor_ms + win_ms;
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
            let mut trace_ids: BTreeSet<&str> = matching_traffic
                .iter()
                .map(|r| r.trace_id.as_str())
                .collect();
            if let Some(ref tid) = extracted_tid {
                trace_ids.insert(tid.as_str());
            }
            let win_ms = req.window_ms.unwrap_or(250) as i64;
            let windows: Vec<(Option<&str>, i64, i64)> = matching_traffic
                .iter()
                .filter_map(|r| {
                    let end_ms = DateTime::parse_from_rfc3339(&r.ts)
                        .ok()?
                        .timestamp_millis();
                    let start_ms = end_ms - r.ttfb_ms as i64;
                    Some((r.service.as_deref(), start_ms - win_ms, end_ms + win_ms))
                })
                .collect();

            events.retain(|ev| match ev {
                StoredEvent::Proxy(r) => id_matches_proxy(r),
                StoredEvent::Log(l) => {
                    let text = l.payload.as_searchable_string();
                    if text.contains(rid.as_str())
                        || trace_ids.iter().any(|tid| text.contains(*tid))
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
        let mut trace_ids: BTreeSet<&str> = proxy_records
            .iter()
            .filter(|r| {
                r.request_id == *rid
                    || r.trace_id == *rid
                    || extracted_tid.as_deref() == Some(r.trace_id.as_str())
            })
            .map(|r| r.trace_id.as_str())
            .collect();
        if let Some(ref tid) = extracted_tid {
            trace_ids.insert(tid.as_str());
        }
        events.retain(|ev| match ev {
            StoredEvent::Log(l) => {
                let text = l.payload.as_searchable_string();
                text.contains(rid.as_str()) || trace_ids.iter().any(|tid| text.contains(*tid))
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
                service: (req.services.len() == 1).then(|| req.services[0].clone()),
                base_ts: Utc::now().to_rfc3339(),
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
        let mut keep = vec![false; events.len()];
        for &idx in &matched_indices {
            let start = idx.saturating_sub(before);
            let end = (idx + after + 1).min(events.len());
            for slot in &mut keep[start..end] {
                *slot = true;
            }
        }
        events = events
            .into_iter()
            .enumerate()
            .filter_map(|(i, e)| keep[i].then_some(e))
            .collect();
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
            base_ts: Utc::now().to_rfc3339(),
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
        .unwrap_or_else(|| Utc::now().timestamp_millis());
    let base_ts = Utc
        .timestamp_millis_opt(base_ts_ms)
        .single()
        .unwrap_or_else(Utc::now)
        .to_rfc3339();

    let effective_line_cap = match req.max_line_bytes {
        Some(0) => None,
        Some(n) => Some(n),
        None => Some(DEFAULT_MAX_LINE_BYTES),
    };

    // Step 5 & 6: Convert to ObservationEvent, cap long lines, and optionally collapse consecutive duplicates.
    // Track `(event, last_seq)` per entry so collapsed spans advance `next_cursor` and `seq_range[1]` to the last seq.
    let mut obs: Vec<(ObservationEvent, u64)> = Vec::with_capacity(events.len());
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
                            repeat,
                            last_dt_ms,
                            ..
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
    }

    // Step 7: Smart truncation against `lines` and `max_bytes`
    let max_lines = if req.lines == 0 {
        DEFAULT_QUERY_LINES as usize
    } else {
        req.lines as usize
    };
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

    let trunc = apply_truncation(obs, max_lines, max_bytes, is_bounded_window);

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
    let final_events: Vec<ObservationEvent> =
        trunc.events.into_iter().map(|(ev, _)| ev).collect();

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
    mut rx: broadcast::Receiver<LiveEvent>,
    allowed_panes: &BTreeSet<String>,
    allowed_services: &BTreeSet<String>,
    service_keys: &BTreeMap<String, DeploymentKey>,
    mut running_services: BTreeSet<String>,
    wait_for: Option<&Regex>,
    already_matched: bool,
    wait_quiet_ms: Option<u64>,
    timeout_ms: u64,
) -> (bool, u64) {
    if allowed_panes.is_empty() {
        return (already_matched && wait_quiet_ms.is_none(), 0);
    }
    let start = Instant::now();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms.max(1));
    let quiet_dur = wait_quiet_ms.map(Duration::from_millis);
    let mut matched = wait_for.is_none() || already_matched;
    if matched && quiet_dur.is_none() {
        return (true, 0);
    }
    let mut quiet_deadline = if matched {
        quiet_dur.map(|d| tokio::time::Instant::now() + d)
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
                    if running_services.is_empty() && !matched {
                        return (false, start.elapsed().as_millis() as u64);
                    }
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
                                quiet_deadline = Some(tokio::time::Instant::now() + qd);
                            } else {
                                return (true, start.elapsed().as_millis() as u64);
                            }
                        }
                    }
                } else if let Some(qd) = quiet_dur {
                    quiet_deadline = Some(tokio::time::Instant::now() + qd);
                }
            }
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => {
                if matched
                    && let Some(qd) = quiet_dur
                {
                    quiet_deadline = Some(tokio::time::Instant::now() + qd);
                }
            }
            Ok(Err(broadcast::error::RecvError::Closed)) => {
                return (matched && quiet_dur.is_none(), start.elapsed().as_millis() as u64);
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

pub fn compile_regexes(patterns: &[String], flag: &str) -> RuntreeResult<Vec<Regex>> {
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
        {
            let flags = &trimmed[last_slash + 2..];
            if flags.chars().all(|c| matches!(c, 'i' | 'm' | 's' | 'x')) {
                case_insensitive = flags.contains('i');
                multi_line = flags.contains('m');
                dot_matches_new_line = flags.contains('s');
                ignore_whitespace = flags.contains('x');
                &trimmed[1..=last_slash]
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
            .ignore_whitespace(ignore_whitespace);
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
    DateTime::parse_from_rfc3339(trimmed)
        .map(|dt| dt.timestamp_millis())
        .map_err(|e| {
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
        StoredEvent::Mark(m) => std::borrow::Cow::Owned(format!(
            "{} {}",
            m.name,
            m.note.as_deref().unwrap_or("")
        )),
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
        let hint = format!(
            "showing newest lines; inspect earlier lines with `runtree logs --between {first_omitted}..{last_omitted}`"
        );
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
    let head_line_budget = ((max_lines * 35) / 100).max(1).min(max_lines - 1);
    let head_byte_budget = (max_bytes * 35) / 100;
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

    let hint = format!(
        "inspect omitted lines with `runtree logs --between {first_omitted}..{last_omitted}`"
    );
    TruncationResult {
        events: kept,
        truncated: true,
        has_more,
        omitted_seq_range: Some([first_omitted, last_omitted]),
        omitted_count: Some(omitted_count),
        hint: Some(hint),
    }
}
