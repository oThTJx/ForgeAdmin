//! Postgres-backed [`FileStore`] (product persistence).
#![cfg(feature = "postgres")]

use crate::store::{
    FileFuture, FileRecord, FileResult, FileStore, FileUploadIntent, UploadIntentPhase,
};
use crate::{EffectiveUploadPolicy, FileFormat};
use forge_data_postgres::PgDatabase;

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

type Row = (
    String,
    String,
    String,
    i64,
    Option<String>,
    String,
    Option<String>,
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i32>,
    Option<i32>,
    Option<i64>,
);

type IntentRow = (
    String,
    String,
    String,
    String,
    i64,
    String,
    String,
    String,
    i64,
    Option<i64>,
    Option<i64>,
    Option<String>,
    serde_json::Value,
    String,
    Option<i64>,
    Option<i64>,
);

fn row_to_record(r: Row) -> FileRecord {
    let (
        id,
        name,
        stored_name,
        size,
        content_type,
        sha256,
        uploaded_by,
        storage_provider,
        storage_fingerprint,
        created_at_unix,
        format,
        policy_key,
        policy_revision,
        image_width,
        image_height,
        image_pixels,
    ) = r;
    FileRecord {
        id,
        name,
        stored_name,
        size: size as u64,
        content_type,
        sha256,
        uploaded_by,
        storage_provider,
        storage_fingerprint,
        created_at_unix: created_at_unix as u64,
        format: format
            .and_then(|value| serde_json::from_value(serde_json::Value::String(value)).ok()),
        policy_key,
        policy_revision: policy_revision.map(|value| value as u64),
        image_width: image_width.map(|value| value as u32),
        image_height: image_height.map(|value| value as u32),
        image_pixels: image_pixels.map(|value| value as u64),
    }
}

fn format_to_db(format: Option<FileFormat>) -> Option<String> {
    format.and_then(|value| {
        serde_json::to_value(value)
            .ok()
            .and_then(|value| value.as_str().map(str::to_string))
    })
}

fn row_to_intent(r: IntentRow) -> FileResult<FileUploadIntent> {
    let (
        id,
        object_key,
        filename,
        content_type,
        expected_size,
        uploaded_by,
        storage_provider,
        storage_fingerprint,
        expires_at_unix,
        completed_at_unix,
        cleanup_attempted_at_unix,
        cleanup_error,
        policy_snapshot,
        phase,
        upload_lease_until_unix,
        uploaded_at_unix,
    ) = r;
    Ok(FileUploadIntent {
        id,
        object_key,
        filename,
        content_type,
        expected_size: expected_size as u64,
        uploaded_by,
        storage_provider,
        storage_fingerprint,
        expires_at_unix: expires_at_unix as u64,
        completed_at_unix: completed_at_unix.map(|v| v as u64),
        cleanup_attempted_at_unix: cleanup_attempted_at_unix.map(|v| v as u64),
        cleanup_error,
        policy: parse_policy_snapshot(policy_snapshot)?,
        phase: phase_from_db(&phase)?,
        upload_lease_until_unix: upload_lease_until_unix.map(|v| v as u64),
        uploaded_at_unix: uploaded_at_unix.map(|v| v as u64),
    })
}

const SELECT_COLS: &str =
    "id, name, stored_name, size, content_type, sha256, uploaded_by, storage_provider, storage_fingerprint, created_at_unix, format, policy_key, policy_revision, image_width, image_height, image_pixels";

const INTENT_COLS: &str = "id, object_key, filename, content_type, expected_size, uploaded_by, storage_provider, storage_fingerprint, expires_at_unix, completed_at_unix, cleanup_attempted_at_unix, cleanup_error, policy_snapshot, phase, upload_lease_until_unix, uploaded_at_unix";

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
        Ok(())
    }
}

impl FileStore for PgFileStore {
    fn list(&self) -> FileFuture<'_, Vec<FileRecord>> {
        Box::pin(async move {
            let sql =
                format!("SELECT {SELECT_COLS} FROM forge_files ORDER BY created_at_unix DESC");
            let rows = sqlx::query_as::<_, Row>(&sql)
                .fetch_all(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            Ok(rows.into_iter().map(row_to_record).collect())
        })
    }

    fn insert(&self, record: FileRecord) -> FileFuture<'_, ()> {
        Box::pin(async move {
            let format = format_to_db(record.format);
            sqlx::query(
                "INSERT INTO forge_files
                    (id, name, stored_name, size, content_type, sha256, uploaded_by, storage_provider, storage_fingerprint, created_at_unix, format, policy_key, policy_revision, image_width, image_height, image_pixels)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)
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
                    image_pixels = EXCLUDED.image_pixels",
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
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn get(&self, id: String) -> FileFuture<'_, Option<FileRecord>> {
        Box::pin(async move {
            let sql = format!("SELECT {SELECT_COLS} FROM forge_files WHERE id = $1");
            let row = sqlx::query_as::<_, Row>(&sql)
                .bind(&id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            Ok(row.map(row_to_record))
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

    fn create_upload_intent(&self, intent: FileUploadIntent) -> FileFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_file_upload_intents
                    (id, object_key, filename, content_type, expected_size, uploaded_by, storage_provider, storage_fingerprint, expires_at_unix, completed_at_unix, cleanup_attempted_at_unix, cleanup_error, policy_snapshot, phase, upload_lease_until_unix, uploaded_at_unix)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)",
            )
            .bind(&intent.id)
            .bind(&intent.object_key)
            .bind(&intent.filename)
            .bind(&intent.content_type)
            .bind(intent.expected_size as i64)
            .bind(&intent.uploaded_by)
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
            let row = sqlx::query_as::<_, IntentRow>(&sql)
                .bind(&id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            row.map(row_to_intent).transpose()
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
            let row = sqlx::query_as::<_, IntentRow>(&sql)
                .bind(&id)
                .bind(now_unix as i64)
                .bind(lease_until_unix as i64)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("upload intent cannot be claimed: {id}"))?;
            row_to_intent(row)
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
    ) -> FileFuture<'_, ()> {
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
                        "SELECT COALESCE(SUM(size), 0) FROM forge_files WHERE uploaded_by = $1",
                    )
                    .bind(owner)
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
                    (id, name, stored_name, size, content_type, sha256, uploaded_by, storage_provider, storage_fingerprint, created_at_unix, format, policy_key, policy_revision, image_width, image_height, image_pixels)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)",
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
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;

            let updated = sqlx::query(
                "UPDATE forge_file_upload_intents
                 SET completed_at_unix = $1, phase = 'completed'
                 WHERE id = $2 AND completed_at_unix IS NULL AND phase = 'uploaded'",
            )
            .bind(now_unix())
            .bind(&id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;

            if updated.rows_affected() == 0 {
                let existing = sqlx::query_as::<_, IntentRow>(&format!(
                    "SELECT {INTENT_COLS} FROM forge_file_upload_intents WHERE id = $1"
                ))
                .bind(&id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
                let existing = existing.map(row_to_intent).transpose()?;
                let err = match existing {
                    Some(intent) if intent.completed_at_unix.is_some() => {
                        format!("upload intent already completed: {id}")
                    }
                    Some(_) => format!("upload intent already completed: {id}"),
                    None => format!("upload intent not found: {id}"),
                };
                return Err(err);
            }

            tx.commit().await.map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn owner_usage_bytes(&self, owner_id: String) -> FileFuture<'_, u64> {
        Box::pin(async move {
            let (sum,): (Option<i64>,) = sqlx::query_as(
                "SELECT COALESCE(SUM(size), 0) FROM forge_files WHERE uploaded_by = $1",
            )
            .bind(&owner_id)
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
            let rows = sqlx::query_as::<_, IntentRow>(&sql)
                .bind(now_unix as i64)
                .bind(now_unix as i64)
                .bind(retry_before_unix as i64)
                .fetch_all(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            rows.into_iter().map(row_to_intent).collect()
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
