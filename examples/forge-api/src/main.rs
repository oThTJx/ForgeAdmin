//! Proves a consumer can depend **only** on the umbrella `forge` crate.

use axum::extract::{FromRef, Path, State};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use forge::auth::{
    auth_session_required, shared_auth, AuthService, CurrentUser, MemorySessionStore,
    MemoryUserDirectory, SharedAuth, UserAccount, UserStatus,
};
use forge::core::AttrMap;
use forge::data::{Executor, MemoryDatabase, Statement, Value};
use forge::web::{
    access_log_middleware, cors_middleware, prepare_router, request_id_middleware, rules,
    security_headers_middleware, serve_with_probes, timeout_middleware, CorsConfig,
    HttpListenConfig, OpenApiBuilder, OpenApiInfo, OperationDoc, ProbeGate, RateLimitConfig,
    RequestValidate, RouteCatalog, TracingAccessLog, ValidatedJson, ValidationError, WebError,
};
use http::Method;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
struct AppState {
    db: MemoryDatabase,
    auth: SharedAuth,
    openapi: Arc<serde_json::Value>,
    probes: ProbeGate,
}

impl FromRef<AppState> for SharedAuth {
    fn from_ref(state: &AppState) -> Self {
        state.auth.clone()
    }
}

impl FromRef<AppState> for MemoryDatabase {
    fn from_ref(state: &AppState) -> Self {
        state.db.clone()
    }
}

impl FromRef<AppState> for Arc<serde_json::Value> {
    fn from_ref(state: &AppState) -> Self {
        state.openapi.clone()
    }
}

impl FromRef<AppState> for ProbeGate {
    fn from_ref(state: &AppState) -> Self {
        state.probes.clone()
    }
}

#[derive(Deserialize)]
struct LoginIn {
    username: String,
    password: String,
}

impl RequestValidate for LoginIn {
    fn validate(&self) -> Result<(), Vec<ValidationError>> {
        rules::collect([
            rules::required_str("username", &self.username),
            rules::required_str("password", &self.password),
        ])
    }
}

#[derive(Serialize)]
struct LoginOut {
    token: String,
}

#[derive(Serialize, Deserialize)]
struct ItemIn {
    name: String,
}

impl RequestValidate for ItemIn {
    fn validate(&self) -> Result<(), Vec<ValidationError>> {
        rules::collect([
            rules::required_str("name", &self.name),
            rules::max_len("name", &self.name, 64),
        ])
    }
}

#[derive(Serialize)]
struct ItemOut {
    id: String,
    name: String,
}

async fn health(State(gate): State<ProbeGate>) -> impl IntoResponse {
    let report = gate.liveness();
    (report.http_status(), Json(report))
}

async fn ready(State(gate): State<ProbeGate>) -> impl IntoResponse {
    let report = gate.readiness();
    (report.http_status(), Json(report))
}

async fn openapi(State(doc): State<Arc<serde_json::Value>>) -> Json<serde_json::Value> {
    Json((*doc).clone())
}

async fn login(
    State(auth): State<SharedAuth>,
    ValidatedJson(input): ValidatedJson<LoginIn>,
) -> Result<Json<LoginOut>, WebError> {
    let session = auth
        .login(&input.username, &input.password)
        .await
        .map_err(WebError::from)?;
    Ok(Json(LoginOut {
        token: session.session_id,
    }))
}

async fn me(user: CurrentUser) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "user_id": user.user.id,
        "username": user.user.username,
    }))
}

async fn logout(
    State(auth): State<SharedAuth>,
    user: CurrentUser,
) -> Result<Json<serde_json::Value>, WebError> {
    auth.logout(&user.session_id)
        .await
        .map_err(WebError::from)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn create_item(
    State(db): State<MemoryDatabase>,
    _user: CurrentUser,
    ValidatedJson(input): ValidatedJson<ItemIn>,
) -> Result<Json<ItemOut>, WebError> {
    let id = format!("i-{}", input.name);
    db.execute(Statement::new(
        "INSERT",
        vec![
            Value::String(id.clone()),
            Value::Json(serde_json::json!({ "name": input.name })),
        ],
    ))
    .await
    .map_err(|e| WebError::Internal(e.to_string()))?;
    Ok(Json(ItemOut {
        id,
        name: input.name,
    }))
}

async fn get_item(
    Path(id): Path<String>,
    State(db): State<MemoryDatabase>,
    _user: CurrentUser,
) -> Result<Json<ItemOut>, WebError> {
    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String(id.clone())]))
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?
        .ok_or(WebError::NotFound)?;
    let name = match row.get("name") {
        Some(Value::String(s)) => s.clone(),
        _ => return Err(WebError::Internal("bad row".into())),
    };
    Ok(Json(ItemOut { id, name }))
}

#[tokio::main]
async fn main() {
    let db = MemoryDatabase::new();
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth_svc = AuthService::new(users.clone(), sessions);
    users
        .upsert(UserAccount {
            id: "admin".into(),
            username: "admin".into(),
            password: auth_svc.hash_password("admin").unwrap(),
            status: UserStatus::Active,
            permissions: vec!["*".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
        
            is_platform_admin: false,})
        .await
        .unwrap();
    let auth = shared_auth(auth_svc);
    let probes = ProbeGate::new();

    let catalog = RouteCatalog::new()
        .route(Method::GET, "/health")
        .route(Method::GET, "/ready")
        .route(Method::POST, "/auth/login")
        .route(Method::POST, "/auth/logout")
        .route(Method::GET, "/auth/me")
        .route(Method::POST, "/items")
        .route(Method::GET, "/items/{id}")
        .route(Method::GET, "/openapi.json");

    let openapi_value =
        OpenApiBuilder::new(OpenApiInfo::new("forge-api", "0.1.0").description("Umbrella sample"))
            .operation(
                Method::GET,
                "/health",
                OperationDoc::new().summary("Liveness probe").tag("ops"),
            )
            .operation(
                Method::GET,
                "/ready",
                OperationDoc::new().summary("Readiness probe").tag("ops"),
            )
            .operation(
                Method::POST,
                "/auth/login",
                OperationDoc::new().summary("Login").tag("auth"),
            )
            .operation(
                Method::POST,
                "/auth/logout",
                OperationDoc::new().summary("Logout").tag("auth"),
            )
            .build(&catalog);

    let state = AppState {
        db,
        auth: auth.clone(),
        openapi: Arc::new(openapi_value),
        probes: probes.clone(),
    };

    let public = Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/auth/login", post(login))
        .route("/openapi.json", get(openapi))
        .with_state(state.clone());

    let protected = Router::new()
        .route("/auth/logout", post(logout))
        .route("/auth/me", get(me))
        .route("/items", post(create_item))
        .route("/items/{id}", get(get_item))
        .layer(auth_session_required(auth))
        .with_state(state);

    let access_log = Arc::new(TracingAccessLog);
    let cors = CorsConfig::default();
    let api = prepare_router(Router::new().merge(public).merge(protected), 1024 * 1024)
        .layer(axum::middleware::from_fn({
            let access_log = access_log.clone();
            move |req, next| {
                let access_log = access_log.clone();
                async move { access_log_middleware(access_log, req, next).await }
            }
        }))
        .layer(axum::middleware::from_fn(request_id_middleware))
        .layer(axum::middleware::from_fn({
            let cors = cors.clone();
            move |req, next| {
                let cors = cors.clone();
                async move { cors_middleware(cors, req, next).await }
            }
        }))
        .layer(axum::middleware::from_fn(security_headers_middleware))
        .layer(axum::middleware::from_fn(|req, next| async move {
            timeout_middleware(Duration::from_secs(30), req, next).await
        }))
        .layer(axum::middleware::from_fn({
            let cfg = Arc::new(RateLimitConfig::new(300, Duration::from_secs(60)));
            move |req, next| {
                let cfg = cfg.clone();
                async move { forge::web::rate_limit_middleware(cfg, req, next).await }
            }
        }));

    let listen = HttpListenConfig::from_env_or("127.0.0.1", 3002)
        .unwrap_or_else(|_| HttpListenConfig::new("127.0.0.1", 3002));
    let addr = listen.socket_addr().expect("listen addr");
    println!("forge-api (umbrella) on http://{addr}");
    println!(
        "env: FORGE_HTTP_ADDR | FORGE_HTTP_HOST+PORT · probes /health /ready · Ctrl-C clears ready"
    );
    serve_with_probes(addr, api, probes).await.expect("serve");
}
