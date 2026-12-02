//! Field redaction for traces and exported attributes.

use serde_json::{Map, Value};
use std::collections::BTreeSet;

const DEFAULT_SECRET_KEYS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "api_key",
    "apikey",
    "authorization",
    "cookie",
    "set-cookie",
    "access_token",
    "refresh_token",
    "private_key",
];

/// Redacts secrets and optionally omits prompt/tool content from payloads.
#[derive(Debug, Clone)]
pub struct Redactor {
    secret_fields: BTreeSet<String>,
    trace_content: bool,
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new()
    }
}

impl Redactor {
    pub fn new() -> Self {
        Self {
            secret_fields: DEFAULT_SECRET_KEYS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            trace_content: true,
        }
    }

    pub fn with_secret_field(mut self, field: impl Into<String>) -> Self {
        self.secret_fields.insert(field.into().to_ascii_lowercase());
        self
    }

    /// When false, `prompt` / `messages` / `tool_input` / `tool_output` are omitted.
    pub fn trace_content(mut self, yes: bool) -> Self {
        self.trace_content = yes;
        self
    }

    pub fn redact_value(&self, value: &Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(self.redact_object(map)),
            Value::Array(items) => {
                Value::Array(items.iter().map(|v| self.redact_value(v)).collect())
            }
            other => other.clone(),
        }
    }

    fn redact_object(&self, map: &Map<String, Value>) -> Map<String, Value> {
        let mut out = Map::new();
        for (key, value) in map {
            let lower = key.to_ascii_lowercase();
            if self.secret_fields.contains(&lower) {
                out.insert(key.clone(), Value::String("[REDACTED]".into()));
                continue;
            }
            if !self.trace_content && is_content_key(&lower) {
                continue;
            }
            out.insert(key.clone(), self.redact_value(value));
        }
        out
    }
}

fn is_content_key(lower: &str) -> bool {
    matches!(
        lower,
        "prompt"
            | "messages"
            | "content"
            | "tool_input"
            | "tool_output"
            | "input_text"
            | "output_text"
    )
}
