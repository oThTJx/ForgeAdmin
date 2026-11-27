//! Observability adapters (ADR-001).
//!
//! Runtimes emit via [`tracing`] (see `forge_web::TracingAccessLog`). This crate
//! installs subscribers; OTel/Langfuse stay **external** — only an optional OTLP
//! bridge lives here.

use std::fmt;

/// Stable span shape for custom exporters (not OTel SDK types).
#[derive(Debug, Clone)]
pub struct ObsSpan {
    pub name: String,
    pub kind: ObsSpanKind,
    pub attributes: Vec<(String, String)>,
    pub status_code: Option<u16>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObsSpanKind {
    Http,
    Internal,
    Audit,
}

/// Pluggable exporter contract — apps may map to OTel / Langfuse / file.
pub trait ObsExporter: Send + Sync {
    fn export_span(&self, span: ObsSpan);
}

/// Emits spans as `tracing` events (default bridge into OTLP when installed).
#[derive(Debug, Default)]
pub struct TracingExporter;

impl ObsExporter for TracingExporter {
    fn export_span(&self, span: ObsSpan) {
        let kind = match span.kind {
            ObsSpanKind::Http => "http",
            ObsSpanKind::Internal => "internal",
            ObsSpanKind::Audit => "audit",
        };
        tracing::info!(
            span.name = %span.name,
            span.kind = kind,
            status_code = span.status_code,
            duration_ms = span.duration_ms,
            attrs = ?span.attributes,
            "obs.span"
        );
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ObsError {
    #[error("{0}")]
    Message(String),
}

impl ObsError {
    #[cfg(feature = "otel")]
    fn msg(s: impl Into<String>) -> Self {
        Self::Message(s.into())
    }
}

impl fmt::Display for ObsSpanKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http => write!(f, "http"),
            Self::Internal => write!(f, "internal"),
            Self::Audit => write!(f, "audit"),
        }
    }
}

/// Install a stdout/stderr `tracing` subscriber (`RUST_LOG` respected).
#[cfg(feature = "fmt")]
pub fn install_fmt() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

/// Install OTLP (gRPC) + fmt layer. Endpoint example: `http://127.0.0.1:4317`.
///
/// Requires feature `otel`. Failures return [`ObsError`] without panicking.
#[cfg(feature = "otel")]
pub fn install_otlp(endpoint: impl AsRef<str>) -> Result<(), ObsError> {
    use opentelemetry::trace::TracerProvider as _;
    use opentelemetry_otlp::WithExportConfig;
    use opentelemetry_sdk::propagation::TraceContextPropagator;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    use tracing_subscriber::EnvFilter;

    let endpoint = endpoint.as_ref().to_string();
    opentelemetry::global::set_text_map_propagator(TraceContextPropagator::new());

    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint)
        .build()
        .map_err(|e| ObsError::msg(e.to_string()))?;

    let provider = opentelemetry_sdk::trace::SdkTracerProvider::builder()
        .with_batch_exporter(exporter)
        .build();
    let tracer = provider.tracer("forge");
    opentelemetry::global::set_tracer_provider(provider);

    let otel_layer = tracing_opentelemetry::layer().with_tracer(tracer);
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let fmt_layer = tracing_subscriber::fmt::layer();

    tracing_subscriber::registry()
        .with(filter)
        .with(fmt_layer)
        .with(otel_layer)
        .try_init()
        .map_err(|e| ObsError::msg(e.to_string()))?;

    Ok(())
}
