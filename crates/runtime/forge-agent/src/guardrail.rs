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

/// Blocks payloads containing any configured substring (case-sensitive).
pub struct DenySubstring {
    pub name: String,
    pub kind: GuardrailKind,
    pub needle: String,
}

impl Guardrail for DenySubstring {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> GuardrailKind {
        self.kind
    }

    fn check(&self, value: &Value) -> GuardrailResult {
        let raw = value.to_string();
        if raw.contains(&self.needle) {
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
