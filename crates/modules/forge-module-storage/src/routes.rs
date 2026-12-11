//! Storage HTTP routes: metadata, direct upload intents, streaming bytes.

use crate::download::{
    attachment_disposition, etag_for, if_none_match_hits, parse_range, RangeRequest,
};
use crate::inspection::{inspect_upload_stream, InspectionError};
use crate::policy::{resolve_upload_policy, EffectiveUploadPolicy, DEFAULT_POLICY_KEY};
use crate::policy_routes;
use crate::reservation::{UploadIntentInput, UploadReservationError};
use crate::store::{
    FileRecord, FileUploadIntent, StorageState, UploadDelivery, UploadIntentPhase,
};
use crate::FileFormat;
use axum::body::Body;
use axum::extract::{rejection::JsonRejection, Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_contracts::storage::{
    ObjectBackendRef, ObjectByteStream, ObjectKey, ObjectStore, ObjectStoreError,
};
use forge_kernel::core::permissions_grant;
use forge_storage::verify_upload_token;
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use futures_util::StreamExt;
use http::{HeaderMap, Method, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub type SharedStorage = Arc<StorageState>;

fn upload_lease_until(expires_at_unix: u64, _now_unix: u64) -> u64 {
    expires_at_unix
}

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

fn visible_in_tenant(rec: &FileRecord, tenant: Option<&str>) -> bool {
    tenant.map(|tenant| rec.tenant_id == tenant).unwrap_or(true)
}

pub(crate) fn tenant_attr(
    user: &CurrentUser,
    tenant_scoped: bool,
) -> Result<Option<String>, WebError> {
    match user.user.attrs.get("tenant") {
        Some(tenant) if !tenant.trim().is_empty() => Ok(Some(tenant.to_string())),
        _ if tenant_scoped => Err(WebError::Forbidden("tenant_required".into())),
        _ => Ok(None),
    }
}

pub(crate) fn tenant_scope(
    user: &CurrentUser,
    tenant_scoped: bool,
) -> Result<Option<String>, WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*") {
        return Ok(None);
    }
    tenant_attr(user, tenant_scoped)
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

fn map_reservation_error(error: UploadReservationError) -> WebError {
    match error {
        UploadReservationError::PolicyNotFound(_) | UploadReservationError::PolicyDisabled(_) => {
            WebError::Unavailable(error.to_string())
        }
        UploadReservationError::Invalid(message) => WebError::BadRequest(message),
        UploadReservationError::TooLarge => WebError::PayloadTooLarge(error.to_string()),
        UploadReservationError::QuotaExceeded => WebError::PayloadTooLarge(error.to_string()),
        UploadReservationError::Internal(message) => {
            tracing::error!(error = %message, "upload reservation failure");
            WebError::Internal("upload reservation error".into())
        }
    }
}

fn map_inspection_error(error: InspectionError) -> WebError {
    match error {
        InspectionError::TooLarge => WebError::PayloadTooLarge(error.to_string()),
        InspectionError::Internal(message) => {
            tracing::error!(error = %message, "upload content inspection failure");
            WebError::Internal("upload content inspection error".into())
        }
        other => WebError::BadRequest(other.to_string()),
    }
}

fn request_body_stream(body: Body) -> ObjectByteStream {
    body.into_data_stream()
        .map(|chunk| {
            chunk.map_err(|error| ObjectStoreError::Invalid(format!("upload body: {error}")))
        })
        .boxed()
}

async fn enforce_quota(
    state: &StorageState,
    tenant_id: &str,
    owner_id: &str,
    additional_bytes: u64,
    quota: u64,
) -> Result<(), WebError> {
    if quota == 0 {
        return Ok(());
    }
    let used = state
        .store()
        .owner_usage_bytes(tenant_id.to_string(), owner_id.to_string())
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
    State(http): State<StorageHttpState>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.access")?;
    let state = &http.storage;
    let tenant = tenant_scope(&user, http.tenant_scoped)?;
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
    let search = params
        .get("q")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let owner_id = if permissions_grant(
        user.user.permissions.iter().map(|s| s.as_str()),
        "storage.access.all",
    ) {
        None
    } else {
        Some(user.user.id.clone())
    };
    let page_rows = state
        .store()
        .list(crate::FileListQuery {
            tenant_id: tenant.clone(),
            owner_id,
            search,
            limit: page_size,
            offset: (page - 1) * page_size,
        })
        .await
        .map_err(WebError::Internal)?;
    let data: Vec<Value> = page_rows
        .rows
        .into_iter()
        .filter(|row| visible_in_tenant(row, tenant.as_deref()) && can_access(&user, row))
        .map(|row| json!(row))
        .collect();
    let total = page_rows.total;
    let usage_tenant = tenant
        .clone()
        .unwrap_or_else(|| "default".into());
    let usage = state
        .store()
        .owner_usage_bytes(usage_tenant, user.user.id.clone())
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
    State(http): State<StorageHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.access")?;
    let state = &http.storage;
    let active = state.registry().active().map_err(map_object_err)?;
    let policy = default_upload_policy(state).await?;
    let probe_key = ObjectKey::new("forge/probe").map_err(map_object_err)?;
    let upload_mode = match active
        .store
        .presign_put(
            &probe_key,
            "application/octet-stream",
            Duration::from_secs(60),
        )
        .await
    {
        Ok(_) => "direct",
        Err(error) => {
            if !matches!(error, ObjectStoreError::Unsupported(_)) {
                tracing::warn!(error = %error, "capabilities presign probe failed; reporting api_proxy");
            }
            "api_proxy"
        }
    };
    Ok(Json(json!({
        "provider": active.backend.provider,
        "backend_fingerprint": active.backend.fingerprint,
        "upload_mode": upload_mode,
        "quota_bytes_per_owner": policy.quota_bytes_per_owner,
        "default_policy": policy,
        "format_catalog": policy_routes::format_catalog_json(),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadUrlIn {
    filename: String,
    content_type: String,
    expected_size: u64,
    expected_sha256: Option<String>,
}

async fn create_upload_url(
    user: CurrentUser,
    State(http): State<StorageHttpState>,
    payload: Result<Json<UploadUrlIn>, JsonRejection>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.upload")?;
    let Json(input) = payload.map_err(|rejection| WebError::BadRequest(rejection.body_text()))?;
    let tenant = tenant_attr(&user, http.tenant_scoped)?.unwrap_or_else(|| "default".into());
    let reserved = http
        .storage
        .reserve_upload(
            &user.user.id,
            &tenant,
            DEFAULT_POLICY_KEY,
            UploadIntentInput {
                filename: input.filename,
                content_type: input.content_type,
                expected_size: input.expected_size,
                expected_sha256: input.expected_sha256,
            },
        )
        .await
        .map_err(map_reservation_error)?;

    Ok(Json(json!({
        "intent_id": reserved.intent_id,
        "delivery": reserved.delivery,
        "method": reserved.method,
        "url": reserved.url,
        "key": reserved.object_key,
        "expires_at": reserved.expires_at_unix,
        "headers": reserved.headers,
    })))
}

async fn complete_upload(
    user: CurrentUser,
    Path(intent_id): Path<String>,
    State(http): State<StorageHttpState>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.upload")?;
    let state = &http.storage;
    let intent = state
        .store()
        .get_upload_intent(intent_id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if intent.uploaded_by != user.user.id {
        return Err(WebError::Forbidden("upload_intent_not_owned".into()));
    }
    if let Some(tenant) = tenant_scope(&user, http.tenant_scoped)? {
        if intent.tenant_id != tenant {
            return Err(WebError::NotFound);
        }
    }
    if intent.completed_at_unix.is_some() || intent.phase == UploadIntentPhase::Completed {
        let Some(file_id) = intent.file_id.clone() else {
            return Err(WebError::Conflict(
                "completed upload intent is missing file_id".into(),
            ));
        };
        let record = state
            .store()
            .get(file_id)
            .await
            .map_err(WebError::Internal)?
            .ok_or(WebError::NotFound)?;
        if record.deleted_at_unix.is_some() {
            return Err(WebError::NotFound);
        }
        return Ok(Json(json!({ "data": record })));
    }
    let phase_ok = match intent.delivery {
        UploadDelivery::Direct => matches!(
            intent.phase,
            UploadIntentPhase::Pending | UploadIntentPhase::Uploaded
        ),
        UploadDelivery::ApiProxy => intent.phase == UploadIntentPhase::Uploaded,
    };
    if !phase_ok {
        return Err(WebError::BadRequest(
            "upload intent has not uploaded bytes".into(),
        ));
    }
    if forge_auth::unix_now() > intent.expires_at_unix {
        return Err(WebError::BadRequest("upload intent expired".into()));
    }

    let key = ObjectKey::new(intent.object_key.clone()).map_err(map_object_err)?;
    let objects = state
        .registry()
        .resolve(&intent_backend(&intent))
        .map_err(map_object_err)?;
    let head = match objects.head(&key).await {
        Ok(metadata) => metadata,
        Err(error) => return Err(map_object_err(error)),
    };
    if head.size > intent.policy.max_file_bytes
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

    let expected_format = FileFormat::from_content_type(&intent.content_type).ok_or_else(|| {
        WebError::BadRequest("upload intent content type is not a supported format".into())
    })?;
    let read = match objects.open(&key).await {
        Ok(read) => read,
        Err(error) => {
            let _ = objects.delete(&key).await;
            return Err(map_object_err(error));
        }
    };
    let inspected = match inspect_upload_stream(
        read.body,
        expected_format,
        &intent.policy,
        state.config().absolute_max_image_pixels,
    )
    .await
    {
        Ok(result) => result,
        Err(error) => {
            let _ = objects.delete(&key).await;
            return Err(map_inspection_error(error));
        }
    };
    if inspected.size != intent.expected_size {
        let _ = objects.delete(&key).await;
        return Err(WebError::BadRequest("uploaded object size mismatch".into()));
    }
    if let Some(expected) = intent.expected_sha256.as_deref() {
        if expected != inspected.sha256 {
            let _ = objects.delete(&key).await;
            return Err(WebError::BadRequest("hash mismatch".into()));
        }
    }
    enforce_quota(
        state,
        &intent.tenant_id,
        &user.user.id,
        inspected.size,
        intent.policy.quota_bytes_per_owner,
    )
    .await?;

    let record = FileRecord {
        id: Uuid::new_v4().to_string(),
        name: intent.filename.clone(),
        stored_name: intent.object_key.clone(),
        size: inspected.size,
        content_type: Some(inspected.content_type.clone()),
        sha256: inspected.sha256.clone(),
        uploaded_by: Some(user.user.id.clone()),
        storage_provider: intent.storage_provider.clone(),
        storage_fingerprint: intent.storage_fingerprint.clone(),
        created_at_unix: forge_auth::unix_now(),
        format: Some(inspected.format),
        policy_key: Some(intent.policy.policy_key.clone()),
        policy_revision: Some(intent.policy.policy_revision),
        image_width: inspected.image_width,
        image_height: inspected.image_height,
        image_pixels: inspected.image_pixels,
        tenant_id: intent.tenant_id.clone(),
        deleted_at_unix: None,
    };
    if let Err(error) = state
        .store()
        .complete_upload_intent(
            intent_id.clone(),
            record.clone(),
            intent.policy.quota_bytes_per_owner,
        )
        .await
    {
        let lower = error.to_lowercase();
        if lower.contains("already") || lower.contains("completed") {
            let reloaded = state
                .store()
                .get_upload_intent(intent_id.clone())
                .await
                .map_err(WebError::Internal)?
                .ok_or(WebError::NotFound)?;
            if let Some(file_id) = reloaded.file_id {
                if let Some(existing) = state
                    .store()
                    .get(file_id)
                    .await
                    .map_err(WebError::Internal)?
                {
                    if existing.deleted_at_unix.is_none() {
                        return Ok(Json(json!({ "data": existing })));
                    }
                }
            }
            let _ = objects.delete(&key).await;
            return Err(WebError::Conflict(error));
        }
        let _ = objects.delete(&key).await;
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
    if intent.delivery != UploadDelivery::ApiProxy {
        return Err(WebError::BadRequest(
            "direct upload intent cannot use the API proxy".into(),
        ));
    }
    if intent.completed_at_unix.is_some() || intent.phase == UploadIntentPhase::Completed {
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
        || intent
            .policy
            .digest()
            .map(|digest| digest != claims.policy_digest)
            .unwrap_or(true)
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
    let now = forge_auth::unix_now();
    let lease_until = upload_lease_until(intent.expires_at_unix, now);
    let intent = state
        .store()
        .claim_upload_intent(claims.intent_id.clone(), now, lease_until)
        .await
        .map_err(|error| WebError::Conflict(error))?;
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
        let _ = state
            .store()
            .release_upload_claim(claims.intent_id.clone())
            .await;
        return Err(map_object_err(error));
    }
    state
        .store()
        .mark_upload_intent_uploaded(claims.intent_id, forge_auth::unix_now())
        .await
        .map_err(WebError::Internal)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn download_file(
    user: CurrentUser,
    Path(id): Path<String>,
    State(http): State<StorageHttpState>,
    request_headers: HeaderMap,
) -> Result<Response, WebError> {
    require_perm(&user, "storage.access")?;
    let state = &http.storage;
    let tenant = tenant_scope(&user, http.tenant_scoped)?;
    let record = state
        .store()
        .get(id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if record.deleted_at_unix.is_some() || !visible_in_tenant(&record, tenant.as_deref()) {
        return Err(WebError::NotFound);
    }
    if !can_access(&user, &record) {
        return Err(WebError::Forbidden("file_not_in_scope".into()));
    }

    let etag = etag_for(&record.sha256);
    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::ACCEPT_RANGES,
        http::HeaderValue::from_static("bytes"),
    );
    headers.insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("private, max-age=0"),
    );
    headers.insert(
        http::header::X_CONTENT_TYPE_OPTIONS,
        http::HeaderValue::from_static("nosniff"),
    );
    headers.insert(http::header::CONTENT_DISPOSITION, attachment_disposition(&record.name));
    if let Ok(value) = http::HeaderValue::from_str(&etag) {
        headers.insert(http::header::ETAG, value);
    }
    let content_type = record
        .content_type
        .clone()
        .unwrap_or_else(|| "application/octet-stream".into());
    if let Ok(value) = http::HeaderValue::from_str(&content_type) {
        headers.insert(http::header::CONTENT_TYPE, value);
    }

    let if_none_match = request_headers
        .get(http::header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok());
    if if_none_match_hits(if_none_match, &etag) {
        return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
    }

    let size = record.size;
    let range_header = request_headers
        .get(http::header::RANGE)
        .and_then(|value| value.to_str().ok());
    let range = parse_range(range_header, size);
    let key = ObjectKey::new(record.stored_name.clone()).map_err(map_object_err)?;
    let objects = state
        .registry()
        .resolve(&record_backend(&record))
        .map_err(map_object_err)?;

    match range {
        RangeRequest::Unsatisfiable => {
            if let Ok(value) = http::HeaderValue::from_str(&format!("bytes */{size}")) {
                headers.insert(http::header::CONTENT_RANGE, value);
            }
            Ok((StatusCode::RANGE_NOT_SATISFIABLE, headers).into_response())
        }
        RangeRequest::Full => {
            let read = objects.open(&key).await.map_err(map_object_err)?;
            if let Ok(value) = http::HeaderValue::from_str(&read.metadata.size.to_string()) {
                headers.insert(http::header::CONTENT_LENGTH, value);
            }
            let body = Body::from_stream(
                read.body
                    .map(|chunk| chunk.map_err(|error| std::io::Error::other(error.to_string()))),
            );
            Ok((StatusCode::OK, headers, body).into_response())
        }
        RangeRequest::Partial { start, end } => {
            let read = objects
                .open_range(&key, start, end)
                .await
                .map_err(map_object_err)?;
            let length = end - start + 1;
            if let Ok(value) = http::HeaderValue::from_str(&length.to_string()) {
                headers.insert(http::header::CONTENT_LENGTH, value);
            }
            if let Ok(value) =
                http::HeaderValue::from_str(&format!("bytes {start}-{end}/{size}"))
            {
                headers.insert(http::header::CONTENT_RANGE, value);
            }
            let body = Body::from_stream(
                read.body
                    .map(|chunk| chunk.map_err(|error| std::io::Error::other(error.to_string()))),
            );
            Ok((StatusCode::PARTIAL_CONTENT, headers, body).into_response())
        }
    }
}

async fn delete_file(
    user: CurrentUser,
    Path(id): Path<String>,
    State(http): State<StorageHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.delete")?;
    let state = &http.storage;
    let audit = &http.audit;
    let tenant = tenant_scope(&user, http.tenant_scoped)?;
    let record = state
        .store()
        .get(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if record.deleted_at_unix.is_some() || !visible_in_tenant(&record, tenant.as_deref()) {
        return Err(WebError::NotFound);
    }
    if !can_access(&user, &record) {
        return Err(WebError::Forbidden("file_not_in_scope".into()));
    }
    let now = forge_auth::unix_now();
    state
        .store()
        .mark_deleted(id.clone(), now)
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &**audit,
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

#[derive(Clone)]
pub struct StorageHttpState {
    pub storage: SharedStorage,
    pub audit: SharedAudit,
    pub tenant_scoped: bool,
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

#[cfg(test)]
mod tests {
    use super::upload_lease_until;

    #[test]
    fn upload_lease_covers_the_full_intent_lifetime() {
        assert_eq!(upload_lease_until(900, 100), 900);
        assert_eq!(upload_lease_until(900, 950), 900);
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
