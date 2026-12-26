use aho_corasick::{AhoCorasick, MatchKind};
use base64::Engine as _;
use regex::Regex;
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, LazyLock, OnceLock};

pub const REDACTED: &str = "***REDACTED***";

/// Upper bound on secret byte length for lightweight derived encodings (JSON, URL, HTML, shell).
const MAX_LIGHT_DERIVE_BYTES: usize = 2048;
/// Upper bound on secret byte length for heavy derived encodings (hex, 3-offset Base64, double-JSON).
const MAX_HEAVY_DERIVE_BYTES: usize = 512;
/// Upper bound on a single raw pattern length inserted into the dense DFA.
const MAX_RAW_PATTERN_BYTES: usize = 16 * 1024;
/// Upper bound on total expanded patterns compiled into one DFA to prevent DoS from huge cert bundles.
const MAX_EXPANDED_PATTERNS: usize = 4096;
/// Hard byte budget for the dense DFA transition table (`u32` entries * 4 bytes) when adding derived encodings.
const MAX_DFA_TRANSITION_BYTES: usize = 16 * 1024 * 1024;
/// Maximum line length eligible for fast-path structured JSON parsing.
const MAX_JSON_LINE_BYTES: usize = 64 * 1024;
/// Maximum nested JSON-string unwrap depth inside structured JSON logs.
const MAX_NESTED_JSON_DEPTH: u8 = 3;

/// Tracks secret taint through structured JSON and export trees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ExportTaint {
    #[default]
    Clean,
    Tainted,
    Array(Vec<ExportTaint>),
    Object {
        tainted_keys: BTreeSet<String>,
        values: BTreeMap<String, ExportTaint>,
    },
}

impl Drop for ExportTaint {
    fn drop(&mut self) {
        let mut stack = Vec::new();
        match self {
            Self::Array(items) => stack.append(items),
            Self::Object { values, .. } => {
                for (_, v) in std::mem::take(values) {
                    stack.push(v);
                }
            }
            Self::Clean | Self::Tainted => return,
        }
        while let Some(mut node) = stack.pop() {
            match &mut node {
                Self::Array(items) => stack.append(items),
                Self::Object { values, .. } => {
                    for (_, v) in std::mem::take(values) {
                        stack.push(v);
                    }
                }
                Self::Clean | Self::Tainted => {}
            }
        }
    }
}

impl ExportTaint {
    pub fn is_tainted(&self) -> bool {
        match self {
            Self::Clean => false,
            Self::Tainted => true,
            Self::Array(items) => items.iter().any(Self::is_tainted),
            Self::Object {
                tainted_keys,
                values,
            } => !tainted_keys.is_empty() || values.values().any(Self::is_tainted),
        }
    }

    pub fn lookup(&self, dotted_path: &str) -> bool {
        self.lookup_path(dotted_path).is_tainted()
    }

    pub fn lookup_path(&self, dotted_path: &str) -> Self {
        if dotted_path.is_empty() {
            return self.clone();
        }
        match self {
            Self::Clean => Self::Clean,
            Self::Tainted => Self::Tainted,
            Self::Array(items) => {
                if let Ok(idx) = dotted_path.parse::<usize>() {
                    return items.get(idx).cloned().unwrap_or(Self::Clean);
                }
                if let Some((head, rest)) = dotted_path.split_once('.')
                    && let Ok(idx) = head.parse::<usize>()
                {
                    return items
                        .get(idx)
                        .map_or(Self::Clean, |child| child.lookup_path(rest));
                }
                Self::Clean
            }
            Self::Object { values, .. } => {
                if let Some(exact) = values.get(dotted_path) {
                    return exact.clone();
                }
                let mut best: Option<(&str, &ExportTaint)> = None;
                for (k, child) in values {
                    if dotted_path.len() > k.len()
                        && dotted_path.starts_with(k.as_str())
                        && dotted_path.as_bytes()[k.len()] == b'.'
                        && best.is_none_or(|(bk, _)| k.len() > bk.len())
                    {
                        best = Some((k.as_str(), child));
                    }
                }
                if let Some((k, child)) = best {
                    return child.lookup_path(&dotted_path[k.len() + 1..]);
                }
                Self::Clean
            }
        }
    }

    pub fn child(&self, key: &str) -> Self {
        match self {
            Self::Clean => Self::Clean,
            Self::Tainted => Self::Tainted,
            Self::Array(items) => key
                .parse::<usize>()
                .ok()
                .and_then(|i| items.get(i))
                .cloned()
                .unwrap_or(Self::Clean),
            Self::Object { values, .. } => values.get(key).cloned().unwrap_or(Self::Clean),
        }
    }

    pub fn merge_patch(
        &mut self,
        base_val: &serde_json::Value,
        patch_val: &serde_json::Value,
        patch_taint: Self,
    ) {
        if let serde_json::Value::Object(patch_map) = patch_val {
            match self {
                Self::Clean | Self::Array(_) => {
                    *self = Self::Object {
                        tainted_keys: BTreeSet::new(),
                        values: BTreeMap::new(),
                    };
                }
                Self::Tainted => {
                    if let serde_json::Value::Object(base_map) = base_val {
                        let values = base_map
                            .keys()
                            .map(|k| (k.clone(), Self::Tainted))
                            .collect();
                        *self = Self::Object {
                            tainted_keys: BTreeSet::new(),
                            values,
                        };
                    } else {
                        *self = Self::Object {
                            tainted_keys: BTreeSet::new(),
                            values: BTreeMap::new(),
                        };
                    }
                }
                Self::Object { .. } => {}
            }
            if let Self::Object {
                tainted_keys,
                values,
            } = self
            {
                for (k, pv) in patch_map {
                    if pv.is_null() {
                        values.remove(k);
                        tainted_keys.remove(k);
                    } else {
                        let key_is_tainted = matches!(
                            &patch_taint,
                            Self::Object { tainted_keys: ptk, .. } if ptk.contains(k)
                        );
                        if key_is_tainted {
                            tainted_keys.insert(k.clone());
                        }
                        let pt = patch_taint.child(k);
                        let child_base = base_val
                            .as_object()
                            .and_then(|m| m.get(k))
                            .unwrap_or(&serde_json::Value::Null);
                        if let Some(existing) = values.get_mut(k) {
                            existing.merge_patch(child_base, pv, pt);
                            if !existing.is_tainted() {
                                values.remove(k);
                            }
                        } else if pt.is_tainted() {
                            let mut inserted = Self::Clean;
                            inserted.merge_patch(&serde_json::Value::Null, pv, pt);
                            if inserted.is_tainted() {
                                values.insert(k.clone(), inserted);
                            }
                        }
                    }
                }
                if tainted_keys.is_empty() && values.is_empty() {
                    *self = Self::Clean;
                }
            }
        } else {
            *self = patch_taint;
        }
    }

    pub fn record_tainted_values(&self, val: &serde_json::Value, sensitive: &mut SensitiveValues) {
        match self {
            Self::Clean => {}
            Self::Tainted => sensitive.record_secret_json(val),
            Self::Array(items) => {
                if let serde_json::Value::Array(vals) = val {
                    for (t, v) in items.iter().zip(vals.iter()) {
                        t.record_tainted_values(v, sensitive);
                    }
                }
            }
            Self::Object {
                tainted_keys,
                values,
            } => {
                for tk in tainted_keys {
                    sensitive.record_secret(tk);
                }
                if let serde_json::Value::Object(vmap) = val {
                    for (k, child_taint) in values {
                        if let Some(child_val) = vmap.get(k) {
                            child_taint.record_tainted_values(child_val, sensitive);
                        }
                    }
                }
            }
        }
    }

    /// Redacts a resolved JSON/export value using both provenance taint (redacting even short
    /// or low-entropy tainted leaves) and global known-secret scanning for untainted leaves.
    pub fn redact_value(&self, val: &mut serde_json::Value, sensitive: &SensitiveValues) {
        match self {
            Self::Clean => {
                sensitive.redact_json_value(val);
            }
            Self::Tainted => redact_tainted_json_leaves(val, sensitive),
            Self::Array(items) => {
                if let serde_json::Value::Array(vals) = val {
                    for (idx, v) in vals.iter_mut().enumerate() {
                        match items.get(idx) {
                            Some(t) => t.redact_value(v, sensitive),
                            None => {
                                sensitive.redact_json_value(v);
                            }
                        }
                    }
                } else {
                    sensitive.redact_json_value(val);
                }
            }
            Self::Object {
                tainted_keys,
                values,
            } => {
                if let serde_json::Value::Object(map) = val {
                    let any_key_change =
                        !tainted_keys.is_empty() || map.keys().any(|k| sensitive.redact(k) != *k);
                    if any_key_change {
                        for (k, mut v) in std::mem::take(map) {
                            match values.get(&k) {
                                Some(child_taint) => child_taint.redact_value(&mut v, sensitive),
                                None => {
                                    sensitive.redact_json_value(&mut v);
                                }
                            }
                            let out_key = if tainted_keys.contains(&k) {
                                REDACTED.to_string()
                            } else {
                                sensitive.redact(&k)
                            };
                            map.insert(out_key, v);
                        }
                    } else {
                        for (k, v) in map.iter_mut() {
                            match values.get(k) {
                                Some(child_taint) => child_taint.redact_value(v, sensitive),
                                None => {
                                    sensitive.redact_json_value(v);
                                }
                            }
                        }
                    }
                } else {
                    sensitive.redact_json_value(val);
                }
            }
        }
    }
}

fn redact_tainted_json_leaves(val: &mut serde_json::Value, sensitive: &SensitiveValues) {
    match val {
        serde_json::Value::String(s) => {
            if !s.trim().is_empty() {
                *s = REDACTED.to_string();
            }
        }
        serde_json::Value::Number(_) | serde_json::Value::Bool(_) => {
            *val = serde_json::Value::String(REDACTED.to_string());
        }
        serde_json::Value::Null => {}
        serde_json::Value::Array(items) => {
            for item in items {
                redact_tainted_json_leaves(item, sensitive);
            }
        }
        serde_json::Value::Object(map) => {
            let any_key_change = map.keys().any(|k| sensitive.redact(k) != *k);
            if any_key_change {
                for (k, mut v) in std::mem::take(map) {
                    redact_tainted_json_leaves(&mut v, sensitive);
                    map.insert(sensitive.redact(&k), v);
                }
            } else {
                for v in map.values_mut() {
                    redact_tainted_json_leaves(v, sensitive);
                }
            }
        }
    }
}

/// Per-resolution redaction material. Only sent over the private launch RPC,
/// never included in status, persisted selections or diagnostic Debug output.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SensitiveValues {
    raw: BTreeSet<String>,
    #[serde(skip)]
    compiled: Arc<OnceLock<Option<Arc<CompiledRedactor>>>>,
}

impl std::fmt::Debug for SensitiveValues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SensitiveValues(..)")
    }
}

/// Ephemeral per-invocation keyed HMAC-SHA256 hasher (RAM-only, never persisted)
/// used strictly in structured inspection views (`env --json`, `dry-run`, `inspect`)
/// so agents can compare whether two redacted values match without leaking plaintext.
pub struct EphemeralHasher {
    key: hmac::Key,
}

impl Default for EphemeralHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl EphemeralHasher {
    pub fn new() -> Self {
        let rng = SystemRandom::new();
        let mut bytes = [0u8; 32];
        rng.fill(&mut bytes)
            .expect("OS CSPRNG unavailable for ephemeral secret digest key");
        Self {
            key: hmac::Key::new(hmac::HMAC_SHA256, &bytes),
        }
    }

    /// Returns an 8-hex-character ephemeral keyed digest of `value`.
    pub fn digest_hex(&self, value: &str) -> String {
        let tag = hmac::sign(&self.key, value.as_bytes());
        let b = tag.as_ref();
        format!("{:02x}{:02x}{:02x}{:02x}", b[0], b[1], b[2], b[3])
    }
}

struct CompiledRedactor {
    /// SIMD-accelerated prefilter (`Teddy` / `AhoCorasick`) for fast one-shot `redact(&str)`.
    prefilter: AhoCorasick,
    /// Equivalence-class map compressing 256 byte values to `stride` classes (`0` = unseen bytes).
    byte_class: [u8; 256],
    stride: usize,
    /// Dense DFA transition table: `transitions[state * stride + class] -> next_state`.
    transitions: Vec<u32>,
    /// Exact trie prefix length (`depth[state]`) for every state (`depth[0] == 0`).
    depths: Vec<u32>,
    /// Longest matching pattern length ending at `state` (including failure-link suffix matches).
    max_match_len: Vec<u32>,
    max_pattern_len: usize,
}

impl CompiledRedactor {
    fn build(
        base_patterns: &[String],
        light_derived: &[String],
        heavy_derived: &[String],
    ) -> Option<Self> {
        if base_patterns.is_empty() && light_derived.is_empty() && heavy_derived.is_empty() {
            return None;
        }

        // Assign compact byte equivalence classes (`0` reserved for bytes absent from all patterns).
        let mut seen = [false; 256];
        for pat in base_patterns
            .iter()
            .chain(light_derived.iter())
            .chain(heavy_derived.iter())
        {
            for &b in pat.as_bytes() {
                seen[b as usize] = true;
            }
        }
        let mut byte_class = [0u8; 256];
        let mut next_class = 1usize;
        for (b, &present) in seen.iter().enumerate() {
            if present && next_class < 256 {
                byte_class[b] = next_class as u8;
                next_class += 1;
            }
        }
        // If all 256 byte values appeared in patterns, map identity directly.
        let stride = if seen.iter().all(|&p| p) {
            for (b, slot) in byte_class.iter_mut().enumerate() {
                *slot = b as u8;
            }
            256
        } else {
            next_class
        };

        // Build trie with exact per-state `depths` and `max_match_len`, prioritizing raw base
        // secrets first, then lightweight derived encodings, then heavy derived encodings, with a
        // dedicated derived-state reserve so one large PEM cannot starve other secrets' encodings.
        const MISSING: u32 = u32::MAX;
        let max_derived_growth = (MAX_DFA_TRANSITION_BYTES / (stride.max(1) * 4)).max(1024);
        let max_base_states = max_derived_growth.saturating_mul(2);
        let mut transitions = vec![MISSING; stride];
        let mut depths = vec![0u32];
        let mut max_match_len = vec![0u32];
        let mut max_pattern_len = 0usize;
        let mut accepted: Vec<&str> =
            Vec::with_capacity(base_patterns.len() + light_derived.len() + heavy_derived.len());

        let mut insert_pattern = |pat: &str, state_cap: usize| -> Option<usize> {
            let bytes = pat.as_bytes();
            if bytes.is_empty() {
                return None;
            }
            if depths.len().saturating_add(bytes.len()) > state_cap {
                return None;
            }
            max_pattern_len = max_pattern_len.max(bytes.len());
            let mut cur = 0usize;
            for &b in bytes {
                let c = byte_class[b as usize] as usize;
                let idx = cur * stride + c;
                let next = transitions[idx];
                if next == MISSING {
                    let new_id = depths.len() as u32;
                    transitions[idx] = new_id;
                    transitions.resize(transitions.len() + stride, MISSING);
                    depths.push(depths[cur].saturating_add(1));
                    max_match_len.push(0);
                    cur = new_id as usize;
                } else {
                    cur = next as usize;
                }
            }
            max_match_len[cur] = max_match_len[cur].max(bytes.len() as u32);
            Some(depths.len())
        };

        let mut base_states = 1usize;
        for pat in base_patterns {
            if let Some(n) = insert_pattern(pat, max_base_states) {
                base_states = n;
                accepted.push(pat.as_str());
            }
        }
        let derived_cap = base_states.saturating_add(max_derived_growth);
        for pat in light_derived {
            if insert_pattern(pat, derived_cap).is_some() {
                accepted.push(pat.as_str());
            }
        }
        for pat in heavy_derived {
            if insert_pattern(pat, derived_cap).is_some() {
                accepted.push(pat.as_str());
            }
        }
        if accepted.is_empty() {
            return None;
        }

        let prefilter = AhoCorasick::builder()
            .match_kind(MatchKind::Standard)
            .build(&accepted)
            .ok()?;

        // Standard Aho-Corasick BFS: expand failure links into a complete dense DFA.
        let mut fail = vec![0u32; depths.len()];
        let mut queue = VecDeque::new();
        for slot in transitions.iter_mut().take(stride) {
            let next = *slot;
            if next != MISSING {
                fail[next as usize] = 0;
                queue.push_back(next as usize);
            } else {
                *slot = 0;
            }
        }
        while let Some(u) = queue.pop_front() {
            let f = fail[u] as usize;
            max_match_len[u] = max_match_len[u].max(max_match_len[f]);
            let u_base = u * stride;
            let f_base = f * stride;
            for c in 0..stride {
                let child = transitions[u_base + c];
                if child != MISSING {
                    fail[child as usize] = transitions[f_base + c];
                    queue.push_back(child as usize);
                } else {
                    transitions[u_base + c] = transitions[f_base + c];
                }
            }
        }

        Some(Self {
            prefilter,
            byte_class,
            stride,
            transitions,
            depths,
            max_match_len,
            max_pattern_len,
        })
    }

    #[inline]
    fn next_state(&self, sid: u32, byte: u8) -> u32 {
        let c = self.byte_class[byte as usize] as usize;
        self.transitions[sid as usize * self.stride + c]
    }
}

/// Emitted segment from [`StreamingRedactor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedactSegment<'a> {
    Plain { start: u64, bytes: &'a [u8] },
    Redacted { start: u64, end: u64 },
}

/// Zero-stall, bounded-memory streaming Aho-Corasick DFA redactor.
///
/// Uses exact per-state active-prefix depth (`depths[state]`) and coalescing match spans
/// so overlapping/nested secrets (including JSON trailing-backslash escapes) collapse to one
/// `***REDACTED***`, cross-chunk partial matches never leak (GitLab #39933), and non-matching
/// bytes flush immediately with 0 ms stall.
pub struct StreamingRedactor {
    compiled: Option<Arc<CompiledRedactor>>,
    sid: u32,
    pending: Vec<u8>,
    pending_base: u64,
    stream_pos: u64,
    active_matches: VecDeque<(u64, u64)>,
    utf8_tail: [u8; 4],
    utf8_tail_len: usize,
}

impl StreamingRedactor {
    fn new(compiled: Option<Arc<CompiledRedactor>>) -> Self {
        Self {
            compiled,
            sid: 0,
            pending: Vec::new(),
            pending_base: 0,
            stream_pos: 0,
            active_matches: VecDeque::new(),
            utf8_tail: [0u8; 4],
            utf8_tail_len: 0,
        }
    }

    /// Returns `true` when the redactor is currently holding uncommitted prefix or match bytes.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty() || !self.active_matches.is_empty()
    }

    /// Feeds raw bytes into the streaming redactor, invoking `emit` for every verified
    /// plain byte slice or redacted span in strict stream order.
    pub fn push_segments(&mut self, bytes: &[u8], mut emit: impl FnMut(RedactSegment<'_>)) {
        let Some(compiled) = self.compiled.clone() else {
            if !bytes.is_empty() {
                let start = self.stream_pos;
                self.stream_pos += bytes.len() as u64;
                emit(RedactSegment::Plain { start, bytes });
            }
            return;
        };

        const PLAIN_FLUSH_THRESHOLD: usize = 4096;
        let max_pat = compiled.max_pattern_len as u64;
        let mut direct_start: Option<usize> = None;

        for (idx, &b) in bytes.iter().enumerate() {
            let next_sid = compiled.next_state(self.sid, b);
            let sid_idx = next_sid as usize;
            if self.pending.is_empty()
                && self.active_matches.is_empty()
                && compiled.max_match_len[sid_idx] == 0
                && compiled.depths[sid_idx] == 0
            {
                self.sid = next_sid;
                self.stream_pos += 1;
                self.pending_base += 1;
                direct_start.get_or_insert(idx);
                continue;
            }

            if let Some(start_idx) = direct_start.take() {
                let len = idx - start_idx;
                emit(RedactSegment::Plain {
                    start: self.pending_base - len as u64,
                    bytes: &bytes[start_idx..idx],
                });
            }

            self.sid = next_sid;
            self.pending.push(b);
            self.stream_pos += 1;

            let match_len = compiled.max_match_len[sid_idx];
            if match_len > 0 {
                let mut s = self.stream_pos - match_len as u64;
                let mut e = self.stream_pos;
                while let Some(&(ms, me)) = self.active_matches.back() {
                    if s <= me {
                        self.active_matches.pop_back();
                        s = s.min(ms);
                        e = e.max(me);
                    } else {
                        break;
                    }
                }
                self.active_matches.push_back((s, e));
            }

            let depth = compiled.depths[sid_idx];
            let safe_frontier = self.stream_pos.saturating_sub(depth as u64);

            while let Some(&(ms, me)) = self.active_matches.front() {
                if safe_frontier >= me {
                    self.active_matches.pop_front();
                    self.commit_active_match(ms, me, &mut emit);
                } else {
                    break;
                }
            }

            if let Some(&(ms, me)) = self.active_matches.front() {
                if safe_frontier >= ms
                    && ms > self.pending_base
                    && self.pending.len() >= PLAIN_FLUSH_THRESHOLD
                {
                    self.flush_plain_up_to(ms, &mut emit);
                }
                // Keep `pending` strictly bounded even under adversarial continuous overlaps.
                if ms <= self.pending_base && me > self.pending_base.saturating_add(max_pat) {
                    let drop_n = ((me - self.pending_base) as usize).min(self.pending.len());
                    self.pending.drain(..drop_n);
                    self.pending_base += drop_n as u64;
                }
            } else if safe_frontier > self.pending_base
                && self.pending.len() >= PLAIN_FLUSH_THRESHOLD
            {
                self.flush_plain_up_to(safe_frontier, &mut emit);
            }
        }

        if let Some(start_idx) = direct_start.take() {
            let len = bytes.len() - start_idx;
            emit(RedactSegment::Plain {
                start: self.pending_base - len as u64,
                bytes: &bytes[start_idx..],
            });
        } else {
            let safe_frontier = self
                .stream_pos
                .saturating_sub(compiled.depths[self.sid as usize] as u64);
            if let Some(&(ms, _)) = self.active_matches.front() {
                if safe_frontier >= ms && ms > self.pending_base {
                    self.flush_plain_up_to(ms, &mut emit);
                }
            } else if safe_frontier > self.pending_base {
                self.flush_plain_up_to(safe_frontier, &mut emit);
            }
        }
    }

    /// Commits any pending active matches and flushes all remaining buffered bytes at EOF.
    pub fn finish_segments(&mut self, mut emit: impl FnMut(RedactSegment<'_>)) {
        while let Some((ms, me)) = self.active_matches.pop_front() {
            self.commit_active_match(ms, me, &mut emit);
        }
        if !self.pending.is_empty() {
            let start = self.pending_base;
            emit(RedactSegment::Plain {
                start,
                bytes: &self.pending,
            });
            self.pending_base += self.pending.len() as u64;
            self.pending.clear();
        }
        self.sid = 0;
    }

    fn commit_active_match(&mut self, ms: u64, me: u64, emit: &mut impl FnMut(RedactSegment<'_>)) {
        if ms > self.pending_base {
            self.flush_plain_up_to(ms, emit);
        }
        emit(RedactSegment::Redacted { start: ms, end: me });
        if me > self.pending_base {
            let drop_n = ((me - self.pending_base) as usize).min(self.pending.len());
            self.pending.drain(..drop_n);
            self.pending_base += drop_n as u64;
        }
    }

    fn flush_plain_up_to(&mut self, target: u64, emit: &mut impl FnMut(RedactSegment<'_>)) {
        if target <= self.pending_base {
            return;
        }
        let n = ((target - self.pending_base) as usize).min(self.pending.len());
        if n == 0 {
            return;
        }
        let start = self.pending_base;
        emit(RedactSegment::Plain {
            start,
            bytes: &self.pending[..n],
        });
        self.pending.drain(..n);
        self.pending_base += n as u64;
    }

    /// Pushes bytes and appends valid UTF-8 redacted text to `out`, preserving incomplete
    /// trailing multi-byte UTF-8 sequences across chunks instead of emitting `U+FFFD`.
    pub fn push_utf8(&mut self, bytes: &[u8], out: &mut String) {
        let mut raw_out = Vec::new();
        self.push_segments(bytes, |seg| match seg {
            RedactSegment::Plain { bytes, .. } => raw_out.extend_from_slice(bytes),
            RedactSegment::Redacted { .. } => raw_out.extend_from_slice(REDACTED.as_bytes()),
        });
        push_utf8_bytes(
            &raw_out,
            out,
            &mut self.utf8_tail,
            &mut self.utf8_tail_len,
            false,
        );
    }

    /// Finishes the stream and flushes any remaining text (and any genuinely truncated UTF-8 tail).
    pub fn finish_utf8(&mut self, out: &mut String) {
        let mut raw_out = Vec::new();
        self.finish_segments(|seg| match seg {
            RedactSegment::Plain { bytes, .. } => raw_out.extend_from_slice(bytes),
            RedactSegment::Redacted { .. } => raw_out.extend_from_slice(REDACTED.as_bytes()),
        });
        push_utf8_bytes(
            &raw_out,
            out,
            &mut self.utf8_tail,
            &mut self.utf8_tail_len,
            true,
        );
    }
}

#[derive(Debug, Clone)]
struct AnsiTag {
    clean_pos: u64,
    is_sgr: bool,
    is_osc8_close: bool,
    seq: String,
}

/// Stateful `vte 0.15` dual-track ANSI/OSC redactor.
///
/// Survives arbitrary chunk splits inside CSI/SGR/OSC sequences, redacts secrets split across
/// SGR color codes, scrubs OSC 8 clickable hyperlink URLs & OSC 0/2 titles, and replays excised
/// SGR codes right after `***REDACTED***` so terminal colors remain in sync.
pub struct AnsiStreamRedactor {
    parser: vte::Parser,
    inner: AnsiPerformer,
}

struct AnsiPerformer {
    sensitive: SensitiveValues,
    redactor: StreamingRedactor,
    clean_pos: u64,
    tags: VecDeque<AnsiTag>,
    out: String,
    utf8_buf: [u8; 4],
    utf8_len: usize,
}

impl AnsiPerformer {
    fn push_tag(&mut self, tag: AnsiTag) {
        const MAX_PENDING_ANSI_TAGS: usize = 256;
        if !self.redactor.has_pending() && self.tags.is_empty() && self.utf8_len == 0 {
            self.out.push_str(&tag.seq);
        } else {
            if self.tags.back().is_some_and(|prev| {
                prev.is_sgr && tag.is_sgr && prev.clean_pos == tag.clean_pos && prev.seq == tag.seq
            }) {
                return;
            }
            if self.tags.len() >= MAX_PENDING_ANSI_TAGS {
                if let Some(idx) = self.tags.iter().position(|t| !t.is_osc8_close) {
                    self.tags.remove(idx);
                } else {
                    self.tags.pop_front();
                }
            }
            self.tags.push_back(tag);
        }
    }

    fn flush_segments_into_out(&mut self, bytes: &[u8]) {
        let tags = &mut self.tags;
        let out = &mut self.out;
        let utf8_buf = &mut self.utf8_buf;
        let utf8_len = &mut self.utf8_len;

        self.redactor.push_segments(bytes, |seg| {
            emit_ansi_segment(seg, tags, out, utf8_buf, utf8_len);
        });
    }

    fn finish_into_out(&mut self) {
        let tags = &mut self.tags;
        let out = &mut self.out;
        let utf8_buf = &mut self.utf8_buf;
        let utf8_len = &mut self.utf8_len;

        self.redactor.finish_segments(|seg| {
            emit_ansi_segment(seg, tags, out, utf8_buf, utf8_len);
        });
        // Flush any remaining trailing ANSI tags (e.g. final reset `\x1b[0m` or OSC 8 close)
        while let Some(tag) = tags.pop_front() {
            out.push_str(&tag.seq);
        }
        if *utf8_len > 0 {
            out.push('\u{FFFD}');
            *utf8_len = 0;
        }
    }
}

fn push_utf8_bytes(
    bytes: &[u8],
    out: &mut String,
    tail: &mut [u8; 4],
    tail_len: &mut usize,
    eof: bool,
) {
    let mut owned;
    let slice: &[u8] = if *tail_len > 0 {
        owned = Vec::with_capacity(*tail_len + bytes.len());
        owned.extend_from_slice(&tail[..*tail_len]);
        owned.extend_from_slice(bytes);
        *tail_len = 0;
        &owned
    } else {
        bytes
    };
    let mut rest = slice;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                out.push_str(s);
                break;
            }
            Err(e) => {
                let n = e.valid_up_to();
                if n > 0 {
                    // SAFETY: valid_up_to guarantees UTF-8 validity.
                    out.push_str(unsafe { std::str::from_utf8_unchecked(&rest[..n]) });
                }
                rest = &rest[n..];
                if let Some(bad) = e.error_len() {
                    out.push('\u{FFFD}');
                    rest = &rest[bad..];
                } else if eof {
                    out.push('\u{FFFD}');
                    break;
                } else {
                    let len = rest.len().min(4);
                    tail[..len].copy_from_slice(&rest[..len]);
                    *tail_len = len;
                    break;
                }
            }
        }
    }
}

fn emit_ansi_segment(
    seg: RedactSegment<'_>,
    tags: &mut VecDeque<AnsiTag>,
    out: &mut String,
    utf8_buf: &mut [u8; 4],
    utf8_len: &mut usize,
) {
    match seg {
        RedactSegment::Plain { start, bytes } => {
            let mut cursor = 0usize;
            let end = start + bytes.len() as u64;
            while let Some(front) = tags.front() {
                if front.clean_pos > end {
                    break;
                }
                let tag = tags.pop_front().expect("checked front");
                let rel = tag.clean_pos.saturating_sub(start) as usize;
                let rel = rel.min(bytes.len());
                if rel > cursor {
                    push_utf8_bytes(&bytes[cursor..rel], out, utf8_buf, utf8_len, false);
                    cursor = rel;
                }
                out.push_str(&tag.seq);
            }
            if cursor < bytes.len() {
                push_utf8_bytes(&bytes[cursor..], out, utf8_buf, utf8_len, false);
            }
        }
        RedactSegment::Redacted { start, end } => {
            // Emit any tags at or before the start of the redacted span.
            while let Some(front) = tags.front() {
                if front.clean_pos > start {
                    break;
                }
                let tag = tags.pop_front().expect("checked front");
                out.push_str(&tag.seq);
            }
            out.push_str(REDACTED);
            // Replay excised SGR and OSC 8 closing sequences strictly inside `(start, end)`
            // right after `***REDACTED***`; preserve tags at `clean_pos == end` for what follows.
            let mut replay = Vec::new();
            while let Some(front) = tags.front() {
                if front.clean_pos >= end {
                    break;
                }
                let tag = tags.pop_front().expect("checked front");
                if tag.is_sgr || tag.is_osc8_close {
                    replay.push(tag.seq);
                }
            }
            for seq in replay {
                out.push_str(&seq);
            }
        }
    }
}

impl vte::Perform for AnsiPerformer {
    fn print(&mut self, c: char) {
        let mut buf = [0u8; 4];
        let encoded = c.encode_utf8(&mut buf).as_bytes();
        self.clean_pos += encoded.len() as u64;
        self.flush_segments_into_out(encoded);
    }

    fn execute(&mut self, byte: u8) {
        if matches!(byte, b'\n' | b'\r' | b'\t') {
            self.clean_pos += 1;
            self.flush_segments_into_out(&[byte]);
        }
    }

    fn csi_dispatch(
        &mut self,
        params: &vte::Params,
        intermediates: &[u8],
        ignore: bool,
        action: char,
    ) {
        if ignore || action != 'm' || !intermediates.is_empty() {
            return;
        }
        let mut seq = String::from("\x1b[");
        let mut first_param = true;
        for subparams in params.iter() {
            if !first_param {
                seq.push(';');
            }
            first_param = false;
            for (j, p) in subparams.iter().enumerate() {
                if j > 0 {
                    seq.push(':');
                }
                let _ = std::fmt::Write::write_fmt(&mut seq, format_args!("{p}"));
            }
        }
        seq.push(action);
        self.push_tag(AnsiTag {
            clean_pos: self.clean_pos,
            is_sgr: true,
            is_osc8_close: false,
            seq,
        });
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
        let Some(first) = params.first().copied() else {
            return;
        };
        let terminator = if bell_terminated { "\x07" } else { "\x1b\\" };
        match first {
            // OSC 8 clickable hyperlink: `\x1b]8;<params>;<uri><term>`
            b"8" => {
                let meta = params
                    .get(1)
                    .map(|p| String::from_utf8_lossy(p).into_owned())
                    .unwrap_or_default();
                let uri = if params.len() > 2 {
                    params[2..]
                        .iter()
                        .map(|p| String::from_utf8_lossy(p))
                        .collect::<Vec<_>>()
                        .join(";")
                } else {
                    String::new()
                };
                let is_osc8_close = uri.is_empty();
                let scrubbed_meta = self.sensitive.redact(&meta);
                let scrubbed_uri = if uri.is_empty() {
                    uri
                } else {
                    self.sensitive.redact_http_target(&uri)
                };
                self.push_tag(AnsiTag {
                    clean_pos: self.clean_pos,
                    is_sgr: false,
                    is_osc8_close,
                    seq: format!("\x1b]8;{scrubbed_meta};{scrubbed_uri}{terminator}"),
                });
            }
            // OSC 0 / 2 window title
            b"0" | b"2" => {
                let code = if first == b"0" { "0" } else { "2" };
                let title = if params.len() > 1 {
                    params[1..]
                        .iter()
                        .map(|p| String::from_utf8_lossy(p))
                        .collect::<Vec<_>>()
                        .join(";")
                } else {
                    String::new()
                };
                let scrubbed_title = self.sensitive.redact(&title);
                self.push_tag(AnsiTag {
                    clean_pos: self.clean_pos,
                    is_sgr: false,
                    is_osc8_close: false,
                    seq: format!("\x1b]{code};{scrubbed_title}{terminator}"),
                });
            }
            _ => {}
        }
    }
}

impl AnsiStreamRedactor {
    fn new(sensitive: SensitiveValues) -> Self {
        let redactor = sensitive.streaming_redactor();
        Self {
            parser: vte::Parser::new(),
            inner: AnsiPerformer {
                sensitive,
                redactor,
                clean_pos: 0,
                tags: VecDeque::new(),
                out: String::new(),
                utf8_buf: [0u8; 4],
                utf8_len: 0,
            },
        }
    }

    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.parser.advance(&mut self.inner, bytes);
        std::mem::take(&mut self.inner.out)
    }

    pub fn finish(&mut self) -> String {
        self.inner.finish_into_out();
        std::mem::take(&mut self.inner.out)
    }
}

impl SensitiveValues {
    fn reset_compiled(&mut self) {
        self.compiled = Arc::new(OnceLock::new());
    }

    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    pub fn merge(&self, other: &Self) -> Self {
        let mut raw = self.raw.clone();
        raw.extend(other.raw.iter().cloned());
        Self {
            raw,
            compiled: Arc::new(OnceLock::new()),
        }
    }

    /// Records a raw provenance secret value (and any safe unwrapped inner secrets such as
    /// JSON leaf values, PEM body lines, URL-decoded or printable-Base64-decoded forms, or
    /// the password component of a provenance-secret DSN).
    pub fn record_secret(&mut self, value: &str) {
        if value.trim().is_empty() {
            return;
        }
        let mut changed = false;
        self.record_secret_leaf(value, 0, &mut changed);
        if changed {
            self.reset_compiled();
        }
    }

    fn record_secret_leaf(&mut self, value: &str, depth: u8, changed: &mut bool) {
        if is_globally_redactable(value) && self.raw.insert(value.to_owned()) {
            *changed = true;
        }
        let trimmed = value.trim();
        if trimmed != value && is_globally_redactable(trimmed) && self.raw.insert(trimmed.into()) {
            *changed = true;
        }

        // Multiline handling: structured JSON leaves vs PEM body lines vs generic multiline.
        if depth < MAX_NESTED_JSON_DEPTH
            && trimmed.starts_with(['{', '['])
            && trimmed.len() <= MAX_JSON_LINE_BYTES
            && let Ok(json) = serde_json::from_str::<serde_json::Value>(trimmed)
        {
            self.collect_secret_json_leaves(&json, depth + 1, changed);
        } else if value.contains('\n') || value.contains('\r') {
            self.collect_multiline_secret_parts(value, changed);
        } else if value.contains("-----BEGIN ") && value.contains("\\n") {
            let unescaped = value.replace("\\r\\n", "\n").replace("\\n", "\n");
            if is_globally_redactable(&unescaped) && self.raw.insert(unescaped.clone()) {
                *changed = true;
            }
            self.collect_multiline_secret_parts(&unescaped, changed);
        }

        // Reverse / unwrapped provenance: DSN password when the DSN itself is a secret.
        if trimmed.contains("://")
            && let Ok(url) = url::Url::parse(trimmed)
            && let Some(pw) = url.password()
        {
            if is_globally_redactable(pw) && self.raw.insert(pw.to_owned()) {
                *changed = true;
            }
            if let Some(decoded) = percent_decode_utf8(pw, false)
                && decoded != pw
                && is_globally_redactable(&decoded)
                && self.raw.insert(decoded)
            {
                *changed = true;
            }
        }

        // Reverse / unwrapped provenance: URL-decoded value.
        if trimmed.contains('%')
            && let Some(decoded) = percent_decode_utf8(trimmed, false)
            && decoded != trimmed
            && is_globally_redactable(&decoded)
            && self.raw.insert(decoded)
        {
            *changed = true;
        }

        // Reverse / unwrapped provenance: printable-UTF-8 Base64/Base64URL-decoded value.
        if trimmed.len() >= 12 && trimmed.len() <= MAX_HEAVY_DERIVE_BYTES {
            for decoded in decode_printable_base64(trimmed) {
                if decoded != trimmed
                    && is_globally_redactable(&decoded)
                    && self.raw.insert(decoded)
                {
                    *changed = true;
                }
            }
        }
    }

    /// Recursively records all string leaves of a provenance-secret JSON value.
    pub fn record_secret_json(&mut self, value: &serde_json::Value) {
        let mut changed = false;
        self.collect_secret_json_leaves(value, 0, &mut changed);
        if changed {
            self.reset_compiled();
        }
    }

    fn collect_secret_json_leaves(
        &mut self,
        value: &serde_json::Value,
        depth: u8,
        changed: &mut bool,
    ) {
        match value {
            serde_json::Value::String(s) => {
                self.record_secret_leaf(s, depth, changed);
            }
            serde_json::Value::Array(items) => {
                for v in items {
                    self.collect_secret_json_leaves(v, depth, changed);
                }
            }
            serde_json::Value::Object(map) => {
                for v in map.values() {
                    self.collect_secret_json_leaves(v, depth, changed);
                }
            }
            _ => {}
        }
    }

    fn collect_multiline_secret_parts(&mut self, value: &str, changed: &mut bool) {
        let is_pem = value.contains("-----BEGIN ");
        let mut pem_body = String::new();
        for raw_line in value.split(['\n', '\r']) {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if is_pem_boilerplate(line) {
                continue;
            }
            if is_pem {
                pem_body.push_str(line);
            }
            if line.len() >= 16 && is_globally_redactable(line) && self.raw.insert(line.to_owned())
            {
                *changed = true;
            }
        }
        if is_pem && is_globally_redactable(&pem_body) && self.raw.insert(pem_body) {
            *changed = true;
        }
    }

    fn compiled(&self) -> Option<Arc<CompiledRedactor>> {
        self.compiled
            .get_or_init(|| {
                let (base, light, heavy) = expand_all_patterns(&self.raw);
                CompiledRedactor::build(&base, &light, &heavy).map(Arc::new)
            })
            .clone()
    }

    pub fn streaming_redactor(&self) -> StreamingRedactor {
        StreamingRedactor::new(self.compiled())
    }

    pub fn ansi_stream_redactor(&self) -> AnsiStreamRedactor {
        AnsiStreamRedactor::new(self.clone())
    }

    /// Single-pass provenance redaction using the SIMD prefilter + compiled streaming DFA.
    pub fn redact(&self, text: &str) -> String {
        if self.raw.is_empty() || text.is_empty() {
            return text.to_owned();
        }
        let Some(compiled) = self.compiled() else {
            return text.to_owned();
        };
        if !compiled.prefilter.is_match(text) {
            return text.to_owned();
        }
        let mut redactor = StreamingRedactor::new(Some(compiled));
        let mut out = String::with_capacity(text.len());
        redactor.push_utf8(text.as_bytes(), &mut out);
        redactor.finish_utf8(&mut out);
        out
    }

    /// Redacts secrets split across ANSI SGR codes and inside OSC 8 hyperlinks while
    /// preserving terminal colors (replaying excised SGR codes after `***REDACTED***`).
    pub fn redact_preserving_ansi(&self, raw: &str) -> String {
        if self.raw.is_empty() || raw.is_empty() {
            return raw.to_owned();
        }
        let mut redactor = self.ansi_stream_redactor();
        let mut out = redactor.push(raw.as_bytes());
        out.push_str(&redactor.finish());
        out
    }

    pub fn redact_argv(&self, args: &[String]) -> Vec<String> {
        args.iter().map(|s| self.redact(s)).collect()
    }

    pub fn redact_links(&self, links: &[crate::ResolvedLink]) -> Vec<crate::ResolvedLink> {
        links
            .iter()
            .cloned()
            .map(|mut link| {
                link.url = self.redact_http_target(&link.url);
                link.label = self.redact(&link.label);
                link
            })
            .collect()
    }

    /// Provenance-based environment map redaction:
    /// - Any non-empty variable whose key is in `tainted_keys` becomes `***REDACTED***`
    ///   (even if its value is shorter than 8 chars).
    /// - All other variables are scanned with [`Self::redact`] to scrub any known secret
    ///   embedded inside them.
    pub fn redact_env(
        &self,
        map: &BTreeMap<String, String>,
        tainted_keys: &BTreeSet<String>,
        reveal: bool,
    ) -> BTreeMap<String, String> {
        if reveal {
            return map.clone();
        }
        map.iter()
            .map(|(k, v)| {
                if v.trim().is_empty() {
                    (k.clone(), v.clone())
                } else if tainted_keys.contains(k) {
                    (k.clone(), REDACTED.to_string())
                } else {
                    (k.clone(), self.redact(v))
                }
            })
            .collect()
    }

    /// Fast-path structured JSON scrubber (zero key-name heuristics).
    /// Walks values and object keys recursively, unwraps nested JSON strings up to depth 3,
    /// and returns `true` only if at least one string mutated.
    pub fn redact_json_value(&self, value: &mut serde_json::Value) -> bool {
        if self.raw.is_empty() {
            return false;
        }
        self.redact_json_value_depth(value, 0)
    }

    fn redact_json_value_depth(&self, value: &mut serde_json::Value, depth: u8) -> bool {
        match value {
            serde_json::Value::String(s) => {
                // First check if this string is itself a nested JSON object/array (up to depth 3).
                let trimmed = s.trim();
                if depth < MAX_NESTED_JSON_DEPTH
                    && trimmed.len() <= MAX_JSON_LINE_BYTES
                    && ((trimmed.starts_with('{') && trimmed.ends_with('}'))
                        || (trimmed.starts_with('[') && trimmed.ends_with(']')))
                    && let Ok(mut nested) = serde_json::from_str::<serde_json::Value>(trimmed)
                    && self.redact_json_value_depth(&mut nested, depth + 1)
                    && let Ok(reserialized) = serde_json::to_string(&nested)
                {
                    *s = self.redact(&reserialized);
                    return true;
                }
                let redacted = self.redact(s);
                if redacted != *s {
                    *s = redacted;
                    true
                } else {
                    false
                }
            }
            serde_json::Value::Array(items) => {
                let mut mutated = false;
                for item in items {
                    if self.redact_json_value_depth(item, depth) {
                        mutated = true;
                    }
                }
                mutated
            }
            serde_json::Value::Object(obj) => {
                let mut mutated = false;
                let mut any_key_changed = false;
                for key in obj.keys() {
                    if self.redact(key) != *key {
                        any_key_changed = true;
                        break;
                    }
                }
                if any_key_changed {
                    mutated = true;
                    for (key, mut v) in std::mem::take(obj) {
                        self.redact_json_value_depth(&mut v, depth);
                        obj.insert(self.redact(&key), v);
                    }
                } else {
                    for v in obj.values_mut() {
                        if self.redact_json_value_depth(v, depth) {
                            mutated = true;
                        }
                    }
                }
                mutated
            }
            _ => false,
        }
    }

    /// Parses a complete single-line JSON object (`{...}`, `<= 64 KiB`), recursively redacts
    /// all provenance secrets without normalizing keys, and returns `(map, mutated)`.
    pub fn redact_json_line(
        &self,
        line: &str,
    ) -> Option<(serde_json::Map<String, serde_json::Value>, bool)> {
        let trimmed = line.trim();
        if trimmed.len() > MAX_JSON_LINE_BYTES
            || !trimmed.starts_with('{')
            || !trimmed.ends_with('}')
        {
            return None;
        }
        let mut val = serde_json::from_str::<serde_json::Value>(trimmed).ok()?;
        if !val.is_object() {
            return None;
        }
        let mutated = self.redact_json_value(&mut val);
        match val {
            serde_json::Value::Object(map) => Some((map, mutated)),
            _ => None,
        }
    }

    /// Zero-heuristic structured HTTP URI / path+query provenance scrubber.
    ///
    /// Tests raw, RFC 3986 percent-decoded, `form_urlencoded`-decoded, and double-decoded forms
    /// of path segments, query parameters, and URL userinfo against known provenance secrets
    /// while preserving valid URI delimiter structure (`?k1=v1&k2=***REDACTED***`).
    pub fn redact_http_target(&self, target: &str) -> String {
        if self.raw.is_empty() || target.is_empty() {
            return target.to_owned();
        }
        // Split fragment first (`#...`)
        let (before_frag, frag) = match target.split_once('#') {
            Some((a, b)) => (a, Some(b)),
            None => (target, None),
        };
        // Split query (`?...`)
        let (before_query, query) = match before_frag.split_once('?') {
            Some((a, b)) => (a, Some(b)),
            None => (before_frag, None),
        };

        // Handle full URLs (`scheme://authority/path`) vs origin-form (`/path`)
        let scrubbed_base = if let Some(scheme_idx) = before_query.find("://")
            && is_valid_uri_scheme(&before_query[..scheme_idx])
        {
            let after_scheme = &before_query[scheme_idx + 3..];
            let (authority, path) = match after_scheme.find('/') {
                Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
                None => (after_scheme, ""),
            };
            let scrubbed_auth = self.scrub_uri_authority(authority);
            let scrubbed_path = self.scrub_uri_path(path);
            format!(
                "{}://{}{}",
                &before_query[..scheme_idx],
                scrubbed_auth,
                scrubbed_path
            )
        } else {
            self.scrub_uri_path(before_query)
        };

        let mut out = scrubbed_base;
        if let Some(q) = query {
            out.push('?');
            for (i, pair) in q.split('&').enumerate() {
                if i > 0 {
                    out.push('&');
                }
                if let Some((k, v)) = pair.split_once('=') {
                    let clean_k = self.scrub_uri_component(k, true);
                    let clean_v = self.scrub_uri_component(v, true);
                    out.push_str(&clean_k);
                    out.push('=');
                    out.push_str(&clean_v);
                } else {
                    out.push_str(&self.scrub_uri_component(pair, true));
                }
            }
        }
        if let Some(f) = frag {
            out.push('#');
            out.push_str(&self.scrub_uri_component(f, false));
        }
        // Final whole-string pass catches secrets spanning delimiters (e.g. a full secret URL).
        self.redact(&out)
    }

    fn scrub_uri_authority(&self, authority: &str) -> String {
        let Some((userinfo, hostport)) = authority.rsplit_once('@') else {
            return self.redact(authority);
        };
        let scrubbed_userinfo = if let Some((user, pass)) = userinfo.split_once(':') {
            format!(
                "{}:{}",
                self.scrub_uri_component(user, false),
                self.scrub_uri_component(pass, false)
            )
        } else {
            self.scrub_uri_component(userinfo, false)
        };
        format!("{scrubbed_userinfo}@{}", self.redact(hostport))
    }

    fn scrub_uri_path(&self, path: &str) -> String {
        if path.is_empty() {
            return String::new();
        }
        path.split('/')
            .map(|seg| self.scrub_uri_component(seg, false))
            .collect::<Vec<_>>()
            .join("/")
    }

    fn scrub_uri_component(&self, comp: &str, form_plus: bool) -> String {
        if comp.is_empty() {
            return String::new();
        }
        let raw_redacted = self.redact(comp);
        // Check 1st and 2nd percent-decoded passes (preserving `+` in paths, decoding `+` in queries),
        // running against `raw_redacted` so mixed raw + encoded secrets in one component are both caught.
        if let Some(d1) = percent_decode_lossy(&raw_redacted, form_plus) {
            if self.redact(&d1) != d1 {
                return REDACTED.to_string();
            }
            if d1.contains('%')
                && let Some(d2) = percent_decode_lossy(&d1, form_plus)
                && self.redact(&d2) != d2
            {
                return REDACTED.to_string();
            }
        }
        raw_redacted
    }

    pub fn redact_error(&self, mut err: crate::RuntreeError) -> crate::RuntreeError {
        err.message = self.redact(&err.message);
        err.hint = err.hint.map(|s| self.redact(&s));
        if let Some(details) = &mut err.details {
            for v in details.values_mut() {
                self.redact_json_value(v);
            }
        }
        err
    }

    /// Retains only secrets whose raw or derived encodings appear in `text`,
    /// preserving reverse-provenance children (such as decoded DSN passwords) of kept secrets.
    pub fn relevant_to(&self, text: &str) -> Self {
        if self.raw.is_empty() || text.is_empty() {
            return Self::default();
        }
        let mut out = Self::default();
        for secret in &self.raw {
            if !is_globally_redactable(secret) {
                continue;
            }
            let mut single = BTreeSet::new();
            single.insert(secret.clone());
            let (base, light, heavy) = expand_all_patterns(&single);
            if base
                .iter()
                .chain(light.iter())
                .chain(heavy.iter())
                .any(|p| text.contains(p.as_str()))
            {
                out.record_secret(secret);
            }
        }
        out
    }
}

fn is_valid_uri_scheme(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

/// Returns whether a secret value is specific enough for unanchored global
/// substring replacement across free text (logs, paths, service names, errors,
/// previews, and non-secret env values).
pub fn is_globally_redactable(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.len() < 8 {
        return false;
    }
    if !trimmed.chars().any(char::is_alphanumeric) {
        return false;
    }
    let first = trimmed.as_bytes()[0];
    if trimmed.bytes().all(|b| b == first) {
        return false;
    }
    if trimmed.len() < 16
        && (trimmed.bytes().all(|b| b.is_ascii_lowercase())
            || trimmed.bytes().all(|b| b.is_ascii_uppercase())
            || trimmed.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    true
}

fn is_pem_boilerplate(line: &str) -> bool {
    line.starts_with("-----BEGIN ")
        || line.starts_with("-----END ")
        || line.starts_with("Proc-Type:")
        || line.starts_with("DEK-Info:")
}

/// Multi-pass expansion:
/// 1. Base variants (raw, trimmed, LF/CRLF) for every secret so raw plaintext is never starved.
/// 2. Lightweight derived variants (JSON, single URL, HTML, shell/debug) up to `MAX_EXPANDED_PATTERNS`.
/// 3. Heavy derived variants (double-JSON, double-URL, ADR 0297 Base64/Base64URL, hex) up to remaining cap.
fn expand_all_patterns(raw: &BTreeSet<String>) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut base_set = BTreeSet::new();
    for secret in raw {
        expand_base_variants(secret, &mut base_set);
    }

    let total_derived_cap = MAX_EXPANDED_PATTERNS.saturating_sub(base_set.len());
    let mut light_set = BTreeSet::new();
    for secret in raw {
        if light_set.len() >= total_derived_cap {
            break;
        }
        expand_light_derived(secret, &base_set, &mut light_set, total_derived_cap);
    }

    let heavy_cap = total_derived_cap.saturating_sub(light_set.len());
    let mut heavy_set = BTreeSet::new();
    for secret in raw {
        if heavy_set.len() >= heavy_cap {
            break;
        }
        expand_heavy_derived(secret, &base_set, &light_set, &mut heavy_set, heavy_cap);
    }

    (
        base_set.into_iter().collect(),
        light_set.into_iter().collect(),
        heavy_set.into_iter().collect(),
    )
}

fn push_derived(base: &BTreeSet<String>, out: &mut BTreeSet<String>, cap: usize, p: String) {
    if out.len() < cap && !p.is_empty() && !base.contains(&p) {
        out.insert(p);
    }
}

fn push_heavy_derived(
    base: &BTreeSet<String>,
    light: &BTreeSet<String>,
    out: &mut BTreeSet<String>,
    cap: usize,
    p: String,
) {
    if out.len() < cap && !p.is_empty() && !base.contains(&p) && !light.contains(&p) {
        out.insert(p);
    }
}

fn expand_base_variants(secret: &str, out: &mut BTreeSet<String>) {
    if !is_globally_redactable(secret) || secret.len() > MAX_RAW_PATTERN_BYTES {
        return;
    }
    out.insert(secret.to_owned());
    let trimmed = secret.trim();
    if trimmed != secret && is_globally_redactable(trimmed) {
        out.insert(trimmed.to_owned());
    }
    if secret.contains('\n') {
        let lf = secret.replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        if lf != secret && is_globally_redactable(&lf) && lf.len() <= MAX_RAW_PATTERN_BYTES {
            out.insert(lf);
        }
        if crlf != secret && is_globally_redactable(&crlf) && crlf.len() <= MAX_RAW_PATTERN_BYTES {
            out.insert(crlf);
        }
    }
}

fn expand_light_derived(
    secret: &str,
    base: &BTreeSet<String>,
    out: &mut BTreeSet<String>,
    cap: usize,
) {
    if !is_globally_redactable(secret) || secret.len() > MAX_LIGHT_DERIVE_BYTES {
        return;
    }
    let v = secret;

    // JSON escaping dialects (standard, Go HTML-safe, PHP/Ruby slash).
    if let Ok(json_quoted) = serde_json::to_string(v) {
        let json_inner = &json_quoted[1..json_quoted.len() - 1];
        if json_inner != v {
            push_derived(base, out, cap, json_inner.to_owned());
        }
        if json_inner.contains(['<', '>', '&']) {
            let go_json = json_inner
                .replace('<', r"\u003c")
                .replace('>', r"\u003e")
                .replace('&', r"\u0026");
            push_derived(base, out, cap, go_json);
        }
        if json_inner.contains('/') {
            push_derived(base, out, cap, json_inner.replace('/', r"\/"));
        }
    }

    // Single-pass URL percent-encoding (form `+`, RFC 3986 `%20`, lowercase `%xx`).
    let form_upper: String = url::form_urlencoded::byte_serialize(v.as_bytes()).collect();
    let rfc3986_upper = rfc3986_encode(v.as_bytes(), false);
    for enc in [&form_upper, &rfc3986_upper] {
        if enc != v {
            push_derived(base, out, cap, enc.clone());
            let lower = lowercase_percent_hex(enc);
            if lower != *enc {
                push_derived(base, out, cap, lower);
            }
        }
    }

    // HTML / XML entity escaping.
    if v.contains(['&', '<', '>', '"', '\'']) {
        push_derived(base, out, cap, escape_html_entities(v, "&#39;"));
        if v.contains('\'') {
            push_derived(base, out, cap, escape_html_entities(v, "&#x27;"));
            push_derived(base, out, cap, escape_html_entities(v, "&apos;"));
        }
    }

    // Shell & debug escaping (`sh -x` single-quote, Rust `{:?}`, backslash).
    if v.contains('\'') {
        push_derived(base, out, cap, v.replace('\'', r"'\''"));
    }
    let rust_dbg = format!("{v:?}");
    let rust_dbg_inner = &rust_dbg[1..rust_dbg.len() - 1];
    if rust_dbg_inner != v {
        push_derived(base, out, cap, rust_dbg_inner.to_owned());
    }
    if v.contains(['\\', '"', '\'', '$', '`', '\n', '\r', '\t']) {
        push_derived(base, out, cap, backslash_escape(v));
    }
}

fn expand_heavy_derived(
    secret: &str,
    base: &BTreeSet<String>,
    light: &BTreeSet<String>,
    out: &mut BTreeSet<String>,
    cap: usize,
) {
    if !is_globally_redactable(secret) || secret.len() > MAX_HEAVY_DERIVE_BYTES {
        return;
    }
    let v = secret;

    // Double-JSON-escaped (JSON inside JSON string).
    if let Ok(json_quoted) = serde_json::to_string(v) {
        let json_inner = &json_quoted[1..json_quoted.len() - 1];
        if let Ok(double_quoted) = serde_json::to_string(json_inner) {
            let double_inner = &double_quoted[1..double_quoted.len() - 1];
            if double_inner != json_inner && double_inner != v {
                push_heavy_derived(base, light, out, cap, double_inner.to_owned());
            }
        }
    }

    // Double URL percent-encoding (`%` -> `%25`, plus form `+` -> `%2B`/`%2b`),
    // lowercasing single-pass hex digits BEFORE double-encoding so `%253c` matches.
    let form_upper: String = url::form_urlencoded::byte_serialize(v.as_bytes()).collect();
    let rfc3986_upper = rfc3986_encode(v.as_bytes(), false);
    for enc in [&form_upper, &rfc3986_upper] {
        if enc != v {
            let enc_lower = lowercase_percent_hex(enc);
            for single in [enc.as_str(), enc_lower.as_str()] {
                if single.contains('%') || single.contains('+') {
                    let dbl_upper = single.replace('%', "%25").replace('+', "%2B");
                    if dbl_upper != single {
                        push_heavy_derived(base, light, out, cap, dbl_upper);
                    }
                    if single.contains('+') {
                        let dbl_lower = single.replace('%', "%25").replace('+', "%2b");
                        if dbl_lower != single {
                            push_heavy_derived(base, light, out, cap, dbl_lower);
                        }
                    }
                }
            }
        }
    }

    // GitHub Actions ADR 0297 3-offset Base64 & Base64URL.
    for engine in [
        &base64::engine::general_purpose::STANDARD,
        &base64::engine::general_purpose::URL_SAFE,
    ] {
        add_adr0297_base64_variants(v.as_bytes(), engine, base, light, out, cap);
    }

    // Hex encoding (lower & upper) strictly for `8..=256` bytes.
    if (8..=256).contains(&v.len()) {
        let (hex_lo, hex_hi) = encode_hex_pair(v.as_bytes());
        push_heavy_derived(base, light, out, cap, hex_lo);
        push_heavy_derived(base, light, out, cap, hex_hi);
    }
}

fn add_adr0297_base64_variants<E: base64::Engine>(
    bytes: &[u8],
    engine: &E,
    base: &BTreeSet<String>,
    light: &BTreeSet<String>,
    out: &mut BTreeSet<String>,
    cap: usize,
) {
    // Full padded and unpadded encodings
    let full = engine.encode(bytes);
    if full.len() >= 8 {
        push_heavy_derived(base, light, out, cap, full.clone());
    }
    let unpadded = full.trim_end_matches('=');
    if unpadded.len() >= 8 && unpadded != full {
        push_heavy_derived(base, light, out, cap, unpadded.to_owned());
    }

    // Shift 0 invariant: strip `=` and 1 volatile trailing char if padded.
    let s0_had_pad = full.ends_with('=');
    let s0 = if s0_had_pad && unpadded.len() > 1 {
        &unpadded[..unpadded.len() - 1]
    } else {
        unpadded
    };
    if s0.len() >= 8 {
        push_heavy_derived(base, light, out, cap, s0.to_owned());
    }

    // Shift 1 invariant: prepend 1 dummy byte, drop first 2 chars, strip `=` (+1 if padded).
    let mut buf1 = Vec::with_capacity(bytes.len() + 1);
    buf1.push(0);
    buf1.extend_from_slice(bytes);
    let enc1 = engine.encode(&buf1);
    let had_pad1 = enc1.ends_with('=');
    let t1 = enc1.trim_end_matches('=');
    if t1.len() > 2 {
        let end1 = if had_pad1 { t1.len() - 1 } else { t1.len() };
        if end1 > 2 && end1 - 2 >= 8 {
            push_heavy_derived(base, light, out, cap, t1[2..end1].to_owned());
        }
    }

    // Shift 2 invariant: prepend 2 dummy bytes, drop first 3 chars, strip `=` (+1 if padded).
    let mut buf2 = Vec::with_capacity(bytes.len() + 2);
    buf2.extend_from_slice(&[0, 0]);
    buf2.extend_from_slice(bytes);
    let enc2 = engine.encode(&buf2);
    let had_pad2 = enc2.ends_with('=');
    let t2 = enc2.trim_end_matches('=');
    if t2.len() > 3 {
        let end2 = if had_pad2 { t2.len() - 1 } else { t2.len() };
        if end2 > 3 && end2 - 3 >= 8 {
            push_heavy_derived(base, light, out, cap, t2[3..end2].to_owned());
        }
    }
}

fn rfc3986_encode(bytes: &[u8], lowercase: bool) -> String {
    const UPPER: &[u8; 16] = b"0123456789ABCDEF";
    const LOWER: &[u8; 16] = b"0123456789abcdef";
    let hex = if lowercase { LOWER } else { UPPER };
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(hex[(b >> 4) as usize] as char);
            out.push(hex[(b & 0x0f) as usize] as char);
        }
    }
    out
}

fn lowercase_percent_hex(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            out.push('%');
            out.push((bytes[i + 1] as char).to_ascii_lowercase());
            out.push((bytes[i + 2] as char).to_ascii_lowercase());
            i += 3;
        } else {
            let ch = s[i..].chars().next().expect("valid utf-8 boundary");
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn percent_decode_bytes(input: &str, form_plus: bool) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut changed = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                changed = true;
                i += 3;
                continue;
            }
        } else if form_plus && bytes[i] == b'+' {
            out.push(b' ');
            changed = true;
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    changed.then_some(out)
}

fn percent_decode_utf8(input: &str, form_plus: bool) -> Option<String> {
    let out = percent_decode_bytes(input, form_plus)?;
    String::from_utf8(out).ok()
}

fn percent_decode_lossy(input: &str, form_plus: bool) -> Option<String> {
    let out = percent_decode_bytes(input, form_plus)?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_printable_base64(input: &str) -> Vec<String> {
    let mut results = Vec::new();
    let engines: [&base64::engine::GeneralPurpose; 4] = [
        &base64::engine::general_purpose::STANDARD,
        &base64::engine::general_purpose::STANDARD_NO_PAD,
        &base64::engine::general_purpose::URL_SAFE,
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
    ];
    for engine in engines {
        if let Ok(raw) = engine.decode(input)
            && let Ok(text) = String::from_utf8(raw)
            && text
                .chars()
                .all(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r'))
            && !results.contains(&text)
        {
            results.push(text);
        }
    }
    results
}

fn escape_html_entities(s: &str, apos: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str(apos),
            _ => out.push(ch),
        }
    }
    out
}

fn backslash_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str(r"\\"),
            '"' => out.push_str(r#"\""#),
            '\'' => out.push_str(r"\'"),
            '$' => out.push_str(r"\$"),
            '`' => out.push_str(r"\`"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            _ => out.push(ch),
        }
    }
    out
}

fn encode_hex_pair(bytes: &[u8]) -> (String, String) {
    const LO: &[u8; 16] = b"0123456789abcdef";
    const HI: &[u8; 16] = b"0123456789ABCDEF";
    let mut lo = String::with_capacity(bytes.len() * 2);
    let mut hi = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        lo.push(LO[(b >> 4) as usize] as char);
        lo.push(LO[(b & 0x0f) as usize] as char);
        hi.push(HI[(b >> 4) as usize] as char);
        hi.push(HI[(b & 0x0f) as usize] as char);
    }
    (lo, hi)
}

pub fn strip_ansi_escapes(text: &str) -> String {
    static ANSI_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\x1b\[[0-9:;<=>?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)")
            .expect("valid ansi regex")
    });
    ANSI_RE.replace_all(text, "").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream_chunks(sensitive: &SensitiveValues, chunks: &[&[u8]]) -> String {
        let mut r = sensitive.streaming_redactor();
        let mut out = String::new();
        for c in chunks {
            r.push_utf8(c, &mut out);
        }
        r.finish_utf8(&mut out);
        out
    }

    #[test]
    fn streaming_handles_gitlab_39933_partial_match_and_byte_splits() {
        let mut sv = SensitiveValues::default();
        sv.record_secret("AbAbC1234!");

        // GitLab Runner #39933: chunk 1 ends with partial prefix `AbAb`, chunk 2 starts `AbC1234!`
        // so the real match begins INSIDE the already-pending partial prefix.
        let out = stream_chunks(&sv, &[b"pre AbAb", b"AbC1234! post"]);
        assert_eq!(out, format!("pre Ab{REDACTED} post"));

        // 1-byte chunk splitting across the entire secret
        let input = b"tok=AbAbC1234!\n";
        let one_byte_chunks: Vec<&[u8]> = input.chunks(1).collect();
        assert_eq!(
            stream_chunks(&sv, &one_byte_chunks),
            format!("tok={REDACTED}\n")
        );
    }

    #[test]
    fn streaming_coalesces_overlapping_nested_and_trailing_backslash_json() {
        let mut sv = SensitiveValues::default();
        sv.record_secret(r"secret12\");
        sv.record_secret("overlapAA11");
        sv.record_secret("AA11BB2233");

        // Trailing-backslash secret inside JSON string must NOT consume only one `\`
        // and escape the closing quote!
        let json_line = r#"{"k":"secret12\\"}"#;
        let out = sv.redact(json_line);
        assert_eq!(out, format!(r#"{{"k":"{REDACTED}"}}"#));
        let parsed: serde_json::Value = serde_json::from_str(&out).expect("must remain valid JSON");
        assert_eq!(parsed["k"], REDACTED);

        // Overlapping distinct secrets coalesce cleanly into a single REDACTED
        assert_eq!(
            sv.redact("x=overlapAA11BB2233 y"),
            format!("x={REDACTED} y")
        );
    }

    #[test]
    fn streaming_preserves_multibyte_utf8_across_chunk_boundaries() {
        let mut sv = SensitiveValues::default();
        sv.record_secret("S3cr3tTok!9");
        let full = "héllo 🚀 S3cr3tTok!9 世界\n";
        let bytes = full.as_bytes();
        let chunks: Vec<&[u8]> = bytes.chunks(1).collect();
        let out = stream_chunks(&sv, &chunks);
        assert_eq!(out, format!("héllo 🚀 {REDACTED} 世界\n"));
        assert!(!out.contains('\u{FFFD}'));
    }

    #[test]
    fn ansi_dual_track_scrubs_split_sgr_and_osc8_hyperlinks_and_replays_sgr() {
        let mut sv = SensitiveValues::default();
        sv.record_secret("MyS3cr3tKey#42");

        // Secret split across SGR color change + chunk split mid-CSI sequence
        let raw = "\x1b[31mMyS3cr\x1b[1m3tKey#42\x1b[0m ok";
        let mut r = sv.ansi_stream_redactor();
        let mut out = String::new();
        for chunk in raw.as_bytes().chunks(3) {
            out.push_str(&r.push(chunk));
        }
        out.push_str(&r.finish());
        assert!(!out.contains("MyS3cr"));
        assert!(!out.contains("3tKey#42"));
        assert!(out.contains(REDACTED));
        // Excised `\x1b[1m` replayed after REDACTED and trailing `\x1b[0m` preserved
        assert!(out.contains(&format!("\x1b[31m{REDACTED}\x1b[1m\x1b[0m ok")));

        // OSC 8 clickable hyperlink carrying secret in URL query
        let osc = "\x1b]8;;https://example.test/cb?k=MyS3cr3tKey%2342\x07Open\x1b]8;;\x07";
        let scrubbed_osc = sv.redact_preserving_ansi(osc);
        assert!(!scrubbed_osc.contains("MyS3cr3tKey"), "{scrubbed_osc}");
        assert!(scrubbed_osc.contains("Open"), "{scrubbed_osc}");
        assert!(scrubbed_osc.contains(REDACTED), "{scrubbed_osc}");
    }

    #[test]
    fn multi_encoding_covers_adr0297_base64_json_dialects_url_html_hex_pem_and_reverse() {
        let secret = "p@ss<1>&2/3'\"+4";
        let mut sv = SensitiveValues::default();
        sv.record_secret(secret);

        // ADR 0297 3-offset Base64 (`Authorization: Basic base64(prefix + secret)` at mod 3 = 0,1,2)
        for prefix in ["", "a", "ab", "user:", "u:", "usr:"] {
            let combined = format!("{prefix}{secret}");
            let b64_std = base64::engine::general_purpose::STANDARD.encode(combined.as_bytes());
            let b64_url = base64::engine::general_purpose::URL_SAFE.encode(combined.as_bytes());
            assert!(
                sv.redact(&format!("Authorization: Basic {b64_std}"))
                    .contains(REDACTED),
                "missed std b64 for prefix={prefix:?}: {b64_std}"
            );
            assert!(
                sv.redact(&format!("tok={b64_url}")).contains(REDACTED),
                "missed url b64 for prefix={prefix:?}: {b64_url}"
            );
        }

        // Go HTML-safe JSON (`\u003c`, `\u003e`, `\u0026`)
        let go_json = r#"{"s":"p@ss\u003c1\u003e\u00262/3'\"+4"}"#;
        assert!(!sv.redact(go_json).contains("p@ss"));

        // PHP slash-escaped JSON (`\/`)
        let php_json = r#"{"s":"p@ss<1>&2\/3'\"+4"}"#;
        assert!(!sv.redact(php_json).contains("p@ss"));

        // URL dialects: RFC 3986, lowercase hex, double-encoded
        let rfc_lo = rfc3986_encode(secret.as_bytes(), true);
        let dbl = rfc3986_encode(secret.as_bytes(), false).replace('%', "%25");
        assert_eq!(sv.redact(&rfc_lo), REDACTED);
        assert_eq!(sv.redact(&dbl), REDACTED);

        // HTML entities
        let html = escape_html_entities(secret, "&#x27;");
        assert_eq!(sv.redact(&html), REDACTED);

        // Hex (lower & upper)
        let (hex_lo, hex_hi) = encode_hex_pair(secret.as_bytes());
        assert_eq!(sv.redact(&hex_lo), REDACTED);
        assert_eq!(sv.redact(&hex_hi), REDACTED);

        // Multiline PEM (armor preserved, body lines & stripped body scrubbed, PTY `\r\n` scrubbed)
        let pem_begin = ["-----BEGIN ", "PRIVATE KEY-----"].concat();
        let pem_end = ["-----END ", "PRIVATE KEY-----"].concat();
        let pem_body = ["MIIE", "vQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQ=="].concat();
        let pem = format!("{pem_begin}\n{pem_body}\n{pem_end}");
        sv.record_secret(&pem);
        let pem_out = sv.redact(&format!("{pem_begin}\r\n{pem_body}\r\n{pem_end}"));
        assert!(!pem_out.contains(&pem_body[..12]));
        // Standalone armor header line is NOT falsely redacted
        assert_eq!(sv.redact(&pem_begin), pem_begin);

        // Reverse printable Base64 provenance
        let b64_secret = base64::engine::general_purpose::STANDARD.encode(b"Decoded_Secr3t_99");
        sv.record_secret(&b64_secret);
        assert_eq!(
            sv.redact("plain=Decoded_Secr3t_99"),
            format!("plain={REDACTED}")
        );
    }

    #[test]
    fn fast_path_json_and_http_target_scrubbers_preserve_structure() {
        let mut sv = SensitiveValues::default();
        sv.record_secret("K3y_Value&123");

        // Clean JSON line returns mutated = false (zero-churn)
        let (clean_map, mutated) = sv
            .redact_json_line(r#"{"level":"info","msg":"ready"}"#)
            .unwrap();
        assert!(!mutated);
        assert_eq!(clean_map["msg"], "ready");

        // Triple-nested JSON stack trace with Go HTML-escaped secret
        let inner = serde_json::json!({"body": r#"{"secret":"K3y_Value\u0026123"}"#}).to_string();
        let outer = serde_json::json!({"level": "error", "trace": inner}).to_string();
        let (redacted_map, mutated) = sv.redact_json_line(&outer).unwrap();
        assert!(mutated);
        let rendered = serde_json::to_string(&redacted_map).unwrap();
        assert!(!rendered.contains("K3y_Value"), "{rendered}");
        assert!(rendered.contains(REDACTED), "{rendered}");

        // HTTP target scrubber preserves delimiters while catching double-encoded query secrets
        let target = "/api/v1/items?ok=1&q=K3y_Value%2526123&next=2";
        assert_eq!(
            sv.redact_http_target(target),
            format!("/api/v1/items?ok=1&q={REDACTED}&next=2")
        );
    }

    #[test]
    fn specificity_guard_and_ephemeral_hmac_digest() {
        assert!(!is_globally_redactable("short"));
        assert!(!is_globally_redactable("postgres"));
        assert!(!is_globally_redactable("--------"));
        assert!(!is_globally_redactable("000000000000000"));
        assert!(is_globally_redactable("s3cr3t99"));
        assert!(is_globally_redactable("averylonglowercasepassword"));

        let h1 = EphemeralHasher::new();
        let h2 = EphemeralHasher::new();
        let d1a = h1.digest_hex("same-secret");
        let d1b = h1.digest_hex("same-secret");
        let d2 = h2.digest_hex("same-secret");
        assert_eq!(d1a.len(), 8);
        assert_eq!(d1a, d1b);
        assert_ne!(d1a, d2);
    }

    #[test]
    fn streaming_multi_line_pem_and_nested_secrets_never_leak_or_emit_non_monotonic_segments() {
        let mut sv = SensitiveValues::default();
        let pem_begin = ["-----BEGIN ", "PRIVATE KEY-----"].concat();
        let pem_end = ["-----END ", "PRIVATE KEY-----"].concat();
        let multi = format!(
            "{pem_begin}\nFIRST_LINE_123456\nshort_sec\nTHIRD_LINE_123456\nFOURTH_LINE_12345\n{pem_end}"
        );
        sv.record_secret(&multi);

        // Push byte-by-byte and assert strictly monotonic disjoint segments & zero plaintext leak.
        let input = format!("prefix {multi} suffix");
        let mut r = sv.streaming_redactor();
        let mut segs: Vec<(bool, u64, u64)> = Vec::new();
        let mut out = String::new();
        let mut collect = |seg: RedactSegment<'_>| match seg {
            RedactSegment::Plain { start, bytes } => {
                segs.push((false, start, start + bytes.len() as u64));
                out.push_str(&String::from_utf8_lossy(bytes));
            }
            RedactSegment::Redacted { start, end } => {
                segs.push((true, start, end));
                out.push_str(REDACTED);
            }
        };
        for chunk in input.as_bytes().chunks(1) {
            r.push_segments(chunk, &mut collect);
        }
        r.finish_segments(&mut collect);

        assert!(
            !out.contains("short_sec"),
            "middle short line leaked: {out}"
        );
        assert!(!out.contains("FIRST_LINE_123456"), "{out}");
        assert!(!out.contains("FOURTH_LINE_12345"), "{out}");
        assert_eq!(out, format!("prefix {REDACTED} suffix"));
        for pair in segs.windows(2) {
            assert!(
                pair[0].2 <= pair[1].1,
                "segments must be strictly monotonic and disjoint: {segs:?}"
            );
        }

        // Reuse after `finish_segments` resets `sid = 0` cleanly.
        let mut out2 = String::new();
        r.push_utf8(b"after finish clean", &mut out2);
        r.finish_utf8(&mut out2);
        assert_eq!(out2, "after finish clean");
    }

    #[test]
    fn expand_all_patterns_never_starves_later_raw_secrets_and_caps_dfa_budget() {
        let mut sv = SensitiveValues::default();
        // Insert 260 Base64-like uppercase lines sorting BEFORE lowercase secrets.
        for i in 0..260 {
            sv.record_secret(&format!("AAA_PEM_LINE_{i:04}_ABCDEFGHIJKLMNOPQRSTUVWX"));
        }
        sv.record_secret("tok_late_lowercase_secret_99");
        // Also insert a 24 KiB blob; must compile cleanly without blowing up memory.
        sv.record_secret(&format!("HUGE_{}", "Xy9!".repeat(6000)));

        let out = sv.redact("leaked=tok_late_lowercase_secret_99");
        assert_eq!(out, format!("leaked={REDACTED}"));
    }

    #[test]
    fn ansi_stream_redactor_preserves_osc8_close_semicolons_and_drops_private_csi() {
        let mut sv = SensitiveValues::default();
        sv.record_secret("MyS3cr3tKey#42");

        // OSC 8 link whose entire text is a secret must preserve closing `\x1b]8;;\x07`.
        let link = "\x1b]8;;https://example.test/app;jsessionid=MyS3cr3tKey#42\x07MyS3cr3tKey#42\x1b]8;;\x07 after";
        let out = sv.redact_preserving_ansi(link);
        assert!(!out.contains("MyS3cr3tKey#42"), "{out:?}");
        assert!(
            out.contains(";jsessionid="),
            "URI semicolon truncated: {out:?}"
        );
        assert!(
            out.contains(&format!("{REDACTED}\x1b]8;;\x07 after")),
            "OSC 8 closing tag was dropped: {out:?}"
        );

        // OSC 2 title containing `;` is not truncated, and private CSI `\x1b[>4;2m` is dropped.
        let title_and_priv = "\x1b]2;a;b;MyS3cr3tKey#42\x07\x1b[>4;2mhello";
        let out2 = sv.redact_preserving_ansi(title_and_priv);
        assert!(
            out2.contains(&format!("\x1b]2;a;b;{REDACTED}\x07")),
            "{out2:?}"
        );
        assert!(!out2.contains(">m"), "private CSI was mangled: {out2:?}");
        assert!(out2.ends_with("hello"), "{out2:?}");
    }

    #[test]
    fn http_target_relevant_to_json_leaves_and_unicode_redaction() {
        let mut sv = SensitiveValues::default();
        sv.record_secret("MySec&ret/1");
        sv.record_secret("FirstSec!1");
        sv.record_secret("postgres://admin:p%40ss%2Fw!rd@db:5432/app");
        sv.record_secret("пароль_секрет_99");
        sv.record_secret_json(&serde_json::json!({
            "dsn": "postgres://u:json_pw%2199@db:5432/app"
        }));

        // Origin-form path containing `://` still scrubs segments before `://`.
        let origin_path = "/proxy/MySec%26ret%2F1/https://example.test";
        let scrubbed_origin = sv.redact_http_target(origin_path);
        assert!(!scrubbed_origin.contains("MySec"), "{scrubbed_origin}");

        // Invalid UTF-8 `%FF` cannot bypass partial percent-decoded scrubbing.
        let bad_utf8 = "/items?q=%FFMySec%26ret/1";
        assert_eq!(
            sv.redact_http_target(bad_utf8),
            format!("/items?q={REDACTED}")
        );

        // Two secrets in one component (one raw + one partially encoded) are both caught.
        let dual = "/items?q=FirstSec!1_MySec%26ret/1";
        assert_eq!(sv.redact_http_target(dual), format!("/items?q={REDACTED}"));

        // `relevant_to` preserves reverse-derived decoded DSN password when parent DSN matches.
        let rel = sv.relevant_to("DATABASE_URL=postgres://admin:p%40ss%2Fw!rd@db:5432/app");
        assert_eq!(rel.redact("pw=p@ss/w!rd"), format!("pw={REDACTED}"));

        // JSON-nested DSN password percent-decoding & non-ASCII Unicode secret work.
        assert_eq!(sv.redact("pw=json_pw!99"), format!("pw={REDACTED}"));
        assert_eq!(sv.redact("u=пароль_секрет_99"), format!("u={REDACTED}"));
    }

    #[test]
    fn observation_event_lifecycle_exit_code_camel_case_and_request_defaults() {
        let ev = crate::ObservationEvent::Lifecycle {
            seq: 5,
            dt_ms: 12,
            service: Some("api".into()),
            generation: Some(2),
            event: "exited".into(),
            exit_code: Some(1),
            detail: None,
        };
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v["exitCode"], 1);
        assert!(v.get("exit_code").is_none());
        assert_eq!(v["gen"], 2);
        assert_eq!(v["dtMs"], 12);

        assert!(crate::LogQueryRequest::default().collapse);
        assert!(crate::EventStreamRequest::default().collapse);
    }

    #[test]
    fn large_pem_does_not_starve_derived_encodings_and_edge_cases_redacted() {
        let mut sv = SensitiveValues::default();
        // Large PEM (~6 KiB) alongside a normal secret with percent-escapable chars
        let mut pem = String::from("-----BEGIN TEST KEY-----\n");
        for i in 0..80 {
            pem.push_str(&format!(
                "PEMLINE{:02}ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789ABCDEFGH\n",
                i
            ));
        }
        pem.push_str("-----END TEST KEY-----");
        sv.record_secret(&pem);

        let token = "tok/with+plus:and space99";
        sv.record_secret(token);

        // Literal \n-escaped PEM decomposition
        let escaped_pem =
            "-----BEGIN TEST KEY-----\\nESCAPEDPEMBODYLINE1234567890\\n-----END TEST KEY-----";
        sv.record_secret(escaped_pem);

        // Normal secret's derived forms (URL, lowercase double-URL, form double-URL, Base64) are NOT starved by large PEM
        let url_lower = "tok%2fwith%2bplus%3aand%20space99";
        let dbl_url_lower = "tok%252fwith%252bplus%253aand%2520space99";
        let form_dbl = "tok%252Fwith%252Bplus%253Aand%2Bspace99";
        let b64 = base64::engine::general_purpose::STANDARD.encode(token.as_bytes());
        assert_eq!(sv.redact(url_lower), REDACTED);
        assert_eq!(sv.redact(dbl_url_lower), REDACTED);
        assert_eq!(sv.redact(form_dbl), REDACTED);
        assert_eq!(sv.redact(&b64), REDACTED);
        assert_eq!(sv.redact("ESCAPEDPEMBODYLINE1234567890"), REDACTED);

        // Colon-separated ECMA-48 SGR sequences are stripped cleanly
        assert_eq!(
            strip_ansi_escapes("\x1b[38:2:255:128:0mhello\x1b[0m"),
            "hello"
        );

        // Consecutive SGR flood does not blow up AnsiStreamRedactor tag queue
        let mut flood = String::new();
        for i in 0..600 {
            flood.push_str(&format!("\x1b[3{}m", i % 8));
        }
        flood.push_str(token);
        flood.push_str("\x1b[0m");
        let redacted_flood = sv.redact_preserving_ansi(&flood);
        assert!(!redacted_flood.contains(token));
        assert!(redacted_flood.contains(REDACTED));

        // ExportTaint::merge_patch prunes RFC 7396 null leaves on newly inserted nested patch objects
        let patch_val = serde_json::json!({ "nested": { "keep": "x", "drop": null } });
        let mut nested_values = BTreeMap::new();
        nested_values.insert("keep".to_string(), ExportTaint::Tainted);
        nested_values.insert("drop".to_string(), ExportTaint::Tainted);
        let mut root_values = BTreeMap::new();
        root_values.insert(
            "nested".to_string(),
            ExportTaint::Object {
                tainted_keys: BTreeSet::new(),
                values: nested_values,
            },
        );
        let patch_taint = ExportTaint::Object {
            tainted_keys: BTreeSet::new(),
            values: root_values,
        };
        let mut merged = ExportTaint::Object {
            tainted_keys: BTreeSet::new(),
            values: BTreeMap::new(),
        };
        merged.merge_patch(&serde_json::json!({}), &patch_val, patch_taint);
        if let ExportTaint::Object { values: root, .. } = &merged {
            if let Some(ExportTaint::Object { values: nested, .. }) = root.get("nested") {
                assert!(nested.contains_key("keep"));
                assert!(!nested.contains_key("drop"));
            } else {
                panic!("expected nested Object taint");
            }
        } else {
            panic!("expected root Object taint");
        }
    }

    #[test]
    fn streaming_batches_plain_bytes_and_preserves_monotonic_segment_offsets() {
        let mut sv = SensitiveValues::default();
        sv.record_secret("alpha-secret-token-99");
        sv.record_secret("secret-token-99-overlap");

        // 1a. A 4 KiB depth-0 non-matching plain chunk must emit in a single zero-copy callback.
        let mut redactor = sv.streaming_redactor();
        let plain_zero_depth = vec![b'.'; 4096];
        let mut plain_calls = 0usize;
        let mut collected = Vec::new();
        redactor.push_segments(&plain_zero_depth, |seg| match seg {
            RedactSegment::Plain { start, bytes } => {
                assert_eq!(start, collected.len() as u64);
                plain_calls += 1;
                collected.extend_from_slice(bytes);
            }
            RedactSegment::Redacted { .. } => panic!("unexpected redaction in plain chunk"),
        });
        assert_eq!(plain_calls, 1);
        assert_eq!(collected, plain_zero_depth);

        // 1b. Even a 4 KiB run of a byte that starts a derived pattern (`z`) batches into <= 2
        //     callbacks instead of draining 1 byte per input byte.
        let mut redactor_z = sv.streaming_redactor();
        let plain_z = vec![b'z'; 4096];
        let mut z_calls = 0usize;
        let mut z_collected = Vec::new();
        redactor_z.push_segments(&plain_z, |seg| match seg {
            RedactSegment::Plain { start, bytes } => {
                assert_eq!(start, z_collected.len() as u64);
                z_calls += 1;
                z_collected.extend_from_slice(bytes);
            }
            RedactSegment::Redacted { .. } => panic!("unexpected redaction in plain chunk"),
        });
        redactor_z.finish_segments(|seg| match seg {
            RedactSegment::Plain { start, bytes } => {
                assert_eq!(start, z_collected.len() as u64);
                z_calls += 1;
                z_collected.extend_from_slice(bytes);
            }
            RedactSegment::Redacted { .. } => panic!("unexpected redaction in plain chunk"),
        });
        assert!(z_calls <= 3, "expected batched callbacks, got {z_calls}");
        assert_eq!(z_collected, plain_z);

        // 2. Mixed plain runs, false-start prefixes (`alpha-nope`), overlapping matches,
        //    and multi-byte UTF-8 match single-pass redaction byte-for-byte across arbitrary splits.
        let payload = concat!(
            "zzzzzz alpha-nope zzzz ",
            "alpha-secret-token-99-overlap",
            " tail 🚀 alpha-secret-token-99 end"
        );
        let expected = sv.redact(payload);
        for chunk_size in [1usize, 2, 3, 5, 13, 64, payload.len()] {
            let mut stream = sv.streaming_redactor();
            let mut out = Vec::new();
            let mut last_end = 0u64;
            for chunk in payload.as_bytes().chunks(chunk_size) {
                stream.push_segments(chunk, |seg| match seg {
                    RedactSegment::Plain { start, bytes } => {
                        assert!(start >= last_end, "non-monotonic plain start");
                        last_end = start + bytes.len() as u64;
                        out.extend_from_slice(bytes);
                    }
                    RedactSegment::Redacted { start, end } => {
                        assert!(start >= last_end, "non-monotonic redacted start");
                        assert!(end > start);
                        last_end = end;
                        out.extend_from_slice(REDACTED.as_bytes());
                    }
                });
            }
            stream.finish_segments(|seg| match seg {
                RedactSegment::Plain { start, bytes } => {
                    assert!(start >= last_end);
                    last_end = start + bytes.len() as u64;
                    out.extend_from_slice(bytes);
                }
                RedactSegment::Redacted { start, end } => {
                    assert!(start >= last_end);
                    assert!(end > start);
                    last_end = end;
                    out.extend_from_slice(REDACTED.as_bytes());
                }
            });
            assert_eq!(
                String::from_utf8(out).unwrap(),
                expected,
                "mismatch for chunk_size={chunk_size}"
            );
        }
    }
}
