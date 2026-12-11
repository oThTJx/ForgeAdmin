//! Server-authoritative upload reservation service.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

use forge_contracts::storage::ObjectKey;
use forge_storage::sign_upload_token;
use serde::Serialize;
use uuid::Uuid;

use crate::policy::{resolve_upload_policy, EffectiveUploadPolicy};
use crate::store::{FileUploadIntent, StorageState, UploadDelivery, UploadIntentPhase};
use crate::FileFormat;

#[derive(Debug, Clone)]
pub struct UploadIntentInput {
    pub filename: String,
    pub content_type: String,
    pub expected_size: u64,
    pub expected_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReservedUpload {
    pub intent_id: String,
    pub url: String,
    pub object_key: String,
    pub expires_at_unix: u64,
    pub headers: BTreeMap<String, String>,
    pub policy_digest: String,
    pub expected_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadReservationError {
    PolicyNotFound(String),
    PolicyDisabled(String),
    Invalid(String),
    TooLarge,
    QuotaExceeded,
    Internal(String),
}

impl fmt::Display for UploadReservationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PolicyNotFound(key) => write!(formatter, "upload policy not found: {key}"),
            Self::PolicyDisabled(key) => write!(formatter, "upload policy is disabled: {key}"),
            Self::Invalid(message) => formatter.write_str(message),
            Self::TooLarge => formatter.write_str("file exceeds upload policy"),
            Self::QuotaExceeded => formatter.write_str("storage quota exceeded"),
            Self::Internal(message) => write!(formatter, "upload reservation error: {message}"),
        }
    }
}

impl Error for UploadReservationError {}

impl StorageState {
    pub async fn reserve_upload(
        &self,
        owner: &str,
        policy_key: &str,
        input: UploadIntentInput,
    ) -> Result<ReservedUpload, UploadReservationError> {
        let boundary = self
            .policy_store()
            .get_boundary()
            .await
            .map_err(|error| UploadReservationError::Internal(error.to_string()))?;
        let policy = self
            .policy_store()
            .get_policy(policy_key.to_string())
            .await
            .map_err(|error| UploadReservationError::Internal(error.to_string()))?
            .ok_or_else(|| UploadReservationError::PolicyNotFound(policy_key.to_string()))?;
        if !policy.enabled {
            return Err(UploadReservationError::PolicyDisabled(
                policy_key.to_string(),
            ));
        }
        let policy = resolve_upload_policy(&boundary, &policy)
            .map_err(|error| UploadReservationError::Invalid(error.to_string()))?;
        let (extension, format) = validate_declared_upload(
            &input.filename,
            &input.content_type,
            input.expected_size,
            &policy,
        )?;
        self.enforce_quota(owner, input.expected_size, policy.quota_bytes_per_owner)
            .await?;

        let active = self
            .registry()
            .active()
            .map_err(|error| UploadReservationError::Internal(error.to_string()))?;
        let intent_id = Uuid::new_v4().to_string();
        let object_key = format!("uploads/{}.{}", Uuid::new_v4(), extension);
        ObjectKey::new(object_key.clone())
            .map_err(|error| UploadReservationError::Internal(error.to_string()))?;
        let expires_at_unix = forge_auth::unix_now().saturating_add(policy.upload_intent_ttl_secs);
        let policy_digest = policy
            .digest()
            .map_err(|error| UploadReservationError::Internal(error.to_string()))?;
        let intent = FileUploadIntent {
            id: intent_id.clone(),
            object_key: object_key.clone(),
            filename: input.filename,
            content_type: format.descriptor().content_type.to_string(),
            expected_size: input.expected_size,
            expected_sha256: input.expected_sha256.clone(),
            uploaded_by: owner.to_string(),
            tenant_id: "default".into(),
            delivery: UploadDelivery::ApiProxy,
            file_id: None,
            storage_provider: active.backend.provider.clone(),
            storage_fingerprint: active.backend.fingerprint.clone(),
            expires_at_unix,
            completed_at_unix: None,
            cleanup_attempted_at_unix: None,
            cleanup_error: None,
            policy,
            phase: UploadIntentPhase::Pending,
            upload_lease_until_unix: None,
            uploaded_at_unix: None,
        };
        self.store()
            .create_upload_intent(intent)
            .await
            .map_err(UploadReservationError::Internal)?;

        let token = sign_upload_token(
            self.upload_signing_key(),
            &intent_id,
            &object_key,
            &format.descriptor().content_type,
            input.expected_size,
            &policy_digest,
            expires_at_unix.saturating_mul(1000),
        );
        let mut headers = BTreeMap::new();
        headers.insert(
            "content-type".into(),
            format.descriptor().content_type.to_string(),
        );
        Ok(ReservedUpload {
            intent_id,
            url: format!("/files/upload?token={token}"),
            object_key,
            expires_at_unix,
            headers,
            policy_digest,
            expected_sha256: input.expected_sha256,
        })
    }

    async fn enforce_quota(
        &self,
        owner: &str,
        additional_bytes: u64,
        quota: u64,
    ) -> Result<(), UploadReservationError> {
        if quota == 0 {
            return Ok(());
        }
        let used = self
            .store()
            .owner_usage_bytes("default".into(), owner.to_string())
            .await
            .map_err(UploadReservationError::Internal)?;
        if used.saturating_add(additional_bytes) > quota {
            return Err(UploadReservationError::QuotaExceeded);
        }
        Ok(())
    }
}

fn validate_declared_upload(
    filename: &str,
    content_type: &str,
    expected_size: u64,
    policy: &EffectiveUploadPolicy,
) -> Result<(String, FileFormat), UploadReservationError> {
    if expected_size == 0 {
        return Err(UploadReservationError::Invalid(
            "invalid expected_size".into(),
        ));
    }
    if expected_size > policy.max_file_bytes {
        return Err(UploadReservationError::TooLarge);
    }
    if content_type.trim().is_empty() {
        return Err(UploadReservationError::Invalid(
            "content_type required".into(),
        ));
    }
    let extension = std::path::Path::new(filename)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .ok_or_else(|| UploadReservationError::Invalid("file has no extension".into()))?;
    let format = FileFormat::from_extension(&extension).ok_or_else(|| {
        UploadReservationError::Invalid(format!("extension .{extension} is not supported"))
    })?;
    if !policy.allowed_formats.contains(&format) {
        return Err(UploadReservationError::Invalid(format!(
            "extension .{extension} is not allowed"
        )));
    }
    if FileFormat::from_content_type(content_type) != Some(format) {
        return Err(UploadReservationError::Invalid(
            "content type does not match the filename format".into(),
        ));
    }
    Ok((extension, format))
}
