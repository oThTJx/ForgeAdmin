//! Multi-entry sample (ADR-010): same Admin stack, different entry + attrs.
//! Uses Refine-compatible CRUD mounts (`mount_resource_crud`).

use forge_admin::{
    mount_access_check, mount_resource_crud, notes_resource, AdminRuntime, MemoryNotesStore,
    PermissionPolicy,
};
use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, CurrentUser, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_core::AttrMap;
use forge_di::ContainerBuilder;
use forge_web::{HandlerFn, HandlerFnBody, HttpListenConfig, Inject, Json, Router};
use forge_web_axum::{serve, ForgeAxumState};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

type NotesAdmin = Arc<AdminRuntime<PermissionPolicy>>;

#[derive(Deserialize)]
struct LoginIn {
    username: String,
    password: String,
    entry: Option<String>,
}

#[derive(Serialize)]
struct LoginOut {
    token: String,
    entry: Option<String>,
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

async fn login(
    Inject(auth): Inject<dyn AuthGateway>,
    Json(input): Json<LoginIn>,
) -> Result<Json<LoginOut>, forge_web::WebError> {
    let session = auth
        .login_with_entry(&input.username, &input.password, input.entry.as_deref())
        .await
        .map_err(forge_web::WebError::from)?;
    Ok(Json(LoginOut {
        token: session.session_id,
        entry: session.entry_id,
    }))
}

async fn me(user: CurrentUser) -> Json<serde_json::Value> {
    let mut attrs = serde_json::Map::new();
    for (k, v) in user.identity.attrs.iter() {
        attrs.insert(k.to_string(), serde_json::json!(v));
    }
    Json(serde_json::json!({
        "user_id": user.user.id,
        "username": user.user.username,
        "entry": user.identity.entry.map(|e| e.0),
        "attrs": attrs,
        "permissions": user.user.permissions,
    }))
}

async fn seed_users(auth: &AuthService<MemoryUserDirectory, MemorySessionStore>) {
    let users = auth.users();
    for (id, username, password, perms, site) in [
        (
            "ops",
            "ops",
            "ops",
            vec![
                "notes.access".into(),
                "notes.create".into(),
                "notes.update".into(),
                "notes.delete".into(),
                "notes.publish".into(),
                "notes.scope.all".into(),
            ],
            None,
        ),
        (
            "alice",
            "alice",
            "alice",
            vec![
                "notes.access".into(),
                "notes.create".into(),
                "notes.update".into(),
                "notes.delete".into(),
                "notes.publish".into(),
            ],
            Some("east"),
        ),
        (
            "bob",
            "bob",
            "bob",
            vec!["notes.access".into()],
            Some("west"),
        ),
    ] {
        let mut attrs = AttrMap::new();
        if let Some(site) = site {
            attrs = attrs.set("site", site);
        }
        users
            .upsert(UserAccount {
                id: id.into(),
                username: username.into(),
                password: auth.hash_password(password).unwrap(),
                status: UserStatus::Active,
                permissions: perms,
                perm_version: 1,
                deleted: false,
                attrs,
                // Alice/bob: console-a only — cannot self-pick admin at login.
                allowed_entries: if id == "ops" {
                    vec!["admin".into(), "console-a".into()]
                } else {
                    vec!["console-a".into()]
                },
            })
            .await
            .unwrap();
    }
}

#[tokio::main]
async fn main() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth_svc = AuthService::new(users, sessions);
    seed_users(&auth_svc).await;
    let auth = shared_auth(auth_svc);

    let notes = Arc::new(MemoryNotesStore::new());
    notes.insert_with_attrs("n1", "alice", "East note", false, &[("site", "east")]);
    notes.insert_with_attrs("n2", "bob", "West note", false, &[("site", "west")]);
    notes.insert_with_attrs("n3", "x", "Other", false, &[("site", "central")]);

    // Entry gate (ADR-010): notes only on console-a / admin portals.
    let mut admin_rt = AdminRuntime::new(PermissionPolicy::new().scope_by_attr("site"));
    admin_rt.register(notes_resource().entries(["console-a", "admin"]), notes);
    let admin: NotesAdmin = Arc::new(admin_rt);

    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    b.singleton::<NotesAdmin>(move || Ok(admin.clone()))
        .unwrap();
    let container = b.build().unwrap();

    let protected = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .get("/auth/me", HandlerFn::new(me))
        .merge(mount_resource_crud::<PermissionPolicy>(
            "/admin/notes",
            "notes",
        ))
        .merge(mount_access_check::<PermissionPolicy>());

    let forge_router = Router::new()
        .get("/health", HandlerFn::new(health))
        .post("/auth/login", HandlerFnBody::new(login))
        .nest("", protected);

    let state = ForgeAxumState::new(container, forge_router);
    let listen =
        HttpListenConfig::from_env().unwrap_or_else(|_| HttpListenConfig::new("127.0.0.1", 3001));
    let addr = listen.socket_addr().expect("listen addr");
    println!("admin-api on http://{addr}");
    println!("CRUD: /admin/notes (entries: console-a|admin)  Access: /admin/access");
    println!(
        "login: POST /auth/login {{\"username\":\"alice\",\"password\":\"alice\",\"entry\":\"console-a\"}}"
    );
    println!("wrong entry → Forbidden entry_denied");
    serve(addr, state).await.expect("serve");
}
