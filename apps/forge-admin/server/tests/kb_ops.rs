//! Task 28: KB status / rebuild / audience search + configured index path.

#![cfg(feature = "assistant")]

use axum::Router;
use forge_admin_server::http::kb::protected_routes;
use forge_admin_server::http::KbGateway;
use forge_assistant::{DocAudience, DocsToolSource, MemoryKb};
use forge_auth::{
    auth_session_required, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
    UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::AttrMap;
use forge_web_axum::serve_with_shutdown;
use http::{header, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;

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
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let sid = auth.login("alice", "secret123").await.unwrap().session_id;

    let docs = Arc::new(DocsToolSource::new(MemoryKb::new()));
    let gateway = KbGateway::memory(true, "docs.search", index, docs);
    let mounted = protected_routes(gateway);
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

async fn get(addr: SocketAddr, sid: &str, path: &str) -> (StatusCode, Value) {
    let resp = reqwest::Client::new()
        .get(format!("http://{addr}{path}"))
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let v = resp.json::<Value>().await.unwrap_or(json!({}));
    (status, v)
}

async fn post(addr: SocketAddr, sid: &str, path: &str) -> (StatusCode, Value) {
    let resp = reqwest::Client::new()
        .post(format!("http://{addr}{path}"))
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let v = resp.json::<Value>().await.unwrap_or(json!({}));
    (status, v)
}

#[tokio::test]
async fn configured_path_load_rebuild_and_status() {
    let index = write_temp_index();
    let (addr, sid, handle) = boot(vec!["kb.manage".into()], index.clone()).await;

    let (s0, status0) = get(addr, &sid, "/admin/kb/status").await;
    assert_eq!(s0, StatusCode::OK, "{status0}");
    assert_eq!(status0["enabled"], true);
    assert_eq!(status0["index"], index.display().to_string());
    assert_eq!(status0["index_exists"], true);
    assert_eq!(status0["document_count"], 0);

    let (s1, body1) = post(addr, &sid, "/admin/kb/rebuild").await;
    assert_eq!(s1, StatusCode::OK, "{body1}");
    assert_eq!(body1["document_count"], 2);

    let (s2, status2) = get(addr, &sid, "/admin/kb/status").await;
    assert_eq!(s2, StatusCode::OK, "{status2}");
    assert_eq!(status2["document_count"], 2);
    assert!(status2["last_rebuild_at"].as_u64().unwrap() > 0);
    handle.abort();
}

#[tokio::test]
async fn audience_filtering_and_citations() {
    let index = write_temp_index();
    let (addr, sid, handle) = boot(vec!["kb.manage".into()], index).await;
    let (_s, _) = post(addr, &sid, "/admin/kb/rebuild").await;

    let (sc, customer) = get(
        addr,
        &sid,
        "/admin/kb/search?q=refund&audience=customer&limit=10",
    )
    .await;
    assert_eq!(sc, StatusCode::OK, "{customer}");
    let cites = customer["citations"].as_array().unwrap();
    assert!(
        cites.iter().all(|c| c["path"] != "docs/kb/sop-operator.md"),
        "operator SOP leaked to customer: {customer}"
    );

    let (so, operator) = get(
        addr,
        &sid,
        "/admin/kb/search?q=refund&audience=operator&limit=10",
    )
    .await;
    assert_eq!(so, StatusCode::OK, "{operator}");
    let ops = operator["citations"].as_array().unwrap();
    assert!(
        ops.iter().any(|c| {
            c["path"] == "docs/kb/sop-operator.md"
                && c["snippet"].as_str().unwrap_or("").contains("refund")
                && !c["version"].as_str().unwrap_or("").is_empty()
        }),
        "expected cited operator SOP: {operator}"
    );
    handle.abort();
}

#[tokio::test]
async fn kb_manage_required() {
    let index = write_temp_index();
    let (addr, sid, handle) = boot(vec!["assistant.chat".into()], index).await;
    let (status, body) = get(addr, &sid, "/admin/kb/status").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    handle.abort();
}

#[tokio::test]
async fn memory_index_parse_round_trip() {
    let index = write_temp_index();
    let docs = DocsToolSource::new(MemoryKb::new());
    let n = docs.load_index_file(&index).unwrap();
    assert_eq!(n, 2);
    let hits = docs
        .kb
        .search("orders", forge_assistant::Audience::Customer, 5);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].audience, DocAudience::Public);
    assert!(!hits[0].snippet.is_empty());
}
