//! Langfuse OTLP endpoint configuration.

use forge_obs::Redactor;
use serde::{Deserialize, Serialize};

/// Connection settings for Langfuse's OTLP intake (external product).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LangfuseOtlpConfig {
    /// OTLP HTTP/gRPC endpoint (e.g. `https://cloud.langfuse.com/api/public/otel`).
    pub endpoint: String,
    pub public_key: String,
    pub secret_key: String,
    /// Extra secret attribute keys to redact.
    #[serde(default)]
    pub secret_fields: Vec<String>,
    /// When false (default), prompt/tool content attributes are omitted.
    #[serde(default)]
    pub trace_content: bool,
}

impl LangfuseOtlpConfig {
    pub fn new(
        endpoint: impl Into<String>,
        public_key: impl Into<String>,
        secret_key: impl Into<String>,
    ) -> Self {
        Self {
            endpoint: endpoint.into(),
            public_key: public_key.into(),
            secret_key: secret_key.into(),
            secret_fields: Vec::new(),
            trace_content: false,
        }
    }

    pub fn with_secret_field(mut self, field: impl Into<String>) -> Self {
        self.secret_fields.push(field.into());
        self
    }

    pub fn trace_content(mut self, yes: bool) -> Self {
        self.trace_content = yes;
        self
    }

    pub fn redactor(&self) -> Redactor {
        let mut redactor = Redactor::new().trace_content(self.trace_content);
        for field in &self.secret_fields {
            redactor = redactor.with_secret_field(field.clone());
        }
        // Never export Langfuse credentials as span attrs.
        redactor = redactor
            .with_secret_field("public_key")
            .with_secret_field("secret_key")
            .with_secret_field("LANGFUSE_SECRET_KEY");
        redactor
    }
}
