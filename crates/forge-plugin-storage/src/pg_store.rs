//! Postgres-backed [`FileStore`] (product persistence).
#![cfg(feature = "postgres")]

use crate::store::{FileFuture, FileRecord, FileResult, FileStore};
use forge_data_postgres::PgDatabase;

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
"#;

type Row = (
    String,
    String,
    String,
    i64,
    Option<String>,
    String,
    Option<String>,
    i64,
);

fn row_to_record(r: Row) -> FileRecord {
    let (id, name, stored_name, size, content_type, sha256, uploaded_by, created_at_unix) = r;
    FileRecord {
        id,
        name,
        stored_name,
        size: size as u64,
        content_type,
        sha256,
        uploaded_by,
        created_at_unix: created_at_unix as u64,
    }
}

const SELECT_COLS: &str =
    "id, name, stored_name, size, content_type, sha256, uploaded_by, created_at_unix";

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
            sqlx::query(
                "INSERT INTO forge_files
                    (id, name, stored_name, size, content_type, sha256, uploaded_by, created_at_unix)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                 ON CONFLICT (id) DO UPDATE SET
                    name = EXCLUDED.name,
                    stored_name = EXCLUDED.stored_name,
                    size = EXCLUDED.size,
                    content_type = EXCLUDED.content_type,
                    sha256 = EXCLUDED.sha256,
                    uploaded_by = EXCLUDED.uploaded_by,
                    created_at_unix = EXCLUDED.created_at_unix",
            )
            .bind(&record.id)
            .bind(&record.name)
            .bind(&record.stored_name)
            .bind(record.size as i64)
            .bind(&record.content_type)
            .bind(&record.sha256)
            .bind(&record.uploaded_by)
            .bind(record.created_at_unix as i64)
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
}
