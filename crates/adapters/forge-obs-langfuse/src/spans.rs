//! In-memory GenAI span projection for tests and OTLP attribute mapping.

use forge_obs::Redactor;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// One recorded span ready for OTLP / Langfuse.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedSpan {
    pub name: String,
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub attributes: BTreeMap<String, Value>,
}

/// Builds nested Agent → model/tool/guardrail spans with GenAI + `forge.*` attrs.
#[derive(Debug, Clone)]
pub struct GenAiSpanBuilder {
    redactor: Redactor,
    trace_id: String,
    next_span: u64,
}

impl GenAiSpanBuilder {
    pub fn new(trace_id: impl Into<String>, redactor: Redactor) -> Self {
        Self {
            redactor,
            trace_id: trace_id.into(),
            next_span: 1,
        }
    }

    fn alloc_span_id(&mut self) -> String {
        let id = format!("span-{:04}", self.next_span);
        self.next_span += 1;
        id
    }

    pub fn agent_run(
        &mut self,
        run_id: &str,
        model_name: &str,
        usage_input: u64,
        usage_output: u64,
        prompt: Option<&str>,
        api_key: Option<&str>,
    ) -> Vec<RecordedSpan> {
        let run_span_id = self.alloc_span_id();
        let mut run_attrs = Map::new();
        run_attrs.insert("gen_ai.operation.name".into(), json!("invoke_agent"));
        run_attrs.insert("gen_ai.system".into(), json!("forge"));
        run_attrs.insert("forge.run_id".into(), json!(run_id));
        run_attrs.insert("forge.span_kind".into(), json!("agent_run"));
        if let Some(key) = api_key {
            run_attrs.insert("api_key".into(), json!(key));
        }
        if let Some(p) = prompt {
            run_attrs.insert("prompt".into(), json!(p));
        }
        let run = RecordedSpan {
            name: "forge.agent.run".into(),
            trace_id: self.trace_id.clone(),
            span_id: run_span_id.clone(),
            parent_span_id: None,
            attributes: attrs_map(self.redactor.redact_value(&Value::Object(run_attrs))),
        };

        let model_span_id = self.alloc_span_id();
        let mut model_attrs = Map::new();
        model_attrs.insert("gen_ai.operation.name".into(), json!("chat"));
        model_attrs.insert("gen_ai.request.model".into(), json!(model_name));
        model_attrs.insert("gen_ai.usage.input_tokens".into(), json!(usage_input));
        model_attrs.insert("gen_ai.usage.output_tokens".into(), json!(usage_output));
        model_attrs.insert("forge.run_id".into(), json!(run_id));
        model_attrs.insert("forge.span_kind".into(), json!("model"));
        if let Some(p) = prompt {
            model_attrs.insert("prompt".into(), json!(p));
            model_attrs.insert("messages".into(), json!([{"role":"user","content":p}]));
        }
        let model = RecordedSpan {
            name: "forge.agent.model".into(),
            trace_id: self.trace_id.clone(),
            span_id: model_span_id.clone(),
            parent_span_id: Some(run_span_id.clone()),
            attributes: attrs_map(self.redactor.redact_value(&Value::Object(model_attrs))),
        };

        let tool_span_id = self.alloc_span_id();
        let mut tool_attrs = Map::new();
        tool_attrs.insert("gen_ai.operation.name".into(), json!("execute_tool"));
        tool_attrs.insert("gen_ai.tool.name".into(), json!("echo"));
        tool_attrs.insert("forge.run_id".into(), json!(run_id));
        tool_attrs.insert("forge.span_kind".into(), json!("tool"));
        tool_attrs.insert("tool_input".into(), json!({"x": 1}));
        tool_attrs.insert("tool_output".into(), json!("ok"));
        let tool = RecordedSpan {
            name: "forge.agent.tool".into(),
            trace_id: self.trace_id.clone(),
            span_id: tool_span_id,
            parent_span_id: Some(run_span_id.clone()),
            attributes: attrs_map(self.redactor.redact_value(&Value::Object(tool_attrs))),
        };

        let guard_span_id = self.alloc_span_id();
        let mut guard_attrs = Map::new();
        guard_attrs.insert("forge.span_kind".into(), json!("guardrail"));
        guard_attrs.insert("forge.guardrail.kind".into(), json!("deny_substring"));
        guard_attrs.insert("forge.run_id".into(), json!(run_id));
        guard_attrs.insert("forge.guardrail.passed".into(), json!(true));
        let guardrail = RecordedSpan {
            name: "forge.agent.guardrail".into(),
            trace_id: self.trace_id.clone(),
            span_id: guard_span_id,
            parent_span_id: Some(run_span_id),
            attributes: attrs_map(self.redactor.redact_value(&Value::Object(guard_attrs))),
        };

        vec![run, model, tool, guardrail]
    }
}

fn attrs_map(value: Value) -> BTreeMap<String, Value> {
    match value {
        Value::Object(map) => map.into_iter().collect(),
        other => {
            let mut m = BTreeMap::new();
            m.insert("value".into(), other);
            m
        }
    }
}
