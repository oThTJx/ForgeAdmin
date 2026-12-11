//! PostgreSQL-backed upload policy persistence.
#![cfg(feature = "postgres")]

use crate::format::FileFormat;
use crate::pg_store::UPLOAD_INTENT_POLICY_SQL;
use crate::policy::{
    resolve_upload_policy, UploadBoundary, UploadPolicy, UploadPolicyOverrides, DEFAULT_POLICY_KEY,
};
use crate::policy_store::{
    ensure_revision, now_unix, validate_policy_key, BoundaryDraft, CreateUploadPolicy,
    PolicyStoreError, PolicyStoreFuture, UploadPolicyDraft, UploadPolicyStore,
};
use forge_admin_runtime::MigrationFragment;
use forge_data_postgres::PgDatabase;

pub const UPLOAD_POLICY_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_storage_upload_boundary (
    id SMALLINT PRIMARY KEY CHECK (id = 1),
    revision BIGINT NOT NULL CHECK (revision > 0),
    max_file_bytes BIGINT NOT NULL CHECK (max_file_bytes > 0),
    allowed_formats JSONB NOT NULL CHECK (jsonb_array_length(allowed_formats) > 0),
    max_image_width INTEGER NOT NULL CHECK (max_image_width > 0),
    max_image_height INTEGER NOT NULL CHECK (max_image_height > 0),
    max_image_pixels BIGINT NOT NULL CHECK (max_image_pixels > 0),
    quota_bytes_per_owner BIGINT NOT NULL CHECK (quota_bytes_per_owner >= 0),
    upload_intent_ttl_secs BIGINT NOT NULL CHECK (upload_intent_ttl_secs > 0),
    updated_at_unix BIGINT NOT NULL CHECK (updated_at_unix >= 0),
    updated_by TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS forge_storage_upload_policies (
    key TEXT PRIMARY KEY,
    name_zh TEXT NOT NULL,
    name_en TEXT NOT NULL,
    description_zh TEXT NOT NULL,
    description_en TEXT NOT NULL,
    enabled BOOLEAN NOT NULL,
    built_in BOOLEAN NOT NULL,
    revision BIGINT NOT NULL CHECK (revision > 0),
    overrides JSONB NOT NULL,
    updated_at_unix BIGINT NOT NULL CHECK (updated_at_unix >= 0),
    updated_by TEXT NOT NULL
);

INSERT INTO forge_storage_upload_boundary
    (id, revision, max_file_bytes, allowed_formats, max_image_width,
     max_image_height, max_image_pixels, quota_bytes_per_owner,
     upload_intent_ttl_secs, updated_at_unix, updated_by)
VALUES
    (1, 1, 20971520,
     '["gif","jpeg","png","webp","pdf","txt","csv","json","docx","xlsx","pptx","zip"]'::jsonb,
     8192, 8192, 32000000, 0, 900, 0, 'system')
ON CONFLICT (id) DO NOTHING;

INSERT INTO forge_storage_upload_policies
    (key, name_zh, name_en, description_zh, description_en, enabled,
     built_in, revision, overrides, updated_at_unix, updated_by)
VALUES
    ('default', '默认文件', 'Default files', '继承全局上传边界。',
     'Inherits the global upload boundary.', TRUE, TRUE, 1, '{}'::jsonb, 0, 'system'),
    ('image', '普通图片', 'Images', 'JPEG、PNG、WebP 和 GIF 图片。',
     'JPEG, PNG, WebP, and GIF images.', TRUE, TRUE, 1,
     '{"allowed_formats":["jpeg","png","webp","gif"],"max_image_width":8192,"max_image_height":8192,"max_image_pixels":32000000}'::jsonb,
     0, 'system'),
    ('avatar', '头像', 'Avatar', '适用于用户头像和成员资料图片。',
     'For user and member profile images.', TRUE, TRUE, 1,
     '{"max_file_bytes":2097152,"allowed_formats":["jpeg","png","webp"],"min_image_width":64,"min_image_height":64,"max_image_width":2048,"max_image_height":2048,"max_image_pixels":4000000}'::jsonb,
     0, 'system'),
    ('document', '办公文档', 'Documents', 'PDF、文本、JSON 和 Office 文档。',
     'PDF, text, JSON, and Office documents.', TRUE, TRUE, 1,
     '{"allowed_formats":["pdf","txt","csv","json","docx","xlsx","pptx"]}'::jsonb,
     0, 'system')
ON CONFLICT (key) DO NOTHING;
"#;

pub fn upload_policy_migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "upload-policy-v1", UPLOAD_POLICY_SCHEMA_SQL),
        MigrationFragment::new(2, "upload-intent-policy-v2", UPLOAD_INTENT_POLICY_SQL),
        MigrationFragment::new(
            3,
            "file-inspection-metadata-v3",
            crate::pg_store::FILE_INSPECTION_METADATA_SQL,
        ),
        MigrationFragment::new(
            4,
            "file-delivery-tenant-v4",
            crate::pg_store::FILE_DELIVERY_TENANT_SQL,
        ),
    ]
}

type BoundaryRow = (
    i64,
    i64,
    serde_json::Value,
    i32,
    i32,
    i64,
    i64,
    i64,
    i64,
    String,
);

type PolicyRow = (
    String,
    String,
    String,
    String,
    String,
    bool,
    bool,
    i64,
    serde_json::Value,
    i64,
    String,
);

const BOUNDARY_COLS: &str = "revision, max_file_bytes, allowed_formats, max_image_width, max_image_height, max_image_pixels, quota_bytes_per_owner, upload_intent_ttl_secs, updated_at_unix, updated_by";
const POLICY_COLS: &str = "key, name_zh, name_en, description_zh, description_en, enabled, built_in, revision, overrides, updated_at_unix, updated_by";

#[derive(Clone)]
pub struct PgUploadPolicyStore {
    db: PgDatabase,
}

impl PgUploadPolicyStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> Result<(), PolicyStoreError> {
        sqlx::raw_sql(UPLOAD_POLICY_SCHEMA_SQL)
            .execute(self.db.pool())
            .await
            .map_err(sql_error)?;
        Ok(())
    }
}

impl UploadPolicyStore for PgUploadPolicyStore {
    fn get_boundary(&self) -> PolicyStoreFuture<'_, UploadBoundary> {
        Box::pin(async move {
            let sql =
                format!("SELECT {BOUNDARY_COLS} FROM forge_storage_upload_boundary WHERE id = 1");
            let row = sqlx::query_as::<_, BoundaryRow>(&sql)
                .fetch_optional(self.db.pool())
                .await
                .map_err(sql_error)?
                .ok_or_else(|| PolicyStoreError::NotFound("global upload boundary".into()))?;
            row_to_boundary(row)
        })
    }

    fn list_policies(&self) -> PolicyStoreFuture<'_, Vec<UploadPolicy>> {
        Box::pin(async move {
            let sql =
                format!("SELECT {POLICY_COLS} FROM forge_storage_upload_policies ORDER BY key");
            let rows = sqlx::query_as::<_, PolicyRow>(&sql)
                .fetch_all(self.db.pool())
                .await
                .map_err(sql_error)?;
            rows.into_iter().map(row_to_policy).collect()
        })
    }

    fn get_policy(&self, key: String) -> PolicyStoreFuture<'_, Option<UploadPolicy>> {
        Box::pin(async move {
            let policy = fetch_policy(self.db.pool(), &key, false)
                .await?
                .map(row_to_policy)
                .transpose()?;
            Ok(policy)
        })
    }

    fn update_boundary(
        &self,
        expected_revision: u64,
        draft: BoundaryDraft,
        actor: String,
    ) -> PolicyStoreFuture<'_, UploadBoundary> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(sql_error)?;
            let boundary_sql = format!(
                "SELECT {BOUNDARY_COLS} FROM forge_storage_upload_boundary WHERE id = 1 FOR UPDATE"
            );
            let current = sqlx::query_as::<_, BoundaryRow>(&boundary_sql)
                .fetch_optional(&mut *tx)
                .await
                .map_err(sql_error)?
                .ok_or_else(|| PolicyStoreError::NotFound("global upload boundary".into()))?;
            let current = row_to_boundary(current)?;
            ensure_revision(expected_revision, current.revision)?;

            let candidate = UploadBoundary {
                revision: current.revision.saturating_add(1),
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

            let policy_sql = format!(
                "SELECT {POLICY_COLS} FROM forge_storage_upload_policies WHERE enabled = TRUE ORDER BY key FOR UPDATE"
            );
            let policies = sqlx::query_as::<_, PolicyRow>(&policy_sql)
                .fetch_all(&mut *tx)
                .await
                .map_err(sql_error)?;
            let mut conflicts = Vec::new();
            for row in policies {
                let policy = row_to_policy(row)?;
                if let Err(error) = resolve_upload_policy(&candidate, &policy) {
                    conflicts.push(format!("{}: {error}", policy.key));
                }
            }
            if !conflicts.is_empty() {
                return Err(PolicyStoreError::Invalid(conflicts.join("; ")));
            }

            let allowed_formats = json(&candidate.allowed_formats)?;
            sqlx::query(
                "UPDATE forge_storage_upload_boundary
                 SET revision = $1, max_file_bytes = $2, allowed_formats = $3,
                     max_image_width = $4, max_image_height = $5,
                     max_image_pixels = $6, quota_bytes_per_owner = $7,
                     upload_intent_ttl_secs = $8, updated_at_unix = $9, updated_by = $10
                 WHERE id = 1",
            )
            .bind(candidate.revision as i64)
            .bind(candidate.max_file_bytes as i64)
            .bind(allowed_formats)
            .bind(candidate.max_image_width as i32)
            .bind(candidate.max_image_height as i32)
            .bind(candidate.max_image_pixels as i64)
            .bind(candidate.quota_bytes_per_owner as i64)
            .bind(candidate.upload_intent_ttl_secs as i64)
            .bind(candidate.updated_at_unix as i64)
            .bind(&candidate.updated_by)
            .execute(&mut *tx)
            .await
            .map_err(sql_error)?;
            tx.commit().await.map_err(sql_error)?;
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
            let mut tx = self.db.pool().begin().await.map_err(sql_error)?;
            let boundary = lock_boundary(&mut tx).await?;
            if fetch_policy(&mut *tx, &input.key, false).await?.is_some() {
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
            resolve_upload_policy(&boundary, &policy)
                .map_err(|error| PolicyStoreError::Invalid(error.to_string()))?;
            insert_policy(&mut tx, &policy).await?;
            tx.commit().await.map_err(sql_error)?;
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
            let mut tx = self.db.pool().begin().await.map_err(sql_error)?;
            let boundary = lock_boundary(&mut tx).await?;
            let existing = fetch_policy(&mut *tx, &key, true)
                .await?
                .ok_or_else(|| PolicyStoreError::NotFound(key.clone()))?;
            let existing = row_to_policy(existing)?;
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
            resolve_upload_policy(&boundary, &candidate)
                .map_err(|error| PolicyStoreError::Invalid(error.to_string()))?;
            update_policy_row(&mut tx, &candidate).await?;
            tx.commit().await.map_err(sql_error)?;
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
            let mut tx = self.db.pool().begin().await.map_err(sql_error)?;
            let boundary = lock_boundary(&mut tx).await?;
            let existing = fetch_policy(&mut *tx, &key, true)
                .await?
                .ok_or_else(|| PolicyStoreError::NotFound(key.clone()))?;
            let existing = row_to_policy(existing)?;
            ensure_revision(expected_revision, existing.revision)?;
            let candidate = UploadPolicy {
                enabled,
                revision: existing.revision.saturating_add(1),
                updated_at_unix: now_unix(),
                updated_by: actor,
                ..existing
            };
            resolve_upload_policy(&boundary, &candidate)
                .map_err(|error| PolicyStoreError::Invalid(error.to_string()))?;
            update_policy_row(&mut tx, &candidate).await?;
            tx.commit().await.map_err(sql_error)?;
            Ok(candidate)
        })
    }
}

async fn fetch_policy<'e, E>(
    executor: E,
    key: &str,
    for_update: bool,
) -> Result<Option<PolicyRow>, PolicyStoreError>
where
    E: sqlx::PgExecutor<'e>,
{
    let suffix = if for_update { " FOR UPDATE" } else { "" };
    let sql =
        format!("SELECT {POLICY_COLS} FROM forge_storage_upload_policies WHERE key = $1{suffix}");
    sqlx::query_as::<_, PolicyRow>(&sql)
        .bind(key)
        .fetch_optional(executor)
        .await
        .map_err(sql_error)
}

async fn lock_boundary(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<UploadBoundary, PolicyStoreError> {
    let sql = format!(
        "SELECT {BOUNDARY_COLS} FROM forge_storage_upload_boundary WHERE id = 1 FOR UPDATE"
    );
    let row = sqlx::query_as::<_, BoundaryRow>(&sql)
        .fetch_optional(&mut **tx)
        .await
        .map_err(sql_error)?
        .ok_or_else(|| PolicyStoreError::NotFound("global upload boundary".into()))?;
    row_to_boundary(row)
}

async fn insert_policy(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    policy: &UploadPolicy,
) -> Result<(), PolicyStoreError> {
    sqlx::query(
        "INSERT INTO forge_storage_upload_policies
            (key, name_zh, name_en, description_zh, description_en, enabled,
             built_in, revision, overrides, updated_at_unix, updated_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
    )
    .bind(&policy.key)
    .bind(&policy.name_zh)
    .bind(&policy.name_en)
    .bind(&policy.description_zh)
    .bind(&policy.description_en)
    .bind(policy.enabled)
    .bind(policy.built_in)
    .bind(policy.revision as i64)
    .bind(json(&policy.overrides)?)
    .bind(policy.updated_at_unix as i64)
    .bind(&policy.updated_by)
    .execute(&mut **tx)
    .await
    .map_err(sql_error)?;
    Ok(())
}

async fn update_policy_row(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    policy: &UploadPolicy,
) -> Result<(), PolicyStoreError> {
    sqlx::query(
        "UPDATE forge_storage_upload_policies
         SET name_zh = $2, name_en = $3, description_zh = $4,
             description_en = $5, enabled = $6, revision = $7,
             overrides = $8, updated_at_unix = $9, updated_by = $10
         WHERE key = $1",
    )
    .bind(&policy.key)
    .bind(&policy.name_zh)
    .bind(&policy.name_en)
    .bind(&policy.description_zh)
    .bind(&policy.description_en)
    .bind(policy.enabled)
    .bind(policy.revision as i64)
    .bind(json(&policy.overrides)?)
    .bind(policy.updated_at_unix as i64)
    .bind(&policy.updated_by)
    .execute(&mut **tx)
    .await
    .map_err(sql_error)?;
    Ok(())
}

fn row_to_boundary(row: BoundaryRow) -> Result<UploadBoundary, PolicyStoreError> {
    let (
        revision,
        max_file_bytes,
        allowed_formats,
        max_image_width,
        max_image_height,
        max_image_pixels,
        quota_bytes_per_owner,
        upload_intent_ttl_secs,
        updated_at_unix,
        updated_by,
    ) = row;
    Ok(UploadBoundary {
        revision: positive(revision, "boundary revision")?,
        max_file_bytes: positive(max_file_bytes, "max_file_bytes")?,
        allowed_formats: serde_json::from_value::<std::collections::BTreeSet<FileFormat>>(
            allowed_formats,
        )
        .map_err(|error| PolicyStoreError::Internal(error.to_string()))?,
        max_image_width: positive_i32(max_image_width, "max_image_width")?,
        max_image_height: positive_i32(max_image_height, "max_image_height")?,
        max_image_pixels: positive(max_image_pixels, "max_image_pixels")?,
        quota_bytes_per_owner: non_negative(quota_bytes_per_owner, "quota_bytes_per_owner")?,
        upload_intent_ttl_secs: positive(upload_intent_ttl_secs, "upload_intent_ttl_secs")?,
        updated_at_unix: non_negative(updated_at_unix, "updated_at_unix")?,
        updated_by,
    })
}

fn row_to_policy(row: PolicyRow) -> Result<UploadPolicy, PolicyStoreError> {
    let (
        key,
        name_zh,
        name_en,
        description_zh,
        description_en,
        enabled,
        built_in,
        revision,
        overrides,
        updated_at_unix,
        updated_by,
    ) = row;
    Ok(UploadPolicy {
        key,
        name_zh,
        name_en,
        description_zh,
        description_en,
        enabled,
        built_in,
        revision: positive(revision, "policy revision")?,
        overrides: serde_json::from_value::<UploadPolicyOverrides>(overrides)
            .map_err(|error| PolicyStoreError::Internal(error.to_string()))?,
        updated_at_unix: non_negative(updated_at_unix, "updated_at_unix")?,
        updated_by,
    })
}

fn json(value: &impl serde::Serialize) -> Result<serde_json::Value, PolicyStoreError> {
    serde_json::to_value(value).map_err(|error| PolicyStoreError::Internal(error.to_string()))
}

fn positive(value: i64, field: &str) -> Result<u64, PolicyStoreError> {
    if value <= 0 {
        return Err(PolicyStoreError::Invalid(format!(
            "{field} must be positive"
        )));
    }
    Ok(value as u64)
}

fn non_negative(value: i64, field: &str) -> Result<u64, PolicyStoreError> {
    if value < 0 {
        return Err(PolicyStoreError::Invalid(format!(
            "{field} must not be negative"
        )));
    }
    Ok(value as u64)
}

fn positive_i32(value: i32, field: &str) -> Result<u32, PolicyStoreError> {
    if value <= 0 {
        return Err(PolicyStoreError::Invalid(format!(
            "{field} must be positive"
        )));
    }
    Ok(value as u32)
}

fn sql_error(error: sqlx::Error) -> PolicyStoreError {
    PolicyStoreError::Internal(error.to_string())
}
