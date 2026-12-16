use std::sync::Arc;

use forge_agent::{
    AgentMessage, MemoryModelAttemptStore, ModelFuture, ModelGateway, ModelRequest, ModelResponse,
    ModelTurnEvent, ModelTurnStream, StreamingModelGateway, TokenUsage, ToolRegistry,
};
use forge_assistant::{AssistantTurnService, MemoryAssistantAgentStore, MemoryAuditSink};
use futures_util::stream;

struct NoopModel;

impl ModelGateway for NoopModel {
    fn complete<'a>(&'a self, _request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async {
            Ok(ModelResponse {
                message: AgentMessage::assistant("ok"),
                tool_calls: vec![],
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            })
        })
    }
}

impl StreamingModelGateway for NoopModel {
    fn stream_complete<'a>(&'a self, request: &'a ModelRequest) -> ModelTurnStream<'a> {
        Box::pin(stream::once(async move {
            let response = ModelGateway::complete(self, request).await?;
            Ok(ModelTurnEvent::Completed(response))
        }))
    }
}

pub fn turns() -> Arc<AssistantTurnService> {
    Arc::new(AssistantTurnService::new(
        Arc::new(NoopModel),
        ToolRegistry::new(),
        Arc::new(MemoryAssistantAgentStore::new()),
        Arc::new(MemoryAuditSink::new()),
        Arc::new(MemoryModelAttemptStore::new()),
    ))
}
