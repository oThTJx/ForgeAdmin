use axum::body::Body;
use axum::response::Response;
use axum::Router;
use forge_admin_runtime::SharedAudit;
use forge_auth::{auth_session_required, SharedAuth, SESSION_COOKIE_NAME};
use forge_module_storage::{
    storage_protected_routes, storage_public_routes, SharedStorage, StorageHttpState,
};
use http::Request;
use serde_json::Value;
use tower::ServiceExt;

pub fn storage_app(auth: SharedAuth, storage: SharedStorage, audit: SharedAudit) -> Router {
    storage_app_with_tenant(auth, storage, audit, false)
}

pub fn storage_app_with_tenant(
    auth: SharedAuth,
    storage: SharedStorage,
    audit: SharedAudit,
    tenant_scoped: bool,
) -> Router {
    let state = StorageHttpState {
        storage,
        audit,
        tenant_scoped,
    };
    let public = storage_public_routes(state.clone());
    let protected = storage_protected_routes(state)
        .router
        .layer(auth_session_required(auth));
    Router::new().merge(public.router).merge(protected)
}

pub async fn call(
    router: &Router,
    method: &str,
    path: &str,
    cookie: &str,
    body: Value,
) -> Response {
    let bytes = if body.is_null() {
        Vec::new()
    } else {
        serde_json::to_vec(&body).unwrap()
    };
    let mut builder = Request::builder().method(method).uri(path).header(
        http::header::COOKIE,
        format!("{SESSION_COOKIE_NAME}={cookie}"),
    );
    if !bytes.is_empty() {
        builder = builder.header(http::header::CONTENT_TYPE, "application/json");
    }
    let req = builder.body(Body::from(bytes)).unwrap();
    router.clone().oneshot(req).await.unwrap()
}

#[allow(dead_code)]
pub async fn call_raw(
    router: &Router,
    method: &str,
    path: &str,
    cookie: &str,
    body: Vec<u8>,
    content_type: Option<&str>,
) -> Response {
    let mut builder = Request::builder().method(method).uri(path).header(
        http::header::COOKIE,
        format!("{SESSION_COOKIE_NAME}={cookie}"),
    );
    if let Some(ct) = content_type {
        builder = builder.header(http::header::CONTENT_TYPE, ct);
    }
    let req = builder.body(Body::from(body)).unwrap();
    router.clone().oneshot(req).await.unwrap()
}

#[allow(dead_code)]
pub async fn call_with_headers(
    router: &Router,
    method: &str,
    path: &str,
    cookie: &str,
    extra_headers: &[(&str, &str)],
) -> Response {
    let mut builder = Request::builder().method(method).uri(path).header(
        http::header::COOKIE,
        format!("{SESSION_COOKIE_NAME}={cookie}"),
    );
    for (name, value) in extra_headers {
        builder = builder.header(*name, *value);
    }
    let req = builder.body(Body::empty()).unwrap();
    router.clone().oneshot(req).await.unwrap()
}

pub async fn body_json(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or_default()
}

#[allow(dead_code)]
pub async fn body_bytes(response: Response) -> Vec<u8> {
    axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap_or_default()
        .to_vec()
}
