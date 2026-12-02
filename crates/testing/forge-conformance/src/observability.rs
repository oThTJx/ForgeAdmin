//! Observability / Langfuse OTLP attribute conformance.

use crate::ConformanceReport;
use forge_obs_langfuse::{export_sample_spans, install_langfuse_otlp, LangfuseOtlpConfig};

/// Redaction + GenAI relationship checks (in-memory span projection).
pub fn run_observability_conformance(adapter_name: &str) -> ConformanceReport {
    let mut report = ConformanceReport::new("observability", adapter_name);

    let cfg = LangfuseOtlpConfig::new("http://127.0.0.1:4317", "pk", "sk")
        .with_secret_field("api_key")
        .trace_content(false);

    let install = install_langfuse_otlp(cfg.clone());
    report.check(
        "install_config",
        install.is_ok(),
        format!("{install:?}"),
    );

    let spans = export_sample_spans(&cfg, "conf-obs");
    report.check(
        "span_count",
        spans.len() == 4,
        format!("len={}", spans.len()),
    );

    let run = spans.first();
    let children_ok = run.is_some_and(|r| {
        spans.iter().skip(1).all(|s| s.parent_span_id.as_deref() == Some(r.span_id.as_str()))
    });
    report.check("parent_child", children_ok, "agent→model/tool/guardrail");

    let model = spans.iter().find(|s| s.name == "forge.agent.model");
    let usage_ok = model.is_some_and(|m| {
        m.attributes
            .get("gen_ai.usage.input_tokens")
            .and_then(|v| v.as_u64())
            == Some(12)
            && m.attributes
                .get("gen_ai.request.model")
                .and_then(|v| v.as_str())
                == Some("gpt-test")
    });
    report.check("genai_usage_model", usage_ok, format!("{model:?}"));

    let same_trace = spans
        .windows(2)
        .all(|w| w[0].trace_id == w[1].trace_id);
    report.check("trace_propagation", same_trace, spans[0].trace_id.clone());

    let redacted = spans[0]
        .attributes
        .get("api_key")
        .and_then(|v| v.as_str())
        == Some("[REDACTED]");
    report.check("secret_redaction", redacted, format!("{:?}", spans[0].attributes.get("api_key")));

    let content_omitted = spans.iter().all(|s| {
        !s.attributes.contains_key("prompt")
            && !s.attributes.contains_key("tool_input")
            && !s.attributes.contains_key("tool_output")
    });
    report.check("content_omitted", content_omitted, "trace_content=false");

    // Redactor is accessible via forge-obs for hosts wiring TraceSink.
    let _ = forge_obs::Redactor::new();
    report.check("forge_obs_redactor", true, "Redactor::new");

    report
}
