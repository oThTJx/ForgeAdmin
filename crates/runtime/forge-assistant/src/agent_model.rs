//! AiGateway → forge-agent ModelGateway adapter.

use std::collections::HashSet;
use std::sync::Arc;

use forge_agent::{
    AgentContractError, AgentContractResult, AgentMessage, AgentRole, ModelFuture, ModelGateway,
    ModelRequest, ModelResponse, ModelTurnEvent, ModelTurnStream, PendingToolCall,
    StreamingModelGateway, TokenUsage, ToolCallKey, ToolSchema,
};
use forge_module_ai_api::{
    AiGateway, CallContext, ChatItem, ChatRequest, CommonParams, ContentPart, InvocationOutcome,
    MessageRole, ModelInvocation, ModelOutput, ModelRequest as AiModelRequest, ModelStream,
    RouteKey, StreamEvent, ToolSpec,
};
use futures_util::{stream, StreamExt};
use serde_json::{json, Value};
use uuid::Uuid;

/// Operator assistant chat route — product code never names an upstream model.
pub const ROUTE_ASSISTANT_OPERATOR_CHAT: &str = "assistant.operator.chat";

/// Maps durable agent model requests onto a RouteKey-backed [`AiGateway`].
pub struct GatewayAgentModel {
    gateway: Arc<dyn AiGateway>,
    route: RouteKey,
}

impl GatewayAgentModel {
    pub fn new(gateway: Arc<dyn AiGateway>, route: RouteKey) -> Self {
        Self { gateway, route }
    }

    pub fn route(&self) -> &RouteKey {
        &self.route
    }
}

impl ModelGateway for GatewayAgentModel {
    fn complete<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            let chat = to_chat_request(request)?;
            let ctx = call_context_from(request);
            let invocation = ModelInvocation::new(self.route.clone(), AiModelRequest::Chat(chat));
            let outcome = self
                .gateway
                .invoke(ctx, invocation)
                .await
                .map_err(|e| AgentContractError::Failed(e.to_string()))?;
            map_completed(request, outcome)
        })
    }
}

impl StreamingModelGateway for GatewayAgentModel {
    fn stream_complete<'a>(&'a self, request: &'a ModelRequest) -> ModelTurnStream<'a> {
        enum Phase {
            Open,
            Live(ModelStream),
            Done,
        }

        async fn next_event(
            request: &ModelRequest,
            mut s: ModelStream,
        ) -> Option<(AgentContractResult<ModelTurnEvent>, Phase)> {
            loop {
                match s.next().await {
                    None => {
                        return Some((
                            Err(AgentContractError::Failed(
                                "model stream ended without Completed".into(),
                            )),
                            Phase::Done,
                        ));
                    }
                    Some(Ok(StreamEvent::TextDelta { text })) => {
                        return Some((Ok(ModelTurnEvent::TextDelta { text }), Phase::Live(s)));
                    }
                    Some(Ok(StreamEvent::ToolCallDelta { .. })) => continue,
                    Some(Ok(StreamEvent::Error { code, message })) => {
                        return Some((
                            Err(AgentContractError::Failed(format!("{code}: {message}"))),
                            Phase::Done,
                        ));
                    }
                    Some(Ok(StreamEvent::Completed { response })) => {
                        return Some((
                            map_completed(request, InvocationOutcome::Completed(response))
                                .map(ModelTurnEvent::Completed),
                            Phase::Done,
                        ));
                    }
                    Some(Err(err)) => {
                        return Some((
                            Err(AgentContractError::Failed(err.to_string())),
                            Phase::Done,
                        ));
                    }
                }
            }
        }

        Box::pin(stream::unfold(Phase::Open, move |phase| {
            let gateway = Arc::clone(&self.gateway);
            let route = self.route.clone();
            async move {
                match phase {
                    Phase::Done => None,
                    Phase::Open => {
                        let chat = match to_chat_request(request) {
                            Ok(c) => c,
                            Err(err) => return Some((Err(err), Phase::Done)),
                        };
                        let ctx = call_context_from(request);
                        let invocation = ModelInvocation::new(route, AiModelRequest::Chat(chat));
                        match gateway.stream(ctx, invocation).await {
                            Ok(s) => next_event(request, s).await,
                            Err(err) => Some((
                                Err(AgentContractError::Failed(err.to_string())),
                                Phase::Done,
                            )),
                        }
                    }
                    Phase::Live(s) => next_event(request, s).await,
                }
            }
        }))
    }
}

pub fn to_chat_request(request: &ModelRequest) -> AgentContractResult<ChatRequest> {
    let mut items = Vec::new();
    if let Some(system) = &request.system {
        items.push(ChatItem::Message {
            role: MessageRole::System,
            content: vec![ContentPart::Text {
                text: system.clone(),
            }],
        });
    }
    for message in &request.messages {
        items.extend(agent_message_to_items(message)?);
    }
    let tools = request
        .tools
        .iter()
        .map(|tool| ToolSpec {
            name: tool.name.clone(),
            description: tool.description.clone(),
            parameters: tool.parameters.clone(),
        })
        .collect();
    Ok(ChatRequest {
        items,
        prompt: None,
        tools,
        params: CommonParams::default(),
        provider_options: Value::Null,
        prompt_vars: Default::default(),
    })
}

fn agent_message_to_items(message: &AgentMessage) -> AgentContractResult<Vec<ChatItem>> {
    match message.role {
        AgentRole::System => Ok(vec![ChatItem::Message {
            role: MessageRole::System,
            content: vec![ContentPart::Text {
                text: message.content.clone(),
            }],
        }]),
        AgentRole::User => Ok(vec![ChatItem::Message {
            role: MessageRole::User,
            content: vec![ContentPart::Text {
                text: message.content.clone(),
            }],
        }]),
        AgentRole::Assistant => {
            let mut items = Vec::new();
            if !message.content.is_empty() || message.tool_calls.is_empty() {
                items.push(ChatItem::Message {
                    role: MessageRole::Assistant,
                    content: vec![ContentPart::Text {
                        text: message.content.clone(),
                    }],
                });
            }
            for call in &message.tool_calls {
                items.push(ChatItem::ToolCall {
                    call_id: call.provider_call_id.clone(),
                    name: call.name.clone(),
                    arguments: call.arguments.clone(),
                });
            }
            Ok(items)
        }
        AgentRole::Tool => {
            let call_id = message.tool_call_id.clone().ok_or_else(|| {
                AgentContractError::Message("tool message missing tool_call_id".into())
            })?;
            let output = parse_tool_output(&message.content);
            Ok(vec![ChatItem::ToolResult { call_id, output }])
        }
    }
}

fn parse_tool_output(content: &str) -> Value {
    serde_json::from_str(content).unwrap_or_else(|_| json!({ "text": content }))
}

pub fn call_context_from(request: &ModelRequest) -> CallContext {
    let request_id = request
        .metadata
        .get("request_id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let trace_id = request
        .metadata
        .get("trace_id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| request_id.clone());
    let mut ctx = CallContext::new(request_id, trace_id);
    ctx.run_id = Some(request.run_id.clone());
    ctx.actor_id = request
        .metadata
        .get("actor_id")
        .and_then(Value::as_str)
        .map(str::to_string);
    ctx.tenant_id = request
        .metadata
        .get("tenant_id")
        .and_then(Value::as_str)
        .map(str::to_string);
    ctx.tenant_product_id = request
        .metadata
        .get("tenant_product_id")
        .and_then(Value::as_str)
        .map(str::to_string);
    ctx.deadline_unix_ms = request
        .metadata
        .get("deadline_unix_ms")
        .and_then(Value::as_u64);
    ctx.idempotency_key = request
        .metadata
        .get("idempotency_key")
        .and_then(Value::as_str)
        .map(str::to_string);
    ctx
}

fn map_completed(
    request: &ModelRequest,
    outcome: InvocationOutcome,
) -> AgentContractResult<ModelResponse> {
    match outcome {
        InvocationOutcome::Accepted(_) => Err(AgentContractError::Failed(
            "agent model adapter expected completed chat, got async media handle".into(),
        )),
        InvocationOutcome::Completed(response) => match response.output {
            ModelOutput::Chat { items, text } => {
                let (message, tool_calls) = map_chat_items(request, &items, text.as_deref())?;
                Ok(ModelResponse {
                    message,
                    tool_calls,
                    usage: TokenUsage {
                        input_tokens: response.usage.input_tokens,
                        output_tokens: response.usage.output_tokens,
                    },
                    raw: Some(json!({
                        "invocation_id": response.invocation_id,
                    })),
                })
            }
            other => Err(AgentContractError::Failed(format!(
                "agent model adapter expected chat output, got {other:?}"
            ))),
        },
    }
}

fn map_chat_items(
    request: &ModelRequest,
    items: &[ChatItem],
    fallback_text: Option<&str>,
) -> AgentContractResult<(AgentMessage, Vec<PendingToolCall>)> {
    let mut content = String::new();
    let mut tool_calls = Vec::new();
    let mut seen_ids = HashSet::new();

    for item in items {
        match item {
            ChatItem::Message {
                role,
                content: parts,
            } => {
                if *role != MessageRole::Assistant {
                    continue;
                }
                for part in parts {
                    if let ContentPart::Text { text } = part {
                        content.push_str(text);
                    }
                }
            }
            ChatItem::ToolCall {
                call_id,
                name,
                arguments,
            } => {
                if call_id.trim().is_empty() {
                    return Err(AgentContractError::Message(
                        "model tool call missing call id".into(),
                    ));
                }
                if !seen_ids.insert(call_id.clone()) {
                    return Err(AgentContractError::Message(format!(
                        "duplicate tool call id `{call_id}`"
                    )));
                }
                let schema = request
                    .tools
                    .iter()
                    .find(|t| t.name == *name)
                    .ok_or_else(|| {
                        AgentContractError::Message(format!("unknown tool name `{name}`"))
                    })?;
                if !arguments.is_object() && !arguments.is_null() {
                    return Err(AgentContractError::Message(format!(
                        "malformed tool arguments for `{name}`"
                    )));
                }
                tool_calls.push(pending_from_schema(
                    request.turn,
                    call_id,
                    name,
                    arguments.clone(),
                    schema,
                ));
            }
            ChatItem::ToolResult { .. } => {}
        }
    }

    if content.is_empty() {
        if let Some(text) = fallback_text {
            content = text.to_string();
        }
    }

    let message = if tool_calls.is_empty() {
        AgentMessage::assistant(content)
    } else {
        AgentMessage::assistant_with_calls(content, tool_calls.clone())
    };
    Ok((message, tool_calls))
}

fn pending_from_schema(
    turn: u32,
    provider_call_id: &str,
    name: &str,
    arguments: Value,
    schema: &ToolSchema,
) -> PendingToolCall {
    PendingToolCall {
        tool_call_key: ToolCallKey::new(turn, provider_call_id),
        provider_call_id: provider_call_id.to_string(),
        name: name.to_string(),
        arguments,
        schema_hash: schema.fingerprint.schema_hash.clone(),
        approval: schema.approval,
        origin: schema.fingerprint.origin.clone(),
    }
}
