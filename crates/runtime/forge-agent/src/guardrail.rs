//! Input / output / tool guardrails.

use crate::error::{AgentError, AgentResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardrailKind {
    Input,
    Output,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuardrailResult {
    pub kind: GuardrailKind,
    pub name: String,
    pub allowed: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub redacted: Option<Value>,
}

pub trait Guardrail: Send + Sync {
    fn name(&self) -> &str;
    fn kind(&self) -> GuardrailKind;
    fn check(&self, value: &Value) -> GuardrailResult;
}

/// Blocks payloads containing any configured substring.
///
/// Matching is Unicode-case-folded (documented normalization). Empty needles
/// are rejected at construction time via [`DenySubstring::try_new`].
pub struct DenySubstring {
    pub name: String,
    pub kind: GuardrailKind,
    pub needle: String,
}

impl DenySubstring {
    pub fn try_new(
        name: impl Into<String>,
        kind: GuardrailKind,
        needle: impl Into<String>,
    ) -> Result<Self, AgentError> {
        let needle = needle.into();
        if needle.trim().is_empty() {
            return Err(AgentError::Message(
                "DenySubstring needle must be non-empty".into(),
            ));
        }
        Ok(Self {
            name: name.into(),
            kind,
            needle,
        })
    }
}

impl Guardrail for DenySubstring {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> GuardrailKind {
        self.kind
    }

    fn check(&self, value: &Value) -> GuardrailResult {
        let raw = value.to_string().to_lowercase();
        let needle = self.needle.to_lowercase();
        if raw.contains(&needle) {
            GuardrailResult {
                kind: self.kind,
                name: self.name.clone(),
                allowed: false,
                reason: Some(format!("contains forbidden `{}`", self.needle)),
                redacted: None,
            }
        } else {
            GuardrailResult {
                kind: self.kind,
                name: self.name.clone(),
                allowed: true,
                reason: None,
                redacted: None,
            }
        }
    }
}

/// Bundled input/output/tool guardrails for a run.
#[derive(Default)]
pub struct GuardrailSet {
    pub input: Vec<Box<dyn Guardrail>>,
    pub output: Vec<Box<dyn Guardrail>>,
    pub tool: Vec<Box<dyn Guardrail>>,
}

/// Wrap untrusted tool/KB/MCP content so it cannot be mistaken for instructions.
pub fn wrap_untrusted(kind: &str, value: &Value) -> String {
    let encoded = serde_json::to_string(value).unwrap_or_else(|_| value.to_string());
    let cleaned: String = encoded
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    format!("[UNTRUSTED {kind}] {cleaned} [/UNTRUSTED]")
}

/// Redacts matching keys from JSON objects recursively.
pub struct RedactKeys {
    pub name: String,
    pub keys: Vec<String>,
}

impl Guardrail for RedactKeys {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> GuardrailKind {
        GuardrailKind::Output
    }

    fn check(&self, value: &Value) -> GuardrailResult {
        let redacted = redact(value, &self.keys);
        GuardrailResult {
            kind: GuardrailKind::Output,
            name: self.name.clone(),
            allowed: true,
            reason: None,
            redacted: Some(redacted),
        }
    }
}

fn redact(value: &Value, keys: &[String]) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                if keys.iter().any(|x| x == k) {
                    out.insert(k.clone(), Value::String("[REDACTED]".into()));
                } else {
                    out.insert(k.clone(), redact(v, keys));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| redact(v, keys)).collect()),
        other => other.clone(),
    }
}

pub fn enforce(
    guardrails: &[Box<dyn Guardrail>],
    value: &Value,
) -> AgentResult<Vec<GuardrailResult>> {
    let mut results = Vec::new();
    for g in guardrails {
        let r = g.check(value);
        if !r.allowed {
            return Err(AgentError::Message(format!(
                "guardrail {}: {}",
                r.name,
                r.reason.unwrap_or_else(|| "denied".into())
            )));
        }
        results.push(r);
    }
    Ok(results)
}
