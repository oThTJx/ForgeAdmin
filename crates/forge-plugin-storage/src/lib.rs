//! Local disk storage plugin (minimal).

use forge_auth::CurrentUser;
use forge_core::permissions_grant;
use forge_module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult, ModuleShutdownContext,
};
use forge_plugin_api::{merge_admin_bag, MenuSeed};
use forge_web::{HandlerFn, HandlerFnBody, Inject, Json, Path, Router, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::future::Future;
use std::path::{Path as FsPath, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use uuid::Uuid;

pub const PLUGIN_ID: &str = "forge.plugin.storage";

#[derive(Clone)]
pub struct StorageState {
    root: PathBuf,
}

impl StorageState {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
}

pub type SharedStorage = Arc<StorageState>;

fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

async fn list_files(
    user: CurrentUser,
    Inject(store): Inject<SharedStorage>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.access")?;
    let root = store.root.clone();
    let entries = tokio::task::spawn_blocking(move || -> Result<Vec<Value>, String> {
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for ent in std::fs::read_dir(&root).map_err(|e| e.to_string())? {
            let ent = ent.map_err(|e| e.to_string())?;
            let meta = ent.metadata().map_err(|e| e.to_string())?;
            if meta.is_file() {
                out.push(json!({
                    "name": ent.file_name().to_string_lossy(),
                    "size": meta.len(),
                }));
            }
        }
        out.sort_by(|a, b| {
            a.get("name")
                .and_then(|v| v.as_str())
                .cmp(&b.get("name").and_then(|v| v.as_str()))
        });
        Ok(out)
    })
    .await
    .map_err(|e| WebError::Internal(e.to_string()))?
    .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": entries, "total": entries.len() })))
}

#[derive(Deserialize)]
struct UploadIn {
    filename: Option<String>,
    /// Raw base64 file body (no data: prefix).
    content_base64: String,
}

async fn upload_file(
    user: CurrentUser,
    Inject(store): Inject<SharedStorage>,
    Json(input): Json<UploadIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.upload")?;
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(input.content_base64.as_bytes())
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    let name = input
        .filename
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{}.bin", Uuid::new_v4()));
    let safe = FsPath::new(&name)
        .file_name()
        .ok_or_else(|| WebError::BadRequest("bad filename".into()))?
        .to_owned();
    let path = store.root.join(&safe);
    let root = store.root.clone();
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok::<_, String>(safe.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| WebError::Internal(e.to_string()))?
    .map_err(WebError::Internal)
    .map(|name| Json(json!({ "data": { "name": name } })))
}

async fn delete_file(
    user: CurrentUser,
    Path(name): Path<String>,
    Inject(store): Inject<SharedStorage>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.delete")?;
    let safe = FsPath::new(&name)
        .file_name()
        .ok_or_else(|| WebError::BadRequest("bad filename".into()))?
        .to_owned();
    let path = store.root.join(&safe);
    tokio::task::spawn_blocking(move || std::fs::remove_file(path))
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?
        .map_err(|e| WebError::Internal(e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

fn routes() -> Router {
    Router::new()
        .get("/admin/files", HandlerFn::new(list_files))
        .post("/admin/files", HandlerFnBody::new(upload_file))
        .delete("/admin/files/{name}", HandlerFn::new(delete_file))
}

pub struct StoragePlugin;

impl Module for StoragePlugin {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(PLUGIN_ID)
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        merge_admin_bag(registrar, |bag| {
            bag.push_permissions(["storage.access", "storage.upload", "storage.delete"]);
            bag.push_menus([
                MenuSeed {
                    id: "ops".into(),
                    parent_id: None,
                    title: "运维".into(),
                    path: None,
                    component_key: None,
                    permission: Some("storage.access".into()),
                    menu_type: "dir".into(),
                    sort: 30,
                    plugin_id: PLUGIN_ID.into(),
                },
                MenuSeed {
                    id: "ops.files".into(),
                    parent_id: Some("ops".into()),
                    title: "文件存储".into(),
                    path: Some("/ops/files".into()),
                    component_key: Some("ops.files".into()),
                    permission: Some("storage.access".into()),
                    menu_type: "menu".into(),
                    sort: 32,
                    plugin_id: PLUGIN_ID.into(),
                },
            ]);
            bag.merge_router(routes());
        })
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}
