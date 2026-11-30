//! Proves a consumer can depend **only** on the umbrella `forge` crate.

use forge::auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, CurrentUser, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus,
};
use forge::core::AttrMap;
use forge::data::{Executor, MemoryDatabase, Statement, Value};
use forge::di::ContainerBuilder;
use forge::web::{
    rules, AccessLogMiddleware, CorsMiddleware, HandlerFn, HandlerFnBody, HttpListenConfig, Inject,
    Json, OpenApiBuilder, OpenApiInfo, OperationDoc, Path, ProbeGate, RateLimitMiddleware,
    ReadyReport, RequestIdMiddleware, RequestValidate, Router, SecurityHeadersMiddleware,
    TimeoutMiddleware, ValidatedJson, ValidationError, WebResponse,
};
use forge::web_axum::{serve_with_probes, ForgeAxumState};
use http::Method;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
struct AppState {
    db: MemoryDatabase,
}

#[derive(Clone)]
struct OpenApiDoc(serde_json::Value);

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

async fn health(Inject(gate): Inject<ProbeGate>) -> WebResponse {
    let report = gate.liveness();
    WebResponse::json(report.http_status(), &report).expect("health json")
}

async fn ready(Inject(gate): Inject<ProbeGate>) -> WebResponse {
    let report: ReadyReport = gate.readiness();
    WebResponse::json(report.http_status(), &report).expect("ready json")
}

async fn openapi(Inject(doc): Inject<OpenApiDoc>) -> Json<serde_json::Value> {
    Json(doc.0.clone())
}

async fn login(
    Inject(auth): Inject<dyn AuthGateway>,
    ValidatedJson(input): ValidatedJson<LoginIn>,
) -> Result<Json<LoginOut>, forge::web::WebError> {
    let session = auth
        .login(&input.username, &input.password)
        .await
        .map_err(forge::web::WebError::from)?;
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
    Inject(auth): Inject<dyn AuthGateway>,
    user: CurrentUser,
) -> Result<Json<serde_json::Value>, forge::web::WebError> {
    auth.logout(&user.session_id)
        .await
        .map_err(forge::web::WebError::from)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn create_item(
    Inject(state): Inject<AppState>,
    _user: CurrentUser,
    ValidatedJson(input): ValidatedJson<ItemIn>,
) -> Result<Json<ItemOut>, forge::web::WebError> {
    let id = format!("i-{}", input.name);
    state
        .db
        .execute(Statement::new(
            "INSERT",
            vec![
                Value::String(id.clone()),
                Value::Json(serde_json::json!({ "name": input.name })),
            ],
        ))
        .await
        .map_err(|e| forge::web::WebError::Internal(e.to_string()))?;
    Ok(Json(ItemOut {
        id,
        name: input.name,
    }))
}

async fn get_item(
    Path(id): Path<String>,
    Inject(state): Inject<AppState>,
    _user: CurrentUser,
) -> Result<Json<ItemOut>, forge::web::WebError> {
    let row = state
        .db
        .fetch_one(Statement::new("GET", vec![Value::String(id.clone())]))
        .await
        .map_err(|e| forge::web::WebError::Internal(e.to_string()))?
        .ok_or(forge::web::WebError::NotFound)?;
    let name = match row.get("name") {
        Some(Value::String(s)) => s.clone(),
        _ => return Err(forge::web::WebError::Internal("bad row".into())),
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
        })
        .await
        .unwrap();
    let auth = shared_auth(auth_svc);

    let protected = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .post("/auth/logout", HandlerFn::new(logout))
        .get("/auth/me", HandlerFn::new(me))
        .post("/items", HandlerFnBody::new(create_item))
        .get("/items/{id}", HandlerFn::new(get_item));

    let probes = ProbeGate::new();

    let api = Router::new()
        .layer(Arc::new(AccessLogMiddleware::stderr()))
        .layer(Arc::new(CorsMiddleware::new()))
        .layer(Arc::new(SecurityHeadersMiddleware::new()))
        .layer(Arc::new(RateLimitMiddleware::new(
            300,
            Duration::from_secs(60),
        )))
        .layer(Arc::new(TimeoutMiddleware::new(Duration::from_secs(30))))
        .layer(Arc::new(RequestIdMiddleware::new()))
        .get("/health", HandlerFn::new(health))
        .get("/ready", HandlerFn::new(ready))
        .post("/auth/login", HandlerFnBody::new(login))
        .nest("", protected);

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
            .build(&api);

    let router = api.get("/openapi.json", HandlerFn::new(openapi));

    let mut b = ContainerBuilder::new();
    b.singleton::<AppState>(move || Ok(AppState { db: db.clone() }))
        .unwrap();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    b.singleton::<OpenApiDoc>(move || Ok(OpenApiDoc(openapi_value.clone())))
        .unwrap();
    let probes_di = probes.clone();
    b.singleton::<ProbeGate>(move || Ok(probes_di.clone()))
        .unwrap();
    let container = b.build().unwrap();

    let state = ForgeAxumState::new(container, router);
    let listen = HttpListenConfig::from_env_or("127.0.0.1", 3002)
        .unwrap_or_else(|_| HttpListenConfig::new("127.0.0.1", 3002));
    let addr = listen.socket_addr().expect("listen addr");
    println!("forge-api (umbrella) on http://{addr}");
    println!(
        "env: FORGE_HTTP_ADDR | FORGE_HTTP_HOST+PORT · probes /health /ready · Ctrl-C clears ready"
    );
    serve_with_probes(addr, state, probes).await.expect("serve");
}
