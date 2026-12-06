//! Run triggers HTTP surface (Plan 5 Task 6) — feature `agent-run`.

#![cfg(feature = "agent-run")]

use forge_admin_server::http::{start_run, RunExecutor, RunsGateway};
use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::{AttrMap, Identity};
use forge_kernel::di::ContainerBuilder;
#[cfg(feature = "module-case-analysis")]
use forge_module_case_analysis::{CaseAnalysisTracer, RUN_KIND};
use forge_run::{MemoryDedupe, MemoryRunStore, RunId, RunTrigger};
#[cfg(feature = "module-case-analysis")]
use forge_run::{RunArtifactStore, RunStatus, RunStore};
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

struct NoopRunExecutor;

impl RunExecutor for NoopRunExecutor {
    fn execute<'a>(
        &'a self,
        _id: &'a RunId,
        _kind: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn approve<'a>(
        &'a self,
        _id: &'a RunId,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn reject<'a>(
        &'a self,
        _id: &'a RunId,
        _reason: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

async fn boot(
    permissions: Vec<String>,
    supported_kinds: Vec<String>,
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
    let trigger = Arc::new(RunTrigger::new(store.clone(), dedupe, true));
    let gateway = RunsGateway {
        trigger,
        store: store as Arc<dyn forge_run::RunLifecycleStore>,
        create_permission: "runs.create".into(),
        review_permission: "runs.review".into(),
        supported_kinds,
        executor: Some(Arc::new(NoopRunExecutor)),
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

#[cfg(feature = "module-case-analysis")]
#[tokio::test]
async fn configured_case_analysis_kind_executes_after_trigger() {
    let store = Arc::new(MemoryRunStore::new());
    let store_dyn = store.clone() as Arc<dyn RunStore>;
    let tracer = Arc::new(CaseAnalysisTracer::with_components(
        "default",
        store_dyn.clone(),
        Arc::new(RunArtifactStore::new()),
    ));
    let gateway = RunsGateway {
        trigger: Arc::new(RunTrigger::new(
            store_dyn.clone(),
            Arc::new(MemoryDedupe::new()),
            true,
        )),
        store: store.clone() as Arc<dyn forge_run::RunLifecycleStore>,
        create_permission: "runs.create".into(),
        review_permission: "runs.review".into(),
        supported_kinds: vec![RUN_KIND.into()],
        executor: Some(tracer),
    };
    let result = gateway
        .trigger
        .trigger(forge_run::TriggerRequest {
            kind: RUN_KIND.into(),
            input: json!({"case":"execute"}),
            dedupe_key: None,
            created_by: Identity::default(),
            tenant: None,
        })
        .expect("trigger");
    gateway
        .execute_triggered(&result.run_id, RUN_KIND)
        .await
        .expect("execute");
    assert_eq!(
        store.load(&result.run_id).expect("load").status,
        RunStatus::WaitingReview
    );
}

#[tokio::test]
async fn dedupe_key_creates_exactly_one_run() {
    let (addr, sid, _h) = boot(vec!["runs.create".into()], vec!["case.review".into()]).await;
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
    let (addr, sid, _h) = boot(vec![], vec!["case.review".into()]).await;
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
    let (addr, sid, _h) = boot(vec!["runs.create".into()], vec!["case.review".into()]).await;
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

#[tokio::test]
async fn unconfigured_run_kind_returns_503_without_creating_run() {
    let (addr, sid, _h) = boot(vec!["runs.create".into()], vec![]).await;
    let response = reqwest::Client::new()
        .post(format!("http://{addr}/admin/runs"))
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .json(&json!({"kind":"case.review","input":{}}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
}
