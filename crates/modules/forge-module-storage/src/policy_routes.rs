//! Upload policy administration routes.

use std::collections::BTreeSet;

use axum::extract::{rejection::JsonRejection, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::format::{format_catalog, FileFormat};
use crate::policy::{resolve_upload_policy, UploadPolicyOverrides};
use crate::policy_store::{BoundaryDraft, CreateUploadPolicy, PolicyStoreError, UploadPolicyDraft};
use crate::routes::{require_perm, SharedStorage};

fn map_store_error(error: PolicyStoreError) -> WebError {
    match error {
        PolicyStoreError::NotFound(_key) => WebError::NotFound,
        PolicyStoreError::RevisionConflict { .. } => WebError::Conflict(error.to_string()),
        PolicyStoreError::Invalid(message) => WebError::BadRequest(message),
        PolicyStoreError::Internal(message) => {
            tracing::error!(error = %message, "upload policy store failure");
            WebError::Internal("upload policy store error".into())
        }
    }
}

fn can_manage(user: &CurrentUser) -> bool {
    require_perm(user, "storage.policies.manage").is_ok()
}

fn upload_policy_json<T>(payload: Result<Json<T>, JsonRejection>) -> Result<Json<T>, WebError> {
    payload.map_err(|rejection| WebError::BadRequest(rejection.body_text()))
}

pub(crate) fn format_catalog_json() -> Vec<Value> {
    format_catalog()
        .iter()
        .map(|descriptor| {
            json!({
                "id": descriptor.format,
                "kind": descriptor.kind,
                "name": {
                    "zh-CN": descriptor.name_zh,
                    "en-US": descriptor.name_en,
                },
                "content_type": descriptor.content_type,
                "extensions": descriptor.extensions,
                "image": descriptor.is_image(),
            })
        })
        .collect()
}

async fn policy_views(state: &SharedStorage) -> Result<Vec<Value>, WebError> {
    let boundary = state
        .policy_store()
        .get_boundary()
        .await
        .map_err(map_store_error)?;
    let policies = state
        .policy_store()
        .list_policies()
        .await
        .map_err(map_store_error)?;
    policies
        .into_iter()
        .map(|policy| {
            Ok(match resolve_upload_policy(&boundary, &policy) {
                Ok(effective) => json!({
                    "policy": policy,
                    "effective": effective,
                    "validation_error": null,
                }),
                Err(error) if !policy.enabled => json!({
                    "policy": policy,
                    "effective": null,
                    "validation_error": error.to_string(),
                }),
                Err(error) => {
                    return Err(WebError::Internal(format!(
                        "persisted enabled upload policy {} is invalid: {error}",
                        policy.key
                    )))
                }
            })
        })
        .collect()
}

pub(crate) async fn get_policy_settings(
    user: CurrentUser,
    State(state): State<SharedStorage>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.policies.read")?;
    let boundary = state
        .policy_store()
        .get_boundary()
        .await
        .map_err(map_store_error)?;
    Ok(Json(json!({
        "data": {
            "boundary": boundary,
            "policies": policy_views(&state).await?,
            "formats": format_catalog_json(),
            "actions": {
                "can_manage": can_manage(&user),
            }
        }
    })))
}

pub(crate) async fn list_upload_policies(
    user: CurrentUser,
    State(state): State<SharedStorage>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.policies.read")?;
    Ok(Json(json!({
        "data": policy_views(&state).await?,
        "formats": format_catalog_json(),
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BoundaryUpdateIn {
    expected_revision: u64,
    max_file_bytes: u64,
    allowed_formats: BTreeSet<FileFormat>,
    max_image_width: u32,
    max_image_height: u32,
    max_image_pixels: u64,
    quota_bytes_per_owner: u64,
    upload_intent_ttl_secs: u64,
}

pub(crate) async fn update_upload_boundary(
    user: CurrentUser,
    State(state): State<SharedStorage>,
    State(audit): State<SharedAudit>,
    payload: Result<Json<BoundaryUpdateIn>, JsonRejection>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.policies.manage")?;
    let Json(input) = upload_policy_json(payload)?;
    let before = state
        .policy_store()
        .get_boundary()
        .await
        .map_err(map_store_error)?;
    let updated = state
        .policy_store()
        .update_boundary(
            input.expected_revision,
            BoundaryDraft {
                max_file_bytes: input.max_file_bytes,
                allowed_formats: input.allowed_formats,
                max_image_width: input.max_image_width,
                max_image_height: input.max_image_height,
                max_image_pixels: input.max_image_pixels,
                quota_bytes_per_owner: input.quota_bytes_per_owner,
                upload_intent_ttl_secs: input.upload_intent_ttl_secs,
            },
            user.user.id.clone(),
        )
        .await
        .map_err(map_store_error)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "storage.policies",
        Some("upload-boundary"),
        "update-boundary",
        serde_json::to_value(before).ok(),
        serde_json::to_value(&updated).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": updated })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreatePolicyIn {
    key: String,
    name_zh: String,
    name_en: String,
    description_zh: String,
    description_en: String,
    enabled: bool,
    #[serde(default)]
    overrides: UploadPolicyOverrides,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdatePolicyIn {
    expected_revision: u64,
    name_zh: String,
    name_en: String,
    description_zh: String,
    description_en: String,
    enabled: bool,
    #[serde(default)]
    overrides: UploadPolicyOverrides,
}

fn policy_draft(
    name_zh: String,
    name_en: String,
    description_zh: String,
    description_en: String,
    enabled: bool,
    overrides: UploadPolicyOverrides,
) -> UploadPolicyDraft {
    UploadPolicyDraft {
        name_zh,
        name_en,
        description_zh,
        description_en,
        enabled,
        overrides,
    }
}

pub(crate) async fn create_upload_policy(
    user: CurrentUser,
    State(state): State<SharedStorage>,
    State(audit): State<SharedAudit>,
    payload: Result<Json<CreatePolicyIn>, JsonRejection>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.policies.manage")?;
    let Json(input) = upload_policy_json(payload)?;
    let created = state
        .policy_store()
        .create_policy(
            CreateUploadPolicy {
                key: input.key.clone(),
                policy: policy_draft(
                    input.name_zh,
                    input.name_en,
                    input.description_zh,
                    input.description_en,
                    input.enabled,
                    input.overrides,
                ),
            },
            user.user.id.clone(),
        )
        .await
        .map_err(map_store_error)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "storage.policies",
        Some(&created.key),
        "create",
        None,
        serde_json::to_value(&created).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": { "policy": created } })))
}

pub(crate) async fn update_upload_policy(
    user: CurrentUser,
    axum::extract::Path(key): axum::extract::Path<String>,
    State(state): State<SharedStorage>,
    State(audit): State<SharedAudit>,
    payload: Result<Json<UpdatePolicyIn>, JsonRejection>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.policies.manage")?;
    let Json(input) = upload_policy_json(payload)?;
    let before = state
        .policy_store()
        .get_policy(key.clone())
        .await
        .map_err(map_store_error)?
        .ok_or(WebError::NotFound)?;
    let updated = state
        .policy_store()
        .update_policy(
            key.clone(),
            input.expected_revision,
            policy_draft(
                input.name_zh,
                input.name_en,
                input.description_zh,
                input.description_en,
                input.enabled,
                input.overrides,
            ),
            user.user.id.clone(),
        )
        .await
        .map_err(map_store_error)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "storage.policies",
        Some(&key),
        "update",
        serde_json::to_value(before).ok(),
        serde_json::to_value(&updated).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": { "policy": updated } })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DisablePolicyIn {
    expected_revision: u64,
}

pub(crate) async fn disable_upload_policy(
    user: CurrentUser,
    axum::extract::Path(key): axum::extract::Path<String>,
    State(state): State<SharedStorage>,
    State(audit): State<SharedAudit>,
    payload: Result<Json<DisablePolicyIn>, JsonRejection>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "storage.policies.manage")?;
    let Json(input) = upload_policy_json(payload)?;
    let before = state
        .policy_store()
        .get_policy(key.clone())
        .await
        .map_err(map_store_error)?
        .ok_or(WebError::NotFound)?;
    let disabled = state
        .policy_store()
        .set_policy_enabled(
            key.clone(),
            input.expected_revision,
            false,
            user.user.id.clone(),
        )
        .await
        .map_err(map_store_error)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "storage.policies",
        Some(&key),
        "disable",
        serde_json::to_value(before).ok(),
        serde_json::to_value(&disabled).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": { "policy": disabled } })))
}
