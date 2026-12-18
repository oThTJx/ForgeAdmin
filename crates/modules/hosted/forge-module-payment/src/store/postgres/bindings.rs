use super::*;

#[async_trait::async_trait]
impl PaymentBindings for PgPaymentStore {
    async fn upsert_binding(
        &self,
        scope: &PaymentConfigScope,
        binding: PaymentBindingRecord,
    ) -> Result<(), String> {
        scope
            .validate_record_tenant(&binding.tenant_id)
            .map_err(|error| format!("PAYMENT_TENANT_CONFLICT: {error}"))?;
        let result = sqlx::query(
            r#"INSERT INTO payment_bindings
                 (id, public_id, data_scope, tenant_id, tenant_product_id,
                  application_id, merchant_credential_id, enabled)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
               ON CONFLICT (id) DO UPDATE SET
                 public_id = EXCLUDED.public_id,
                 data_scope = EXCLUDED.data_scope,
                 tenant_id = EXCLUDED.tenant_id,
                 tenant_product_id = EXCLUDED.tenant_product_id,
                 application_id = EXCLUDED.application_id,
                 merchant_credential_id = EXCLUDED.merchant_credential_id,
                 enabled = EXCLUDED.enabled,
                 updated_at = NOW()
               WHERE payment_bindings.data_scope = EXCLUDED.data_scope
                 AND payment_bindings.tenant_id IS NOT DISTINCT FROM EXCLUDED.tenant_id
                 AND payment_bindings.tenant_product_id IS NOT DISTINCT FROM EXCLUDED.tenant_product_id"#,
        )
        .bind(binding.id.as_str())
        .bind(&binding.public_id)
        .bind(scope.as_str())
        .bind(scope.tenant_id())
        .bind(scope.tenant_product_id())
        .bind(&binding.application_id)
        .bind(&binding.merchant_credential_id)
        .bind(binding.enabled)
        .execute(self.db.pool())
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err("PAYMENT_TENANT_CONFLICT: binding id belongs to another scope".into());
        }
        Ok(())
    }

    async fn list_bindings(
        &self,
        scope: &PaymentConfigScope,
    ) -> Result<Vec<PaymentBindingRecord>, String> {
        let rows = sqlx::query(
            r#"SELECT id, public_id, COALESCE(tenant_id, '') AS tenant_id, application_id, merchant_credential_id, enabled
                 FROM payment_bindings
                WHERE data_scope = $1
                  AND tenant_id IS NOT DISTINCT FROM $2
                  AND tenant_product_id IS NOT DISTINCT FROM $3
                ORDER BY public_id"#,
        )
        .bind(scope.as_str())
        .bind(scope.tenant_id())
        .bind(scope.tenant_product_id())
        .fetch_all(self.db.pool())
        .await
        .map_err(map_error)?;
        rows.into_iter()
            .map(|row| {
                Ok(PaymentBindingRecord {
                    id: PaymentBindingId::new(row.try_get::<String, _>("id").map_err(map_error)?),
                    public_id: row.try_get("public_id").map_err(map_error)?,
                    tenant_id: row.try_get("tenant_id").map_err(map_error)?,
                    application_id: row.try_get("application_id").map_err(map_error)?,
                    merchant_credential_id: row
                        .try_get("merchant_credential_id")
                        .map_err(map_error)?,
                    enabled: row.try_get("enabled").map_err(map_error)?,
                })
            })
            .collect()
    }

    async fn list_tenant_ids(&self) -> Result<Vec<String>, String> {
        let rows = sqlx::query(
            r#"SELECT DISTINCT tenant_id
                 FROM payment_bindings
                WHERE tenant_id IS NOT NULL
                ORDER BY tenant_id"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_error)?;
        rows.into_iter()
            .map(|row| row.try_get::<String, _>("tenant_id").map_err(map_error))
            .collect()
    }

    async fn upsert_method(
        &self,
        scope: &PaymentConfigScope,
        method: PaymentMethodRecord,
    ) -> Result<(), String> {
        scope
            .validate_record_tenant(&method.tenant_id)
            .map_err(|error| format!("PAYMENT_TENANT_CONFLICT: {error}"))?;
        let result = sqlx::query(
            r#"INSERT INTO payment_methods
                 (id, data_scope, tenant_id, tenant_product_id, binding_id, provider, scene,
                  display_name, allowed_return_urls, enabled, config_version)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
               ON CONFLICT (id) DO UPDATE SET
                 data_scope = EXCLUDED.data_scope,
                 tenant_id = EXCLUDED.tenant_id,
                 tenant_product_id = EXCLUDED.tenant_product_id,
                 binding_id = EXCLUDED.binding_id,
                 provider = EXCLUDED.provider,
                 scene = EXCLUDED.scene,
                 display_name = EXCLUDED.display_name,
                 allowed_return_urls = EXCLUDED.allowed_return_urls,
                 enabled = EXCLUDED.enabled,
                 config_version = EXCLUDED.config_version,
                 updated_at = NOW()
               WHERE payment_methods.data_scope = EXCLUDED.data_scope
                 AND payment_methods.tenant_id IS NOT DISTINCT FROM EXCLUDED.tenant_id
                 AND payment_methods.tenant_product_id IS NOT DISTINCT FROM EXCLUDED.tenant_product_id"#,
        )
        .bind(method.id.as_str())
        .bind(scope.as_str())
        .bind(scope.tenant_id())
        .bind(scope.tenant_product_id())
        .bind(method.binding_id.as_str())
        .bind(method.provider.as_str())
        .bind(method.scene.as_str())
        .bind(&method.display_name)
        .bind(serde_json::json!(method.allowed_return_urls))
        .bind(method.enabled)
        .bind(method.config_version as i64)
        .execute(self.db.pool())
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err("PAYMENT_TENANT_CONFLICT: method id belongs to another scope".into());
        }
        Ok(())
    }

    async fn get_method(
        &self,
        scope: &PaymentConfigScope,
        method_id: &PaymentMethodId,
    ) -> Result<Option<PaymentMethodRecord>, String> {
        let row = sqlx::query(
            r#"SELECT id, COALESCE(tenant_id, '') AS tenant_id, binding_id, provider, scene, display_name,
                      allowed_return_urls, enabled, config_version
                 FROM payment_methods
                WHERE data_scope = $1
                  AND tenant_id IS NOT DISTINCT FROM $2
                  AND tenant_product_id IS NOT DISTINCT FROM $3
                  AND id = $4"#,
        )
        .bind(scope.as_str())
        .bind(scope.tenant_id())
        .bind(scope.tenant_product_id())
        .bind(method_id.as_str())
        .fetch_optional(self.db.pool())
        .await
        .map_err(map_error)?;
        row.map(|row| {
            let urls: Value = row.try_get("allowed_return_urls").map_err(map_error)?;
            Ok(PaymentMethodRecord {
                id: PaymentMethodId::new(row.try_get::<String, _>("id").map_err(map_error)?),
                tenant_id: row.try_get("tenant_id").map_err(map_error)?,
                binding_id: PaymentBindingId::new(
                    row.try_get::<String, _>("binding_id").map_err(map_error)?,
                ),
                provider: ProviderKey::parse(
                    row.try_get::<String, _>("provider").map_err(map_error)?,
                )
                .map_err(|error| error.to_string())?,
                scene: PaymentScene::parse(&row.try_get::<String, _>("scene").map_err(map_error)?)
                    .map_err(|error| error.to_string())?,
                display_name: row.try_get("display_name").map_err(map_error)?,
                allowed_return_urls: serde_json::from_value(urls)
                    .map_err(|error| error.to_string())?,
                enabled: row.try_get("enabled").map_err(map_error)?,
                config_version: row.try_get::<i64, _>("config_version").map_err(map_error)? as u64,
            })
        })
        .transpose()
    }

    async fn list_methods(
        &self,
        scope: &PaymentConfigScope,
    ) -> Result<Vec<PaymentMethodRecord>, String> {
        let rows = sqlx::query(
            r#"SELECT id, COALESCE(tenant_id, '') AS tenant_id, binding_id, provider, scene, display_name,
                      allowed_return_urls, enabled, config_version
                 FROM payment_methods
                WHERE data_scope = $1
                  AND tenant_id IS NOT DISTINCT FROM $2
                  AND tenant_product_id IS NOT DISTINCT FROM $3
                ORDER BY display_name, id"#,
        )
        .bind(scope.as_str())
        .bind(scope.tenant_id())
        .bind(scope.tenant_product_id())
        .fetch_all(self.db.pool())
        .await
        .map_err(map_error)?;
        rows.into_iter()
            .map(|row| {
                let urls: Value = row.try_get("allowed_return_urls").map_err(map_error)?;
                Ok(PaymentMethodRecord {
                    id: PaymentMethodId::new(row.try_get::<String, _>("id").map_err(map_error)?),
                    tenant_id: row.try_get("tenant_id").map_err(map_error)?,
                    binding_id: PaymentBindingId::new(
                        row.try_get::<String, _>("binding_id").map_err(map_error)?,
                    ),
                    provider: ProviderKey::parse(
                        row.try_get::<String, _>("provider").map_err(map_error)?,
                    )
                    .map_err(|error| error.to_string())?,
                    scene: PaymentScene::parse(
                        &row.try_get::<String, _>("scene").map_err(map_error)?,
                    )
                    .map_err(|error| error.to_string())?,
                    display_name: row.try_get("display_name").map_err(map_error)?,
                    allowed_return_urls: serde_json::from_value(urls)
                        .map_err(|error| error.to_string())?,
                    enabled: row.try_get("enabled").map_err(map_error)?,
                    config_version: row.try_get::<i64, _>("config_version").map_err(map_error)?
                        as u64,
                })
            })
            .collect()
    }

    async fn get_binding(
        &self,
        scope: &PaymentConfigScope,
        binding_id: &PaymentBindingId,
    ) -> Result<Option<PaymentBindingRecord>, String> {
        let row = sqlx::query(
            r#"SELECT id, public_id, COALESCE(tenant_id, '') AS tenant_id, application_id, merchant_credential_id, enabled
                 FROM payment_bindings
                WHERE data_scope = $1
                  AND tenant_id IS NOT DISTINCT FROM $2
                  AND tenant_product_id IS NOT DISTINCT FROM $3
                  AND id = $4"#,
        )
        .bind(scope.as_str())
        .bind(scope.tenant_id())
        .bind(scope.tenant_product_id())
        .bind(binding_id.as_str())
        .fetch_optional(self.db.pool())
        .await
        .map_err(map_error)?;
        row.map(|row| {
            Ok(PaymentBindingRecord {
                id: PaymentBindingId::new(row.try_get::<String, _>("id").map_err(map_error)?),
                public_id: row.try_get("public_id").map_err(map_error)?,
                tenant_id: row.try_get("tenant_id").map_err(map_error)?,
                application_id: row.try_get("application_id").map_err(map_error)?,
                merchant_credential_id: row.try_get("merchant_credential_id").map_err(map_error)?,
                enabled: row.try_get("enabled").map_err(map_error)?,
            })
        })
        .transpose()
    }
}
