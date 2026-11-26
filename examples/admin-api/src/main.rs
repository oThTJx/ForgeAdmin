//! Multi-entry sample (ADR-010): same Admin stack, different entry + attrs.
//! Attr keys like `site` are **app-chosen** — not framework tenant/store types.

use forge_admin::{
    notes_resource, AdminPrincipal, AdminRuntime, MemoryNotesStore, PermissionPolicy, RecordId,
    UserQuery,
};
use forge_auth::{
    AuthService, CurrentUser, MemorySessionStore, MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_core::AttrMap;
use forge_di::ContainerBuilder;
use forge_web::{HandlerFn, HandlerFnBody, Inject, Json, Path, Router};
use forge_web_axum::{forge_axum_handler, ForgeAxumState};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

type Auth = AuthService<MemoryUserDirectory, MemorySessionStore>;
type NotesAdmin = Arc<AdminRuntime<PermissionPolicy>>;

#[derive(Deserialize)]
struct LoginIn {
    username: String,
    password: String,
    /// Which port / product surface (app-defined name).
    entry: Option<String>,
}

#[derive(Serialize)]
struct LoginOut {
    token: String,
    entry: Option<String>,
}

#[derive(Serialize)]
struct MeOut {
    user_id: String,
    username: String,
    entry: Option<String>,
    attrs: serde_json::Map<String, serde_json::Value>,
    permissions: Vec<String>,
}

fn principal(user: &CurrentUser) -> AdminPrincipal {
    AdminPrincipal::from_identity(user.identity.clone(), user.user.permissions.clone())
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

async fn login(
    Inject(auth): Inject<Auth>,
    Json(input): Json<LoginIn>,
) -> Result<Json<LoginOut>, forge_web::WebError> {
    let session = auth
        .login_with_entry(&input.username, &input.password, input.entry.as_deref())
        .map_err(forge_web::WebError::from)?;
    Ok(Json(LoginOut {
        token: session.session_id,
        entry: session.entry_id,
    }))
}

async fn me(user: CurrentUser) -> Json<MeOut> {
    let mut attrs = serde_json::Map::new();
    for (k, v) in user.identity.attrs.iter() {
        attrs.insert(k.to_string(), serde_json::json!(v));
    }
    Json(MeOut {
        user_id: user.user.id,
        username: user.user.username,
        entry: user.identity.entry.map(|e| e.0),
        attrs,
        permissions: user.user.permissions,
    })
}

async fn list_notes(
    user: CurrentUser,
    Inject(admin): Inject<NotesAdmin>,
) -> Result<Json<serde_json::Value>, forge_web::WebError> {
    let rows = admin
        .list(
            &principal(&user),
            UserQuery {
                resource_id: "notes".into(),
                limit: None,
            },
        )
        .map_err(forge_web::WebError::from)?;
    let data: Vec<_> = rows.into_iter().map(|r| r.data).collect();
    Ok(Json(serde_json::json!({ "items": data })))
}

async fn get_note(
    Path(id): Path<String>,
    user: CurrentUser,
    Inject(admin): Inject<NotesAdmin>,
) -> Result<Json<serde_json::Value>, forge_web::WebError> {
    let found = admin
        .view(&principal(&user), "notes", &RecordId::new(id))
        .map_err(forge_web::WebError::from)?;
    match found {
        Some(r) => Ok(Json(r.data)),
        None => Err(forge_web::WebError::NotFound),
    }
}

async fn publish_note(
    Path(id): Path<String>,
    user: CurrentUser,
    Inject(admin): Inject<NotesAdmin>,
    Inject(store): Inject<Arc<MemoryNotesStore>>,
) -> Result<Json<serde_json::Value>, forge_web::WebError> {
    let updated = admin
        .run_action(
            &principal(&user),
            "notes",
            "publish",
            &RecordId::new(id),
            |rec| {
                if let Some(obj) = rec.data.as_object_mut() {
                    obj.insert("published".into(), serde_json::json!(true));
                }
                Ok(())
            },
        )
        .map_err(forge_web::WebError::from)?;
    store.upsert_record(&updated);
    Ok(Json(updated.data))
}

fn seed_users(users: &MemoryUserDirectory) {
    users
        .upsert(UserAccount {
            id: "ops".into(),
            username: "ops".into(),
            password: "ops".into(),
            status: UserStatus::Active,
            permissions: vec![
                "notes.access".into(),
                "notes.publish".into(),
                "notes.scope.all".into(),
            ],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
        })
        .unwrap();

    users
        .upsert(UserAccount {
            id: "alice".into(),
            username: "alice".into(),
            password: "alice".into(),
            status: UserStatus::Active,
            permissions: vec!["notes.access".into(), "notes.publish".into()],
            perm_version: 1,
            deleted: false,
            // App-defined key — could be tenant/store/region/whatever the project needs.
            attrs: AttrMap::new().set("site", "east"),
        })
        .unwrap();

    users
        .upsert(UserAccount {
            id: "bob".into(),
            username: "bob".into(),
            password: "bob".into(),
            status: UserStatus::Active,
            permissions: vec!["notes.access".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new().set("site", "west"),
        })
        .unwrap();
}

#[tokio::main]
async fn main() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    seed_users(&users);
    let auth = AuthService::new(users, sessions);

    let notes = Arc::new(MemoryNotesStore::new());
    notes.insert_with_attrs("n1", "alice", "East note", false, &[("site", "east")]);
    notes.insert_with_attrs("n2", "bob", "West note", false, &[("site", "west")]);
    notes.insert_with_attrs("n3", "x", "Other", false, &[("site", "central")]);

    // Policy told to filter by app key "site" — not a Kernel concept.
    let mut admin_rt = AdminRuntime::new(PermissionPolicy::new().scope_by_attr("site"));
    admin_rt.register(notes_resource(), notes.clone());
    let admin: NotesAdmin = Arc::new(admin_rt);

    let mut b = ContainerBuilder::new();
    b.singleton::<Auth>(move || Ok(auth.clone())).unwrap();
    b.singleton::<NotesAdmin>(move || Ok(admin.clone())).unwrap();
    b.singleton::<Arc<MemoryNotesStore>>(move || Ok(notes.clone()))
        .unwrap();
    let container = b.build().unwrap();

    let forge_router = Router::new()
        .get("/health", HandlerFn::new(health))
        .post("/auth/login", HandlerFnBody::new(login))
        .get("/auth/me", HandlerFn::new(me))
        .get("/admin/notes", HandlerFn::new(list_notes))
        .get("/admin/notes/{id}", HandlerFn::new(get_note))
        .post("/admin/notes/{id}/publish", HandlerFn::new(publish_note));

    let state = ForgeAxumState {
        container,
        router: forge_router,
    };
    let app = axum::Router::new()
        .fallback(forge_axum_handler)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:3001")
        .await
        .expect("bind");
    println!("admin-api on http://127.0.0.1:3001");
    println!("entries are app names; attrs keys are app-defined (demo uses site=east|west)");
    println!("login: POST /auth/login {{\"username\":\"alice\",\"password\":\"alice\",\"entry\":\"console-a\"}}");
    axum::serve(listener, app).await.expect("serve");
}
