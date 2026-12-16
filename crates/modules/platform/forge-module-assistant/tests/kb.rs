//! KB operator HTTP surface owned by `forge.module.assistant`.

use axum::Router;
use forge_assistant::{load_profiles_from_toml, DocsToolSource, MemoryKb};
use forge_auth::{
    auth_session_required, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
    UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::AttrMap;
use forge_module_assistant::{
    kb_routes, AssistantRuntimeSlot, AssistantRuntimeState, KbGateway, OperatorRuntimeState,
};
use forge_web_axum::serve_with_shutdown;
use http::{header, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;

mod support;

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

fn write_temp_index() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "forge-kb-ops-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("index.json");
    let body = json!({
        "documents": [
            {
                "path": "docs/kb/faq-public.md",
                "audience": "public",
                "body": "Customers can view their own orders in the portal."
            },
            {
                "path": "docs/kb/sop-operator.md",
                "audience": "operator",
                "body": "Operators confirm then refund. Secret SOP procedure."
            }
        ]
    });
    std::fs::write(&path, serde_json::to_vec_pretty(&body).unwrap()).unwrap();
    path
}

async fn boot(
    permissions: Vec<String>,
    index: PathBuf,
) -> (SocketAddr, String, tokio::task::JoinHandle<()>) {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("secret123").unwrap();
    let platform = permissions.iter().any(|p| p == "kb.manage" || p == "*");
    users
        .upsert(UserAccount {
            id: "u1".into(),
            username: "alice".into(),
            password,
            status: UserStatus::Active,
            permissions,
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_platform_admin: platform,
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let sid = auth.login("alice", "secret123").await.unwrap().session_id;

    let docs = Arc::new(DocsToolSource::new(MemoryKb::new()));
    let gateway = KbGateway::memory(true, "docs.search", index, docs);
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
    .remove(0);
    let slot = AssistantRuntimeSlot::from_ready(
        AssistantRuntimeState {
            operator: OperatorRuntimeState {
                turns: support::turns(),
                profile: operator,
                invocations: None,
            },
            customer: None,
            kb: Some(gateway),
        },
        None,
        false,
    );

    let mounted = kb_routes(slot);
    let router = Router::new()
        .merge(mounted.router)
        .layer(auth_session_required(auth));
    let addr = free_addr().await;
    let handle = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        })
        .await
        .ok();
    });
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    (addr, sid, handle)
}

async fn get(addr: SocketAddr, cookie: &str, path: &str) -> (StatusCode, Value) {
    let resp = reqwest::Client::new()
        .get(format!("http://{addr}{path}"))
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={cookie}"))
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let v = resp.json::<Value>().await.unwrap_or(json!({}));
    (status, v)
}

#[tokio::test]
async fn unauthenticated_kb_status_is_401() {
    let index = write_temp_index();
    let (addr, _sid, handle) = boot(vec!["kb.manage".into()], index).await;
    let resp = reqwest::Client::new()
        .get(format!("http://{addr}/admin/kb/status"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    handle.abort();
}

#[tokio::test]
async fn missing_kb_manage_returns_403() {
    let index = write_temp_index();
    let (addr, sid, handle) = boot(vec!["assistant.chat".into()], index).await;
    let (status, body) = get(addr, &sid, "/admin/kb/status").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    handle.abort();
}

#[tokio::test]
async fn status_rebuild_and_search_preserve_shapes() {
    let index = write_temp_index();
    let (addr, sid, handle) = boot(vec!["kb.manage".into()], index.clone()).await;

    let (status, body) = get(addr, &sid, "/admin/kb/status").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], true);
    assert_eq!(body["tool"], "docs.search");

    let resp = reqwest::Client::new()
        .post(format!("http://{addr}/admin/kb/rebuild"))
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let body = resp.json::<Value>().await.unwrap_or(json!({}));
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], true);
    assert!(body["document_count"].as_u64().unwrap_or(0) >= 1);

    let (status, body) = get(
        addr,
        &sid,
        "/admin/kb/search?q=refund&audience=operator&limit=5",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["audience"], "operator");
    assert!(body["citations"].as_array().is_some());
    handle.abort();
}

#[tokio::test]
async fn uninitialized_slot_returns_503() {
    let operator_value = toml::Value::Table(toml::toml! {
        [operator]
        instructions = "ops"
        [knowledge]
        enabled = true
    });
    let slot = AssistantRuntimeSlot::new(Some(operator_value), None, false).unwrap();
    assert!(slot.has_knowledge());
    assert!(slot.get().is_none());

    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("secret123").unwrap();
    users
        .upsert(UserAccount {
            id: "u1".into(),
            username: "alice".into(),
            password,
            status: UserStatus::Active,
            permissions: vec!["kb.manage".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_platform_admin: true,
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let sid = auth.login("alice", "secret123").await.unwrap().session_id;
    let mounted = kb_routes(slot);
    let router = Router::new()
        .merge(mounted.router)
        .layer(auth_session_required(auth));
    let addr = free_addr().await;
    let handle = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        })
        .await
        .ok();
    });
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    let (status, body) = get(addr, &sid, "/admin/kb/status").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    handle.abort();
}
