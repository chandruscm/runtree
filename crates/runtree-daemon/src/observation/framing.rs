use chrono::Utc;
use serde_json::{Map, Value};
use std::time::Instant;

use runtree_protocol::{SensitiveValues, StreamingRedactor};

use super::{EventClock, LogPayload, StoredLogEntry};

const MAX_FRAMING_LINE_CHARS: usize = 65_536;
const MAX_JSON_LINE_BYTES: usize = 65_536;

/// Stateful per-pane PTY byte-to-logical-line processor.
///
/// Uses `vte 0.15` to strip ANSI/CSI/OSC control sequences without 80/100-column wrapping,
/// settles `\r` progress overwrites and `ESC[K` line erasures, redacts provenance secrets via
/// `StreamingRedactor` and `redact_json_value`, and detects valid single-line `{...}` JSON
/// objects natively without normalizing framework keys or inferring severity.
pub struct LineFramingProcessor {
    parser: vte::Parser,
    performer: LinePerformer,
    redactor: StreamingRedactor,
    sensitive: SensitiveValues,
    pending_text: String,
    service: String,
    pane: String,
    pane_id: String,
    generation: u32,
}

#[derive(Default)]
struct LinePerformer {
    line: Vec<char>,
    cursor: usize,
    truncated: bool,
    completed: Vec<(String, bool)>,
}

impl LinePerformer {
    fn take_completed(&mut self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.completed)
    }

    fn flush_current(&mut self) -> Option<(String, bool)> {
        if self.line.is_empty() {
            self.truncated = false;
            return None;
        }
        let s: String = self.line.drain(..).collect();
        let was_truncated = self.truncated;
        self.cursor = 0;
        self.truncated = false;
        Some((s, was_truncated))
    }
}

impl vte::Perform for LinePerformer {
    fn print(&mut self, c: char) {
        if self.cursor < self.line.len() {
            self.line[self.cursor] = c;
            self.cursor += 1;
        } else if self.line.len() < MAX_FRAMING_LINE_CHARS {
            self.line.push(c);
            self.cursor = self.line.len();
        } else {
            self.truncated = true;
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            b'\r' => {
                self.cursor = 0;
            }
            b'\n' => {
                let s: String = self.line.drain(..).collect();
                let was_truncated = self.truncated;
                self.cursor = 0;
                self.truncated = false;
                self.completed.push((s, was_truncated));
            }
            b'\x08' => {
                self.cursor = self.cursor.saturating_sub(1);
            }
            b'\t' => {
                self.print('\t');
            }
            _ => {}
        }
    }

    fn csi_dispatch(
        &mut self,
        params: &vte::Params,
        intermediates: &[u8],
        ignore: bool,
        action: char,
    ) {
        if ignore || !intermediates.is_empty() {
            return;
        }
        match action {
            // Erase in Line (EL): 0 = cursor to end, 1 = start to cursor (inclusive), 2 = entire line
            'K' => {
                let mode = params
                    .iter()
                    .next()
                    .and_then(|p| p.first().copied())
                    .unwrap_or(0);
                match mode {
                    0 => {
                        self.line.truncate(self.cursor);
                    }
                    1 => {
                        let end = self.cursor.saturating_add(1).min(self.line.len());
                        for ch in &mut self.line[..end] {
                            *ch = ' ';
                        }
                    }
                    2 => {
                        self.line.clear();
                        self.cursor = 0;
                        self.truncated = false;
                    }
                    _ => {}
                }
            }
            // Cursor Horizontal Absolute (CHA) / Cursor Backward (CUB) / Cursor Forward (CUF)
            'G' => {
                let col = params
                    .iter()
                    .next()
                    .and_then(|p| p.first().copied())
                    .unwrap_or(1)
                    .saturating_sub(1) as usize;
                self.cursor = col.min(self.line.len());
            }
            'D' => {
                let n = params
                    .iter()
                    .next()
                    .and_then(|p| p.first().copied())
                    .unwrap_or(1)
                    .max(1) as usize;
                self.cursor = self.cursor.saturating_sub(n);
            }
            'C' => {
                let n = params
                    .iter()
                    .next()
                    .and_then(|p| p.first().copied())
                    .unwrap_or(1)
                    .max(1) as usize;
                self.cursor = (self.cursor + n).min(self.line.len());
            }
            _ => {}
        }
    }
}

impl LineFramingProcessor {
    pub fn new(
        sensitive: SensitiveValues,
        service: String,
        pane: String,
        pane_id: String,
        generation: u32,
    ) -> Self {
        let redactor = sensitive.streaming_redactor();
        Self {
            parser: vte::Parser::new(),
            performer: LinePerformer::default(),
            redactor,
            sensitive,
            pending_text: String::new(),
            service,
            pane,
            pane_id,
            generation,
        }
    }

    pub fn set_generation(&mut self, generation: u32) {
        self.generation = generation;
    }

    pub fn push(&mut self, bytes: &[u8], clock: &EventClock) -> Vec<StoredLogEntry> {
        self.parser.advance(&mut self.performer, bytes);
        let completed = self.performer.take_completed();
        let mut out = Vec::new();
        for (raw_line, truncated) in completed {
            self.process_logical_line(raw_line, truncated, clock, &mut out);
        }
        out
    }

    pub fn finish(&mut self, clock: &EventClock) -> Vec<StoredLogEntry> {
        let mut out = Vec::new();
        if let Some((tail, truncated)) = self.performer.flush_current() {
            self.process_logical_line(tail, truncated, clock, &mut out);
        }
        self.redactor.finish_utf8(&mut self.pending_text);
        self.drain_pending_text(clock, true, &mut out);
        self.parser = vte::Parser::new();
        self.redactor = self.sensitive.streaming_redactor();
        out
    }

    /// Returns a redacted snapshot of any unfinished line currently in the framing buffer
    /// (without consuming it), withholding any active secret prefix so partial PTY writes
    /// cannot leak secrets before completion.
    pub fn peek_pending_line(&self) -> Option<String> {
        if self.performer.line.is_empty() || self.redactor.has_pending() {
            return None;
        }
        let s: String = self.performer.line.iter().collect();
        let trimmed = s.trim_end_matches('\r');
        if trimmed.is_empty() {
            return None;
        }
        if self.sensitive.is_empty() {
            return Some(trimmed.to_owned());
        }
        let mut r = self.sensitive.streaming_redactor();
        let mut safe = String::new();
        r.push_utf8(trimmed.as_bytes(), &mut safe);
        (!safe.is_empty()).then_some(safe)
    }

    fn process_logical_line(
        &mut self,
        raw_line: String,
        truncated: bool,
        clock: &EventClock,
        out: &mut Vec<StoredLogEntry>,
    ) {
        if truncated && !self.sensitive.is_empty() {
            // Flush prior multiline prefix, then stream the truncated line WITHOUT `finish_utf8`
            // so any secret straddling `MAX_FRAMING_LINE_CHARS` is withheld rather than leaked.
            self.redactor.finish_utf8(&mut self.pending_text);
            self.drain_pending_text(clock, true, out);
            self.redactor = self.sensitive.streaming_redactor();

            let mut line_redactor = self.sensitive.streaming_redactor();
            let mut safe = String::new();
            line_redactor.push_utf8(raw_line.as_bytes(), &mut safe);
            let line = safe.trim_end_matches('\r').to_string();
            out.push(self.make_entry(clock, LogPayload::Text(line)));
            return;
        }

        let trimmed = raw_line.trim();
        if !truncated
            && trimmed.starts_with('{')
            && trimmed.ends_with('}')
            && trimmed.len() <= MAX_JSON_LINE_BYTES
            && let Ok(map) = serde_json::from_str::<Map<String, Value>>(trimmed)
        {
            // Flush any held multiline text prefix before emitting an independent JSON object.
            self.redactor.finish_utf8(&mut self.pending_text);
            self.drain_pending_text(clock, true, out);
            self.redactor = self.sensitive.streaming_redactor();

            let mut obj = Value::Object(map);
            let mutated = self.sensitive.redact_json_value(&mut obj);
            // Also verify the serialized JSON itself does not match a provenance secret
            // (e.g. a whole JSON-object secret whose leaf strings are < 8 chars).
            let whole_json_matched = if self.sensitive.is_empty() {
                false
            } else if !mutated {
                self.sensitive.redact(trimmed) != trimmed
            } else if let Ok(serialized) = serde_json::to_string(&obj) {
                self.sensitive.redact(&serialized) != serialized
            } else {
                false
            };
            if !whole_json_matched
                && let Value::Object(redacted_map) = obj
            {
                out.push(self.make_entry(clock, LogPayload::Json(redacted_map)));
                return;
            }
        }

        let mut chunk = raw_line;
        chunk.push('\n');
        self.redactor
            .push_utf8(chunk.as_bytes(), &mut self.pending_text);
        self.drain_pending_text(clock, false, out);
    }

    fn drain_pending_text(
        &mut self,
        clock: &EventClock,
        flush_remainder: bool,
        out: &mut Vec<StoredLogEntry>,
    ) {
        while let Some(pos) = self.pending_text.find('\n') {
            let line = self.pending_text[..pos].trim_end_matches('\r').to_string();
            self.pending_text.drain(..=pos);
            out.push(self.make_entry(clock, LogPayload::Text(line)));
        }
        if flush_remainder && !self.pending_text.is_empty() {
            let rem = std::mem::take(&mut self.pending_text);
            let line = rem.trim_end_matches('\r').to_string();
            if !line.is_empty() {
                out.push(self.make_entry(clock, LogPayload::Text(line)));
            }
        }
    }

    fn make_entry(&self, clock: &EventClock, payload: LogPayload) -> StoredLogEntry {
        let approx_bytes = payload.approx_bytes();
        StoredLogEntry {
            seq: clock.next(),
            ts_ms: Utc::now().timestamp_millis(),
            instant: Instant::now(),
            service: self.service.clone(),
            pane: self.pane.clone(),
            pane_id: self.pane_id.clone(),
            generation: self.generation,
            approx_bytes,
            payload,
        }
    }
}
