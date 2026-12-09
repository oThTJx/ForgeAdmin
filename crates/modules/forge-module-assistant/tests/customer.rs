//! Customer assistant surface owned by `forge.module.assistant`.

use axum::Router;
use forge_assistant::{
    load_profiles_from_toml, tool_call, AssistantRuntime, HandoffLog, MemoryConversationStore,
    ModelStep, ScriptedModel, ToolCall, ToolDefinition, ToolResult, ToolSource, ToolSourceError,
};
use forge_kernel::core::ModuleContext;
use forge_module_assistant::{
    customer_routes, AssistantRuntimeSlot, AssistantRuntimeState, CustomerRuntimeState,
    CustomerSessionSigner, OperatorRuntimeState, CUSTOMER_SESSION_SECRET_ENV,
};
use forge_web_axum::serve_with_shutdown;
use http::StatusCode;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::net::TcpListener;

const CUSTOMER_SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct OrdersSource {
    owner: String,
    hits: AtomicUsize,
}

impl ToolSource for OrdersSource {
    fn source_key(&self) -> &'static str {
        "capabilities"
    }

    fn tools(&self, profile: &forge_assistant::AssistantProfile) -> Vec<ToolDefinition> {
        profile
            .tools
            .iter()
            .filter(|t| *t == "orders.read")
            .map(|t| ToolDefinition::new(t, t))
            .collect()
    }

    fn is_mutating(&self, _: &str) -> bool {
        false
    }

    fn invoke<'a>(
        &'a self,
        ctx: ModuleContext,
        _call: ToolCall,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>,
    > {
        Box::pin(async move {
            self.hits.fetch_add(1, Ordering::SeqCst);
            let uid = ctx.identity.user_id.clone().unwrap_or_default();
            if uid != self.owner {
                return Err(ToolSourceError::Denied("not owner".into()));
            }
            Ok(ToolResult {
                value: json!({"orders":[{"id":"A","owner": uid}]}),
            })
        })
    }
}

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

async fn boot(user_id: &str) -> (SocketAddr, Arc<HandoffLog>, tokio::task::JoinHandle<()>) {
    std::env::set_var(CUSTOMER_SESSION_SECRET_ENV, CUSTOMER_SECRET);
    let source = Arc::new(OrdersSource {
        owner: user_id.into(),
        hits: AtomicUsize::new(0),
    });
    let model = Arc::new(ScriptedModel::new(vec![
        ModelStep::ToolCalls(vec![tool_call("orders.read", json!({}))]),
        ModelStep::Message(format!("orders for {user_id}")),
    ]));
    let store = Arc::new(MemoryConversationStore::new());
    let runtime = Arc::new(AssistantRuntime::new(model, vec![source], store));
    let profile = load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.customer]
instructions = "customer help"
sources = ["capabilities"]
tools = ["orders.read"]
[assistant.customer.escalation]
max_turns = 10
handoff_queue = "support"
"#,
    )
    .unwrap()
    .into_iter()
    .find(|p| p.id == "customer")
    .unwrap();
    let handoffs = Arc::new(HandoffLog::new());
    let operator = load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "ops"
tools = []
"#,
    )
    .unwrap()
    .into_iter()
    .next()
    .unwrap();
    let slot = AssistantRuntimeSlot::from_ready(AssistantRuntimeState {
        operator: OperatorRuntimeState {
            runtime: runtime.clone(),
            profile: operator,
        },
        customer: Some(CustomerRuntimeState {
            runtime,
            profile,
            handoffs: handoffs.clone(),
        }),
        kb: None,
    });

    let mounted = customer_routes(slot);
    let router = Router::new().merge(mounted.router);
    let addr = free_addr().await;
    let handle = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        })
        .await
        .ok();
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    (addr, handoffs, handle)
}

async fn post(
    addr: SocketAddr,
    path: &str,
    customer_id: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let client = reqwest::Client::new();
    let mut req = client.post(format!("http://{addr}{path}")).json(&body);
    if let Some(id) = customer_id {
        let token = CustomerSessionSigner::new(CUSTOMER_SECRET)
            .expect("signer")
            .issue(id, u64::MAX);
        req = req.header(http::header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let resp = req.send().await.expect("send");
    let status = resp.status();
    let v = resp.json::<Value>().await.unwrap_or(json!({}));
    (status, v)
}

#[tokio::test]
async fn missing_customer_header_is_401() {
    let (addr, _h, handle) = boot("alice").await;
    let (status, _) = post(
        addr,
        "/assistant/chat",
        None,
        json!({"message":"hi","session_id":"c1"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    handle.abort();
}

#[tokio::test]
async fn malformed_customer_token_is_401() {
    std::env::set_var(CUSTOMER_SESSION_SECRET_ENV, CUSTOMER_SECRET);
    let (addr, _h, handle) = boot("alice").await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{addr}/assistant/chat"))
        .header(http::header::AUTHORIZATION, "Bearer not-a-token")
        .json(&json!({"message":"hi","session_id":"c1"}))
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    handle.abort();
}

#[tokio::test]
async fn expired_customer_token_is_401() {
    std::env::set_var(CUSTOMER_SESSION_SECRET_ENV, CUSTOMER_SECRET);
    let (addr, _h, handle) = boot("alice").await;
    let token = CustomerSessionSigner::new(CUSTOMER_SECRET)
        .unwrap()
        .issue("alice", 1);
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{addr}/assistant/chat"))
        .header(http::header::AUTHORIZATION, format!("Bearer {token}"))
        .json(&json!({"message":"hi","session_id":"c1"}))
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    handle.abort();
}

#[tokio::test]
async fn operator_only_tool_not_offered_on_customer_profile() {
    let profile = load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.customer]
instructions = "c"
tools = ["orders.read"]
"#,
    )
    .unwrap()
    .remove(0);
    assert!(!profile.tools.iter().any(|t| t == "payment.refund"));
    assert_eq!(
        forge_assistant::customer_tool_allowlist(&profile),
        &["orders.read".to_string()]
    );
}

#[tokio::test]
async fn missing_customer_profile_causes_no_customer_contribution() {
    let operator_value = toml::Value::Table(toml::toml! {
        [operator]
        instructions = "ops"
    });
    let slot = AssistantRuntimeSlot::new(Some(operator_value)).unwrap();
    assert!(!slot.has_customer());
    let module = forge_module_assistant::build(slot).unwrap();
    let contrib = module.contribute().unwrap();
    assert!(contrib.public_routes.catalog.routes().is_empty());
}

#[tokio::test]
async fn escalate_creates_exactly_one_handoff() {
    let (addr, handoffs, handle) = boot("alice").await;
    let (status, body) = post(
        addr,
        "/assistant/escalate",
        Some("alice"),
        json!({"note":"需要人工","session_id":"c1"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["kind"], "escalated");
    assert_eq!(body["queue"], "support");
    assert_eq!(handoffs.rows().len(), 1);
    handle.abort();
}

#[tokio::test]
async fn customer_orders_are_self_scoped() {
    let (addr, _h, handle) = boot("alice").await;
    let (status, body) = post(
        addr,
        "/assistant/chat",
        Some("alice"),
        json!({"message":"我的订单","session_id":"c1"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["kind"], "message");
    let text = body["text"].as_str().unwrap_or("");
    assert!(text.contains("alice"), "{text}");
    assert!(!text.contains("bob"));
    handle.abort();
}
