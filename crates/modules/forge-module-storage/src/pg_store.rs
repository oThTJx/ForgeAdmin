//! Postgres-backed [`FileStore`] (product persistence).
#![cfg(feature = "postgres")]

use crate::store::{
    CompleteOutcome, FileFuture, FileListQuery, FilePage, FileRecord, FileResult, FileStore,
    FileUploadIntent, UploadDelivery, UploadIntentPhase,
};
use crate::{EffectiveUploadPolicy, FileFormat};
use forge_data_postgres::PgDatabase;
use sqlx::{Postgres, QueryBuilder, Row};

pub const UPLOAD_INTENTS_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_file_upload_intents (
    id TEXT PRIMARY KEY,
    object_key TEXT NOT NULL,
    filename TEXT NOT NULL,
    content_type TEXT NOT NULL,
    expected_size BIGINT NOT NULL,
    uploaded_by TEXT NOT NULL,
    expires_at_unix BIGINT NOT NULL,
    completed_at_unix BIGINT
);
CREATE INDEX IF NOT EXISTS forge_file_upload_intents_owner_idx
    ON forge_file_upload_intents (uploaded_by, expires_at_unix);
"#;

pub const FILE_BACKEND_IDENTITY_SQL: &str = r#"
ALTER TABLE forge_files
    ADD COLUMN IF NOT EXISTS storage_provider TEXT NOT NULL DEFAULT 'local';
ALTER TABLE forge_files
    ADD COLUMN IF NOT EXISTS storage_fingerprint TEXT NOT NULL DEFAULT 'unavailable';
ALTER TABLE forge_file_upload_intents
    ADD COLUMN IF NOT EXISTS storage_provider TEXT NOT NULL DEFAULT 'local';
ALTER TABLE forge_file_upload_intents
    ADD COLUMN IF NOT EXISTS storage_fingerprint TEXT NOT NULL DEFAULT 'unavailable';
"#;

pub const INTENT_CLEANUP_SQL: &str = r#"
ALTER TABLE forge_file_upload_intents
    ADD COLUMN IF NOT EXISTS cleanup_attempted_at_unix BIGINT;
ALTER TABLE forge_file_upload_intents
    ADD COLUMN IF NOT EXISTS cleanup_error TEXT;
CREATE INDEX IF NOT EXISTS forge_file_upload_intents_cleanup_idx
    ON forge_file_upload_intents (expires_at_unix, cleanup_attempted_at_unix)
    WHERE completed_at_unix IS NULL;
"#;

pub const UPLOAD_INTENT_POLICY_SQL: &str = r#"
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
          FROM information_schema.columns
         WHERE table_schema = current_schema()
           AND table_name = 'forge_file_upload_intents'
           AND column_name = 'policy_snapshot'
    ) THEN
        DELETE FROM forge_file_upload_intents;
    END IF;
END $$;
ALTER TABLE forge_file_upload_intents
    ADD COLUMN IF NOT EXISTS policy_snapshot JSONB NOT NULL;
ALTER TABLE forge_file_upload_intents
    ADD COLUMN IF NOT EXISTS phase TEXT NOT NULL DEFAULT 'pending';
ALTER TABLE forge_file_upload_intents
    ADD COLUMN IF NOT EXISTS upload_lease_until_unix BIGINT;
ALTER TABLE forge_file_upload_intents
    ADD COLUMN IF NOT EXISTS uploaded_at_unix BIGINT;
CREATE INDEX IF NOT EXISTS forge_file_upload_intents_phase_idx
    ON forge_file_upload_intents (phase, expires_at_unix);
"#;

pub const FILE_INSPECTION_METADATA_SQL: &str = r#"
ALTER TABLE forge_files
    ADD COLUMN IF NOT EXISTS format TEXT;
ALTER TABLE forge_files
    ADD COLUMN IF NOT EXISTS policy_key TEXT;
ALTER TABLE forge_files
    ADD COLUMN IF NOT EXISTS policy_revision BIGINT;
ALTER TABLE forge_files
    ADD COLUMN IF NOT EXISTS image_width INTEGER;
ALTER TABLE forge_files
    ADD COLUMN IF NOT EXISTS image_height INTEGER;
ALTER TABLE forge_files
    ADD COLUMN IF NOT EXISTS image_pixels BIGINT;
"#;

pub const FILE_DELIVERY_TENANT_SQL: &str = r#"
ALTER TABLE forge_files ADD COLUMN IF NOT EXISTS tenant_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE forge_files ADD COLUMN IF NOT EXISTS deleted_at_unix BIGINT;
CREATE INDEX IF NOT EXISTS forge_files_tenant_created_idx
    ON forge_files (tenant_id, created_at_unix DESC)
    WHERE deleted_at_unix IS NULL;
CREATE INDEX IF NOT EXISTS forge_files_owner_created_idx
    ON forge_files (uploaded_by, created_at_unix DESC)
    WHERE deleted_at_unix IS NULL;
ALTER TABLE forge_file_upload_intents ADD COLUMN IF NOT EXISTS expected_sha256 TEXT;
ALTER TABLE forge_file_upload_intents ADD COLUMN IF NOT EXISTS tenant_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE forge_file_upload_intents ADD COLUMN IF NOT EXISTS delivery TEXT NOT NULL DEFAULT 'api_proxy';
ALTER TABLE forge_file_upload_intents ADD COLUMN IF NOT EXISTS file_id TEXT;
CREATE INDEX IF NOT EXISTS forge_file_upload_intents_tenant_idx
    ON forge_file_upload_intents (tenant_id, expires_at_unix);
"#;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_files (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    stored_name TEXT NOT NULL,
    size BIGINT NOT NULL,
    content_type TEXT,
    sha256 TEXT NOT NULL,
    uploaded_by TEXT,
    created_at_unix BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS forge_files_created_idx ON forge_files (created_at_unix DESC);

CREATE TABLE IF NOT EXISTS forge_file_upload_intents (
    id TEXT PRIMARY KEY,
    object_key TEXT NOT NULL,
    filename TEXT NOT NULL,
    content_type TEXT NOT NULL,
    expected_size BIGINT NOT NULL,
    uploaded_by TEXT NOT NULL,
    expires_at_unix BIGINT NOT NULL,
    completed_at_unix BIGINT
);
CREATE INDEX IF NOT EXISTS forge_file_upload_intents_owner_idx
    ON forge_file_upload_intents (uploaded_by, expires_at_unix);
"#;

fn format_to_db(format: Option<FileFormat>) -> Option<String> {
    format.and_then(|value| {
        serde_json::to_value(value)
            .ok()
            .and_then(|value| value.as_str().map(str::to_string))
    })
}

fn escape_ilike(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn delivery_to_db(delivery: UploadDelivery) -> &'static str {
    match delivery {
        UploadDelivery::ApiProxy => "api_proxy",
        UploadDelivery::Direct => "direct",
    }
}

fn delivery_from_db(delivery: &str) -> FileResult<UploadDelivery> {
    match delivery {
        "api_proxy" => Ok(UploadDelivery::ApiProxy),
        "direct" => Ok(UploadDelivery::Direct),
        other => Err(format!("unknown upload delivery: {other}")),
    }
}

fn record_from_row(row: &sqlx::postgres::PgRow) -> FileResult<FileRecord> {
    let format: Option<String> = row.try_get("format").map_err(|e| e.to_string())?;
    Ok(FileRecord {
        id: row.try_get("id").map_err(|e| e.to_string())?,
        name: row.try_get("name").map_err(|e| e.to_string())?,
        stored_name: row.try_get("stored_name").map_err(|e| e.to_string())?,
        size: row.try_get::<i64, _>("size").map_err(|e| e.to_string())? as u64,
        content_type: row.try_get("content_type").map_err(|e| e.to_string())?,
        sha256: row.try_get("sha256").map_err(|e| e.to_string())?,
        uploaded_by: row.try_get("uploaded_by").map_err(|e| e.to_string())?,
        storage_provider: row.try_get("storage_provider").map_err(|e| e.to_string())?,
        storage_fingerprint: row
            .try_get("storage_fingerprint")
            .map_err(|e| e.to_string())?,
        created_at_unix: row
            .try_get::<i64, _>("created_at_unix")
            .map_err(|e| e.to_string())? as u64,
        format: format
            .and_then(|value| serde_json::from_value(serde_json::Value::String(value)).ok()),
        policy_key: row.try_get("policy_key").map_err(|e| e.to_string())?,
        policy_revision: row
            .try_get::<Option<i64>, _>("policy_revision")
            .map_err(|e| e.to_string())?
            .map(|value| value as u64),
        image_width: row
            .try_get::<Option<i32>, _>("image_width")
            .map_err(|e| e.to_string())?
            .map(|value| value as u32),
        image_height: row
            .try_get::<Option<i32>, _>("image_height")
            .map_err(|e| e.to_string())?
            .map(|value| value as u32),
        image_pixels: row
            .try_get::<Option<i64>, _>("image_pixels")
            .map_err(|e| e.to_string())?
            .map(|value| value as u64),
        tenant_id: row.try_get("tenant_id").map_err(|e| e.to_string())?,
        deleted_at_unix: row
            .try_get::<Option<i64>, _>("deleted_at_unix")
            .map_err(|e| e.to_string())?
            .map(|value| value as u64),
    })
}

fn intent_from_row(row: &sqlx::postgres::PgRow) -> FileResult<FileUploadIntent> {
    let phase: String = row.try_get("phase").map_err(|e| e.to_string())?;
    let delivery: String = row.try_get("delivery").map_err(|e| e.to_string())?;
    let policy_snapshot: serde_json::Value =
        row.try_get("policy_snapshot").map_err(|e| e.to_string())?;
    Ok(FileUploadIntent {
        id: row.try_get("id").map_err(|e| e.to_string())?,
        object_key: row.try_get("object_key").map_err(|e| e.to_string())?,
        filename: row.try_get("filename").map_err(|e| e.to_string())?,
        content_type: row.try_get("content_type").map_err(|e| e.to_string())?,
        expected_size: row
            .try_get::<i64, _>("expected_size")
            .map_err(|e| e.to_string())? as u64,
        expected_sha256: row.try_get("expected_sha256").map_err(|e| e.to_string())?,
        uploaded_by: row.try_get("uploaded_by").map_err(|e| e.to_string())?,
        tenant_id: row.try_get("tenant_id").map_err(|e| e.to_string())?,
        delivery: delivery_from_db(&delivery)?,
        file_id: row.try_get("file_id").map_err(|e| e.to_string())?,
        storage_provider: row.try_get("storage_provider").map_err(|e| e.to_string())?,
        storage_fingerprint: row
            .try_get("storage_fingerprint")
            .map_err(|e| e.to_string())?,
        expires_at_unix: row
            .try_get::<i64, _>("expires_at_unix")
            .map_err(|e| e.to_string())? as u64,
        completed_at_unix: row
            .try_get::<Option<i64>, _>("completed_at_unix")
            .map_err(|e| e.to_string())?
            .map(|v| v as u64),
        cleanup_attempted_at_unix: row
            .try_get::<Option<i64>, _>("cleanup_attempted_at_unix")
            .map_err(|e| e.to_string())?
            .map(|v| v as u64),
        cleanup_error: row.try_get("cleanup_error").map_err(|e| e.to_string())?,
        policy: parse_policy_snapshot(policy_snapshot)?,
        phase: phase_from_db(&phase)?,
        upload_lease_until_unix: row
            .try_get::<Option<i64>, _>("upload_lease_until_unix")
            .map_err(|e| e.to_string())?
            .map(|v| v as u64),
        uploaded_at_unix: row
            .try_get::<Option<i64>, _>("uploaded_at_unix")
            .map_err(|e| e.to_string())?
            .map(|v| v as u64),
    })
}

const SELECT_COLS: &str =
    "id, name, stored_name, size, content_type, sha256, uploaded_by, storage_provider, storage_fingerprint, created_at_unix, format, policy_key, policy_revision, image_width, image_height, image_pixels, tenant_id, deleted_at_unix";

const INTENT_COLS: &str = "id, object_key, filename, content_type, expected_size, expected_sha256, uploaded_by, tenant_id, delivery, file_id, storage_provider, storage_fingerprint, expires_at_unix, completed_at_unix, cleanup_attempted_at_unix, cleanup_error, policy_snapshot, phase, upload_lease_until_unix, uploaded_at_unix";

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn phase_to_db(phase: UploadIntentPhase) -> &'static str {
    match phase {
        UploadIntentPhase::Pending => "pending",
        UploadIntentPhase::Uploading => "uploading",
        UploadIntentPhase::Uploaded => "uploaded",
        UploadIntentPhase::Completed => "completed",
        UploadIntentPhase::Expired => "expired",
    }
}

fn phase_from_db(phase: &str) -> FileResult<UploadIntentPhase> {
    match phase {
        "pending" => Ok(UploadIntentPhase::Pending),
        "uploading" => Ok(UploadIntentPhase::Uploading),
        "uploaded" => Ok(UploadIntentPhase::Uploaded),
        "completed" => Ok(UploadIntentPhase::Completed),
        "expired" => Ok(UploadIntentPhase::Expired),
        other => Err(format!("unknown upload intent phase: {other}")),
    }
}

fn parse_policy_snapshot(snapshot: serde_json::Value) -> FileResult<EffectiveUploadPolicy> {
    serde_json::from_value(snapshot)
        .map_err(|error| format!("invalid upload policy snapshot: {error}"))
}

#[derive(Clone)]
pub struct PgFileStore {
    db: PgDatabase,
}

impl PgFileStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> FileResult<()> {
        sqlx::raw_sql(SCHEMA_SQL)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        sqlx::raw_sql(FILE_BACKEND_IDENTITY_SQL)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        sqlx::raw_sql(INTENT_CLEANUP_SQL)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        sqlx::raw_sql(UPLOAD_INTENT_POLICY_SQL)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        sqlx::raw_sql(FILE_INSPECTION_METADATA_SQL)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        sqlx::raw_sql(FILE_DELIVERY_TENANT_SQL)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

impl FileStore for PgFileStore {
    fn list(&self, query: FileListQuery) -> FileFuture<'_, FilePage> {
        Box::pin(async move {
            let mut count_qb: QueryBuilder<Postgres> =
                QueryBuilder::new("SELECT COUNT(*) FROM forge_files WHERE deleted_at_unix IS NULL");
            let mut list_qb: QueryBuilder<Postgres> = QueryBuilder::new(format!(
                "SELECT {SELECT_COLS} FROM forge_files WHERE deleted_at_unix IS NULL"
            ));
            if let Some(tenant_id) = query.tenant_id.as_deref() {
                count_qb.push(" AND tenant_id = ").push_bind(tenant_id.to_string());
                list_qb.push(" AND tenant_id = ").push_bind(tenant_id.to_string());
            }
            if let Some(owner_id) = query.owner_id.as_deref() {
                count_qb
                    .push(" AND uploaded_by = ")
                    .push_bind(owner_id.to_string());
                list_qb
                    .push(" AND uploaded_by = ")
                    .push_bind(owner_id.to_string());
            }
            if let Some(search) = query.search.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                let pattern = format!("%{}%", escape_ilike(search));
                count_qb
                    .push(" AND name ILIKE ")
                    .push_bind(pattern.clone())
                    .push(" ESCAPE '\\'");
                list_qb
                    .push(" AND name ILIKE ")
                    .push_bind(pattern)
                    .push(" ESCAPE '\\'");
            }
            let total: i64 = count_qb
                .build_query_scalar()
                .fetch_one(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            list_qb.push(" ORDER BY created_at_unix DESC, id ASC LIMIT ");
            list_qb.push_bind(query.limit as i64);
            list_qb.push(" OFFSET ");
            list_qb.push_bind(query.offset as i64);
            let rows = list_qb
                .build()
                .fetch_all(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            let rows = rows
                .iter()
                .map(record_from_row)
                .collect::<FileResult<Vec<_>>>()?;
            Ok(FilePage {
                rows,
                total: total as u64,
            })
        })
    }

    fn insert(&self, record: FileRecord) -> FileFuture<'_, ()> {
        Box::pin(async move {
            let format = format_to_db(record.format);
            sqlx::query(
                "INSERT INTO forge_files
                    (id, name, stored_name, size, content_type, sha256, uploaded_by, storage_provider, storage_fingerprint, created_at_unix, format, policy_key, policy_revision, image_width, image_height, image_pixels, tenant_id, deleted_at_unix)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)
                 ON CONFLICT (id) DO UPDATE SET
                    name = EXCLUDED.name,
                    stored_name = EXCLUDED.stored_name,
                    size = EXCLUDED.size,
                    content_type = EXCLUDED.content_type,
                    sha256 = EXCLUDED.sha256,
                    uploaded_by = EXCLUDED.uploaded_by,
                    storage_provider = EXCLUDED.storage_provider,
                    storage_fingerprint = EXCLUDED.storage_fingerprint,
                    created_at_unix = EXCLUDED.created_at_unix,
                    format = EXCLUDED.format,
                    policy_key = EXCLUDED.policy_key,
                    policy_revision = EXCLUDED.policy_revision,
                    image_width = EXCLUDED.image_width,
                    image_height = EXCLUDED.image_height,
                    image_pixels = EXCLUDED.image_pixels,
                    tenant_id = EXCLUDED.tenant_id,
                    deleted_at_unix = EXCLUDED.deleted_at_unix",
            )
            .bind(&record.id)
            .bind(&record.name)
            .bind(&record.stored_name)
            .bind(record.size as i64)
            .bind(&record.content_type)
            .bind(&record.sha256)
            .bind(&record.uploaded_by)
            .bind(&record.storage_provider)
            .bind(&record.storage_fingerprint)
            .bind(record.created_at_unix as i64)
            .bind(&format)
            .bind(&record.policy_key)
            .bind(record.policy_revision.map(|value| value as i64))
            .bind(record.image_width.map(|value| value as i32))
            .bind(record.image_height.map(|value| value as i32))
            .bind(record.image_pixels.map(|value| value as i64))
            .bind(&record.tenant_id)
            .bind(record.deleted_at_unix.map(|value| value as i64))
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn get(&self, id: String) -> FileFuture<'_, Option<FileRecord>> {
        Box::pin(async move {
            let sql = format!("SELECT {SELECT_COLS} FROM forge_files WHERE id = $1");
            let row = sqlx::query(&sql)
                .bind(&id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            row.as_ref().map(record_from_row).transpose()
        })
    }

    fn delete(&self, id: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_files WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn mark_deleted(&self, id: String, deleted_at_unix: u64) -> FileFuture<'_, ()> {
        Box::pin(async move {
            let updated = sqlx::query(
                "UPDATE forge_files SET deleted_at_unix = $2
                 WHERE id = $1 AND deleted_at_unix IS NULL",
            )
            .bind(&id)
            .bind(deleted_at_unix as i64)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            if updated.rows_affected() != 1 {
                return Err(format!("file not found: {id}"));
            }
            Ok(())
        })
    }

    fn list_deleted_before(
        &self,
        before_unix: u64,
        limit: u64,
    ) -> FileFuture<'_, Vec<FileRecord>> {
        Box::pin(async move {
            let sql = format!(
                "SELECT {SELECT_COLS} FROM forge_files
                 WHERE deleted_at_unix IS NOT NULL AND deleted_at_unix < $1
                 ORDER BY deleted_at_unix ASC, id ASC
                 LIMIT $2"
            );
            let rows = sqlx::query(&sql)
                .bind(before_unix as i64)
                .bind(limit as i64)
                .fetch_all(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            rows.iter().map(record_from_row).collect()
        })
    }

    fn purge_file(&self, id: String) -> FileFuture<'_, ()> {
        self.delete(id)
    }

    fn create_upload_intent(&self, intent: FileUploadIntent) -> FileFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_file_upload_intents
                    (id, object_key, filename, content_type, expected_size, expected_sha256, uploaded_by, tenant_id, delivery, file_id, storage_provider, storage_fingerprint, expires_at_unix, completed_at_unix, cleanup_attempted_at_unix, cleanup_error, policy_snapshot, phase, upload_lease_until_unix, uploaded_at_unix)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20)",
            )
            .bind(&intent.id)
            .bind(&intent.object_key)
            .bind(&intent.filename)
            .bind(&intent.content_type)
            .bind(intent.expected_size as i64)
            .bind(&intent.expected_sha256)
            .bind(&intent.uploaded_by)
            .bind(&intent.tenant_id)
            .bind(delivery_to_db(intent.delivery))
            .bind(&intent.file_id)
            .bind(&intent.storage_provider)
            .bind(&intent.storage_fingerprint)
            .bind(intent.expires_at_unix as i64)
            .bind(intent.completed_at_unix.map(|v| v as i64))
            .bind(intent.cleanup_attempted_at_unix.map(|v| v as i64))
            .bind(&intent.cleanup_error)
            .bind(
                serde_json::to_value(&intent.policy)
                    .map_err(|error| error.to_string())?,
            )
            .bind(phase_to_db(intent.phase))
            .bind(intent.upload_lease_until_unix.map(|v| v as i64))
            .bind(intent.uploaded_at_unix.map(|v| v as i64))
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn get_upload_intent(&self, id: String) -> FileFuture<'_, Option<FileUploadIntent>> {
        Box::pin(async move {
            let sql = format!("SELECT {INTENT_COLS} FROM forge_file_upload_intents WHERE id = $1");
            let row = sqlx::query(&sql)
                .bind(&id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            row.as_ref().map(intent_from_row).transpose()
        })
    }

    fn delete_upload_intent(&self, id: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_file_upload_intents WHERE id = $1")
                .bind(id)
                .execute(self.db.pool())
                .await
                .map_err(|error| error.to_string())?;
            Ok(())
        })
    }

    fn claim_upload_intent(
        &self,
        id: String,
        now_unix: u64,
        lease_until_unix: u64,
    ) -> FileFuture<'_, FileUploadIntent> {
        Box::pin(async move {
            let sql = format!(
                "UPDATE forge_file_upload_intents
                 SET phase = 'uploading', upload_lease_until_unix = $3, uploaded_at_unix = NULL
                 WHERE id = $1
                   AND expires_at_unix >= $2
                   AND (
                       phase = 'pending'
                       OR phase = 'expired'
                       OR (phase = 'uploading' AND upload_lease_until_unix <= $2)
                   )
                 RETURNING {INTENT_COLS}"
            );
            let row = sqlx::query(&sql)
                .bind(&id)
                .bind(now_unix as i64)
                .bind(lease_until_unix as i64)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("upload intent cannot be claimed: {id}"))?;
            intent_from_row(&row)
        })
    }

    fn mark_upload_intent_uploaded(&self, id: String, uploaded_at_unix: u64) -> FileFuture<'_, ()> {
        Box::pin(async move {
            let updated = sqlx::query(
                "UPDATE forge_file_upload_intents
                 SET phase = 'uploaded', upload_lease_until_unix = NULL,
                     uploaded_at_unix = $2
                 WHERE id = $1 AND phase = 'uploading'",
            )
            .bind(id)
            .bind(uploaded_at_unix as i64)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            if updated.rows_affected() != 1 {
                return Err("upload intent is not uploading".into());
            }
            Ok(())
        })
    }

    fn release_upload_claim(&self, id: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE forge_file_upload_intents
                 SET phase = 'pending', upload_lease_until_unix = NULL
                 WHERE id = $1 AND phase = 'uploading'",
            )
            .bind(id)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn complete_upload_intent(
        &self,
        id: String,
        record: FileRecord,
        quota_bytes_per_owner: u64,
    ) -> FileFuture<'_, CompleteOutcome> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(|e| e.to_string())?;
            if quota_bytes_per_owner > 0 {
                if let Some(owner) = record.uploaded_by.as_deref() {
                    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
                        .bind(owner)
                        .execute(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                    let (used,): (Option<i64>,) = sqlx::query_as(
                        "SELECT COALESCE(SUM(size), 0) FROM forge_files
                         WHERE uploaded_by = $1 AND tenant_id = $2 AND deleted_at_unix IS NULL",
                    )
                    .bind(owner)
                    .bind(&record.tenant_id)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
                    let used = used.unwrap_or(0) as u64;
                    if used.saturating_add(record.size) > quota_bytes_per_owner {
                        return Err(format!(
                            "storage quota exceeded ({}+{} > {quota_bytes_per_owner})",
                            used, record.size
                        ));
                    }
                }
            }

            // Insert without ON CONFLICT so primary-key collisions abort the whole tx.
            let format = format_to_db(record.format);
            sqlx::query(
                "INSERT INTO forge_files
                    (id, name, stored_name, size, content_type, sha256, uploaded_by, storage_provider, storage_fingerprint, created_at_unix, format, policy_key, policy_revision, image_width, image_height, image_pixels, tenant_id, deleted_at_unix)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)",
            )
            .bind(&record.id)
            .bind(&record.name)
            .bind(&record.stored_name)
            .bind(record.size as i64)
            .bind(&record.content_type)
            .bind(&record.sha256)
            .bind(&record.uploaded_by)
            .bind(&record.storage_provider)
            .bind(&record.storage_fingerprint)
            .bind(record.created_at_unix as i64)
            .bind(&format)
            .bind(&record.policy_key)
            .bind(record.policy_revision.map(|value| value as i64))
            .bind(record.image_width.map(|value| value as i32))
            .bind(record.image_height.map(|value| value as i32))
            .bind(record.image_pixels.map(|value| value as i64))
            .bind(&record.tenant_id)
            .bind(record.deleted_at_unix.map(|value| value as i64))
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;

            let updated = sqlx::query(
                "UPDATE forge_file_upload_intents
                 SET completed_at_unix = $1, phase = 'completed', file_id = $3
                 WHERE id = $2 AND completed_at_unix IS NULL
                   AND phase IN ('uploaded', 'pending')",
            )
            .bind(now_unix())
            .bind(&id)
            .bind(&record.id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;

            if updated.rows_affected() == 0 {
                let existing = sqlx::query(&format!(
                    "SELECT {INTENT_COLS} FROM forge_file_upload_intents WHERE id = $1"
                ))
                .bind(&id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
                let existing = existing.as_ref().map(intent_from_row).transpose()?;
                return match existing {
                    Some(intent) if intent.completed_at_unix.is_some() => {
                        Ok(CompleteOutcome::AlreadyCompleted)
                    }
                    Some(_) => Err(format!("upload intent is not completable: {id}")),
                    None => Err(format!("upload intent not found: {id}")),
                };
            }

            tx.commit().await.map_err(|e| e.to_string())?;
            Ok(CompleteOutcome::Completed)
        })
    }

    fn owner_usage_bytes(
        &self,
        tenant_id: Option<String>,
        owner_id: String,
    ) -> FileFuture<'_, u64> {
        Box::pin(async move {
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT COALESCE(SUM(size), 0) FROM forge_files
                 WHERE uploaded_by = ",
            );
            qb.push_bind(&owner_id);
            qb.push(" AND deleted_at_unix IS NULL");
            if let Some(tenant_id) = tenant_id.as_deref() {
                qb.push(" AND tenant_id = ").push_bind(tenant_id.to_string());
            }
            let (sum,): (Option<i64>,) = qb
                .build_query_as()
                .fetch_one(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            Ok(sum.unwrap_or(0) as u64)
        })
    }

    fn claim_expired_intents(
        &self,
        now_unix: u64,
        retry_before_unix: u64,
    ) -> FileFuture<'_, Vec<FileUploadIntent>> {
        Box::pin(async move {
            let sql = format!(
                "UPDATE forge_file_upload_intents
                 SET cleanup_attempted_at_unix = $1, cleanup_error = NULL
                 WHERE id IN (
                     SELECT id FROM forge_file_upload_intents
                     WHERE completed_at_unix IS NULL
                       AND (
                           expires_at_unix < $2
                           OR (
                               phase = 'uploading'
                               AND upload_lease_until_unix IS NOT NULL
                               AND upload_lease_until_unix < $2
                           )
                       )
                       AND (cleanup_attempted_at_unix IS NULL OR cleanup_attempted_at_unix < $3)
                     ORDER BY expires_at_unix
                     LIMIT 100
                     FOR UPDATE SKIP LOCKED
                 )
                 RETURNING {INTENT_COLS}"
            );
            let rows = sqlx::query(&sql)
                .bind(now_unix as i64)
                .bind(now_unix as i64)
                .bind(retry_before_unix as i64)
                .fetch_all(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            rows.iter().map(intent_from_row).collect()
        })
    }

    fn record_intent_cleanup_error(&self, id: String, error: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE forge_file_upload_intents
                 SET cleanup_error = $2
                 WHERE id = $1",
            )
            .bind(id)
            .bind(error)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_policy_snapshot, phase_from_db};

    #[test]
    fn unknown_phase_returns_error() {
        assert!(phase_from_db("not-a-phase").is_err());
    }

    #[test]
    fn invalid_policy_snapshot_returns_error() {
        assert!(parse_policy_snapshot(serde_json::json!({"unexpected": true})).is_err());
    }
}
