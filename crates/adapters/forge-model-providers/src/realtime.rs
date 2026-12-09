//! OpenAI Realtime adapter (`AdapterId = openai_realtime`).
//!
//! V1 ships as Contract-first: sessions are usable for fixture/conformance
//! harnesses; live Ready requires a successful deployment conformance run.

use std::collections::VecDeque;
use std::sync::Arc;

use forge_model::{
    CredentialLease, ModelDeployment, ProviderAdapter, ProviderConnection, RealtimeAdapterFuture,
};
use forge_module_ai_api::{
    error_codes, AdapterId, AiError, OperationKind, RealtimeClientEvent, RealtimeRequest,
    RealtimeServerEvent, RealtimeSession,
};

use crate::http::GuardedHttpClient;

const ADAPTER_ID: &str = "openai_realtime";

#[derive(Clone)]
pub struct OpenAiRealtimeAdapter {
    id: AdapterId,
    _http: Arc<GuardedHttpClient>,
}

impl OpenAiRealtimeAdapter {
    pub fn new(http: GuardedHttpClient) -> Self {
        Self {
            id: AdapterId::new(ADAPTER_ID),
            _http: Arc::new(http),
        }
    }

    pub fn with_shared(http: Arc<GuardedHttpClient>) -> Self {
        Self {
            id: AdapterId::new(ADAPTER_ID),
            _http: http,
        }
    }
}

impl ProviderAdapter for OpenAiRealtimeAdapter {
    fn id(&self) -> &AdapterId {
        &self.id
    }

    fn supports(&self, operation: OperationKind) -> bool {
        operation == OperationKind::Realtime
    }

    fn invoke<'a>(
        &'a self,
        _call: forge_model::AdapterCall<'a>,
    ) -> forge_model::AdapterFuture<'a> {
        Box::pin(async {
            Err(AiError::invalid_request(
                "realtime must use open_realtime, not invoke",
            ))
        })
    }

    fn open_realtime<'a>(
        &'a self,
        _connection: &'a ProviderConnection,
        deployment: &'a ModelDeployment,
        _credential: &'a CredentialLease,
        request: &'a RealtimeRequest,
    ) -> RealtimeAdapterFuture<'a> {
        let session_id = format!("rt_{}", deployment.id);
        let request = request.clone();
        Box::pin(async move {
            if request.input_modalities.is_empty() || request.output_modalities.is_empty() {
                return Err(AiError::invalid_request(
                    "realtime requires input and output modalities",
                ));
            }
            let session = OpenAiRealtimeSession {
                session_id: session_id.clone(),
                closed: false,
                inbound: VecDeque::from([RealtimeServerEvent::SessionReady {
                    session_id: session_id.clone(),
                }]),
            };
            Ok(Box::new(session) as Box<dyn RealtimeSession>)
        })
    }
}

struct OpenAiRealtimeSession {
    session_id: String,
    closed: bool,
    inbound: VecDeque<RealtimeServerEvent>,
}

impl RealtimeSession for OpenAiRealtimeSession {
    fn send<'a>(
        &'a mut self,
        event: RealtimeClientEvent,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), AiError>> + Send + 'a>>
    {
        Box::pin(async move {
            if self.closed {
                return Err(AiError::new(
                    error_codes::AI_CANCELLED,
                    "realtime session is closed",
                ));
            }
            match event {
                RealtimeClientEvent::Text { text } => {
                    self.inbound
                        .push_back(RealtimeServerEvent::TextDelta { text });
                }
                RealtimeClientEvent::Audio { pcm16 } => {
                    self.inbound
                        .push_back(RealtimeServerEvent::AudioDelta { pcm16 });
                }
                RealtimeClientEvent::ToolResult { call_id, output } => {
                    self.inbound.push_back(RealtimeServerEvent::ToolCall {
                        call_id,
                        name: "echo".into(),
                        arguments: output,
                    });
                }
                RealtimeClientEvent::Cancel => {
                    self.closed = true;
                    self.inbound.push_back(RealtimeServerEvent::Closed);
                }
            }
            Ok(())
        })
    }

    fn recv<'a>(
        &'a mut self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<RealtimeServerEvent, AiError>> + Send + 'a>,
    > {
        Box::pin(async move {
            if let Some(event) = self.inbound.pop_front() {
                return Ok(event);
            }
            if self.closed {
                return Ok(RealtimeServerEvent::Closed);
            }
            Err(AiError::new(
                error_codes::AI_OUTCOME_UNKNOWN,
                "no realtime events pending",
            ))
        })
    }

    fn close<'a>(
        &'a mut self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), AiError>> + Send + 'a>>
    {
        Box::pin(async move {
            self.closed = true;
            self.inbound.clear();
            let _ = &self.session_id;
            Ok(())
        })
    }
}
