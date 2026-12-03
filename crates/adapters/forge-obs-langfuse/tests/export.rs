//! Langfuse/OTLP attribute export tests (Plan 05 Task 10).

use forge_obs_langfuse::{export_sample_spans, install_langfuse_otlp, LangfuseOtlpConfig};

fn config() -> LangfuseOtlpConfig {
    LangfuseOtlpConfig::new("http://127.0.0.1:4317", "pk-test", "sk-test")
        .with_secret_field("custom_secret")
        .trace_content(false)
}

#[tokio::test(flavor = "multi_thread")]
async fn install_validates_config() {
    assert!(install_langfuse_otlp(config()).is_ok());
    assert!(install_langfuse_otlp(LangfuseOtlpConfig::new("", "pk", "sk")).is_err());
}

#[test]
fn run_model_tool_guardrail_relationships() {
    let spans = export_sample_spans(&config(), "run-1");
    assert_eq!(spans.len(), 4);
    let run = &spans[0];
    assert_eq!(run.name, "forge.agent.run");
    assert!(run.parent_span_id.is_none());

    let children: Vec<_> = spans
        .iter()
        .skip(1)
        .map(|s| (s.name.as_str(), s.parent_span_id.as_deref()))
        .collect();
    assert!(children
        .iter()
        .all(|(_, p)| *p == Some(run.span_id.as_str())));
    assert!(children.iter().any(|(n, _)| *n == "forge.agent.model"));
    assert!(children.iter().any(|(n, _)| *n == "forge.agent.tool"));
    assert!(children.iter().any(|(n, _)| *n == "forge.agent.guardrail"));

    for span in &spans {
        assert_eq!(span.trace_id, "trace-run-1");
        assert_eq!(
            span.attributes.get("forge.run_id").and_then(|v| v.as_str()),
            Some("run-1")
        );
    }
}

#[test]
fn token_usage_and_model_metadata() {
    let spans = export_sample_spans(&config(), "run-2");
    let model = spans
        .iter()
        .find(|s| s.name == "forge.agent.model")
        .expect("model");
    assert_eq!(
        model
            .attributes
            .get("gen_ai.request.model")
            .and_then(|v| v.as_str()),
        Some("gpt-test")
    );
    assert_eq!(
        model
            .attributes
            .get("gen_ai.usage.input_tokens")
            .and_then(|v| v.as_u64()),
        Some(12)
    );
    assert_eq!(
        model
            .attributes
            .get("gen_ai.usage.output_tokens")
            .and_then(|v| v.as_u64()),
        Some(4)
    );
    assert_eq!(
        model
            .attributes
            .get("gen_ai.operation.name")
            .and_then(|v| v.as_str()),
        Some("chat")
    );
}

#[test]
fn trace_and_span_propagation() {
    let spans = export_sample_spans(&config(), "run-3");
    let trace = &spans[0].trace_id;
    assert!(!trace.is_empty());
    assert!(spans.iter().all(|s| s.trace_id == *trace));
    let ids: Vec<_> = spans.iter().map(|s| s.span_id.as_str()).collect();
    let unique: std::collections::BTreeSet<_> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len(), "span ids must be unique");
}

#[test]
fn configured_secret_fields_are_redacted() {
    let mut cfg = config();
    cfg.secret_fields.push("api_key".into());
    let spans = export_sample_spans(&cfg, "run-4");
    let run = &spans[0];
    assert_eq!(
        run.attributes.get("api_key").and_then(|v| v.as_str()),
        Some("[REDACTED]")
    );
}

#[test]
fn prompt_and_tool_content_omitted_by_default() {
    let spans = export_sample_spans(&config(), "run-5");
    for span in &spans {
        assert!(
            !span.attributes.contains_key("prompt"),
            "{} should omit prompt",
            span.name
        );
        assert!(!span.attributes.contains_key("messages"));
        assert!(!span.attributes.contains_key("tool_input"));
        assert!(!span.attributes.contains_key("tool_output"));
    }

    let with_content =
        LangfuseOtlpConfig::new("http://127.0.0.1:4317", "pk", "sk").trace_content(true);
    let spans = export_sample_spans(&with_content, "run-6");
    let model = spans
        .iter()
        .find(|s| s.name == "forge.agent.model")
        .unwrap();
    assert!(model.attributes.contains_key("prompt"));
    let tool = spans.iter().find(|s| s.name == "forge.agent.tool").unwrap();
    assert!(tool.attributes.contains_key("tool_input"));
}
