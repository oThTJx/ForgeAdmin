//! Upload policy persistence contract and deterministic memory implementation.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use crate::format::FileFormat;
use crate::policy::{
    resolve_upload_policy, seeded_upload_boundary, seeded_upload_policies, UploadBoundary,
    UploadPolicy, UploadPolicyOverrides, DEFAULT_POLICY_KEY,
};

pub type PolicyStoreFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, PolicyStoreError>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundaryDraft {
    pub max_file_bytes: u64,
    pub allowed_formats: BTreeSet<FileFormat>,
    pub max_image_width: u32,
    pub max_image_height: u32,
    pub max_image_pixels: u64,
    pub quota_bytes_per_owner: u64,
    pub upload_intent_ttl_secs: u64,
}

impl From<UploadBoundary> for BoundaryDraft {
    fn from(boundary: UploadBoundary) -> Self {
        Self {
            max_file_bytes: boundary.max_file_bytes,
            allowed_formats: boundary.allowed_formats,
            max_image_width: boundary.max_image_width,
            max_image_height: boundary.max_image_height,
            max_image_pixels: boundary.max_image_pixels,
            quota_bytes_per_owner: boundary.quota_bytes_per_owner,
            upload_intent_ttl_secs: boundary.upload_intent_ttl_secs,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadPolicyDraft {
    pub name_zh: String,
    pub name_en: String,
    pub description_zh: String,
    pub description_en: String,
    pub enabled: bool,
    pub overrides: UploadPolicyOverrides,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateUploadPolicy {
    pub key: String,
    pub policy: UploadPolicyDraft,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyStoreError {
    NotFound(String),
    RevisionConflict { expected: u64, actual: u64 },
    Invalid(String),
    Internal(String),
}

impl fmt::Display for PolicyStoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(key) => write!(formatter, "upload policy not found: {key}"),
            Self::RevisionConflict { expected, actual } => {
                write!(
                    formatter,
                    "upload policy revision conflict: expected {expected}, actual {actual}"
                )
            }
            Self::Invalid(message) => formatter.write_str(message),
            Self::Internal(message) => write!(formatter, "upload policy store error: {message}"),
        }
    }
}

impl Error for PolicyStoreError {}

pub trait UploadPolicyStore: Send + Sync {
    fn get_boundary(&self) -> PolicyStoreFuture<'_, UploadBoundary>;
    fn list_policies(&self) -> PolicyStoreFuture<'_, Vec<UploadPolicy>>;
    fn get_policy(&self, key: String) -> PolicyStoreFuture<'_, Option<UploadPolicy>>;
    fn update_boundary(
        &self,
        expected_revision: u64,
        draft: BoundaryDraft,
        actor: String,
    ) -> PolicyStoreFuture<'_, UploadBoundary>;
    fn create_policy(
        &self,
        input: CreateUploadPolicy,
        actor: String,
    ) -> PolicyStoreFuture<'_, UploadPolicy>;
    fn update_policy(
        &self,
        key: String,
        expected_revision: u64,
        draft: UploadPolicyDraft,
        actor: String,
    ) -> PolicyStoreFuture<'_, UploadPolicy>;
    fn set_policy_enabled(
        &self,
        key: String,
        expected_revision: u64,
        enabled: bool,
        actor: String,
    ) -> PolicyStoreFuture<'_, UploadPolicy>;
}

struct MemoryPolicyInner {
    boundary: UploadBoundary,
    policies: BTreeMap<String, UploadPolicy>,
}

#[derive(Clone)]
pub struct MemoryUploadPolicyStore {
    inner: Arc<Mutex<MemoryPolicyInner>>,
}

impl MemoryUploadPolicyStore {
    pub fn seeded() -> Self {
        let policies = seeded_upload_policies()
            .into_iter()
            .map(|policy| (policy.key.clone(), policy))
            .collect();
        Self {
            inner: Arc::new(Mutex::new(MemoryPolicyInner {
                boundary: seeded_upload_boundary(),
                policies,
            })),
        }
    }

    pub fn new(
        boundary: UploadBoundary,
        policies: Vec<UploadPolicy>,
    ) -> Result<Self, PolicyStoreError> {
        boundary
            .validate()
            .map_err(|error| PolicyStoreError::Invalid(error.to_string()))?;
        let mut stored = BTreeMap::new();
        for policy in policies {
            if stored.insert(policy.key.clone(), policy).is_some() {
                return Err(PolicyStoreError::Invalid(
                    "duplicate upload policy key".into(),
                ));
            }
        }
        Ok(Self {
            inner: Arc::new(Mutex::new(MemoryPolicyInner {
                boundary,
                policies: stored,
            })),
        })
    }
}

impl UploadPolicyStore for MemoryUploadPolicyStore {
    fn get_boundary(&self) -> PolicyStoreFuture<'_, UploadBoundary> {
        Box::pin(async move { Ok(self.inner.lock().expect("poison").boundary.clone()) })
    }

    fn list_policies(&self) -> PolicyStoreFuture<'_, Vec<UploadPolicy>> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .policies
                .values()
                .cloned()
                .collect())
        })
    }

    fn get_policy(&self, key: String) -> PolicyStoreFuture<'_, Option<UploadPolicy>> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .policies
                .get(&key)
                .cloned())
        })
    }

    fn update_boundary(
        &self,
        expected_revision: u64,
        draft: BoundaryDraft,
        actor: String,
    ) -> PolicyStoreFuture<'_, UploadBoundary> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            ensure_revision(expected_revision, guard.boundary.revision)?;
            let candidate = UploadBoundary {
                revision: guard.boundary.revision.saturating_add(1),
                max_file_bytes: draft.max_file_bytes,
                allowed_formats: draft.allowed_formats,
                max_image_width: draft.max_image_width,
                max_image_height: draft.max_image_height,
                max_image_pixels: draft.max_image_pixels,
                quota_bytes_per_owner: draft.quota_bytes_per_owner,
                upload_intent_ttl_secs: draft.upload_intent_ttl_secs,
                updated_at_unix: now_unix(),
                updated_by: actor,
            };
            candidate
                .validate()
                .map_err(|error| PolicyStoreError::Invalid(error.to_string()))?;

            let mut conflicts = Vec::new();
            for policy in guard.policies.values().filter(|policy| policy.enabled) {
                if let Err(error) = resolve_upload_policy(&candidate, policy) {
                    conflicts.push(format!("{}: {error}", policy.key));
                }
            }
            if !conflicts.is_empty() {
                return Err(PolicyStoreError::Invalid(conflicts.join("; ")));
            }
            guard.boundary = candidate.clone();
            Ok(candidate)
        })
    }

    fn create_policy(
        &self,
        input: CreateUploadPolicy,
        actor: String,
    ) -> PolicyStoreFuture<'_, UploadPolicy> {
        Box::pin(async move {
            validate_policy_key(&input.key)?;
            let mut guard = self.inner.lock().expect("poison");
            if guard.policies.contains_key(&input.key) {
                return Err(PolicyStoreError::Invalid(format!(
                    "upload policy already exists: {}",
                    input.key
                )));
            }
            let policy = UploadPolicy {
                key: input.key.clone(),
                name_zh: input.policy.name_zh,
                name_en: input.policy.name_en,
                description_zh: input.policy.description_zh,
                description_en: input.policy.description_en,
                enabled: input.policy.enabled,
                built_in: false,
                revision: 1,
                overrides: input.policy.overrides,
                updated_at_unix: now_unix(),
                updated_by: actor,
            };
            resolve_upload_policy(&guard.boundary, &policy)
                .map_err(|error| PolicyStoreError::Invalid(error.to_string()))?;
            guard.policies.insert(policy.key.clone(), policy.clone());
            Ok(policy)
        })
    }

    fn update_policy(
        &self,
        key: String,
        expected_revision: u64,
        draft: UploadPolicyDraft,
        actor: String,
    ) -> PolicyStoreFuture<'_, UploadPolicy> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let existing = guard
                .policies
                .get(&key)
                .cloned()
                .ok_or_else(|| PolicyStoreError::NotFound(key.clone()))?;
            ensure_revision(expected_revision, existing.revision)?;
            let candidate = UploadPolicy {
                key: existing.key,
                name_zh: draft.name_zh,
                name_en: draft.name_en,
                description_zh: draft.description_zh,
                description_en: draft.description_en,
                enabled: draft.enabled,
                built_in: existing.built_in,
                revision: existing.revision.saturating_add(1),
                overrides: draft.overrides,
                updated_at_unix: now_unix(),
                updated_by: actor,
            };
            resolve_upload_policy(&guard.boundary, &candidate)
                .map_err(|error| PolicyStoreError::Invalid(error.to_string()))?;
            guard
                .policies
                .insert(candidate.key.clone(), candidate.clone());
            Ok(candidate)
        })
    }

    fn set_policy_enabled(
        &self,
        key: String,
        expected_revision: u64,
        enabled: bool,
        actor: String,
    ) -> PolicyStoreFuture<'_, UploadPolicy> {
        Box::pin(async move {
            if key == DEFAULT_POLICY_KEY && !enabled {
                return Err(PolicyStoreError::Invalid(
                    "default upload policy cannot be disabled".into(),
                ));
            }
            let mut guard = self.inner.lock().expect("poison");
            let existing = guard
                .policies
                .get(&key)
                .cloned()
                .ok_or_else(|| PolicyStoreError::NotFound(key.clone()))?;
            ensure_revision(expected_revision, existing.revision)?;
            let candidate = UploadPolicy {
                enabled,
                revision: existing.revision.saturating_add(1),
                updated_at_unix: now_unix(),
                updated_by: actor,
                ..existing
            };
            resolve_upload_policy(&guard.boundary, &candidate)
                .map_err(|error| PolicyStoreError::Invalid(error.to_string()))?;
            guard
                .policies
                .insert(candidate.key.clone(), candidate.clone());
            Ok(candidate)
        })
    }
}

pub(crate) fn ensure_revision(expected: u64, actual: u64) -> Result<(), PolicyStoreError> {
    if expected != actual {
        return Err(PolicyStoreError::RevisionConflict { expected, actual });
    }
    Ok(())
}

pub(crate) fn validate_policy_key(key: &str) -> Result<(), PolicyStoreError> {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return Err(PolicyStoreError::Invalid(
            "upload policy key must not be empty".into(),
        ));
    };
    if !first.is_ascii_lowercase()
        || key.len() > 64
        || !chars.all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '.' | '_' | '-')
        })
    {
        return Err(PolicyStoreError::Invalid(
            "upload policy key must match [a-z][a-z0-9._-]{0,63}".into(),
        ));
    }
    Ok(())
}

pub(crate) fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}
