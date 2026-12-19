use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

/// Semantic exit codes used across all `runtree` CLI commands so humans,
/// shell scripts, and coding agents can branch reliably without parsing text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(i32)]
pub enum ExitCode {
    Ok = 0,
    GeneralError = 1,
    InvalidArgs = 2,
    NotFound = 3,
    ConfirmationRequired = 4,
    Conflict = 5,
    ReadyTimeout = 6,
    ServiceExited = 7,
}

impl ExitCode {
    pub fn as_i32(self) -> i32 {
        self as i32
    }
}

/// Structured domain error emitted cleanly in both human-readable stderr
/// formatting and non-TTY/JSON error envelopes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntreeError {
    pub code: String,
    pub message: String,
    pub exit_code: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<BTreeMap<String, Value>>,
}

impl RuntreeError {
    /// Render the same bounded diagnostic context in the CLI and TUI.
    pub fn diagnostic_output(&self) -> String {
        let Some(details) = &self.details else {
            return String::new();
        };
        let mut sections = Vec::new();
        for (field, label) in [("recentLogs", "Recent Logs"), ("output", "Task Output")] {
            if let Some(Value::String(text)) = details.get(field)
                && !text.trim().is_empty()
            {
                sections.push(format!("--- {label} ---\n{text}"));
            }
        }
        if let Some(Value::Object(services)) = details.get("serviceLogs") {
            for (id, excerpt) in services {
                if let Some(lines) = excerpt["recentLogs"].as_array() {
                    let text = lines
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !text.is_empty() {
                        sections.push(format!("--- {id} ---\n{text}"));
                    }
                }
            }
        }
        sections.join("\n")
    }

    pub fn new(code: impl Into<String>, message: impl Into<String>, exit_code: ExitCode) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            exit_code: exit_code.as_i32(),
            hint: None,
            details: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_details(mut self, details: BTreeMap<String, Value>) -> Self {
        self.details = Some(details);
        self
    }

    pub fn with_detail(mut self, key: impl Into<String>, value: Value) -> Self {
        self.details
            .get_or_insert_with(BTreeMap::new)
            .insert(key.into(), value);
        self
    }
}

impl fmt::Display for RuntreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for RuntreeError {}

pub type RuntreeResult<T> = Result<T, RuntreeError>;
