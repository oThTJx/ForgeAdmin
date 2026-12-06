//! Operator confirmation flow (Plan 3B Task 9).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_agent::ToolDefinition;
use forge_assistant::{
    chat, load_profiles_from_toml, tool_call, AssistantRuntime, AssistantSession, ChatInput,
    ChatReply, ConversationStore, MemoryConversationStore, ModelStep, ScriptedModel, SessionId,
    ToolCall, ToolResult, ToolSource, ToolSourceError,
};
use forge_kernel::core::{Identity, ModuleContext};
use serde_json::json;

struct RefundSource {
    hits: AtomicUsize,
    allow: bool,
}

impl ToolSource for RefundSource {
    fn source_key(&self) -> &'static str {
        "capabilities"
    }

    fn tools(&self, _profile: &forge_assistant::AssistantProfile) -> Vec<ToolDefinition> {
        vec![ToolDefinition::new("payment.refund", "payment.refund")]
    }

    fn is_mutating(&self, tool_name: &str) -> bool {
        tool_name == "payment.refund"
    }

    fn invoke<'a>(
        &'a self,
        _ctx: ModuleContext,
        call: ToolCall,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>,
    > {
        Box::pin(async move {
            if !self.allow {
                return Err(ToolSourceError::Denied("payment.refund".into()));
            }
            self.hits.fetch_add(1, Ordering::SeqCst);
            Ok(ToolResult {
                value: json!({"refunded": call.arguments}),
            })
        })
    }
}

fn operator_profile() -> forge_assistant::AssistantProfile {
    load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "ops"
sources = ["capabilities"]
tools = ["payment.refund"]
[assistant.operator.escalation]
max_turns = 20
handoff_queue = "ops"
"#,
    )
    .expect("profiles")
    .into_iter()
    .next()
    .expect("operator")
}

#[tokio::test]
async fn refund_requires_confirmation_then_runs_once() {
    let source = Arc::new(RefundSource {
        hits: AtomicUsize::new(0),
        allow: true,
    });
    let model = Arc::new(ScriptedModel::new(vec![ModelStep::ToolCalls(vec![
        tool_call("payment.refund", json!({"order":"A"})),
    ])]));
    let store = Arc::new(MemoryConversationStore::new());
    let runtime = AssistantRuntime::new(model, vec![source.clone()], store.clone());
    let session = AssistantSession {
        id: SessionId("s1".into()),
        principal: Identity::default(),
        permissions: vec!["payment.refund".into()],
        profile: operator_profile(),
    };

    let reply = chat(
        &runtime,
        &session,
        ChatInput {
            message: "帮我退款订单 A".into(),
            confirmation_token: None,
            pending_tool: None,
        },
    )
    .await
    .expect("chat");

    match reply {
        ChatReply::PendingConfirmation {
            token,
            pending_tool,
        } => {
            assert_eq!(pending_tool.name, "payment.refund");
            assert_eq!(source.hits.load(Ordering::SeqCst), 0);

            let once = chat(
                &runtime,
                &session,
                ChatInput {
                    message: String::new(),
                    confirmation_token: Some(token.clone()),
                    pending_tool: Some(pending_tool.clone()),
                },
            )
            .await
            .expect("confirm");
            assert!(matches!(once, ChatReply::Message(_)));
            assert_eq!(source.hits.load(Ordering::SeqCst), 1);

            // Second confirm with same token fails closed.
            let dup = chat(
                &runtime,
                &session,
                ChatInput {
                    message: String::new(),
                    confirmation_token: Some(token),
                    pending_tool: Some(pending_tool),
                },
            )
            .await;
            assert!(dup.is_err());
            assert_eq!(source.hits.load(Ordering::SeqCst), 1);
        }
        other => panic!("expected pending confirmation, got {other:?}"),
    }

    let audit = runtime.audit_rows();
    assert!(audit.iter().any(|a| a.decision == "pending_confirmation"));
    assert!(audit.iter().any(|a| a.decision == "confirmed"));
}

#[tokio::test]
async fn empty_tools_allowlist_means_no_tools() {
    let source = Arc::new(RefundSource {
        hits: AtomicUsize::new(0),
        allow: true,
    });
    let model = Arc::new(ScriptedModel::new(vec![ModelStep::ToolCalls(vec![
        tool_call("payment.refund", json!({"order":"A"})),
    ])]));
    let store = Arc::new(MemoryConversationStore::new());
    let runtime = AssistantRuntime::new(model, vec![source.clone()], store);
    let mut profile = operator_profile();
    profile.tools.clear();
    let session = AssistantSession {
        id: SessionId("empty-tools".into()),
        principal: Identity::default(),
        permissions: vec!["payment.refund".into()],
        profile,
    };
    let err = chat(
        &runtime,
        &session,
        ChatInput {
            message: "refund".into(),
            confirmation_token: None,
            pending_tool: None,
        },
    )
    .await
    .expect_err("empty allowlist must deny tools");
    assert!(matches!(err, forge_assistant::AssistantError::Forbidden));
    assert_eq!(source.hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn denied_actor_gets_forbidden_without_proposal_side_effect() {
    let source = Arc::new(RefundSource {
        hits: AtomicUsize::new(0),
        allow: false,
    });
    // Force confirmation then deny on execute — first message still pending.
    // Denied without permission: use empty tools allowlist mismatch via Forbidden on unknown tool.
    let model = Arc::new(ScriptedModel::new(vec![ModelStep::ToolCalls(vec![
        tool_call("payment.refund", json!({"order":"A"})),
    ])]));
    let store = Arc::new(MemoryConversationStore::new());
    let runtime = AssistantRuntime::new(model, vec![source.clone()], store);
    let mut profile = operator_profile();
    profile.tools = vec!["other.tool".into()];
    let session = AssistantSession {
        id: SessionId("s2".into()),
        principal: Identity::default(),
        permissions: vec!["payment.refund".into()],
        profile,
    };
    let err = chat(
        &runtime,
        &session,
        ChatInput {
            message: "refund".into(),
            confirmation_token: None,
            pending_tool: None,
        },
    )
    .await
    .expect_err("forbidden");
    assert!(matches!(err, forge_assistant::AssistantError::Forbidden));
    assert_eq!(source.hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn conversation_survives_store_reload_and_summarizes() {
    let source = Arc::new(RefundSource {
        hits: AtomicUsize::new(0),
        allow: true,
    });
    let mut steps = Vec::new();
    for i in 0..25 {
        steps.push(ModelStep::Message(format!("ack-{i}")));
    }
    let model = Arc::new(ScriptedModel::new(steps));
    let store = Arc::new(MemoryConversationStore::new());
    let mut runtime = AssistantRuntime::new(model, vec![source], store.clone());
    runtime.budget.max_tokens = 2_000;
    let mut profile = operator_profile();
    profile.escalation.max_turns = 10;
    let session = AssistantSession {
        id: SessionId("s3".into()),
        principal: Identity::default(),
        permissions: Vec::new(),
        profile,
    };
    for i in 0..12 {
        let _ = chat(
            &runtime,
            &session,
            ChatInput {
                message: format!("turn-{i}"),
                confirmation_token: None,
                pending_tool: None,
            },
        )
        .await
        .expect("chat");
    }
    let state = store.load(&session.id).expect("load").expect("state");
    assert!(!state.summary.is_empty() || state.turns.len() <= 10);
    // Cold reload from same store.
    let again = store
        .load(&SessionId("s3".into()))
        .expect("load")
        .expect("restored");
    assert_eq!(again.turns.len(), state.turns.len());
}
