//! Postgres-backed [`FileStore`] (product persistence).
#![cfg(feature = "postgres")]

use crate::store::{
    CompleteOutcome, FileDataScope, FileFuture, FileListQuery, FilePage, FileRecord, FileResult,
    FileStore, FileUploadIntent, UploadDelivery, UploadIntentPhase,
};
use crate::{EffectiveUploadPolicy, FileFormat};
use forge_data_postgres::PgDatabase;
use sqlx::{Postgres, QueryBuilder, Row};

use crate::store::{StoredFiles, UploadIntents};

mod pg_files;
mod pg_intents;

impl FileStore for PgFileStore {}

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_files (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    stored_name TEXT NOT NULL,
    size BIGINT NOT NULL,
    content_type TEXT,
    sha256 TEXT NOT NULL,
    uploaded_by TEXT,
    created_at_unix BIGINT NOT NULL,
    storage_provider TEXT NOT NULL DEFAULT 'local',
    storage_fingerprint TEXT NOT NULL DEFAULT 'unavailable',
    format TEXT,
    policy_key TEXT,
    policy_revision BIGINT,
    image_width INTEGER,
    image_height INTEGER,
    image_pixels BIGINT,
    data_scope TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT NOT NULL DEFAULT 'default',
    deleted_at_unix BIGINT,
    CONSTRAINT forge_files_data_scope_check CHECK (data_scope IN ('deployment', 'tenant')),
    CONSTRAINT forge_files_scope_tenant_ck CHECK (
        (data_scope = 'deployment' AND tenant_id = '')
        OR (data_scope = 'tenant' AND tenant_id <> '')
    )
);
CREATE INDEX IF NOT EXISTS forge_files_created_idx
    ON forge_files (created_at_unix DESC);
CREATE INDEX IF NOT EXISTS forge_files_tenant_created_idx
    ON forge_files (tenant_id, created_at_unix DESC)
    WHERE deleted_at_unix IS NULL;
CREATE INDEX IF NOT EXISTS forge_files_owner_created_idx
    ON forge_files (uploaded_by, created_at_unix DESC)
    WHERE deleted_at_unix IS NULL;

CREATE TABLE IF NOT EXISTS forge_file_upload_intents (
    id TEXT PRIMARY KEY,
    object_key TEXT NOT NULL,
    filename TEXT NOT NULL,
    content_type TEXT NOT NULL,
    expected_size BIGINT NOT NULL,
    uploaded_by TEXT NOT NULL,
    expires_at_unix BIGINT NOT NULL,
    completed_at_unix BIGINT,
    storage_provider TEXT NOT NULL DEFAULT 'local',
    storage_fingerprint TEXT NOT NULL DEFAULT 'unavailable',
    cleanup_attempted_at_unix BIGINT,
    cleanup_error TEXT,
    policy_snapshot JSONB NOT NULL,
    phase TEXT NOT NULL DEFAULT 'pending',
    upload_lease_until_unix BIGINT,
    uploaded_at_unix BIGINT,
    expected_sha256 TEXT,
    data_scope TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT NOT NULL DEFAULT 'default',
    delivery TEXT NOT NULL DEFAULT 'api_proxy',
    file_id TEXT,
    CONSTRAINT forge_file_upload_intents_data_scope_check CHECK (data_scope IN ('deployment', 'tenant')),
    CONSTRAINT forge_file_upload_intents_scope_tenant_ck CHECK (
        (data_scope = 'deployment' AND tenant_id = '')
        OR (data_scope = 'tenant' AND tenant_id <> '')
    )
);
CREATE INDEX IF NOT EXISTS forge_file_upload_intents_owner_idx
    ON forge_file_upload_intents (uploaded_by, expires_at_unix);
CREATE INDEX IF NOT EXISTS forge_file_upload_intents_cleanup_idx
    ON forge_file_upload_intents (expires_at_unix, cleanup_attempted_at_unix)
    WHERE completed_at_unix IS NULL;
CREATE INDEX IF NOT EXISTS forge_file_upload_intents_phase_idx
    ON forge_file_upload_intents (phase, expires_at_unix);
CREATE INDEX IF NOT EXISTS forge_file_upload_intents_tenant_idx
    ON forge_file_upload_intents (tenant_id, expires_at_unix);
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
        data_scope: {
            let raw: String = row.try_get("data_scope").map_err(|e| e.to_string())?;
            FileDataScope::parse_or_tenant(&raw)
        },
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
        data_scope: {
            let raw: String = row.try_get("data_scope").map_err(|e| e.to_string())?;
            FileDataScope::parse_or_tenant(&raw)
        },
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
    "id, name, stored_name, size, content_type, sha256, uploaded_by, storage_provider, storage_fingerprint, created_at_unix, format, policy_key, policy_revision, image_width, image_height, image_pixels, data_scope, tenant_id, deleted_at_unix";

const INTENT_COLS: &str = "id, object_key, filename, content_type, expected_size, expected_sha256, uploaded_by, data_scope, tenant_id, delivery, file_id, storage_provider, storage_fingerprint, expires_at_unix, completed_at_unix, cleanup_attempted_at_unix, cleanup_error, policy_snapshot, phase, upload_lease_until_unix, uploaded_at_unix";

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
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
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
