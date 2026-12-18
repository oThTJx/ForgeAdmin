use super::*;

impl ControlPlaneStore {
    pub async fn upsert_connection(
        &self,
        scope: &ConnectionScope,
        conn: &ProviderConnection,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        let now = now_unix_ms();
        match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_provider_connection
                       (id, data_scope, tenant_id, tenant_product_id, preset_id, display_name, base_url,
                        enabled, version, created_at_unix_ms, updated_at_unix_ms)
                       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,1,$9,$9)
                       ON CONFLICT (data_scope, tenant_id, tenant_product_id, id) DO UPDATE SET
                         preset_id=EXCLUDED.preset_id,
                         display_name=EXCLUDED.display_name,
                         base_url=EXCLUDED.base_url,
                         enabled=EXCLUDED.enabled,
                         version=forge_ai_provider_connection.version+1,
                         updated_at_unix_ms=EXCLUDED.updated_at_unix_ms
                       RETURNING version"#,
                )
                .bind(&conn.id)
                .bind(scope.as_str())
                .bind(scope.tenant_id())
                .bind(scope.tenant_product_id())
                .bind(&conn.preset_id)
                .bind(&conn.display_name)
                .bind(&conn.base_url)
                .bind(conn.enabled)
                .bind(now)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
                Ok(row.get::<i64, _>("version") as u64)
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_provider_connection
                       SET preset_id=$2, display_name=$3, base_url=$4, enabled=$5,
                           version=version+1, updated_at_unix_ms=$6
                       WHERE id=$1 AND version=$7 AND data_scope=$8
                         AND tenant_id IS NOT DISTINCT FROM $9
                         AND tenant_product_id IS NOT DISTINCT FROM $10"#,
                )
                .bind(&conn.id)
                .bind(&conn.preset_id)
                .bind(&conn.display_name)
                .bind(&conn.base_url)
                .bind(conn.enabled)
                .bind(now)
                .bind(v as i64)
                .bind(scope.as_str())
                .bind(scope.tenant_id())
                .bind(scope.tenant_product_id())
                .execute(self.db.pool())
                .await
                .map_err(map_db)?;
                if res.rows_affected() == 0 {
                    return Err(stale());
                }
                Ok(v + 1)
            }
        }
    }

    pub async fn upsert_credential(
        &self,
        cred: &ProviderCredential,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        let secret_ref = serde_json::to_value(&cred.secret_ref)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let limits = serde_json::to_value(&cred.limits)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_provider_credential
                       (id, connection_id, label, secret_ref, priority, weight, enabled, limits, version)
                       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,1)
                       ON CONFLICT (id) DO UPDATE SET
                         connection_id=EXCLUDED.connection_id,
                         label=EXCLUDED.label,
                         secret_ref=EXCLUDED.secret_ref,
                         priority=EXCLUDED.priority,
                         weight=EXCLUDED.weight,
                         enabled=EXCLUDED.enabled,
                         limits=EXCLUDED.limits,
                         version=forge_ai_provider_credential.version+1
                       RETURNING version"#,
                )
                .bind(&cred.id)
                .bind(&cred.connection_id)
                .bind(&cred.label)
                .bind(secret_ref)
                .bind(cred.priority)
                .bind(cred.weight as i32)
                .bind(cred.enabled)
                .bind(limits)
                .fetch_one(self.db.pool())
                .await
                .map_err(|e| {
                    if let sqlx::Error::Database(db) = &e {
                        if db.constraint() == Some("forge_ai_provider_credential_connection_id_label_key")
                            || db.message().contains("unique")
                        {
                            return AiError::invalid_request(format!(
                                "duplicate credential label `{}` on connection `{}`",
                                cred.label, cred.connection_id
                            ));
                        }
                    }
                    map_db(e)
                })?;
                Ok(row.get::<i64, _>("version") as u64)
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_provider_credential
                       SET connection_id=$2, label=$3, secret_ref=$4, priority=$5, weight=$6,
                           enabled=$7, limits=$8, version=version+1
                       WHERE id=$1 AND version=$9"#,
                )
                .bind(&cred.id)
                .bind(&cred.connection_id)
                .bind(&cred.label)
                .bind(secret_ref)
                .bind(cred.priority)
                .bind(cred.weight as i32)
                .bind(cred.enabled)
                .bind(limits)
                .bind(v as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_db)?;
                if res.rows_affected() == 0 {
                    return Err(stale());
                }
                Ok(v + 1)
            }
        }
    }

    pub async fn delete_connection(
        &self,
        scope: &ConnectionScope,
        id: &str,
    ) -> StoreResult<()> {
        let res = sqlx::query(
            r#"DELETE FROM forge_ai_provider_connection
               WHERE id=$1 AND data_scope=$2
                 AND tenant_id IS NOT DISTINCT FROM $3
                 AND tenant_product_id IS NOT DISTINCT FROM $4"#,
        )
        .bind(id)
        .bind(scope.as_str())
        .bind(scope.tenant_id())
        .bind(scope.tenant_product_id())
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request("connection not found"));
        }
        Ok(())
    }

    pub async fn delete_credential(&self, id: &str) -> StoreResult<()> {
        let res = sqlx::query("DELETE FROM forge_ai_provider_credential WHERE id=$1")
            .bind(id)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request("credential not found"));
        }
        Ok(())
    }

    pub async fn load_scoped_connections(
        &self,
    ) -> StoreResult<Vec<(ConnectionScope, ProviderConnection)>> {
        let rows = sqlx::query(
            r#"SELECT id, data_scope, tenant_id, tenant_product_id, preset_id, display_name, base_url, enabled
               FROM forge_ai_provider_connection
               ORDER BY data_scope, tenant_id, tenant_product_id, id"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let data_scope: String = row.get("data_scope");
            let tenant_id: Option<String> = row.get("tenant_id");
            let tenant_product_id: Option<String> = row.get("tenant_product_id");
            let scope = scope_from_db(&data_scope, tenant_id, tenant_product_id)?;
            out.push((
                scope,
                ProviderConnection {
                    id: row.get("id"),
                    preset_id: row.get("preset_id"),
                    display_name: row.get("display_name"),
                    base_url: row.get("base_url"),
                    enabled: row.get("enabled"),
                },
            ));
        }
        Ok(out)
    }

    pub async fn load_credentials(&self) -> StoreResult<Vec<ProviderCredential>> {
        let rows = sqlx::query(
            r#"SELECT id, connection_id, label, secret_ref, priority, weight, enabled, limits
               FROM forge_ai_provider_credential"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let secret_ref: Value = row.get("secret_ref");
            let limits: Value = row.get("limits");
            out.push(ProviderCredential {
                id: row.get("id"),
                connection_id: row.get("connection_id"),
                label: row.get("label"),
                secret_ref: serde_json::from_value(secret_ref)
                    .map_err(|e| AiError::invalid_request(format!("secret_ref decode: {e}")))?,
                priority: row.get("priority"),
                weight: row.get::<i32, _>("weight") as u32,
                enabled: row.get("enabled"),
                limits: serde_json::from_value(limits).unwrap_or_default(),
            });
        }
        Ok(out)
    }
}
