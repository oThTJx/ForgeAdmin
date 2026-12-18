use super::*;

impl UploadIntents for PgFileStore {
    fn create_upload_intent(&self, intent: FileUploadIntent) -> FileFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_file_upload_intents
                    (id, object_key, filename, content_type, expected_size, expected_sha256, uploaded_by, data_scope, tenant_id, delivery, file_id, storage_provider, storage_fingerprint, expires_at_unix, completed_at_unix, cleanup_attempted_at_unix, cleanup_error, policy_snapshot, phase, upload_lease_until_unix, uploaded_at_unix)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21)",
            )
            .bind(&intent.id)
            .bind(&intent.object_key)
            .bind(&intent.filename)
            .bind(&intent.content_type)
            .bind(intent.expected_size as i64)
            .bind(&intent.expected_sha256)
            .bind(&intent.uploaded_by)
            .bind(intent.data_scope.as_str())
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
            let row = sqlx::query(sqlx::AssertSqlSafe(sql))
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
            let row = sqlx::query(sqlx::AssertSqlSafe(sql))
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
                        return Ok(CompleteOutcome::QuotaExceeded {
                            used,
                            size: record.size,
                            quota: quota_bytes_per_owner,
                        });
                    }
                }
            }

            // Insert without ON CONFLICT so primary-key collisions abort the whole tx.
            let format = format_to_db(record.format);
            sqlx::query(
                "INSERT INTO forge_files
                    (id, name, stored_name, size, content_type, sha256, uploaded_by, storage_provider, storage_fingerprint, created_at_unix, format, policy_key, policy_revision, image_width, image_height, image_pixels, data_scope, tenant_id, deleted_at_unix)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)",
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
                let existing = sqlx::query(sqlx::AssertSqlSafe(format!(
                    "SELECT {INTENT_COLS} FROM forge_file_upload_intents WHERE id = $1"
                )))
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
                qb.push(" AND tenant_id = ")
                    .push_bind(tenant_id.to_string());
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
            let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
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
