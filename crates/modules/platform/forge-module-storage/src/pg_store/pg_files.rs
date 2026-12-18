use super::*;

impl StoredFiles for PgFileStore {
    fn list(&self, query: FileListQuery) -> FileFuture<'_, FilePage> {
        Box::pin(async move {
            let mut count_qb: QueryBuilder<Postgres> =
                QueryBuilder::new("SELECT COUNT(*) FROM forge_files WHERE deleted_at_unix IS NULL");
            let mut list_qb: QueryBuilder<Postgres> = QueryBuilder::new(format!(
                "SELECT {SELECT_COLS} FROM forge_files WHERE deleted_at_unix IS NULL"
            ));
            if let Some(scope) = query.data_scope {
                count_qb
                    .push(" AND data_scope = ")
                    .push_bind(scope.as_str().to_string());
                list_qb
                    .push(" AND data_scope = ")
                    .push_bind(scope.as_str().to_string());
            }
            if let Some(tenant_id) = query.tenant_id.as_deref() {
                count_qb
                    .push(" AND tenant_id = ")
                    .push_bind(tenant_id.to_string());
                list_qb
                    .push(" AND tenant_id = ")
                    .push_bind(tenant_id.to_string());
            }
            if let Some(owner_id) = query.owner_id.as_deref() {
                count_qb
                    .push(" AND uploaded_by = ")
                    .push_bind(owner_id.to_string());
                list_qb
                    .push(" AND uploaded_by = ")
                    .push_bind(owner_id.to_string());
            }
            if let Some(search) = query
                .search
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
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
                    (id, name, stored_name, size, content_type, sha256, uploaded_by, storage_provider, storage_fingerprint, created_at_unix, format, policy_key, policy_revision, image_width, image_height, image_pixels, data_scope, tenant_id, deleted_at_unix)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)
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
                    data_scope = EXCLUDED.data_scope,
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
            .bind(record.data_scope.as_str())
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
            let row = sqlx::query(sqlx::AssertSqlSafe(sql))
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

    fn mark_deleted(&self, id: String, deleted_at_unix: u64) -> FileFuture<'_, bool> {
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
            Ok(updated.rows_affected() == 1)
        })
    }

    fn list_deleted_before(&self, before_unix: u64, limit: u64) -> FileFuture<'_, Vec<FileRecord>> {
        Box::pin(async move {
            let sql = format!(
                "SELECT {SELECT_COLS} FROM forge_files
                 WHERE deleted_at_unix IS NOT NULL AND deleted_at_unix < $1
                 ORDER BY deleted_at_unix ASC, id ASC
                 LIMIT $2"
            );
            let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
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
}
