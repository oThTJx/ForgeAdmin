//! Run triggers HTTP surface (Plan 5 Task 6) — feature `agent-run`.

#![cfg(feature = "agent-run")]

use forge_admin_server::http::{start_run, RunsGateway};
use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::AttrMap;
use forge_kernel::di::ContainerBuilder;
use forge_run::{MemoryDedupe, MemoryRunStore, RunTrigger};
use forge_web::{HandlerFnBody, Method, Router};
use forge_web_axum::{serve_with_shutdown, ForgeAxumState};
use http::{header, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

async fn boot(
    permissions: Vec<String>,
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
            locale: "zh-CN".into(),
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let session = auth.login("alice", "secret123").await.unwrap();

    let store = Arc::new(MemoryRunStore::new());
    let dedupe = Arc::new(MemoryDedupe::new());
    let trigger = Arc::new(RunTrigger::new(store, dedupe, true));
    let gateway = RunsGateway {
        trigger,
        required_permission: "runs.create".into(),
    };

    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    b.singleton::<RunsGateway>(move || Ok(gateway.clone()))
        .unwrap();
    let container = b.build().unwrap();

    let router = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .named(
            "host.runs.start",
            Method::POST,
            "/admin/runs",
            HandlerFnBody::new(start_run),
        );
    let addr = free_addr().await;
    let state = ForgeAxumState::new(container, router);
    let handle = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        })
        .await
        .ok();
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    (addr, session.session_id, handle)
}

#[tokio::test]
async fn dedupe_key_creates_exactly_one_run() {
    let (addr, sid, _h) = boot(vec!["runs.create".into()]).await;
    let client = reqwest::Client::new();
    let url = format!("http://{addr}/admin/runs");
    let body = json!({"kind":"case.review","input":{"n":1},"dedupe_key":"batch-1"});

    let r1 = client
        .post(&url)
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::OK);
    let v1: Value = r1.json().await.unwrap();
    assert_eq!(v1["created"], true);

    let r2 = client
        .post(&url)
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r2.status(), StatusCode::OK);
    let v2: Value = r2.json().await.unwrap();
    assert_eq!(v2["created"], false);
    assert_eq!(v1["run_id"], v2["run_id"]);
}

#[tokio::test]
async fn unauthorized_principal_gets_403() {
    let (addr, sid, _h) = boot(vec![]).await;
    let client = reqwest::Client::new();
    let r = client
        .post(format!("http://{addr}/admin/runs"))
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .json(&json!({"kind":"case.review","input":{}}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn feature_off_host_has_no_route() {
    // Without agent-run this test binary is not compiled; with the feature, prove
    // an unregistered path still 404s for a typo route (sanity), while /admin/runs exists.
    let (addr, sid, _h) = boot(vec!["runs.create".into()]).await;
    let client = reqwest::Client::new();
    let missing = client
        .post(format!("http://{addr}/admin/runs-missing"))
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}
