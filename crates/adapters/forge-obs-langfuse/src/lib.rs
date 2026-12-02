//! Langfuse integration via standard OTLP (Plan 05 Task 10).
//!
//! Does **not** embed Langfuse's ingestion database or product UI. Spans use
//! OpenTelemetry GenAI semantic conventions plus Forge-specific `forge.*`
//! attributes. Secrets and prompt/tool content follow [`forge_obs::Redactor`].

mod config;
mod spans;

pub use config::LangfuseOtlpConfig;
pub use spans::{GenAiSpanBuilder, RecordedSpan};

use forge_obs::ObsError;

/// Install OTLP export aimed at Langfuse's OTLP intake.
///
/// Without the `otel` feature this validates config and returns Ok after a
/// dry-run attribute build (hosts enable `otel` in production).
pub fn install_langfuse_otlp(config: LangfuseOtlpConfig) -> Result<(), ObsError> {
    if config.endpoint.trim().is_empty() {
        return Err(ObsError::Message("langfuse endpoint required".into()));
    }
    if config.public_key.trim().is_empty() || config.secret_key.trim().is_empty() {
        return Err(ObsError::Message("langfuse keys required".into()));
    }

    // Ensure redaction policy is constructible before wiring exporters.
    let _ = config.redactor();

    #[cfg(feature = "otel")]
    {
        // Langfuse authenticates OTLP with basic auth (public:secret). The
        // underlying forge-obs installer currently takes an endpoint string;
        // hosts that need auth headers should terminate TLS at a sidecar or
        // extend forge-obs once OTLP metadata injection is Stable.
        forge_obs::install_otlp(&config.endpoint)?;
    }

    #[cfg(not(feature = "otel"))]
    {
        let _ = config;
    }

    Ok(())
}

/// Build a representative in-memory GenAI span tree for conformance tests.
pub fn export_sample_spans(config: &LangfuseOtlpConfig, run_id: &str) -> Vec<RecordedSpan> {
    let mut builder = GenAiSpanBuilder::new(format!("trace-{run_id}"), config.redactor());
    builder.agent_run(
        run_id,
        "gpt-test",
        12,
        4,
        Some("secret user prompt"),
        Some("sk-live-should-redact"),
    )
}
