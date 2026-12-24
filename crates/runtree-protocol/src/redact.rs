use aho_corasick::{AhoCorasick, MatchKind};
use base64::Engine as _;
use regex::Regex;
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, LazyLock, OnceLock};

pub const REDACTED: &str = "***REDACTED***";

/// Upper bound on secret byte length for heavy derived encodings (hex, 3-offset Base64, double-JSON).
const MAX_HEAVY_DERIVE_BYTES: usize = 512;
/// Upper bound on total expanded patterns compiled into one DFA to prevent DoS from huge cert bundles.
const MAX_EXPANDED_PATTERNS: usize = 4096;
/// Maximum line length eligible for fast-path structured JSON parsing.
const MAX_JSON_LINE_BYTES: usize = 64 * 1024;
/// Maximum nested JSON-string unwrap depth inside structured JSON logs.
const MAX_NESTED_JSON_DEPTH: u8 = 3;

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
    fn build(patterns: &[String]) -> Option<Self> {
        if patterns.is_empty() {
            return None;
        }
        let prefilter = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(patterns)
            .ok()?;

        // Assign compact byte equivalence classes (`0` reserved for bytes absent from all patterns).
        let mut seen = [false; 256];
        for pat in patterns {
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

        // Build trie with exact per-state `depths` and `max_match_len`.
        const MISSING: u32 = u32::MAX;
        let mut transitions = vec![MISSING; stride];
        let mut depths = vec![0u32];
        let mut max_match_len = vec![0u32];
        let mut max_pattern_len = 0usize;

        for pat in patterns {
            let bytes = pat.as_bytes();
            if bytes.is_empty() {
                continue;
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
        }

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
    active_match: Option<(u64, u64)>,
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
            active_match: None,
            utf8_tail: [0u8; 4],
            utf8_tail_len: 0,
        }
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

        let max_pat = compiled.max_pattern_len as u64;

        for &b in bytes {
            self.sid = compiled.next_state(self.sid, b);
            self.pending.push(b);
            self.stream_pos += 1;

            let sid_idx = self.sid as usize;
            let match_len = compiled.max_match_len[sid_idx];
            if match_len > 0 {
                let s = self.stream_pos - match_len as u64;
                let e = self.stream_pos;
                match self.active_match {
                    None => self.active_match = Some((s, e)),
                    Some((ms, me)) if s <= me => {
                        self.active_match = Some((ms.min(s), e.max(me)));
                    }
                    Some((ms, me)) => {
                        self.commit_active_match(ms, me, &mut emit);
                        self.active_match = Some((s, e));
                    }
                }
            }

            let depth = compiled.depths[sid_idx];
            let safe_frontier = self.stream_pos.saturating_sub(depth as u64);

            if let Some((ms, me)) = self.active_match {
                if safe_frontier >= me {
                    self.commit_active_match(ms, me, &mut emit);
                    self.active_match = None;
                    if safe_frontier > self.pending_base {
                        self.flush_plain_up_to(safe_frontier, &mut emit);
                    }
                } else {
                    if safe_frontier >= ms && ms > self.pending_base {
                        self.flush_plain_up_to(ms, &mut emit);
                    }
                    // Keep `pending` strictly bounded even under adversarial continuous overlaps.
                    if ms <= self.pending_base && me > self.pending_base.saturating_add(max_pat) {
                        let drop_n = (me - self.pending_base) as usize;
                        let drop_n = drop_n.min(self.pending.len());
                        self.pending.drain(..drop_n);
                        self.pending_base += drop_n as u64;
                    }
                }
            } else if safe_frontier > self.pending_base {
                self.flush_plain_up_to(safe_frontier, &mut emit);
            }
        }
    }

    /// Commits any pending active match and flushes all remaining buffered bytes at EOF.
    pub fn finish_segments(&mut self, mut emit: impl FnMut(RedactSegment<'_>)) {
        if let Some((ms, me)) = self.active_match.take() {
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
        self.decode_utf8_chunk(&raw_out, out, false);
    }

    /// Finishes the stream and flushes any remaining text (and any genuinely truncated UTF-8 tail).
    pub fn finish_utf8(&mut self, out: &mut String) {
        let mut raw_out = Vec::new();
        self.finish_segments(|seg| match seg {
            RedactSegment::Plain { bytes, .. } => raw_out.extend_from_slice(bytes),
            RedactSegment::Redacted { .. } => raw_out.extend_from_slice(REDACTED.as_bytes()),
        });
        self.decode_utf8_chunk(&raw_out, out, true);
    }

    fn decode_utf8_chunk(&mut self, chunk: &[u8], out: &mut String, eof: bool) {
        let mut buf: Vec<u8>;
        let slice: &[u8] = if self.utf8_tail_len > 0 {
            buf = Vec::with_capacity(self.utf8_tail_len + chunk.len());
            buf.extend_from_slice(&self.utf8_tail[..self.utf8_tail_len]);
            buf.extend_from_slice(chunk);
            self.utf8_tail_len = 0;
            &buf
        } else {
            chunk
        };

        let mut rest = slice;
        while !rest.is_empty() {
            match std::str::from_utf8(rest) {
                Ok(valid) => {
                    out.push_str(valid);
                    break;
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        // SAFETY: guaranteed valid UTF-8 by `Utf8Error::valid_up_to`.
                        let valid = unsafe { std::str::from_utf8_unchecked(&rest[..valid_up_to]) };
                        out.push_str(valid);
                    }
                    rest = &rest[valid_up_to..];
                    if let Some(invalid_len) = err.error_len() {
                        out.push('\u{FFFD}');
                        rest = &rest[invalid_len..];
                    } else if eof {
                        out.push('\u{FFFD}');
                        break;
                    } else {
                        let len = rest.len().min(4);
                        self.utf8_tail[..len].copy_from_slice(&rest[..len]);
                        self.utf8_tail_len = len;
                        break;
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
struct AnsiTag {
    clean_pos: u64,
    is_sgr: bool,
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
        // Flush any remaining trailing ANSI tags (e.g. final reset `\x1b[0m`)
        while let Some(tag) = tags.pop_front() {
            out.push_str(&tag.seq);
        }
        if *utf8_len > 0 {
            out.push('\u{FFFD}');
            *utf8_len = 0;
        }
    }
}

fn push_utf8_bytes(bytes: &[u8], out: &mut String, tail: &mut [u8; 4], tail_len: &mut usize) {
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
                    push_utf8_bytes(&bytes[cursor..rel], out, utf8_buf, utf8_len);
                    cursor = rel;
                }
                out.push_str(&tag.seq);
            }
            if cursor < bytes.len() {
                push_utf8_bytes(&bytes[cursor..], out, utf8_buf, utf8_len);
            }
        }
        RedactSegment::Redacted { start, end } => {
            // Emit any tags strictly at or before the start of the redacted span.
            while let Some(front) = tags.front() {
                if front.clean_pos > start {
                    break;
                }
                let tag = tags.pop_front().expect("checked front");
                out.push_str(&tag.seq);
            }
            out.push_str(REDACTED);
            // Replay excised SGR sequences inside `(start, end]` after `***REDACTED***`
            // so terminal colors never desync; drop non-SGR sequences inside the span.
            let mut replay_sgr = Vec::new();
            while let Some(front) = tags.front() {
                if front.clean_pos > end {
                    break;
                }
                let tag = tags.pop_front().expect("checked front");
                if tag.is_sgr {
                    replay_sgr.push(tag.seq);
                }
            }
            for sgr in replay_sgr {
                out.push_str(&sgr);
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
        if ignore || action != 'm' {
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
                seq.push_str(&p.to_string());
            }
        }
        for &b in intermediates {
            seq.push(b as char);
        }
        seq.push(action);
        self.tags.push_back(AnsiTag {
            clean_pos: self.clean_pos,
            is_sgr: true,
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
                let uri = params
                    .get(2)
                    .map(|p| String::from_utf8_lossy(p).into_owned())
                    .unwrap_or_default();
                let scrubbed_meta = self.sensitive.redact(&meta);
                let scrubbed_uri = if uri.is_empty() {
                    uri
                } else {
                    self.sensitive.redact_http_target(&uri)
                };
                self.tags.push_back(AnsiTag {
                    clean_pos: self.clean_pos,
                    is_sgr: false,
                    seq: format!("\x1b]8;{scrubbed_meta};{scrubbed_uri}{terminator}"),
                });
            }
            // OSC 0 / 2 window title
            b"0" | b"2" => {
                let code = if first == b"0" { "0" } else { "2" };
                let title = params
                    .get(1)
                    .map(|p| String::from_utf8_lossy(p).into_owned())
                    .unwrap_or_default();
                let scrubbed_title = self.sensitive.redact(&title);
                self.tags.push_back(AnsiTag {
                    clean_pos: self.clean_pos,
                    is_sgr: false,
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
        let mut add = |candidate: &str| {
            if is_globally_redactable(candidate) && self.raw.insert(candidate.to_owned()) {
                changed = true;
            }
        };

        add(value);
        let trimmed = value.trim();
        if trimmed != value {
            add(trimmed);
        }

        // Multiline handling: structured JSON leaves vs PEM body lines vs generic multiline.
        if trimmed.starts_with(['{', '['])
            && trimmed.len() <= MAX_JSON_LINE_BYTES
            && let Ok(json) = serde_json::from_str::<serde_json::Value>(trimmed)
        {
            self.collect_secret_json_leaves(&json, &mut changed);
        } else if value.contains('\n') || value.contains('\r') {
            self.collect_multiline_secret_parts(value, &mut changed);
        }

        // Reverse / unwrapped provenance: DSN password when the DSN itself is a secret.
        if trimmed.contains("://")
            && let Ok(url) = url::Url::parse(trimmed)
            && let Some(pw) = url.password()
        {
            if is_globally_redactable(pw) && self.raw.insert(pw.to_owned()) {
                changed = true;
            }
            if let Some(decoded) = percent_decode_utf8(pw, false)
                && decoded != pw
                && is_globally_redactable(&decoded)
                && self.raw.insert(decoded)
            {
                changed = true;
            }
        }

        // Reverse / unwrapped provenance: URL-decoded value.
        if trimmed.contains('%')
            && let Some(decoded) = percent_decode_utf8(trimmed, false)
            && decoded != trimmed
            && is_globally_redactable(&decoded)
            && self.raw.insert(decoded)
        {
            changed = true;
        }

        // Reverse / unwrapped provenance: printable-UTF-8 Base64/Base64URL-decoded value.
        if trimmed.len() >= 12 && trimmed.len() <= MAX_HEAVY_DERIVE_BYTES {
            for decoded in decode_printable_base64(trimmed) {
                if decoded != trimmed
                    && is_globally_redactable(&decoded)
                    && self.raw.insert(decoded)
                {
                    changed = true;
                }
            }
        }

        if changed {
            self.reset_compiled();
        }
    }

    /// Recursively records all string leaves of a provenance-secret JSON value.
    pub fn record_secret_json(&mut self, value: &serde_json::Value) {
        let mut changed = false;
        self.collect_secret_json_leaves(value, &mut changed);
        if changed {
            self.reset_compiled();
        }
    }

    fn collect_secret_json_leaves(&mut self, value: &serde_json::Value, changed: &mut bool) {
        match value {
            serde_json::Value::String(s) => {
                if is_globally_redactable(s) && self.raw.insert(s.clone()) {
                    *changed = true;
                }
                let trimmed = s.trim();
                if trimmed != s && is_globally_redactable(trimmed) && self.raw.insert(trimmed.into())
                {
                    *changed = true;
                }
                if s.contains('\n') || s.contains('\r') {
                    self.collect_multiline_secret_parts(s, changed);
                }
                if trimmed.contains("://")
                    && let Ok(url) = url::Url::parse(trimmed)
                    && let Some(pw) = url.password()
                    && is_globally_redactable(pw)
                    && self.raw.insert(pw.to_owned())
                {
                    *changed = true;
                }
            }
            serde_json::Value::Array(items) => {
                for v in items {
                    self.collect_secret_json_leaves(v, changed);
                }
            }
            serde_json::Value::Object(map) => {
                for v in map.values() {
                    self.collect_secret_json_leaves(v, changed);
                }
            }
            _ => {}
        }
    }

    fn collect_multiline_secret_parts(&mut self, value: &str, changed: &mut bool) {
        let is_pem = value.contains("-----BEGIN ");
        let mut pem_body = String::new();
        for raw_line in value.split('\n') {
            let line = raw_line.trim_end_matches('\r').trim();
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
                let patterns = expand_all_patterns(&self.raw);
                CompiledRedactor::build(&patterns).map(Arc::new)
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
                    *s = reserialized;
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
        let scrubbed_base = if let Some(scheme_idx) = before_query.find("://") {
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
        if raw_redacted != comp {
            return raw_redacted;
        }
        // Check 1st and 2nd percent-decoded passes (preserving `+` in paths, decoding `+` in queries).
        if let Some(d1) = percent_decode_utf8(comp, form_plus) {
            if self.redact(&d1) != d1 {
                return REDACTED.to_string();
            }
            if d1.contains('%')
                && let Some(d2) = percent_decode_utf8(&d1, form_plus)
                && self.redact(&d2) != d2
            {
                return REDACTED.to_string();
            }
        }
        comp.to_owned()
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

    /// Retains only secrets whose raw or derived encodings appear in `text`.
    pub fn relevant_to(&self, text: &str) -> Self {
        if self.raw.is_empty() || text.is_empty() {
            return Self::default();
        }
        let mut kept = BTreeSet::new();
        for secret in &self.raw {
            if !is_globally_redactable(secret) {
                continue;
            }
            let mut single = BTreeSet::new();
            single.insert(secret.clone());
            let patterns = expand_all_patterns(&single);
            if patterns.iter().any(|p| text.contains(p.as_str())) {
                kept.insert(secret.clone());
            }
        }
        Self {
            raw: kept,
            compiled: Arc::new(OnceLock::new()),
        }
    }

    // --- Legacy compatibility wrappers (removed in Commit 3 once all callers switch to provenance) ---

    fn record_raw(&mut self, value: &str) {
        self.record_secret(value);
    }

    pub fn record(&mut self, key: &str, value: &str) {
        if !is_secret_key(key) || value.trim().is_empty() {
            return;
        }
        self.record_raw(value);
    }

    pub fn record_url(&mut self, raw: &str) {
        let Ok(url) = url::Url::parse(raw) else {
            return;
        };
        let scrubbed = scrub_text(raw);
        if let Some(pw) = url.password()
            && !pw.trim().is_empty()
            && pw.len() >= 4
            && !scrubbed.contains(pw)
        {
            self.record_raw(pw);
            let decoded: String = url::form_urlencoded::parse(pw.as_bytes())
                .map(|(k, v)| {
                    if v.is_empty() {
                        k.into_owned()
                    } else {
                        format!("{k}={v}")
                    }
                })
                .collect();
            if !decoded.trim().is_empty() && decoded.len() >= 4 && !scrubbed.contains(&decoded) {
                self.record_raw(&decoded);
            }
        }
        for pair in url.query().unwrap_or_default().split('&') {
            if let Some((key, value)) = url::form_urlencoded::parse(pair.as_bytes()).next() {
                self.record(&key, &value);
                if let Some((_, encoded)) = pair.split_once('=') {
                    self.record(&key, encoded);
                }
            }
        }
    }

    pub fn record_env(&mut self, map: &BTreeMap<String, String>) {
        for (key, value) in map {
            self.record(key, value);
            if value.contains("://") {
                self.record_url(value);
            }
            if value.starts_with(['{', '['])
                && let Ok(json) = serde_json::from_str(value)
            {
                self.record_json(&json);
            }
        }
    }

    pub fn record_exports(&mut self, exports: &BTreeMap<String, serde_json::Value>) {
        for (key, value) in exports {
            self.record_export_value(value, is_secret_key(key));
        }
    }

    fn record_export_value(&mut self, value: &serde_json::Value, force_secret: bool) {
        match value {
            serde_json::Value::String(s) => {
                if force_secret {
                    self.record_raw(s);
                }
                if s.contains("://") {
                    self.record_url(s);
                }
                if s.starts_with(['{', '['])
                    && let Ok(json) = serde_json::from_str(s)
                {
                    self.record_export_value(&json, force_secret);
                }
            }
            serde_json::Value::Object(obj) => {
                for (k, v) in obj {
                    self.record_export_value(v, force_secret || is_secret_key(k));
                }
            }
            serde_json::Value::Array(items) => {
                for v in items {
                    self.record_export_value(v, force_secret);
                }
            }
            _ => {}
        }
    }

    fn record_json(&mut self, value: &serde_json::Value) {
        self.record_export_value(value, false);
    }

    pub fn hide(&self, text: &str) -> String {
        self.redact(text)
    }

    pub fn scrub(&self, text: &str) -> String {
        scrub_text(&self.redact(text))
    }

    pub fn argv(&self, args: &[String]) -> Vec<String> {
        scrub_argv(args)
            .into_iter()
            .map(|s| self.redact(&s))
            .collect()
    }

    pub fn links(&self, links: &[crate::ResolvedLink]) -> Vec<crate::ResolvedLink> {
        links
            .iter()
            .cloned()
            .map(|mut link| {
                link.url = self.scrub(&link.url);
                link.label = self.redact(&link.label);
                link
            })
            .collect()
    }

    pub fn env(&self, map: &BTreeMap<String, String>, reveal: bool) -> BTreeMap<String, String> {
        let mut result = redact_env_map(map, reveal);
        if !reveal {
            for value in result.values_mut() {
                if self.redact(value) != *value {
                    *value = REDACTED.into();
                }
            }
        }
        result
    }

    pub fn hide_json(&self, value: &mut serde_json::Value) {
        match value {
            serde_json::Value::String(s) => *s = self.scrub(s),
            serde_json::Value::Array(items) => {
                for v in items {
                    self.hide_json(v);
                }
            }
            serde_json::Value::Object(obj) => {
                for (key, mut v) in std::mem::take(obj) {
                    self.hide_json(&mut v);
                    obj.insert(self.scrub(&key), v);
                }
            }
            _ => {}
        }
    }

    pub fn error(&self, mut err: crate::RuntreeError) -> crate::RuntreeError {
        err.message = self.scrub(&err.message);
        err.hint = err.hint.map(|s| self.scrub(&s));
        if let Some(details) = &mut err.details {
            for v in details.values_mut() {
                self.hide_json(v);
            }
        }
        err
    }
}

/// Returns whether a secret value is specific enough for unanchored global
/// substring replacement across free text (logs, paths, service names, errors,
/// previews, and non-secret env values).
pub fn is_globally_redactable(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.len() < 8 {
        return false;
    }
    if !trimmed.bytes().any(|b| b.is_ascii_alphanumeric()) {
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

fn expand_all_patterns(raw: &BTreeSet<String>) -> Vec<String> {
    let mut set = BTreeSet::new();
    for secret in raw {
        if set.len() >= MAX_EXPANDED_PATTERNS {
            break;
        }
        expand_single_secret(secret, &mut set);
    }
    set.into_iter().collect()
}

fn push_pattern(set: &mut BTreeSet<String>, p: String) {
    if set.len() < MAX_EXPANDED_PATTERNS && !p.is_empty() {
        set.insert(p);
    }
}

fn expand_single_secret(secret: &str, out: &mut BTreeSet<String>) {
    if !is_globally_redactable(secret) {
        return;
    }

    // 1. Raw, trimmed, and PTY ONLCR (`\r\n` <-> `\n`) variants.
    let mut base_variants = Vec::with_capacity(4);
    base_variants.push(secret.to_owned());
    let trimmed = secret.trim();
    if trimmed != secret && is_globally_redactable(trimmed) {
        base_variants.push(trimmed.to_owned());
    }
    if secret.contains('\n') {
        let lf = secret.replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        if lf != secret && is_globally_redactable(&lf) {
            base_variants.push(lf);
        }
        if crlf != secret && is_globally_redactable(&crlf) {
            base_variants.push(crlf);
        }
    }

    for v in &base_variants {
        push_pattern(out, v.clone());
    }

    let v = secret;
    let allow_heavy = v.len() <= MAX_HEAVY_DERIVE_BYTES;

    // 2. JSON escaping dialects (standard, Go HTML-safe, PHP/Ruby slash, double-JSON).
    if let Ok(json_quoted) = serde_json::to_string(v) {
        let json_inner = &json_quoted[1..json_quoted.len() - 1];
        if json_inner != v {
            push_pattern(out, json_inner.to_owned());
        }
        // Go `encoding/json` default `SetEscapeHTML(true)`
        if json_inner.contains(['<', '>', '&']) {
            let go_json = json_inner
                .replace('<', r"\u003c")
                .replace('>', r"\u003e")
                .replace('&', r"\u0026");
            push_pattern(out, go_json);
        }
        // PHP / Ruby JSON slash escaping
        if json_inner.contains('/') {
            push_pattern(out, json_inner.replace('/', r"\/"));
        }
        // Double-JSON-escaped (JSON inside JSON string)
        if allow_heavy
            && let Ok(double_quoted) = serde_json::to_string(json_inner)
        {
            let double_inner = &double_quoted[1..double_quoted.len() - 1];
            if double_inner != json_inner && double_inner != v {
                push_pattern(out, double_inner.to_owned());
            }
        }
    }

    // 3. URL percent-encoding (4 dialects: form `+`, RFC 3986 `%20`, lowercase `%xx`, double `%25`).
    let form_upper: String = url::form_urlencoded::byte_serialize(v.as_bytes()).collect();
    let rfc3986_upper = rfc3986_encode(v.as_bytes(), false);
    for enc in [&form_upper, &rfc3986_upper] {
        if enc != v {
            push_pattern(out, enc.clone());
            let lower = lowercase_percent_hex(enc);
            if lower != *enc {
                push_pattern(out, lower);
            }
            if allow_heavy && enc.contains('%') {
                let dbl = enc.replace('%', "%25");
                push_pattern(out, dbl.clone());
                let dbl_lower = lowercase_percent_hex(&dbl);
                if dbl_lower != dbl {
                    push_pattern(out, dbl_lower);
                }
            }
        }
    }

    // 4. HTML / XML entity escaping.
    if v.contains(['&', '<', '>', '"', '\'']) {
        let html_39 = escape_html_entities(v, "&#39;");
        push_pattern(out, html_39);
        if v.contains('\'') {
            push_pattern(out, escape_html_entities(v, "&#x27;"));
            push_pattern(out, escape_html_entities(v, "&apos;"));
        }
    }

    // 5. Shell & debug escaping (`sh -x` single-quote, Rust `{:?}`, backslash).
    if v.contains('\'') {
        push_pattern(out, v.replace('\'', r"'\''"));
    }
    let rust_dbg = format!("{v:?}");
    let rust_dbg_inner = &rust_dbg[1..rust_dbg.len() - 1];
    if rust_dbg_inner != v {
        push_pattern(out, rust_dbg_inner.to_owned());
    }
    if v.contains(['\\', '"', '\'', '$', '`', '\n', '\r', '\t']) {
        push_pattern(out, backslash_escape(v));
    }

    // 6. GitHub Actions ADR 0297 3-offset Base64 & Base64URL.
    if allow_heavy {
        for engine in [
            &base64::engine::general_purpose::STANDARD,
            &base64::engine::general_purpose::URL_SAFE,
        ] {
            add_adr0297_base64_variants(v.as_bytes(), engine, out);
        }
    }

    // 7. Hex encoding (lower & upper) strictly for `8..=256` bytes.
    if (8..=256).contains(&v.len()) {
        let (hex_lo, hex_hi) = encode_hex_pair(v.as_bytes());
        push_pattern(out, hex_lo);
        push_pattern(out, hex_hi);
    }
}

fn add_adr0297_base64_variants<E: base64::Engine>(
    bytes: &[u8],
    engine: &E,
    out: &mut BTreeSet<String>,
) {
    // Full padded and unpadded encodings
    let full = engine.encode(bytes);
    if full.len() >= 8 {
        push_pattern(out, full.clone());
    }
    let unpadded = full.trim_end_matches('=');
    if unpadded.len() >= 8 && unpadded != full {
        push_pattern(out, unpadded.to_owned());
    }

    // Shift 0 invariant: strip `=` and 1 volatile trailing char if padded.
    let s0_had_pad = full.ends_with('=');
    let s0 = if s0_had_pad && unpadded.len() > 1 {
        &unpadded[..unpadded.len() - 1]
    } else {
        unpadded
    };
    if s0.len() >= 8 {
        push_pattern(out, s0.to_owned());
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
            push_pattern(out, t1[2..end1].to_owned());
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
            push_pattern(out, t2[3..end2].to_owned());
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

fn percent_decode_utf8(input: &str, form_plus: bool) -> Option<String> {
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
    if !changed {
        return None;
    }
    String::from_utf8(out).ok()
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
        Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)")
            .expect("valid ansi regex")
    });
    ANSI_RE.replace_all(text, "").into_owned()
}

// ============================================================================
// Legacy heuristic helpers — temporarily retained in Commit 2 for workspace
// buildability and deleted in Commit 3 once all callers move to provenance.
// ============================================================================

static SECRET_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[_\-.])(?:secret|token|password|passwd|pwd|api[_-]?key|app[_-]?key|master[_-]?key|secret[_-]?key|auth[_-]?key|hmac[_-]?key|jwt[_-]?key|creds[_-]?(?:key|iv)|private[_-]?key|access[_-]?key|auth|credential|jwt|cookie|session[_-]?key|encryption[_-]?key|signing[_-]?key|webhook)(?:$|[_\-.])",
    )
    .expect("valid secret key regex")
});

static WEBHOOK_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[_\-.])(?:webhook)(?:$|[_\-.])").expect("valid webhook key regex")
});

static NON_SECRET_METADATA_SUFFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[_\-.](?:EXPIRES_IN|EXPIRY|EXPIRATION|TTL|LIFETIME|TIMEOUT|ALGORITHM|ALG|ISSUER|AUDIENCE|HEADER|PREFIX|TYPE|ENABLED|MODE|NAME|PATH|FILE|DIR|URL|HOST|PORT|DOMAIN|ORIGIN|REDIRECT_URI|CALLBACK_URL)$",
    )
    .expect("valid metadata suffix regex")
});

static INLINE_URL_CREDS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([a-zA-Z][a-zA-Z0-9+.-]*://[^/\s:@?#]+:)([^/?#@\s]+)(@)")
        .expect("valid url creds regex")
});

static INLINE_WEBHOOK_URL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(https://(?:hooks\.slack\.com/services/|(?:ptb\.|canary\.)?discord(?:app)?\.com/api/webhooks/))([A-Za-z0-9/_-]+)",
    )
    .expect("valid webhook url regex")
});

static INLINE_KV_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b([A-Z0-9_]*(?:SECRET|TOKEN|PASSWORD|PASSWD|API_KEY|APP_KEY|MASTER_KEY|SECRET_KEY|AUTH_KEY|HMAC_KEY|JWT_KEY|CREDS_KEY|CREDS_IV|PRIVATE_KEY|ACCESS_KEY|AUTH_TOKEN|JWT|WEBHOOK_URL)[A-Z0-9_]*)\s*([=:])\s*(?:"([^"]*)"|'([^']*)'|([^\s,;]+))"#,
    )
    .expect("valid inline kv secret regex")
});

static INLINE_BEARER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(Bearer\s+)([A-Za-z0-9._~+/=-]{8,})").expect("valid bearer regex")
});

static SECRET_OPTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(--(?:[\w-]*[-_])?(?:token|secret|password|passwd|api[-_]?key|app[-_]?key|master[-_]?key|secret[-_]?key|auth[-_]?key|hmac[-_]?key|jwt[-_]?key|creds[-_]?(?:key|iv)|access[-_]?key|credential|auth|cookie))([= \t]+)(?:"[^"]*"|'[^']*'|[^\s;]+)"#)
        .expect("valid secret option regex")
});

pub fn scrub_argv(args: &[String]) -> Vec<String> {
    let mut hide_next = false;
    args.iter()
        .map(|arg| {
            let hidden = hide_next;
            hide_next =
                !hidden && arg.starts_with("--") && !arg.contains(['=', ' ']) && is_secret_key(arg);
            if hidden {
                REDACTED.into()
            } else {
                scrub_text(arg)
            }
        })
        .collect()
}

static INLINE_KNOWN_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:sk-[A-Za-z0-9_-]{16,}|(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|(?:AKIA|ASIA)[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35})\b",
    )
    .expect("valid token regex")
});

fn normalize_camel_boundaries(key: &str) -> std::borrow::Cow<'_, str> {
    let chars: Vec<char> = key.chars().collect();
    let mut needs_split = false;
    for i in 1..chars.len() {
        let prev = chars[i - 1];
        let curr = chars[i];
        let next = chars.get(i + 1).copied();
        if ((prev.is_ascii_lowercase() || prev.is_ascii_digit()) && curr.is_ascii_uppercase())
            || (prev.is_ascii_uppercase()
                && curr.is_ascii_uppercase()
                && next.is_some_and(|n| n.is_ascii_lowercase()))
        {
            needs_split = true;
            break;
        }
    }
    if !needs_split {
        return std::borrow::Cow::Borrowed(key);
    }
    let mut out = String::with_capacity(key.len() + 4);
    for (i, &curr) in chars.iter().enumerate() {
        if i > 0 {
            let prev = chars[i - 1];
            let next = chars.get(i + 1).copied();
            if ((prev.is_ascii_lowercase() || prev.is_ascii_digit()) && curr.is_ascii_uppercase())
                || (prev.is_ascii_uppercase()
                    && curr.is_ascii_uppercase()
                    && next.is_some_and(|n| n.is_ascii_lowercase()))
            {
                out.push('_');
            }
        }
        out.push(curr);
    }
    std::borrow::Cow::Owned(out)
}

pub fn is_secret_key(key: &str) -> bool {
    let normalized = normalize_camel_boundaries(key);
    let target = normalized.as_ref();
    if WEBHOOK_KEY_RE.is_match(target) {
        return true;
    }
    SECRET_KEY_RE.is_match(target) && !NON_SECRET_METADATA_SUFFIX_RE.is_match(target)
}

pub fn scrub_text(input: &str) -> String {
    let s1 = INLINE_URL_CREDS_RE.replace_all(input, format!("$1{REDACTED}$3"));
    let s2 = INLINE_WEBHOOK_URL_RE.replace_all(&s1, format!("$1{REDACTED}"));
    let s3 = INLINE_BEARER_RE.replace_all(&s2, format!("$1{REDACTED}"));
    let s4 = INLINE_KNOWN_TOKEN_RE.replace_all(&s3, REDACTED);
    let s5 = INLINE_KV_SECRET_RE.replace_all(&s4, |caps: &regex::Captures<'_>| {
        let key = &caps[1];
        if NON_SECRET_METADATA_SUFFIX_RE.is_match(key) && !WEBHOOK_KEY_RE.is_match(key) {
            caps[0].to_string()
        } else {
            format!("{key}{}{REDACTED}", &caps[2])
        }
    });
    SECRET_OPTION_RE
        .replace_all(&s5, format!("$1$2{REDACTED}"))
        .into_owned()
}

pub fn redact_env_map(env: &BTreeMap<String, String>, reveal: bool) -> BTreeMap<String, String> {
    if reveal {
        return env.clone();
    }
    env.iter()
        .map(|(k, v)| {
            if v.trim().is_empty() {
                (k.clone(), v.clone())
            } else if is_secret_key(k) {
                (k.clone(), REDACTED.to_string())
            } else {
                (k.clone(), scrub_text(v))
            }
        })
        .collect()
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
                sv.redact(&format!("Authorization: Basic {b64_std}")).contains(REDACTED),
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
        assert_eq!(sv.redact("plain=Decoded_Secr3t_99"), format!("plain={REDACTED}"));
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
}
