//! Vertical slice: forge-web + forge-data + forge-auth + axum adapter.
//! Business code does not `use axum::extract`.

use forge_auth::{
    AuthService, CurrentUser, MemorySessionStore, MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_core::AttrMap;
use forge_data::{Executor, MemoryDatabase, Statement, Value};
use forge_di::ContainerBuilder;
use forge_web::{HandlerFn, HandlerFnBody, Inject, Json, Path, Router};
use forge_web_axum::{forge_axum_handler, ForgeAxumState};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone)]
struct AppState {
    db: MemoryDatabase,
}

#[derive(Serialize, Deserialize)]
struct UserIn {
    name: String,
}

#[derive(Serialize, Deserialize)]
struct UserOut {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct LoginIn {
    username: String,
    password: String,
}

#[derive(Serialize)]
struct LoginOut {
    token: String,
}

#[derive(Serialize)]
struct MeOut {
    user_id: String,
    username: String,
    permissions: Vec<String>,
    perm_version: u64,
}

type Auth = AuthService<MemoryUserDirectory, MemorySessionStore>;

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

async fn login(
    Inject(auth): Inject<Auth>,
    Json(input): Json<LoginIn>,
) -> Result<Json<LoginOut>, forge_web::WebError> {
    let session = auth
        .login(&input.username, &input.password)
        .map_err(forge_web::WebError::from)?;
    Ok(Json(LoginOut {
        token: session.session_id,
    }))
}

async fn me(user: CurrentUser) -> Json<MeOut> {
    Json(MeOut {
        user_id: user.user.id,
        username: user.user.username,
        permissions: user.user.permissions,
        perm_version: user.identity.perm_version,
    })
}

async fn get_user(
    Path(id): Path<String>,
    Inject(state): Inject<AppState>,
    _user: CurrentUser,
) -> Result<Json<UserOut>, forge_web::WebError> {
    let row = state
        .db
        .fetch_one(Statement::new("GET", vec![Value::String(id.clone())]))
        .await
        .map_err(|e| forge_web::WebError::Internal(e.to_string()))?
        .ok_or(forge_web::WebError::NotFound)?;
    let name = match row.get("name") {
        Some(Value::String(s)) => s.clone(),
        _ => return Err(forge_web::WebError::Internal("bad row".into())),
    };
    Ok(Json(UserOut { id, name }))
}

async fn create_user(
    Inject(state): Inject<AppState>,
    _user: CurrentUser,
    Json(input): Json<UserIn>,
) -> Result<Json<UserOut>, forge_web::WebError> {
    let id = format!("u-{}", input.name);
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
        .map_err(|e| forge_web::WebError::Internal(e.to_string()))?;
    Ok(Json(UserOut {
        id,
        name: input.name,
    }))
}

#[tokio::main]
async fn main() {
    let db = MemoryDatabase::new();
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    users
        .upsert(UserAccount {
            id: "admin".into(),
            username: "admin".into(),
            password: "admin".into(),
            status: UserStatus::Active,
            permissions: vec!["*".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
        })
        .unwrap();
    let auth = AuthService::new(users, sessions);

    let mut b = ContainerBuilder::new();
    b.singleton::<AppState>(move || Ok(AppState { db: db.clone() }))
        .unwrap();
    b.singleton::<Auth>(move || Ok(auth.clone())).unwrap();
    let container = b.build().unwrap();

    let forge_router = Router::new()
        .get("/health", HandlerFn::new(health))
        .post("/auth/login", HandlerFnBody::new(login))
        .get("/auth/me", HandlerFn::new(me))
        .get("/users/{id}", HandlerFn::new(get_user))
        .post("/users", HandlerFnBody::new(create_user));

    let state = ForgeAxumState {
        container,
        router: forge_router,
    };

    let app = axum::Router::new()
        .fallback(forge_axum_handler)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .expect("bind");
    println!("basic-api on http://127.0.0.1:3000");
    println!("login: POST /auth/login {{\"username\":\"admin\",\"password\":\"admin\"}}");
    axum::serve(listener, app).await.expect("serve");
}
