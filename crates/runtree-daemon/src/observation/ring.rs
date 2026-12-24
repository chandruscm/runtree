use std::collections::VecDeque;
use std::time::{Duration, Instant};

use runtree_protocol::{
    DeploymentKey, LogMark, ProxySummary, ServiceHealthState, ServiceLogSummary, ServiceState,
};

use super::{LogPayload, StoredEvent, StoredLifecycleEvent, StoredLogEntry};

pub const MAX_RING_ENTRIES: usize = 2_000;
pub const MAX_RING_BYTES: usize = 512 * 1024;
const MAX_TIMELINE_EVENTS: usize = 256;
const MAX_MARKS_PER_RUN: usize = 64;
const MAX_ROLLBACK_ARCHIVES: usize = 8;
const ROLLBACK_ARCHIVE_TTL: Duration = Duration::from_secs(15 * 60);

/// Bounded in-memory logical-line ring per pane (`2_000` entries / `512 KiB` cap).
#[derive(Debug, Clone)]
pub struct PaneEventRing {
    entries: VecDeque<StoredLogEntry>,
    total_bytes: usize,
    min_seq: Option<u64>,
    last_evicted_seq: Option<u64>,
    evicted_lines: u64,
    generation: u32,
    last_output_at: Option<Instant>,
}

impl Default for PaneEventRing {
    fn default() -> Self {
        Self::new(1)
    }
}

impl PaneEventRing {
    pub fn new(generation: u32) -> Self {
        Self {
            entries: VecDeque::with_capacity(64),
            total_bytes: 0,
            min_seq: None,
            last_evicted_seq: None,
            evicted_lines: 0,
            generation,
            last_output_at: None,
        }
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    pub fn bump_generation(&mut self) -> u32 {
        self.generation = self.generation.saturating_add(1);
        self.generation
    }

    pub fn min_seq(&self) -> Option<u64> {
        self.min_seq
    }

    pub fn last_evicted_seq(&self) -> Option<u64> {
        self.last_evicted_seq
    }

    pub fn evicted_lines(&self) -> u64 {
        self.evicted_lines
    }

    pub fn push(&mut self, entry: StoredLogEntry) {
        let entry_bytes = entry.approx_bytes;
        self.last_output_at = Some(entry.instant);
        while !self.entries.is_empty()
            && (self.entries.len() >= MAX_RING_ENTRIES
                || self.total_bytes.saturating_add(entry_bytes) > MAX_RING_BYTES)
        {
            if let Some(evicted) = self.entries.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.approx_bytes);
                self.evicted_lines = self.evicted_lines.saturating_add(1);
                self.last_evicted_seq = Some(
                    self.last_evicted_seq
                        .map_or(evicted.seq, |prev| prev.max(evicted.seq)),
                );
            }
        }
        self.total_bytes = self.total_bytes.saturating_add(entry_bytes);
        self.entries.push_back(entry);
        self.min_seq = self.entries.front().map(|e| e.seq);
    }

    pub fn entries(&self) -> &VecDeque<StoredLogEntry> {
        &self.entries
    }

    pub fn tail_plain_lines(&self, max_lines: usize) -> Vec<String> {
        let start = self.entries.len().saturating_sub(max_lines);
        self.entries
            .iter()
            .skip(start)
            .map(|e| match &e.payload {
                LogPayload::Text(s) => s.clone(),
                LogPayload::Json(m) => serde_json::to_string(m).unwrap_or_default(),
            })
            .collect()
    }

    pub fn summary(
        &self,
        service: String,
        state: ServiceState,
        exit_code: Option<i32>,
        health: Option<ServiceHealthState>,
    ) -> ServiceLogSummary {
        let seq_range = match (self.entries.front(), self.entries.back()) {
            (Some(first), Some(last)) => Some([first.seq, last.seq]),
            _ => None,
        };
        let ten_secs = Duration::from_secs(10);
        let lines_last_10s = self
            .entries
            .iter()
            .rev()
            .take_while(|e| e.instant.elapsed() <= ten_secs)
            .count();
        let last_output_ago_ms = self.last_output_at.map(|t| t.elapsed().as_millis() as u64);
        ServiceLogSummary {
            service,
            state,
            exit_code,
            generation: self.generation,
            buffered_lines: self.entries.len(),
            seq_range,
            evicted_lines: self.evicted_lines,
            lines_last_10s,
            last_output_ago_ms,
            health,
            on_demand_logs: None,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct RunTimeline {
    pub(super) lifecycle: VecDeque<StoredLifecycleEvent>,
    pub(super) marks: VecDeque<LogMark>,
}

impl RunTimeline {
    pub(super) fn push_lifecycle(&mut self, ev: StoredLifecycleEvent) {
        while self.lifecycle.len() >= MAX_TIMELINE_EVENTS {
            self.lifecycle.pop_front();
        }
        self.lifecycle.push_back(ev);
    }

    pub(super) fn set_mark(&mut self, mark: LogMark) -> LogMark {
        if let Some(pos) = self.marks.iter().position(|m| m.name == mark.name) {
            self.marks.remove(pos);
        }
        while self.marks.len() >= MAX_MARKS_PER_RUN {
            if let Some(non_auto) = self.marks.iter().position(|m| !m.auto) {
                self.marks.remove(non_auto);
            } else {
                self.marks.pop_front();
            }
        }
        self.marks.push_back(mark.clone());
        mark
    }
}

#[derive(Debug, Clone)]
pub(super) struct ArchivedRun {
    pub(super) run_id: String,
    pub(super) key: DeploymentKey,
    pub(super) archived_at: Instant,
    pub(super) events: Vec<StoredEvent>,
    pub(super) service_summaries: Vec<ServiceLogSummary>,
    pub(super) proxy_summary: ProxySummary,
    pub(super) marks: Vec<LogMark>,
    pub(super) last_evicted_seqs: Vec<Option<u64>>,
    pub(super) cursor: u64,
}

#[derive(Debug, Default)]
pub(super) struct RollbackArchive {
    entries: VecDeque<ArchivedRun>,
}

impl RollbackArchive {
    fn prune(&mut self) {
        self.entries
            .retain(|e| e.archived_at.elapsed() <= ROLLBACK_ARCHIVE_TTL);
    }

    pub(super) fn insert(&mut self, archived: ArchivedRun) {
        self.prune();
        self.entries.retain(|e| e.run_id != archived.run_id);
        while self.entries.len() >= MAX_ROLLBACK_ARCHIVES {
            self.entries.pop_front();
        }
        self.entries.push_back(archived);
    }

    pub(super) fn remove(&mut self, key: &DeploymentKey, run_id: Option<&str>) {
        self.prune();
        self.entries
            .retain(|e| &e.key != key && run_id.is_none_or(|id| e.run_id != id));
    }

    pub(super) fn find(
        &mut self,
        key: &DeploymentKey,
        run_id: Option<&str>,
    ) -> Option<ArchivedRun> {
        self.prune();
        if let Some(id) = run_id {
            return self.entries.iter().rev().find(|e| e.run_id == id).cloned();
        }
        self.entries.iter().rev().find(|e| &e.key == key).cloned()
    }
}
