//! Storage HTTP routes: metadata, direct upload intents, streaming bytes.

use crate::policy::{resolve_upload_policy, EffectiveUploadPolicy, DEFAULT_POLICY_KEY};
use crate::policy_routes;
use crate::store::{FileRecord, FileUploadIntent, StorageState};
use crate::FileFormat;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_contracts::storage::{ObjectBackendRef, ObjectByteStream, ObjectKey, ObjectStoreError};
use forge_kernel::core::permissions_grant;
use forge_storage::{sign_upload_token, verify_upload_token};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use futures_util::StreamExt;
use http::{HeaderMap, Method, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

pub type SharedStorage = Arc<StorageState>;

pub(crate) fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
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

fn backend_ref(provider: &str, fingerprint: &str) -> ObjectBackendRef {
    ObjectBackendRef {
        provider: provider.to_string(),
        fingerprint: fingerprint.to_string(),
    }
}

fn record_backend(record: &FileRecord) -> ObjectBackendRef {
    backend_ref(&record.storage_provider, &record.storage_fingerprint)
}

fn intent_backend(intent: &FileUploadIntent) -> ObjectBackendRef {
    backend_ref(&intent.storage_provider, &intent.storage_fingerprint)
}

fn map_object_err(err: ObjectStoreError) -> WebError {
    match err {
        ObjectStoreError::NotFound(_) => WebError::NotFound,
        ObjectStoreError::Forbidden(_) => WebError::Forbidden("storage access denied".into()),
        ObjectStoreError::RateLimited(_) => {
            WebError::TooManyRequests("storage backend rate limited".into())
        }
        ObjectStoreError::Unavailable(_) => {
            WebError::Unavailable("storage backend unavailable".into())
        }
        ObjectStoreError::Invalid(message) => WebError::BadRequest(message),
        ObjectStoreError::Conflict(message) => WebError::Conflict(message),
        ObjectStoreError::Unsupported(_) => {
            WebError::BadRequest("unsupported storage operation".into())
        }
        ObjectStoreError::TooLarge { max } => {
            WebError::PayloadTooLarge(format!("payload exceeds {max} bytes"))
        }
        ObjectStoreError::ExtensionDenied(ext) => {
            WebError::BadRequest(format!("extension .{ext} is not allowed"))
        }
        ObjectStoreError::ContentTypeMismatch => {
            WebError::BadRequest("content type mismatch".into())
        }
        ObjectStoreError::Expired => WebError::BadRequest("upload URL expired".into()),
        ObjectStoreError::Backend(_) => WebError::Internal("storage backend error".into()),
    }
}

fn request_body_stream(body: Body) -> ObjectByteStream {
    body.into_data_stream()
        .map(|chunk| {
            chunk.map_err(|error| ObjectStoreError::Invalid(format!("upload body: {error}")))
        })
        .boxed()
}

async fn body_sha256(
    mut body: ObjectByteStream,
    max_bytes: u64,
) -> Result<(String, u64), ObjectStoreError> {
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    while let Some(chunk) = body.next().await {
        let chunk = chunk?;
        total = total.saturating_add(chunk.len() as u64);
        if total > max_bytes {
            return Err(ObjectStoreError::TooLarge { max: max_bytes });
        }
        hasher.update(&chunk);
    }
    Ok((hex::encode(hasher.finalize()), total))
}

async fn enforce_quota(
    state: &StorageState,
    owner_id: &str,
    additional_bytes: u64,
    quota: u64,
) -> Result<(), WebError> {
    if quota == 0 {
        return Ok(());
    }
    let used = state
        .store()
        .owner_usage_bytes(owner_id.to_string())
        .await
        .map_err(WebError::Internal)?;
    if used.saturating_add(additional_bytes) > quota {
        return Err(WebError::PayloadTooLarge(format!(
            "storage quota exceeded ({used}+{additional_bytes} > {quota} bytes)"
        )));
    }
    Ok(())
}

async fn default_upload_policy(state: &StorageState) -> Result<EffectiveUploadPolicy, WebError> {
    let boundary = state
        .policy_store()
        .get_boundary()
        .await
        .map_err(|error| WebError::Internal(error.to_string()))?;
    let policy = state
        .policy_store()
        .get_policy(DEFAULT_POLICY_KEY.to_string())
        .await
        .map_err(|error| WebError::Internal(error.to_string()))?
        .ok_or_else(|| WebError::Internal("default upload policy is missing".into()))?;
    if !policy.enabled {
        return Err(WebError::Unavailable(
            "default upload policy is disabled".into(),
        ));
    }
    resolve_upload_policy(&boundary, &policy).map_err(|error| WebError::Internal(error.to_string()))
}

async fn list_files(
    user: CurrentUser,
    State(state): State<SharedStorage>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.access")?;
    let mut rows = state.store().list().await.map_err(WebError::Internal)?;
    rows.retain(|row| can_access(&user, row));
    if let Some(query) = params
        .get("q")
        .map(|value| value.trim().to_ascii_lowercase())
    {
        if !query.is_empty() {
            rows.retain(|row| {
                row.name.to_ascii_lowercase().contains(&query)
                    || row.stored_name.to_ascii_lowercase().contains(&query)
                    || row
                        .content_type
                        .as_deref()
                        .map(|content_type| content_type.to_ascii_lowercase().contains(&query))
                        .unwrap_or(false)
            });
        }
    }
    rows.sort_by(|left, right| {
        right
            .created_at_unix
            .cmp(&left.created_at_unix)
            .then(left.id.cmp(&right.id))
    });
    let total = rows.len() as u64;
    let page = params
        .get("page")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(1)
        .max(1);
    let page_size = params
        .get("page_size")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(20)
        .clamp(1, 200);
    let start = ((page - 1) * page_size) as usize;
    let data: Vec<Value> = rows
        .into_iter()
        .skip(start)
        .take(page_size as usize)
        .map(|row| json!(row))
        .collect();
    let usage = state
        .store()
        .owner_usage_bytes(user.user.id.clone())
        .await
        .unwrap_or(0);
    let boundary = state
        .policy_store()
        .get_boundary()
        .await
        .map_err(|error| WebError::Internal(error.to_string()))?;
    Ok(Json(json!({
        "data": data,
        "total": total,
        "page": page,
        "page_size": page_size,
        "usage_bytes": usage,
        "quota_bytes": boundary.quota_bytes_per_owner,
    })))
}

async fn storage_capabilities(
    user: CurrentUser,
    State(state): State<SharedStorage>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.access")?;
    let active = state.registry().active().map_err(map_object_err)?;
    let policy = default_upload_policy(&state).await?;
    Ok(Json(json!({
        "provider": active.backend.provider,
        "backend_fingerprint": active.backend.fingerprint,
        "upload_mode": "api_proxy",
        "quota_bytes_per_owner": policy.quota_bytes_per_owner,
        "default_policy": policy,
        "format_catalog": policy_routes::format_catalog_json(),
    })))
}

#[derive(Deserialize)]
struct UploadUrlIn {
    filename: String,
    content_type: String,
    expected_size: u64,
    expected_sha256: Option<String>,
}

async fn create_upload_url(
    user: CurrentUser,
    State(state): State<SharedStorage>,
    Json(input): Json<UploadUrlIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.upload")?;
    let policy = default_upload_policy(&state).await?;
    if input.expected_size == 0 {
        return Err(WebError::BadRequest("invalid expected_size".into()));
    }
    if input.expected_size > policy.max_file_bytes {
        return Err(WebError::PayloadTooLarge(format!(
            "file exceeds {} bytes",
            policy.max_file_bytes
        )));
    }
    if input.content_type.trim().is_empty() {
        return Err(WebError::BadRequest("content_type required".into()));
    }
    let ext = std::path::Path::new(&input.filename)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .ok_or_else(|| WebError::BadRequest("file has no extension".into()))?;
    let format = FileFormat::from_extension(&ext)
        .ok_or_else(|| WebError::BadRequest(format!("extension .{ext} is not supported")))?;
    if !policy.allowed_formats.contains(&format) {
        return Err(WebError::BadRequest(format!(
            "extension .{ext} is not allowed"
        )));
    }
    if FileFormat::from_content_type(&input.content_type) != Some(format) {
        return Err(WebError::BadRequest(
            "content type does not match the filename format".into(),
        ));
    }
    enforce_quota(
        &state,
        &user.user.id,
        input.expected_size,
        policy.quota_bytes_per_owner,
    )
    .await?;

    let active = state.registry().active().map_err(map_object_err)?;
    let intent_id = Uuid::new_v4().to_string();
    let object_key = format!("uploads/{}.{}", Uuid::new_v4(), ext);
    ObjectKey::new(object_key.clone()).map_err(map_object_err)?;
    let expires_at = forge_auth::unix_now().saturating_add(policy.upload_intent_ttl_secs);
    let intent = FileUploadIntent {
        id: intent_id.clone(),
        object_key: object_key.clone(),
        filename: input.filename,
        content_type: input.content_type.clone(),
        expected_size: input.expected_size,
        uploaded_by: user.user.id.clone(),
        storage_provider: active.backend.provider.clone(),
        storage_fingerprint: active.backend.fingerprint.clone(),
        expires_at_unix: expires_at,
        completed_at_unix: None,
        cleanup_attempted_at_unix: None,
        cleanup_error: None,
    };
    state
        .store()
        .create_upload_intent(intent)
        .await
        .map_err(WebError::Internal)?;

    let expires_at_unix_ms = expires_at.saturating_mul(1000);
    let token = sign_upload_token(
        state.upload_signing_key(),
        &intent_id,
        &object_key,
        &input.content_type,
        input.expected_size,
        expires_at_unix_ms,
    );

    Ok(Json(json!({
        "intent_id": intent_id,
        "delivery": "api_proxy",
        "url": format!("/files/upload?token={token}"),
        "key": object_key,
        "expires_at": expires_at,
        "headers": { "content-type": input.content_type },
        "expected_sha256": input.expected_sha256,
    })))
}

async fn complete_upload(
    user: CurrentUser,
    Path(intent_id): Path<String>,
    State(state): State<SharedStorage>,
    State(audit): State<SharedAudit>,
    Query(params): Query<BTreeMap<String, String>>,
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
    let policy = default_upload_policy(&state).await?;
    let objects = state
        .registry()
        .resolve(&intent_backend(&intent))
        .map_err(map_object_err)?;
    let head = match objects.head(&key).await {
        Ok(metadata) => metadata,
        Err(error) => return Err(map_object_err(error)),
    };
    if head.size > policy.max_file_bytes
        || head.size > intent.expected_size
        || head.size != intent.expected_size
    {
        let _ = objects.delete(&key).await;
        return Err(WebError::BadRequest("uploaded object size mismatch".into()));
    }
    if !head.content_type.eq_ignore_ascii_case(&intent.content_type) {
        let _ = objects.delete(&key).await;
        return Err(WebError::BadRequest("content type mismatch".into()));
    }

    let read = match objects.open(&key).await {
        Ok(read) => read,
        Err(error) => {
            let _ = objects.delete(&key).await;
            return Err(map_object_err(error));
        }
    };
    let (digest, size) = match body_sha256(read.body, policy.max_file_bytes).await {
        Ok(result) => result,
        Err(error) => {
            let _ = objects.delete(&key).await;
            return Err(map_object_err(error));
        }
    };
    if size != intent.expected_size {
        let _ = objects.delete(&key).await;
        return Err(WebError::BadRequest("uploaded object size mismatch".into()));
    }
    if let Some(expected) = params
        .get("expected_sha256")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    {
        if !expected.eq_ignore_ascii_case(&digest) {
            let _ = objects.delete(&key).await;
            return Err(WebError::BadRequest("hash mismatch".into()));
        }
    }
    enforce_quota(&state, &user.user.id, size, policy.quota_bytes_per_owner).await?;

    let record = FileRecord {
        id: Uuid::new_v4().to_string(),
        name: intent.filename.clone(),
        stored_name: intent.object_key.clone(),
        size,
        content_type: Some(intent.content_type.clone()),
        sha256: digest,
        uploaded_by: Some(user.user.id.clone()),
        storage_provider: intent.storage_provider.clone(),
        storage_fingerprint: intent.storage_fingerprint.clone(),
        created_at_unix: forge_auth::unix_now(),
    };
    if let Err(error) = state
        .store()
        .complete_upload_intent(
            intent_id.clone(),
            record.clone(),
            policy.quota_bytes_per_owner,
        )
        .await
    {
        let _ = objects.delete(&key).await;
        let lower = error.to_lowercase();
        if lower.contains("already") || lower.contains("completed") {
            return Err(WebError::BadRequest(error));
        }
        return Err(WebError::Internal(error));
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "storage.files",
        Some(&record.id),
        "upload",
        None,
        serde_json::to_value(&record).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": record })))
}

#[derive(Deserialize)]
struct UploadTokenQuery {
    token: String,
}

async fn local_upload_proxy(
    State(state): State<SharedStorage>,
    Query(query): Query<UploadTokenQuery>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, WebError> {
    let claims =
        verify_upload_token(state.upload_signing_key(), &query.token).map_err(map_object_err)?;
    let intent = state
        .store()
        .get_upload_intent(claims.intent_id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if intent.completed_at_unix.is_some() {
        return Err(WebError::BadRequest(
            "upload intent already completed".into(),
        ));
    }
    if forge_auth::unix_now() > intent.expires_at_unix {
        return Err(WebError::BadRequest("upload intent expired".into()));
    }
    if intent.object_key != claims.object_key
        || !intent
            .content_type
            .eq_ignore_ascii_case(&claims.content_type)
        || intent.expected_size != claims.max_bytes
    {
        return Err(WebError::BadRequest(
            "upload token does not match intent".into(),
        ));
    }
    let request_content_type = headers
        .get(http::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !request_content_type.eq_ignore_ascii_case(&intent.content_type) {
        return Err(WebError::BadRequest("content type mismatch".into()));
    }

    let key = ObjectKey::new(intent.object_key.clone()).map_err(map_object_err)?;
    let objects = state
        .registry()
        .resolve(&intent_backend(&intent))
        .map_err(map_object_err)?;
    if let Err(error) = objects
        .put_stream(
            key.clone(),
            intent.content_type.clone(),
            intent.expected_size,
            request_body_stream(body),
        )
        .await
    {
        let _ = objects.delete(&key).await;
        return Err(map_object_err(error));
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn download_file(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<SharedStorage>,
) -> Result<Response, WebError> {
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
    let objects = state
        .registry()
        .resolve(&record_backend(&record))
        .map_err(map_object_err)?;
    let read = objects.open(&key).await.map_err(map_object_err)?;
    let mut headers = HeaderMap::new();
    let content_type = record
        .content_type
        .clone()
        .unwrap_or_else(|| "application/octet-stream".into());
    if let Ok(value) = http::HeaderValue::from_str(&content_type) {
        headers.insert(http::header::CONTENT_TYPE, value);
    }
    if let Ok(value) = http::HeaderValue::from_str(&read.metadata.size.to_string()) {
        headers.insert(http::header::CONTENT_LENGTH, value);
    }
    let disposition = format!("attachment; filename=\"{}\"", ascii_filename(&record.name));
    if let Ok(value) = http::HeaderValue::from_str(&disposition) {
        headers.insert(http::header::CONTENT_DISPOSITION, value);
    }
    let body = Body::from_stream(
        read.body
            .map(|chunk| chunk.map_err(|error| std::io::Error::other(error.to_string()))),
    );
    Ok((StatusCode::OK, headers, body).into_response())
}

async fn delete_file(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<SharedStorage>,
    State(audit): State<SharedAudit>,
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
    let objects = state
        .registry()
        .resolve(&record_backend(&record))
        .map_err(map_object_err)?;
    match objects.delete(&key).await {
        Ok(()) | Err(ObjectStoreError::NotFound(_)) => {}
        Err(error) => return Err(map_object_err(error)),
    }
    state
        .store()
        .delete(id.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "storage.files",
        Some(&id),
        "delete",
        serde_json::to_value(&record).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn reaper_expired_intents(
    user: CurrentUser,
    State(state): State<SharedStorage>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.delete")?;
    let now = forge_auth::unix_now();
    let expired = state
        .store()
        .claim_expired_intents(now, now.saturating_sub(300))
        .await
        .map_err(WebError::Internal)?;
    let mut purged = 0usize;
    let mut objects_deleted = 0usize;
    let mut object_errors = 0usize;
    for intent in expired {
        let key = match ObjectKey::new(intent.object_key.clone()) {
            Ok(key) => key,
            Err(_) => {
                object_errors += 1;
                let _ = state
                    .store()
                    .record_intent_cleanup_error(intent.id, "invalid object key".into())
                    .await;
                continue;
            }
        };
        let objects = match state.registry().resolve(&intent_backend(&intent)) {
            Ok(objects) => objects,
            Err(_) => {
                object_errors += 1;
                let _ = state
                    .store()
                    .record_intent_cleanup_error(intent.id, "storage backend unavailable".into())
                    .await;
                continue;
            }
        };
        match objects.delete(&key).await {
            Ok(()) | Err(ObjectStoreError::NotFound(_)) => {
                if state.store().delete_upload_intent(intent.id).await.is_ok() {
                    purged += 1;
                    objects_deleted += 1;
                } else {
                    object_errors += 1;
                }
            }
            Err(error) => {
                object_errors += 1;
                let _ = state
                    .store()
                    .record_intent_cleanup_error(intent.id, error.to_string())
                    .await;
            }
        }
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "storage.files",
        None,
        "reaper",
        None,
        Some(json!({
            "purged_intents": purged,
            "objects_deleted": objects_deleted,
            "object_errors": object_errors,
        })),
    )
    .await?;
    Ok(Json(json!({
        "ok": true,
        "purged": purged,
        "objects_deleted": objects_deleted,
        "object_errors": object_errors,
    })))
}

fn ascii_filename(name: &str) -> String {
    name.chars()
        .map(|character| {
            if character.is_ascii_graphic() && character != '"' && character != '\\' {
                character
            } else {
                '_'
            }
        })
        .collect()
}

#[derive(Clone)]
pub struct StorageHttpState {
    pub storage: SharedStorage,
    pub audit: SharedAudit,
}

impl axum::extract::FromRef<StorageHttpState> for SharedStorage {
    fn from_ref(state: &StorageHttpState) -> Self {
        state.storage.clone()
    }
}

impl axum::extract::FromRef<StorageHttpState> for SharedAudit {
    fn from_ref(state: &StorageHttpState) -> Self {
        state.audit.clone()
    }
}

/// Public token-authorized local upload proxy.
pub fn public_routes(state: StorageHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new().route(Method::PUT, "/files/upload");
    RouterContribution::new(
        Router::new()
            .route("/files/upload", put(local_upload_proxy))
            .with_state(state),
        catalog,
    )
}

/// Protected storage routes (state already applied).
pub fn protected_routes(state: StorageHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/files")
        .route(Method::GET, "/admin/files/capabilities")
        .route(Method::GET, "/admin/files/upload-policy-settings")
        .route(Method::PUT, "/admin/files/upload-boundary")
        .route(Method::GET, "/admin/files/upload-policies")
        .route(Method::POST, "/admin/files/upload-policies")
        .route(Method::PUT, "/admin/files/upload-policies/{key}")
        .route(Method::POST, "/admin/files/upload-policies/{key}/disable")
        .route(Method::POST, "/admin/files/upload-url")
        .route(Method::POST, "/admin/files/reaper")
        .route(Method::POST, "/admin/files/{intent_id}/complete")
        .route(Method::GET, "/admin/files/{id}/download")
        .route(Method::DELETE, "/admin/files/{id}");
    let router = Router::new()
        .route("/admin/files", get(list_files))
        .route("/admin/files/capabilities", get(storage_capabilities))
        .route(
            "/admin/files/upload-policy-settings",
            get(policy_routes::get_policy_settings),
        )
        .route(
            "/admin/files/upload-boundary",
            put(policy_routes::update_upload_boundary),
        )
        .route(
            "/admin/files/upload-policies",
            get(policy_routes::list_upload_policies).post(policy_routes::create_upload_policy),
        )
        .route(
            "/admin/files/upload-policies/{key}",
            put(policy_routes::update_upload_policy),
        )
        .route(
            "/admin/files/upload-policies/{key}/disable",
            post(policy_routes::disable_upload_policy),
        )
        .route("/admin/files/upload-url", post(create_upload_url))
        .route("/admin/files/reaper", post(reaper_expired_intents))
        .route("/admin/files/{intent_id}/complete", post(complete_upload))
        .route("/admin/files/{id}/download", get(download_file))
        .route("/admin/files/{id}", delete(delete_file))
        .with_state(state);
    RouterContribution::new(router, catalog)
}
