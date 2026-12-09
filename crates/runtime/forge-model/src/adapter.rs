//! Provider adapter SPI and registry (compile-time adapters only).

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::Stream;
use forge_module_ai_api::{
    AdapterId, AiError, MediaJobHandle, MediaJobState, ModelOutput, ModelRequest, OperationKind,
    ProviderFeedback, RealtimeRequest, RouteKey, Usage,
};
use forge_secret::SecretString;

use crate::snapshot::{EndpointBinding, ModelDeployment, ProviderConnection};

/// Short-lived credential material for one adapter call.
#[derive(Clone)]
pub struct CredentialLease {
    pub credential_id: String,
    pub secret: SecretString,
}

impl std::fmt::Debug for CredentialLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialLease")
            .field("credential_id", &self.credential_id)
            .field("secret", &self.secret)
            .finish()
    }
}

#[derive(Clone, Copy, Default)]
pub struct AdapterCallMeta<'a> {
    pub invocation_id: Option<&'a str>,
    pub tenant_id: Option<&'a str>,
    pub route: Option<&'a RouteKey>,
    pub idempotency_key: Option<&'a str>,
}

pub struct AdapterCall<'a> {
    pub connection: &'a ProviderConnection,
    pub deployment: &'a ModelDeployment,
    pub endpoint: &'a EndpointBinding,
    pub credential: &'a CredentialLease,
    pub request: &'a ModelRequest,
    pub deadline: Option<Duration>,
    pub meta: AdapterCallMeta<'a>,
}

#[derive(Debug, Clone)]
pub struct AdapterOutcome {
    pub output: ModelOutput,
    pub usage: Usage,
    pub feedback: ProviderFeedback,
    pub provider_request_id: Option<String>,
    pub finish_reason: Option<String>,
}

/// Adapter-level stream events. Gateway maps the terminal event into a full
/// `ModelResponse` (route / control-plane metadata live outside adapters).
#[derive(Debug, Clone)]
pub enum AdapterStreamEvent {
    TextDelta {
        text: String,
    },
    ToolCallDelta {
        call_id: String,
        name: String,
        arguments_delta: String,
    },
    Error {
        code: String,
        message: String,
    },
    Completed {
        output: ModelOutput,
        usage: Usage,
        feedback: ProviderFeedback,
        finish_reason: Option<String>,
        provider_request_id: Option<String>,
    },
}

pub type AdapterFuture<'a> =
    Pin<Box<dyn Future<Output = Result<AdapterOutcome, AiError>> + Send + 'a>>;

pub type AdapterEventStream =
    Pin<Box<dyn Stream<Item = Result<AdapterStreamEvent, AiError>> + Send>>;

pub type AdapterStreamFuture<'a> =
    Pin<Box<dyn Future<Output = Result<AdapterEventStream, AiError>> + Send + 'a>>;

pub type MediaFuture<'a> =
    Pin<Box<dyn Future<Output = Result<MediaJobState, AiError>> + Send + 'a>>;

pub type RealtimeAdapterFuture<'a> = Pin<
    Box<
        dyn Future<Output = Result<Box<dyn forge_module_ai_api::RealtimeSession>, AiError>>
            + Send
            + 'a,
    >,
>;

/// Compile-time provider protocol adapter.
pub trait ProviderAdapter: Send + Sync {
    fn id(&self) -> &AdapterId;
    fn supports(&self, operation: OperationKind) -> bool;
    fn invoke<'a>(&'a self, call: AdapterCall<'a>) -> AdapterFuture<'a>;

    fn stream<'a>(&'a self, _call: AdapterCall<'a>) -> AdapterStreamFuture<'a> {
        Box::pin(async { Err(AiError::unsupported_operation(OperationKind::Chat)) })
    }

    fn start_media<'a>(
        &'a self,
        _call: AdapterCall<'a>,
    ) -> MediaFuture<'a> {
        Box::pin(async {
            Err(AiError::unsupported_operation(OperationKind::VideoGeneration))
        })
    }

    fn poll_media<'a>(
        &'a self,
        _handle: &'a MediaJobHandle,
    ) -> MediaFuture<'a> {
        Box::pin(async {
            Err(AiError::unsupported_operation(OperationKind::VideoGeneration))
        })
    }

    fn cancel_media<'a>(
        &'a self,
        _handle: &'a MediaJobHandle,
    ) -> MediaFuture<'a> {
        Box::pin(async {
            Err(AiError::unsupported_operation(OperationKind::VideoGeneration))
        })
    }

    fn open_realtime<'a>(
        &'a self,
        _connection: &'a ProviderConnection,
        _deployment: &'a ModelDeployment,
        _credential: &'a CredentialLease,
        _request: &'a RealtimeRequest,
    ) -> RealtimeAdapterFuture<'a> {
        Box::pin(async { Err(AiError::unsupported_operation(OperationKind::Realtime)) })
    }
}

#[derive(Default)]
pub struct AdapterRegistry {
    by_id: BTreeMap<String, Arc<dyn ProviderAdapter>>,
}

impl AdapterRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, adapter: Arc<dyn ProviderAdapter>) -> Result<(), AiError> {
        let id = adapter.id().as_str().to_string();
        if self.by_id.contains_key(&id) {
            return Err(AiError::invalid_request(format!(
                "duplicate adapter id `{id}`"
            )));
        }
        self.by_id.insert(id, adapter);
        Ok(())
    }

    pub fn get(&self, id: &AdapterId) -> Result<Arc<dyn ProviderAdapter>, AiError> {
        self.by_id
            .get(id.as_str())
            .cloned()
            .ok_or_else(|| AiError::invalid_request(format!("unknown adapter `{}`", id.as_str())))
    }

    pub fn contains(&self, id: &AdapterId) -> bool {
        self.by_id.contains_key(id.as_str())
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}
