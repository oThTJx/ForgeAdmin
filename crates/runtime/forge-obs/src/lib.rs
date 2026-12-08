//! Observability adapters (ADR-001).
//!
//! Runtimes emit via [`tracing`] (see `forge_web_axum::TracingAccessLog`). This crate
//! installs subscribers, owns W3C [`TraceContext`] helpers / redaction, and optional
//! OTLP export. Langfuse stays **external**.

mod capability_trace;
mod context;
mod redaction;
mod tracing_bridge;

pub use capability_trace::{
    CapabilityAttempt, CapabilityDecision, CapabilitySpanAttrs, CapabilitySpanKind,
    CapabilitySpanRecord, CapabilityTraceEvent, CapabilityTraceRecorder,
};
pub use context::{from_header_map, TraceContext};
pub use redaction::Redactor;
pub use tracing_bridge::TracingTraceSink;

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

/// Observability install / export errors (available without the `otel` feature).
#[derive(Debug, thiserror::Error)]
pub enum ObsError {
    #[error("{0}")]
    Message(String),
}

impl ObsError {
    pub fn msg(s: impl Into<String>) -> Self {
        Self::Message(s.into())
    }
}

/// Propagate the current span's W3C `traceparent` into outgoing HTTP headers.
///
/// Call inside an active request span (e.g. before a plugin calls an external
/// API). No-op when no OpenTelemetry layer is active.
#[cfg(feature = "otel")]
pub fn inject_traceparent(headers: &mut http::HeaderMap) {
    use opentelemetry::propagation::Injector;
    use tracing_opentelemetry::OpenTelemetrySpanExt;

    struct HeaderInjector<'a>(&'a mut http::HeaderMap);

    impl Injector for HeaderInjector<'_> {
        fn set(&mut self, key: &str, value: String) {
            if let (Ok(name), Ok(val)) = (
                http::header::HeaderName::from_bytes(key.as_bytes()),
                http::HeaderValue::from_str(&value),
            ) {
                self.0.insert(name, val);
            }
        }
    }

    let ctx = tracing::Span::current().context();
    opentelemetry::global::get_text_map_propagator(|p| {
        p.inject_context(&ctx, &mut HeaderInjector(headers))
    });
}
