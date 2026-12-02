//! Storage HTTP routes: scoped list, validated upload, download, delete.

use crate::store::{guess_content_type, sha256_hex, validate_upload, FileRecord, StorageState};
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_web::{
    HandlerFn, HandlerFnBody, Inject, Json, Path, ResponseBody, Router, WebError, WebResponse,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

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

fn can_access(user: &CurrentUser, rec: &FileRecord) -> bool {
    permissions_grant(
        user.user.permissions.iter().map(|s| s.as_str()),
        "storage.access.all",
    ) || rec.uploaded_by.as_deref() == Some(user.user.id.as_str())
}

async fn list_files(
    user: CurrentUser,
    Inject(state): Inject<SharedStorage>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.access")?;
    let mut rows = state.store().list().await.map_err(WebError::Internal)?;
    rows.retain(|r| can_access(&user, r));
    let total = rows.len();
    let data: Vec<Value> = rows.into_iter().map(|r| json!(r)).collect();
    Ok(Json(json!({ "data": data, "total": total })))
}

#[derive(Deserialize)]
struct UploadIn {
    filename: String,
    /// Raw base64 body (no `data:` prefix).
    content_base64: String,
}

async fn upload_file(
    user: CurrentUser,
    Inject(state): Inject<SharedStorage>,
    Json(input): Json<UploadIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.upload")?;
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(input.content_base64.as_bytes())
        .map_err(|e| WebError::BadRequest(format!("invalid base64: {e}")))?;

    let config = state.config().clone();
    let ext = validate_upload(
        &input.filename,
        bytes.len(),
        &config.allowed_exts,
        config.max_bytes,
    )
    .map_err(WebError::BadRequest)?;

    let stored_name = format!("{}.{}", Uuid::new_v4(), ext);
    let root = config.root.clone();
    let write_name = stored_name.clone();
    let payload = bytes.clone();
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        std::fs::create_dir_all(&root)?;
        std::fs::write(root.join(&write_name), &payload)
    })
    .await
    .map_err(|e| WebError::Internal(e.to_string()))?
    .map_err(|e| WebError::Internal(format!("write file: {e}")))?;

    let record = FileRecord {
        id: Uuid::new_v4().to_string(),
        name: input.filename,
        stored_name,
        size: bytes.len() as u64,
        content_type: Some(guess_content_type(&ext).to_string()),
        sha256: sha256_hex(&bytes),
        uploaded_by: Some(user.user.id.clone()),
        created_at_unix: forge_auth::unix_now(),
    };
    state
        .store()
        .insert(record.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": record })))
}

async fn download_file(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(state): Inject<SharedStorage>,
) -> Result<WebResponse, WebError> {
    require_perm(&user, "storage.access")?;
    let record = state
        .store()
        .get(id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if !can_access(&user, &record) {
        return Err(WebError::Forbidden("file_not_in_scope".into()));
    }
    let path = state.config().root.join(&record.stored_name);
    let bytes = tokio::task::spawn_blocking(move || std::fs::read(path))
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?
        .map_err(|_| WebError::NotFound)?;

    let mut headers = http::HeaderMap::new();
    let ct = record
        .content_type
        .clone()
        .unwrap_or_else(|| "application/octet-stream".into());
    if let Ok(v) = http::HeaderValue::from_str(&ct) {
        headers.insert(http::header::CONTENT_TYPE, v);
    }
    let disposition = format!("attachment; filename=\"{}\"", ascii_filename(&record.name));
    if let Ok(v) = http::HeaderValue::from_str(&disposition) {
        headers.insert(http::header::CONTENT_DISPOSITION, v);
    }
    Ok(WebResponse {
        status: http::StatusCode::OK,
        headers,
        body: ResponseBody::Bytes(bytes::Bytes::from(bytes)),
    })
}

async fn delete_file(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(state): Inject<SharedStorage>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.delete")?;
    let record = state
        .store()
        .get(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if !can_access(&user, &record) {
        return Err(WebError::Forbidden("file_not_in_scope".into()));
    }
    let path = state.config().root.join(&record.stored_name);
    let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(path)).await;
    state.store().delete(id).await.map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

fn ascii_filename(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_graphic() && c != '"' && c != '\\' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn routes() -> Router {
    Router::new()
        .get("/admin/files", HandlerFn::new(list_files))
        .post("/admin/files", HandlerFnBody::new(upload_file))
        .get("/admin/files/{id}/download", HandlerFn::new(download_file))
        .delete("/admin/files/{id}", HandlerFn::new(delete_file))
}
