//! Vertical slice: forge-web + forge-data + forge-auth + axum adapter.
//! Business code does not `use axum::extract`.
//!
//! Default: memory users + sessions.
//! `--features postgres` + `FORGE_DATABASE_URL`: Pg data + Pg auth (ADR-012/014/015).

use forge_auth::{shared_auth, AuthGateway, AuthService, CurrentUser, UserAccount, UserStatus};
use forge_core::AttrMap;
use forge_data::{Executor, Statement, Value};
use forge_di::ContainerBuilder;
use forge_web::{HandlerFn, HandlerFnBody, HttpListenConfig, Inject, Json, Path, Router};
use forge_web_axum::{serve, ForgeAxumState};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[cfg(not(feature = "postgres"))]
use forge_auth::{MemorySessionStore, MemoryUserDirectory};
#[cfg(not(feature = "postgres"))]
use forge_data::MemoryDatabase;

#[cfg(feature = "postgres")]
use forge_auth::{PgSessionStore, PgUserDirectory, UserDirectory};
#[cfg(feature = "postgres")]
use forge_data::{Migration, Migrator};
#[cfg(feature = "postgres")]
use forge_data_postgres::{PgDatabase, PgMigrationStore};

#[derive(Clone)]
enum AppDb {
    #[cfg(not(feature = "postgres"))]
    Memory(MemoryDatabase),
    #[cfg(feature = "postgres")]
    Postgres(PgDatabase),
}

impl AppDb {
    async fn get_user(&self, id: &str) -> Result<Option<UserOut>, forge_web::WebError> {
        match self {
            #[cfg(not(feature = "postgres"))]
            Self::Memory(db) => {
                let row = db
                    .fetch_one(Statement::new("GET", vec![Value::String(id.to_string())]))
                    .await
                    .map_err(|e| forge_web::WebError::Internal(e.to_string()))?;
                Ok(row.map(|row| {
                    let name = match row.get("name") {
                        Some(Value::String(s)) => s.clone(),
                        _ => String::new(),
                    };
                    UserOut {
                        id: id.to_string(),
                        name,
                    }
                }))
            }
            #[cfg(feature = "postgres")]
            Self::Postgres(db) => {
                let row = db
                    .fetch_one(Statement::new(
                        "SELECT id, name FROM users WHERE id = $1",
                        vec![Value::String(id.to_string())],
                    ))
                    .await
                    .map_err(|e| forge_web::WebError::Internal(e.to_string()))?;
                Ok(row.map(|row| {
                    let name = match row.get("name") {
                        Some(Value::String(s)) => s.clone(),
                        _ => String::new(),
                    };
                    UserOut {
                        id: id.to_string(),
                        name,
                    }
                }))
            }
        }
    }

    async fn create_user(&self, name: &str) -> Result<UserOut, forge_web::WebError> {
        let id = format!("u-{name}");
        match self {
            #[cfg(not(feature = "postgres"))]
            Self::Memory(db) => {
                db.execute(Statement::new(
                    "INSERT",
                    vec![
                        Value::String(id.clone()),
                        Value::Json(serde_json::json!({ "name": name })),
                    ],
                ))
                .await
                .map_err(|e| forge_web::WebError::Internal(e.to_string()))?;
            }
            #[cfg(feature = "postgres")]
            Self::Postgres(db) => {
                db.execute(Statement::new(
                    "INSERT INTO users (id, name) VALUES ($1, $2)
                     ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name",
                    vec![Value::String(id.clone()), Value::String(name.to_string())],
                ))
                .await
                .map_err(|e| forge_web::WebError::Internal(e.to_string()))?;
            }
        }
        Ok(UserOut {
            id,
            name: name.to_string(),
        })
    }
}

#[derive(Clone)]
struct AppState {
    db: AppDb,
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

fn admin_account(password_hash: String) -> UserAccount {
    UserAccount {
        id: "admin".into(),
        username: "admin".into(),
        password: password_hash,
        status: UserStatus::Active,
        permissions: vec!["*".into()],
        perm_version: 1,
        deleted: false,
        attrs: AttrMap::new(),
        allowed_entries: vec![],
    }
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

async fn login(
    Inject(auth): Inject<dyn AuthGateway>,
    Json(input): Json<LoginIn>,
) -> Result<Json<LoginOut>, forge_web::WebError> {
    let session = auth
        .login(&input.username, &input.password)
        .await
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
    let user = state
        .db
        .get_user(&id)
        .await?
        .ok_or(forge_web::WebError::NotFound)?;
    Ok(Json(user))
}

async fn create_user(
    Inject(state): Inject<AppState>,
    _user: CurrentUser,
    Json(input): Json<UserIn>,
) -> Result<Json<UserOut>, forge_web::WebError> {
    let user = state.db.create_user(&input.name).await?;
    Ok(Json(user))
}

struct Boot {
    db: AppDb,
    auth: forge_auth::SharedAuth,
}

async fn boot() -> Boot {
    #[cfg(feature = "postgres")]
    {
        let url = std::env::var("FORGE_DATABASE_URL")
            .unwrap_or_else(|_| panic!("postgres feature requires FORGE_DATABASE_URL"));
        let pg = PgDatabase::connect(&url)
            .await
            .unwrap_or_else(|e| panic!("connect postgres: {e}"));
        let store = PgMigrationStore::new(pg.clone());
        let migrator = Migrator::new(vec![Migration::new(
            1,
            "create_users",
            "CREATE TABLE IF NOT EXISTS users (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL
            )",
        )])
        .expect("migrator");
        migrator
            .up(&store)
            .await
            .unwrap_or_else(|e| panic!("migrate: {e}"));

        let users = Arc::new(PgUserDirectory::new(pg.clone()));
        let sessions = Arc::new(PgSessionStore::new(pg.clone()));
        users
            .ensure_schema()
            .await
            .unwrap_or_else(|e| panic!("auth schema: {e}"));
        let auth_svc = AuthService::new(users.clone(), sessions);
        users
            .save(admin_account(auth_svc.hash_password("admin").unwrap()))
            .await
            .unwrap_or_else(|e| panic!("seed admin: {e}"));
        let auth = shared_auth(auth_svc);
        println!("basic-api storage: postgres (data + auth)");
        Boot {
            db: AppDb::Postgres(pg),
            auth,
        }
    }

    #[cfg(not(feature = "postgres"))]
    {
        let users = Arc::new(MemoryUserDirectory::new());
        let sessions = Arc::new(MemorySessionStore::new());
        let auth_svc = AuthService::new(users.clone(), sessions);
        users
            .upsert(admin_account(auth_svc.hash_password("admin").unwrap()))
            .await
            .unwrap();
        let auth = shared_auth(auth_svc);
        println!("basic-api storage: memory");
        Boot {
            db: AppDb::Memory(MemoryDatabase::new()),
            auth,
        }
    }
}

#[tokio::main]
async fn main() {
    let Boot { db, auth } = boot().await;

    let mut b = ContainerBuilder::new();
    b.singleton::<AppState>(move || Ok(AppState { db: db.clone() }))
        .unwrap();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    let container = b.build().unwrap();

    let forge_router = Router::new()
        .get("/health", HandlerFn::new(health))
        .post("/auth/login", HandlerFnBody::new(login))
        .get("/auth/me", HandlerFn::new(me))
        .get("/users/{id}", HandlerFn::new(get_user))
        .post("/users", HandlerFnBody::new(create_user));

    let state = ForgeAxumState::new(container, forge_router);
    let listen =
        HttpListenConfig::from_env().unwrap_or_else(|_| HttpListenConfig::new("127.0.0.1", 3000));
    let addr = listen.socket_addr().expect("listen addr");
    println!("basic-api on http://{addr}");
    println!("login: POST /auth/login {{\"username\":\"admin\",\"password\":\"admin\"}}");
    serve(addr, state).await.expect("serve");
}
