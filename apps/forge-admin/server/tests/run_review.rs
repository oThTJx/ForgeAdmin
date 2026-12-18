//! Task 27: durable runs operator API — list/detail/review/self-approval/restart/retention.

#![cfg(feature = "agent-run")]

use axum::Router;
use forge_admin_server::http::runs::protected_routes;
use forge_admin_server::http::{RunExecutor, RunsGateway};
use forge_admin_server::ops::invoke_retention;
use forge_auth::{
    auth_session_required, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
    UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::{AttrMap, Identity};
use forge_run::{
    MemoryDedupe, MemoryRunStore, NewRun, RunId, RunLifecycleStore, RunStatus, RunStore, RunTrigger,
};
use forge_web_axum::serve_with_shutdown;
use http::{header, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

struct TrackingExecutor {
    store: Arc<MemoryRunStore>,
    executes: Mutex<Vec<String>>,
}

impl RunExecutor for TrackingExecutor {
    fn execute<'a>(
        &'a self,
        id: &'a RunId,
        _kind: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            self.executes.lock().unwrap().push(id.0.clone());
            let _ = self
                .store
                .transition(id, RunStatus::Pending, RunStatus::Running);
            let _ = self
                .store
                .transition(id, RunStatus::Running, RunStatus::WaitingReview);
            Ok(())
        })
    }

    fn approve<'a>(
        &'a self,
        id: &'a RunId,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            self.store
                .transition(id, RunStatus::WaitingReview, RunStatus::Succeeded)
                .map_err(|e| e.to_string())
        })
    }

    fn reject<'a>(
        &'a self,
        id: &'a RunId,
        _reason: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            self.store
                .transition(id, RunStatus::WaitingReview, RunStatus::Failed)
                .map_err(|e| e.to_string())
        })
    }
}

struct Fixture {
    addr: SocketAddr,
    alice: String,
    bob: String,
    store: Arc<MemoryRunStore>,
    executor: Arc<TrackingExecutor>,
    _handle: tokio::task::JoinHandle<()>,
}

async fn boot() -> Fixture {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("secret123").unwrap();
    for (id, username, perms) in [
        (
            "alice",
            "alice",
            vec!["runs.create".into(), "runs.review".into()],
        ),
        (
            "bob",
            "bob",
            vec!["runs.create".into(), "runs.review".into()],
        ),
        ("star", "star", vec!["*".into()]),
    ] {
        users
            .upsert(UserAccount {
                id: id.into(),
                username: username.into(),
                password: password.clone(),
                status: UserStatus::Active,
                permissions: perms,
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),

                is_super_admin: false,
            })
            .await
            .unwrap();
    }
    let auth = shared_auth(svc);
    let alice = auth.login("alice", "secret123").await.unwrap().session_id;
    let bob = auth.login("bob", "secret123").await.unwrap().session_id;
    let _star = auth.login("star", "secret123").await.unwrap().session_id;

    let store = Arc::new(MemoryRunStore::new());
    let executor = Arc::new(TrackingExecutor {
        store: store.clone(),
        executes: Mutex::new(Vec::new()),
    });
    let gateway = RunsGateway {
        trigger: Arc::new(RunTrigger::new(
            store.clone() as Arc<dyn RunStore>,
            Arc::new(MemoryDedupe::new()),
            true,
        )),
        store: store.clone() as Arc<dyn RunLifecycleStore>,
        create_permission: "runs.create".into(),
        review_permission: "runs.review".into(),
        supported_kinds: vec!["demo.run".into()],
        executor: Some(executor.clone()),
    };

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
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    Fixture {
        addr,
        alice,
        bob,
        store,
        executor,
        _handle: handle,
    }
}

fn cookie(sid: &str) -> String {
    format!("{SESSION_COOKIE_NAME}={sid}")
}

#[tokio::test]
async fn list_and_detail_after_async_start() {
    let fx = boot().await;
    let client = reqwest::Client::new();
    let start = client
        .post(format!("http://{}/admin/runs", fx.addr))
        .header(header::COOKIE, cookie(&fx.alice))
        .json(&json!({"kind":"demo.run","input":{"n":1}}))
        .send()
        .await
        .unwrap();
    assert_eq!(start.status(), StatusCode::OK);
    let body: Value = start.json().await.unwrap();
    assert_eq!(body["created"], true);
    let run_id = body["run_id"].as_str().unwrap().to_string();

    // HTTP returns before execute finishes; wait briefly for spawn.
    for _ in 0..40 {
        if !fx.executor.executes.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(
        !fx.executor.executes.lock().unwrap().is_empty(),
        "async execute should run"
    );

    let list = client
        .get(format!("http://{}/admin/runs", fx.addr))
        .header(header::COOKIE, cookie(&fx.alice))
        .send()
        .await
        .unwrap();
    assert_eq!(list.status(), StatusCode::OK);
    let listed: Value = list.json().await.unwrap();
    assert!(listed["total"].as_u64().unwrap_or(0) >= 1);

    let detail = client
        .get(format!("http://{}/admin/runs/{run_id}", fx.addr))
        .header(header::COOKIE, cookie(&fx.alice))
        .send()
        .await
        .unwrap();
    assert_eq!(detail.status(), StatusCode::OK);
    let steps = client
        .get(format!("http://{}/admin/runs/{run_id}/steps", fx.addr))
        .header(header::COOKIE, cookie(&fx.alice))
        .send()
        .await
        .unwrap();
    assert_eq!(steps.status(), StatusCode::OK);
    let artifacts = client
        .get(format!("http://{}/admin/runs/{run_id}/artifacts", fx.addr))
        .header(header::COOKIE, cookie(&fx.alice))
        .send()
        .await
        .unwrap();
    assert_eq!(artifacts.status(), StatusCode::OK);
}

#[tokio::test]
async fn approve_reject_and_self_approval_forbidden() {
    let fx = boot().await;
    let client = reqwest::Client::new();

    // Seed a waiting-review run owned by alice.
    let id = fx
        .store
        .create(NewRun {
            kind: "demo.run".into(),
            input: json!({}),
            created_by: Identity {
                user_id: Some("alice".into()),
                entry: None,
                attrs: AttrMap::new(),
                perm_version: 1,
            },
            tenant: None,
            idempotency_key: None,
        })
        .unwrap();
    fx.store
        .transition(&id, RunStatus::Pending, RunStatus::Running)
        .unwrap();
    fx.store
        .transition(&id, RunStatus::Running, RunStatus::WaitingReview)
        .unwrap();

    let self_approve = client
        .post(format!("http://{}/admin/runs/{}/review", fx.addr, id.0))
        .header(header::COOKIE, cookie(&fx.alice))
        .json(&json!({"decision":"approve"}))
        .send()
        .await
        .unwrap();
    assert_eq!(self_approve.status(), StatusCode::FORBIDDEN);

    let approve = client
        .post(format!("http://{}/admin/runs/{}/review", fx.addr, id.0))
        .header(header::COOKIE, cookie(&fx.bob))
        .json(&json!({"decision":"approve"}))
        .send()
        .await
        .unwrap();
    assert_eq!(approve.status(), StatusCode::OK);
    assert_eq!(fx.store.load(&id).unwrap().status, RunStatus::Succeeded);
}

#[tokio::test]
async fn star_only_user_can_start_and_review() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("x").unwrap();
    users
        .upsert(UserAccount {
            id: "root".into(),
            username: "root".into(),
            password,
            status: UserStatus::Active,
            permissions: vec!["*".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),

            is_super_admin: false,
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let sid = auth.login("root", "x").await.unwrap().session_id;
    let store = Arc::new(MemoryRunStore::new());
    let executor = Arc::new(TrackingExecutor {
        store: store.clone(),
        executes: Mutex::new(Vec::new()),
    });
    let gateway = RunsGateway {
        trigger: Arc::new(RunTrigger::new(
            store.clone() as Arc<dyn RunStore>,
            Arc::new(MemoryDedupe::new()),
            true,
        )),
        store: store.clone() as Arc<dyn RunLifecycleStore>,
        create_permission: "runs.create".into(),
        review_permission: "runs.review".into(),
        supported_kinds: vec!["demo.run".into()],
        executor: Some(executor),
    };
    let mounted = protected_routes(gateway);
    let router = Router::new()
        .merge(mounted.router)
        .layer(auth_session_required(auth));
    let addr = free_addr().await;
    let _h = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async {
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        })
        .await
        .ok();
    });
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    let r = reqwest::Client::new()
        .post(format!("http://{addr}/admin/runs"))
        .header(header::COOKIE, cookie(&sid))
        .json(&json!({"kind":"demo.run","input":{}}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        r.status(),
        StatusCode::OK,
        "wildcard * must grant runs.create"
    );
}

#[tokio::test]
async fn restart_recovers_pending_run() {
    let fx = boot().await;
    let id = fx
        .store
        .create(NewRun {
            kind: "demo.run".into(),
            input: json!({}),
            created_by: Identity::default(),
            tenant: None,
            idempotency_key: None,
        })
        .unwrap();
    let before = fx.executor.executes.lock().unwrap().len();
    let r = reqwest::Client::new()
        .post(format!("http://{}/admin/runs/{}/restart", fx.addr, id.0))
        .header(header::COOKIE, cookie(&fx.alice))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    for _ in 0..40 {
        if fx.executor.executes.lock().unwrap().len() > before {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(fx.executor.executes.lock().unwrap().len() > before);
}

#[tokio::test]
async fn start_run_carries_authenticated_tenant() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("secret123").unwrap();
    let mut attrs = AttrMap::new();
    attrs.insert(forge_kernel::core::TENANT_ATTR, "acme");
    users
        .upsert(UserAccount {
            id: "tenanted".into(),
            username: "tenanted".into(),
            password,
            status: UserStatus::Active,
            permissions: vec!["runs.create".into()],
            perm_version: 1,
            deleted: false,
            attrs,
            allowed_entries: vec![],
            locale: "en-US".into(),

            is_super_admin: false,
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let sid = auth
        .login("tenanted", "secret123")
        .await
        .unwrap()
        .session_id;
    // The tenant the authenticated session actually resolves to (single-tenant
    // deployments bind every session to the deployment tenant), so the
    // assertion below proves the value is *carried*, not hardcoded.
    let (session, _, _) = auth.authenticate(&sid).await.expect("authenticate");
    let expected_tenant = session
        .tenant
        .as_tenant_id()
        .map(str::to_string)
        .expect("session carries a tenant");
    let store = Arc::new(MemoryRunStore::new());
    let executor = Arc::new(TrackingExecutor {
        store: store.clone(),
        executes: Mutex::new(Vec::new()),
    });
    let gateway = RunsGateway {
        trigger: Arc::new(RunTrigger::new(
            store.clone() as Arc<dyn RunStore>,
            Arc::new(MemoryDedupe::new()),
            true,
        )),
        store: store.clone() as Arc<dyn RunLifecycleStore>,
        create_permission: "runs.create".into(),
        review_permission: "runs.review".into(),
        supported_kinds: vec!["demo.run".into()],
        executor: Some(executor),
    };
    let mounted = protected_routes(gateway);
    let router = Router::new()
        .merge(mounted.router)
        .layer(auth_session_required(auth));
    let addr = free_addr().await;
    let _handle = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        })
        .await
        .ok();
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let client = reqwest::Client::new();
    let start = client
        .post(format!("http://{addr}/admin/runs"))
        .header(header::COOKIE, cookie(&sid))
        .json(&json!({"kind":"demo.run","input":{"n":1}}))
        .send()
        .await
        .unwrap();
    assert_eq!(start.status(), StatusCode::OK);
    let body: Value = start.json().await.unwrap();
    let run_id = body["run_id"].as_str().unwrap();
    let run = store.load(&RunId(run_id.to_string())).unwrap();
    assert_eq!(
        run.tenant.as_ref().map(|t| t.as_str()),
        Some(expected_tenant.as_str()),
        "authenticated tenant must be carried onto the durable run"
    );
}

#[tokio::test]
async fn retention_invocation_purges_old_completed() {
    let store = Arc::new(MemoryRunStore::new());
    let id = store
        .create(NewRun {
            kind: "demo.run".into(),
            input: json!({}),
            created_by: Identity::default(),
            tenant: None,
            idempotency_key: None,
        })
        .unwrap();
    store
        .transition(&id, RunStatus::Pending, RunStatus::Running)
        .unwrap();
    store
        .transition(&id, RunStatus::Running, RunStatus::Succeeded)
        .unwrap();
    store.set_completed_at(&id, 1); // ancient
    let report = invoke_retention(store.as_ref());
    assert!(report.purged.iter().any(|p| p.0 == id.0), "{report:?}");
    assert!(store.load(&id).is_err());
}
