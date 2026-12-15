//! `forge new app`

use std::fs;
use std::path::{Path, PathBuf};

pub fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() || (args[0] != "app" && args[0] != "a") {
        return Err("usage: forge new app <Name> [--out DIR]".into());
    }
    let mut name: Option<String> = None;
    let mut out_root = PathBuf::from("apps");
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out" | "-o" => {
                i += 1;
                out_root = PathBuf::from(args.get(i).ok_or("--out needs a value")?);
            }
            flag if flag.starts_with('-') => return Err(format!("unknown flag: {flag}")),
            value if name.is_none() => name = Some(value.to_string()),
            other => return Err(format!("unexpected arg: {other}")),
        }
        i += 1;
    }
    let name = name.ok_or("missing app Name")?;
    let safe = sanitize(&name)?;
    let dest = out_root.join(&safe);
    if dest.exists() {
        return Err(format!("already exists: {}", dest.display()));
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let workspace_root = crate::workspace::find_workspace_root(&cwd);
    let dest_abs = if dest.is_absolute() {
        dest.clone()
    } else {
        cwd.join(&dest)
    };
    // Only inherit workspace.package / patch members when the app is inside this checkout.
    let inside_workspace = workspace_root
        .as_ref()
        .is_some_and(|root| path_is_within(root, &dest_abs));
    write_app(&dest, &safe, !inside_workspace)?;
    println!("created {}", dest.display());

    if inside_workspace {
        if let Some(root) = &workspace_root {
            let member = relative_member_path(root, &dest_abs);
            match crate::workspace::ensure_workspace_member(root, &member) {
                Ok(true) => println!("workspace members += \"{member}\""),
                Ok(false) => println!("workspace already lists \"{member}\""),
                Err(e) => eprintln!("warning: could not patch workspace Cargo.toml: {e}"),
            }
            println!("then: cargo run -p {safe}");
        }
    } else {
        println!("standalone app created (path deps point at this Forge checkout)");
        println!("then: cd {} && cargo run", dest.display());
    }
    Ok(())
}

fn path_is_within(root: &Path, candidate: &Path) -> bool {
    let root = match root.canonicalize() {
        Ok(p) => p,
        Err(_) => return false,
    };
    // `candidate` may not exist yet; canonicalize parents and rejoin the tail.
    let mut cur = candidate.to_path_buf();
    let mut suffix = Vec::new();
    while !cur.exists() {
        match cur.file_name() {
            Some(name) => {
                suffix.push(name.to_os_string());
                if !cur.pop() {
                    return false;
                }
            }
            None => return false,
        }
    }
    let Ok(mut abs) = cur.canonicalize() else {
        return false;
    };
    for part in suffix.into_iter().rev() {
        abs.push(part);
    }
    abs.starts_with(&root)
}

fn relative_member_path(root: &Path, dest: &Path) -> String {
    let root_abs = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let dest_abs = if dest.exists() {
        dest.canonicalize().unwrap_or_else(|_| dest.to_path_buf())
    } else {
        dest.to_path_buf()
    };
    dest_abs
        .strip_prefix(&root_abs)
        .unwrap_or(dest)
        .to_string_lossy()
        .replace('\\', "/")
}

fn sanitize(name: &str) -> Result<String, String> {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    if safe.is_empty() || !safe.chars().next().unwrap().is_ascii_alphanumeric() {
        return Err("name must start with a letter/digit".into());
    }
    Ok(safe)
}

fn render_manifest(safe: &str, standalone: bool) -> String {
    if !standalone {
        return format!(
            r#"[package]
name = "{safe}"
version.workspace = true
edition.workspace = true
license.workspace = true
publish = false

[[bin]]
name = "{safe}"
path = "src/main.rs"

[dependencies]
forge-kernel = {{ workspace = true }}
forge-web-axum = {{ workspace = true }}
forge-auth = {{ workspace = true, features = ["web"] }}
forge-admin-runtime = {{ workspace = true, features = ["web", "auth-web"] }}
axum = {{ workspace = true }}
serde = {{ workspace = true }}
serde_json = {{ workspace = true }}
tokio = {{ workspace = true }}
http = {{ workspace = true }}
"#
        );
    }

    // crates/tools/forge-cli → repo root
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("repo root")
        .to_string_lossy()
        .replace('\\', "/");
    format!(
        r#"[package]
name = "{safe}"
version = "0.1.0"
edition = "2021"
license = "MIT"
publish = false

[[bin]]
name = "{safe}"
path = "src/main.rs"

[workspace]

[dependencies]
forge-kernel = {{ path = "{root}/crates/kernel/forge-kernel" }}
forge-web-axum = {{ path = "{root}/crates/adapters/forge-web-axum" }}
forge-auth = {{ path = "{root}/crates/runtime/forge-auth", features = ["web"] }}
forge-admin-runtime = {{ path = "{root}/crates/runtime/forge-admin-runtime", features = ["web", "auth-web"] }}
axum = {{ version = "0.8", features = ["macros"] }}
serde = "1"
serde_json = "1"
tokio = {{ version = "1", features = ["macros", "rt-multi-thread", "net", "signal", "sync", "time"] }}
http = "1"
"#
    )
}

fn write_app(dest: &Path, safe: &str, standalone: bool) -> Result<(), String> {
    fs::create_dir_all(dest.join("src")).map_err(|e| e.to_string())?;
    fs::write(dest.join("Cargo.toml"), render_manifest(safe, standalone))
        .map_err(|e| e.to_string())?;

    fs::write(
        dest.join("src/main.rs"),
        format!(
            r#"//! Generated by `forge new app {safe}`.

use axum::extract::{{FromRef, State}};
use axum::routing::{{get, post}};
use axum::{{Json, Router}};
use forge_admin_runtime::{{
    mount_access_check, mount_admin_meta, mount_audit_log, mount_resource_crud, notes_resource,
    AdminRuntime, MemoryAuditLog, MemoryNotesStore, PermissionPolicy,
}};
use forge_auth::{{
    auth_session_required, shared_auth, AuthService, CurrentUser, MemorySessionStore,
    MemoryUserDirectory, SharedAuth, UserAccount, UserStatus,
}};
use forge_kernel::core::AttrMap;
use forge_web_axum::{{
    cors_middleware, prepare_router, security_headers_middleware, serve, CorsConfig,
    HttpListenConfig, WebError,
}};
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

#[derive(Clone)]
struct AppState {{
    auth: SharedAuth,
    admin: AppAdmin,
}}

impl FromRef<AppState> for SharedAuth {{
    fn from_ref(state: &AppState) -> Self {{
        state.auth.clone()
    }}
}}

impl FromRef<AppState> for AppAdmin {{
    fn from_ref(state: &AppState) -> Self {{
        state.admin.clone()
    }}
}}

#[derive(Deserialize)]
struct LoginIn {{
    username: String,
    password: String,
}}

async fn health() -> Json<serde_json::Value> {{
    Json(serde_json::json!({{ "ok": true }}))
}}

async fn login(
    State(auth): State<SharedAuth>,
    Json(input): Json<LoginIn>,
) -> Result<Json<serde_json::Value>, WebError> {{
    let session = auth
        .login(&input.username, &input.password)
        .await
        .map_err(WebError::from)?;
    Ok(Json(serde_json::json!({{
        "token": session.session_id,
        "expires_at": session.expires_at_unix,
    }})))
}}

async fn me(user: CurrentUser) -> Json<serde_json::Value> {{
    Json(serde_json::json!({{
        "id": user.user.id,
        "name": user.user.username,
        "permissions": user.user.permissions,
    }}))
}}

#[tokio::main]
async fn main() {{
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth_svc = AuthService::new(users.clone(), sessions)
        .with_session_ttl(Duration::from_secs(60 * 60 * 12));
    users
        .upsert(UserAccount {{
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
            is_platform_admin: false,
        }})
        .await
        .unwrap();
    let auth = shared_auth(auth_svc);

    let notes = Arc::new(MemoryNotesStore::new());
    notes.insert("n1", "admin", "Hello", false);
    let mut admin_rt = AdminRuntime::new(PermissionPolicy::new())
        .with_audit(MemoryAuditLog::shared());
    admin_rt.register(notes_resource(), notes).expect("register");
    let admin: AppAdmin = Arc::new(admin_rt);

    let state = AppState {{
        auth: auth.clone(),
        admin,
    }};

    let public = Router::new()
        .route("/health", get(health))
        .route("/auth/login", post(login));
    let protected = Router::new()
        .route("/auth/me", get(me))
        .merge(mount_resource_crud::<PermissionPolicy>("/admin/notes", "notes"))
        .merge(mount_access_check::<PermissionPolicy>())
        .merge(mount_audit_log::<PermissionPolicy>())
        .merge(mount_admin_meta::<PermissionPolicy>())
        .layer(auth_session_required(auth));

    let cors = CorsConfig::default();
    let api = prepare_router(
        Router::new()
            .merge(public)
            .merge(protected)
            .with_state(state),
        1024 * 1024,
    )
    .layer(axum::middleware::from_fn({{
        let cors = cors.clone();
        move |req, next| {{
            let cors = cors.clone();
            async move {{ cors_middleware(cors, req, next).await }}
        }}
    }}))
    .layer(axum::middleware::from_fn(security_headers_middleware));

    let listen =
        HttpListenConfig::from_env_or("127.0.0.1", 3020)
        .unwrap_or_else(|_| HttpListenConfig::new("127.0.0.1", 3020));
    let addr = listen.socket_addr().expect("listen");
    println!("{safe} on http://{{addr}}");
    println!("login: admin / admin");
    println!("extend via Modules per docs/STANDARDS.md");
    serve(addr, api).await.expect("serve");
}}
"#
        ),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_manifest_has_workspace_and_path_deps() {
        let manifest = render_manifest("demo", true);
        assert!(manifest.contains("[workspace]"));
        assert!(!manifest.contains("workspace = true"));
        assert!(manifest.contains("/crates/kernel/forge-kernel"));
        assert!(manifest.contains("/crates/runtime/forge-admin-runtime"));
    }

    #[test]
    fn outside_workspace_is_not_within() {
        let root = std::env::current_dir().unwrap();
        let outside = std::env::temp_dir().join("forge-outside-app");
        assert!(!path_is_within(&root, &outside));
        assert!(path_is_within(&root, &root.join("apps").join("demo")));
    }

    #[test]
    fn workspace_manifest_inherits_from_repo() {
        let manifest = render_manifest("demo", false);
        assert!(manifest.contains("version.workspace = true"));
        assert!(manifest.contains("forge-kernel = { workspace = true }"));
        assert!(!manifest.contains("[workspace]"));
    }
}
