//! Customer assistant surface owned by `forge.module.assistant`.

use axum::Router;
use forge_assistant::{load_profiles_from_toml, HandoffLog};
use forge_module_assistant::{
    customer_routes, AssistantRuntimeSlot, AssistantRuntimeState, CustomerRuntimeState,
    CustomerSessionSigner, OperatorRuntimeState,
};
use forge_web_axum::serve_with_shutdown;
use http::StatusCode;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;

mod support;

const CUSTOMER_SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

async fn boot(user_id: &str) -> (SocketAddr, Arc<HandoffLog>, tokio::task::JoinHandle<()>) {
    let _ = user_id;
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
    let turns = support::turns();
    let signer = Arc::new(CustomerSessionSigner::new(CUSTOMER_SECRET).expect("signer"));
    let slot = AssistantRuntimeSlot::from_ready(
        AssistantRuntimeState {
            operator: OperatorRuntimeState {
                turns: Arc::clone(&turns),
                profile: operator,
                invocations: None,
            },
            customer: Some(CustomerRuntimeState {
                turns,
                profile,
                handoffs: handoffs.clone(),
            }),
            kb: None,
        },
        Some(signer),
        false,
    );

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
            .issue(id, None, u64::MAX)
            .expect("token");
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
        "/assistant/conversations/c1/turns",
        None,
        json!({"message":"hi"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    handle.abort();
}

#[tokio::test]
async fn malformed_customer_token_is_401() {
    let (addr, _h, handle) = boot("alice").await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{addr}/assistant/conversations/c1/turns"))
        .header(http::header::AUTHORIZATION, "Bearer not-a-token")
        .json(&json!({"message":"hi"}))
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    handle.abort();
}

#[tokio::test]
async fn expired_customer_token_is_401() {
    let (addr, _h, handle) = boot("alice").await;
    let token = CustomerSessionSigner::new(CUSTOMER_SECRET)
        .unwrap()
        .issue("alice", None, 1)
        .expect("token");
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{addr}/assistant/conversations/c1/turns"))
        .header(http::header::AUTHORIZATION, format!("Bearer {token}"))
        .json(&json!({"message":"hi"}))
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
    let slot = AssistantRuntimeSlot::new(Some(operator_value), None, false).unwrap();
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
async fn customer_turn_returns_run_scoped_to_principal() {
    let (addr, _h, handle) = boot("alice").await;
    let (status, body) = post(
        addr,
        "/assistant/conversations/c1/turns",
        Some("alice"),
        json!({"message":"我的订单"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["conversation_id"], "c1");
    let run_id = body["run_id"].as_str().expect("run_id");
    assert!(!run_id.is_empty());
    // Accept returns immediately; drive continues asynchronously.
    assert_eq!(body["status"], "awaiting_model");

    let client = reqwest::Client::new();
    let token = CustomerSessionSigner::new(CUSTOMER_SECRET)
        .expect("signer")
        .issue("alice", None, u64::MAX)
        .expect("token");
    let mut finished = false;
    for _ in 0..50 {
        let resp = client
            .get(format!("http://{addr}/assistant/conversations/c1"))
            .header(http::header::AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .await
            .expect("get conversation");
        assert_eq!(resp.status(), StatusCode::OK);
        let hist: Value = resp.json().await.expect("json");
        if hist["active_run_id"].is_null() {
            assert!(
                hist["messages"]
                    .as_array()
                    .map(|a| !a.is_empty())
                    .unwrap_or(false),
                "expected messages after drive: {hist}"
            );
            finished = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(finished, "async drive should clear active_run_id");
    handle.abort();
}
