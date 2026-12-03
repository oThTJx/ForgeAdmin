//! Storage HTTP routes: scoped list, validated upload, download, delete,
//! and direct-upload intent issuance/completion.

use crate::store::{
    guess_content_type, sha256_hex, validate_upload, FileRecord, FileUploadIntent, StorageState,
};
use forge_auth::CurrentUser;
use forge_contracts::storage::{
    ObjectKey, ObjectStoreError, PutObject, SignDownloadRequest, SignUploadRequest,
};
use forge_kernel::core::permissions_grant;
use forge_web::{
    HandlerFn, HandlerFnBody, Inject, Json, Path, ResponseBody, Router, WebError, WebResponse,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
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

fn map_object_err(err: ObjectStoreError) -> WebError {
    match err {
        ObjectStoreError::NotFound(_) => WebError::NotFound,
        ObjectStoreError::Forbidden(msg) => WebError::Forbidden(msg.into()),
        ObjectStoreError::Invalid(msg) => WebError::BadRequest(msg),
        ObjectStoreError::TooLarge { .. }
        | ObjectStoreError::ExtensionDenied(_)
        | ObjectStoreError::ContentTypeMismatch
        | ObjectStoreError::Expired => WebError::BadRequest("invalid object".into()),
        ObjectStoreError::Backend(_) | ObjectStoreError::Inconsistent(_) => {
            WebError::Internal("storage backend error".into())
        }
    }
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
    let key = ObjectKey::new(stored_name.clone()).map_err(map_object_err)?;
    let content_type = guess_content_type(&ext).to_string();
    state
        .object_store()
        .put(PutObject {
            key: key.clone(),
            bytes: bytes.clone(),
            content_type: content_type.clone(),
        })
        .await
        .map_err(map_object_err)?;

    let record = FileRecord {
        id: Uuid::new_v4().to_string(),
        name: input.filename,
        stored_name,
        size: bytes.len() as u64,
        content_type: Some(content_type),
        sha256: sha256_hex(&bytes),
        uploaded_by: Some(user.user.id.clone()),
        created_at_unix: forge_auth::unix_now(),
    };
    if let Err(err) = state.store().insert(record.clone()).await {
        let _ = state.object_store().delete(&key).await;
        return Err(WebError::Internal(err));
    }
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
    let key = ObjectKey::new(record.stored_name.clone()).map_err(map_object_err)?;
    let bytes = state
        .object_store()
        .get_bytes(&key)
        .await
        .map_err(map_object_err)?;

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
    let key = ObjectKey::new(record.stored_name.clone()).map_err(map_object_err)?;
    state
        .object_store()
        .delete(&key)
        .await
        .map_err(map_object_err)?;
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

#[derive(Deserialize)]
struct UploadUrlIn {
    filename: String,
    content_type: String,
    expected_size: u64,
}

async fn create_upload_url(
    user: CurrentUser,
    Inject(state): Inject<SharedStorage>,
    Json(input): Json<UploadUrlIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.upload")?;
    if !state.config().direct_upload {
        return Err(WebError::BadRequest(
            "direct upload unsupported for this storage driver".into(),
        ));
    }
    let expected = input.expected_size as usize;
    let ext = validate_upload(
        &input.filename,
        expected.max(1),
        &state.config().allowed_exts,
        state.config().max_bytes,
    )
    .map_err(WebError::BadRequest)?;
    if input.expected_size == 0 || input.expected_size as usize > state.config().max_bytes {
        return Err(WebError::BadRequest("invalid expected_size".into()));
    }
    if input.content_type.trim().is_empty() {
        return Err(WebError::BadRequest("content_type required".into()));
    }

    let object_key = format!("uploads/{}.{}", Uuid::new_v4(), ext);
    let key = ObjectKey::new(object_key.clone()).map_err(map_object_err)?;
    let intent_id = Uuid::new_v4().to_string();
    let expires_at = forge_auth::unix_now().saturating_add(state.config().upload_intent_ttl_secs);
    let intent = FileUploadIntent {
        id: intent_id.clone(),
        object_key: object_key.clone(),
        filename: input.filename,
        content_type: input.content_type.clone(),
        expected_size: input.expected_size,
        uploaded_by: user.user.id.clone(),
        expires_at_unix: expires_at,
        completed_at_unix: None,
    };
    state
        .store()
        .create_upload_intent(intent)
        .await
        .map_err(WebError::Internal)?;

    let signed = state
        .object_store()
        .sign_upload(SignUploadRequest {
            key,
            content_type: input.content_type,
            max_bytes: input.expected_size.min(state.config().max_bytes as u64),
            ttl: Duration::from_secs(state.config().upload_intent_ttl_secs),
        })
        .await
        .map_err(map_object_err)?;

    Ok(Json(json!({
        "intent_id": intent_id,
        "url": signed.url,
        "key": object_key,
        "expires_at": expires_at,
        "headers": signed.headers,
    })))
}

async fn complete_upload(
    user: CurrentUser,
    Path(intent_id): Path<String>,
    Inject(state): Inject<SharedStorage>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.upload")?;
    let intent = state
        .store()
        .get_upload_intent(intent_id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if intent.uploaded_by != user.user.id {
        return Err(WebError::Forbidden("upload_intent_not_owned".into()));
    }
    if intent.completed_at_unix.is_some() {
        return Err(WebError::BadRequest(
            "upload intent already completed".into(),
        ));
    }
    if forge_auth::unix_now() > intent.expires_at_unix {
        return Err(WebError::BadRequest("upload intent expired".into()));
    }

    let key = ObjectKey::new(intent.object_key.clone()).map_err(map_object_err)?;
    let head = match state.object_store().head(&key).await {
        Ok(meta) => meta,
        Err(err) => return Err(map_object_err(err)),
    };

    let max_allowed = intent.expected_size.min(state.config().max_bytes as u64);
    if head.size > max_allowed {
        let _ = state.object_store().delete(&key).await;
        return Err(WebError::BadRequest("uploaded object too large".into()));
    }
    if !head.content_type.eq_ignore_ascii_case(&intent.content_type) {
        let _ = state.object_store().delete(&key).await;
        return Err(WebError::BadRequest("content type mismatch".into()));
    }

    let bytes = match state.object_store().get_bytes(&key).await {
        Ok(bytes) => bytes,
        Err(err) => {
            let _ = state.object_store().delete(&key).await;
            return Err(map_object_err(err));
        }
    };
    if bytes.len() as u64 != head.size || bytes.len() as u64 > max_allowed {
        let _ = state.object_store().delete(&key).await;
        return Err(WebError::BadRequest("uploaded object size mismatch".into()));
    }

    let record = FileRecord {
        id: Uuid::new_v4().to_string(),
        name: intent.filename.clone(),
        stored_name: intent.object_key.clone(),
        size: bytes.len() as u64,
        content_type: Some(intent.content_type.clone()),
        sha256: sha256_hex(&bytes),
        uploaded_by: Some(user.user.id.clone()),
        created_at_unix: forge_auth::unix_now(),
    };
    if let Err(err) = state
        .store()
        .complete_upload_intent(intent_id, record.clone())
        .await
    {
        let _ = state.object_store().delete(&key).await;
        return Err(WebError::Internal(err));
    }

    let download = state
        .object_store()
        .sign_download(SignDownloadRequest {
            key,
            ttl: Duration::from_secs(state.config().upload_intent_ttl_secs),
            sensitive: true,
        })
        .await
        .map_err(map_object_err)?;

    Ok(Json(json!({
        "data": record,
        "download": {
            "url": download.url,
            "expires_at_unix_ms": download.expires_at_unix_ms,
            "via_proxy": download.via_proxy,
        }
    })))
}

pub(super) fn routes() -> Router {
    Router::new()
        .get("/admin/files", HandlerFn::new(list_files))
        .post("/admin/files", HandlerFnBody::new(upload_file))
        .post(
            "/admin/files/upload-url",
            HandlerFnBody::new(create_upload_url),
        )
        .post(
            "/admin/files/{intent_id}/complete",
            HandlerFn::new(complete_upload),
        )
        .get("/admin/files/{id}/download", HandlerFn::new(download_file))
        .delete("/admin/files/{id}", HandlerFn::new(delete_file))
}
