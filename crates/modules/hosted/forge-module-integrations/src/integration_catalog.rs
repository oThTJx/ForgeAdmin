use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationCatalog, IntegrationError, IntegrationFuture,
    IntegrationScope, IntegrationSnapshot,
};
#[cfg(feature = "postgres")]
use forge_module_integrations_api::{
    IntegrationApplicationType, MerchantCredential, MerchantCredentialId, ProviderKey,
    ProviderTrustKey, TrustKeyScope, TrustedKeyVersionId,
};
use std::sync::Arc;

#[derive(Clone)]
pub struct MemoryIntegrationCatalog {
    snapshot: Arc<IntegrationSnapshot>,
}

impl std::fmt::Debug for MemoryIntegrationCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryIntegrationCatalog")
            .field("generation", &self.snapshot.generation)
            .finish()
    }
}

impl MemoryIntegrationCatalog {
    pub fn new(snapshot: IntegrationSnapshot) -> Result<Self, IntegrationError> {
        snapshot.validate()?;
        Ok(Self {
            snapshot: Arc::new(snapshot),
        })
    }
}

impl IntegrationCatalog for MemoryIntegrationCatalog {
    fn load_snapshot<'a>(
        &'a self,
        scope: IntegrationScope,
    ) -> IntegrationFuture<'a, IntegrationSnapshot> {
        Box::pin(async move {
            let mut snapshot = (*self.snapshot).clone();
            let tenant = scope.tenant_id().unwrap_or_default().to_string();
            let deployment = scope.tenant_id().is_none();
            snapshot.applications.retain(|application| {
                if deployment {
                    application.tenant_id.is_empty()
                } else {
                    application.tenant_id == tenant
                }
            });
            snapshot.merchants.retain(|merchant| {
                if deployment {
                    merchant.tenant_id.is_empty()
                } else {
                    merchant.tenant_id == tenant
                }
            });
            Ok(snapshot)
        })
    }

    fn load_application<'a>(
        &'a self,
        id: &'a ApplicationId,
    ) -> IntegrationFuture<'a, Option<IntegrationApplication>> {
        let id = id.clone();
        Box::pin(async move { Ok(self.snapshot.application(&id).cloned()) })
    }
}

pub struct ApplicationSecret {
    pub application: IntegrationApplication,
    pub secret: String,
}

/// Resolve an application's encrypted secret from the vault.
///
/// `scope` is the caller's explicit data scope: there is no ambient task-local
/// inference and no tenant fallback. A product-instance caller must pass its
/// `TenantProduct` scope; an application that does not belong to `scope` is
/// rejected instead of being served from another layer's rows.
pub async fn resolve_application_secret(
    catalog: &dyn IntegrationCatalog,
    store: &dyn crate::ConnectionStore,
    scope: &crate::ConnectionScope,
    application_id: &ApplicationId,
    field: &str,
) -> Result<ApplicationSecret, IntegrationError> {
    let application = catalog
        .load_application(application_id)
        .await?
        .ok_or(IntegrationError::NotFound)?;
    if application.tenant_id != scope.tenant_id().unwrap_or_default() {
        return Err(IntegrationError::Invalid(format!(
            "application `{application_id}` is outside scope `{}`",
            scope.as_str()
        )));
    }
    let secret = store
        .secret_by_connection(scope, &application.connection_id, field)
        .await
        .map_err(IntegrationError::Unavailable)?
        .ok_or_else(|| {
            IntegrationError::Invalid(format!(
                "application `{application_id}` missing secret `{field}`"
            ))
        })?;
    Ok(ApplicationSecret {
        application,
        secret,
    })
}

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;
    use sqlx::Row;

    pub struct PgIntegrationCatalog {
        db: PgDatabase,
    }

    impl PgIntegrationCatalog {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_error(error: sqlx::Error) -> IntegrationError {
        IntegrationError::Internal(error.to_string())
    }

    fn application_type(raw: &str) -> Result<IntegrationApplicationType, IntegrationError> {
        match raw {
            "wechat_oa" => Ok(IntegrationApplicationType::WechatOfficialAccount),
            "wechat_mnp" => Ok(IntegrationApplicationType::WechatMiniProgram),
            "wechat_app" => Ok(IntegrationApplicationType::WechatMobileApp),
            "alipay_app" => Ok(IntegrationApplicationType::AlipayApplication),
            other => Err(IntegrationError::Invalid(format!(
                "unknown application type `{other}`"
            ))),
        }
    }

    fn trust_scope(raw: &str) -> Result<TrustKeyScope, IntegrationError> {
        match raw {
            "provider" => Ok(TrustKeyScope::Provider),
            "application" => Ok(TrustKeyScope::Application),
            "merchant" => Ok(TrustKeyScope::Merchant),
            other => Err(IntegrationError::Invalid(format!(
                "unknown trust key scope `{other}`"
            ))),
        }
    }

    fn application_row(
        row: sqlx::postgres::PgRow,
    ) -> Result<IntegrationApplication, IntegrationError> {
        Ok(IntegrationApplication {
            id: ApplicationId::parse(row.try_get::<String, _>("id").map_err(map_error)?)?,
            tenant_id: row.try_get("tenant_id").map_err(map_error)?,
            connection_id: row.try_get("connection_id").map_err(map_error)?,
            provider: ProviderKey::parse(row.try_get::<String, _>("provider").map_err(map_error)?)?,
            app_type: application_type(&row.try_get::<String, _>("app_type").map_err(map_error)?)?,
            app_id: row.try_get("app_id").map_err(map_error)?,
            display_name: row.try_get("display_name").map_err(map_error)?,
            enabled: row.try_get("enabled").map_err(map_error)?,
            config_version: row.try_get::<i64, _>("config_version").map_err(map_error)? as u64,
        })
    }

    fn merchant_row(row: sqlx::postgres::PgRow) -> Result<MerchantCredential, IntegrationError> {
        Ok(MerchantCredential {
            id: MerchantCredentialId::parse(row.try_get::<String, _>("id").map_err(map_error)?)?,
            tenant_id: row.try_get("tenant_id").map_err(map_error)?,
            connection_id: row.try_get("connection_id").map_err(map_error)?,
            provider: ProviderKey::parse(row.try_get::<String, _>("provider").map_err(map_error)?)?,
            merchant_id: row.try_get("merchant_id").map_err(map_error)?,
            display_name: row.try_get("display_name").map_err(map_error)?,
            enabled: row.try_get("enabled").map_err(map_error)?,
            config_version: row.try_get::<i64, _>("config_version").map_err(map_error)? as u64,
        })
    }

    fn trust_row(row: sqlx::postgres::PgRow) -> Result<ProviderTrustKey, IntegrationError> {
        Ok(ProviderTrustKey {
            id: TrustedKeyVersionId::parse(row.try_get::<String, _>("id").map_err(map_error)?)?,
            provider: ProviderKey::parse(row.try_get::<String, _>("provider").map_err(map_error)?)?,
            scope: trust_scope(&row.try_get::<String, _>("scope").map_err(map_error)?)?,
            scope_id: row.try_get("scope_id").map_err(map_error)?,
            key_id: row.try_get("key_id").map_err(map_error)?,
            secret_ref: row.try_get("secret_ref").map_err(map_error)?,
            valid_from_unix: row
                .try_get::<i64, _>("valid_from_unix")
                .map_err(map_error)? as u64,
            valid_until_unix: row
                .try_get::<Option<i64>, _>("valid_until_unix")
                .map_err(map_error)?
                .map(|value| value.max(0) as u64),
            enabled: row.try_get("enabled").map_err(map_error)?,
        })
    }

    impl IntegrationCatalog for PgIntegrationCatalog {
        fn load_snapshot<'a>(
            &'a self,
            scope: IntegrationScope,
        ) -> IntegrationFuture<'a, IntegrationSnapshot> {
            Box::pin(async move {
                // Explicit scope only: no ambient task-local inference and no
                // cross-scope fallback (design §1.3).
                let tenant = scope.tenant_id();
                let product = scope.tenant_product_id();
                let application_sql = match (tenant, product) {
                    (Some(_), Some(_)) => {
                        r#"SELECT id, tenant_id, connection_id, provider, app_type,
                                  app_id, display_name, enabled, config_version
                             FROM integration_applications
                            WHERE tenant_id = $1 AND enabled = TRUE
                              AND data_scope = 'tenant_product' AND tenant_product_id = $2
                            ORDER BY app_type, app_id"#
                    }
                    (Some(_), None) => {
                        r#"SELECT id, tenant_id, connection_id, provider, app_type,
                                  app_id, display_name, enabled, config_version
                             FROM integration_applications
                            WHERE tenant_id = $1 AND enabled = TRUE
                              AND data_scope = 'tenant'
                            ORDER BY app_type, app_id"#
                    }
                    _ => {
                        r#"SELECT id, tenant_id, connection_id, provider, app_type,
                                  app_id, display_name, enabled, config_version
                             FROM integration_applications
                            WHERE data_scope = 'deployment' AND enabled = TRUE
                            ORDER BY app_type, app_id"#
                    }
                };
                let mut application_query = sqlx::query(application_sql);
                if let Some(tenant) = tenant {
                    application_query = application_query.bind(tenant);
                }
                if let Some(product) = product {
                    application_query = application_query.bind(product);
                }
                let application_rows = application_query
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_error)?;
                let merchant_sql = match (tenant, product) {
                    (Some(_), Some(_)) => {
                        r#"SELECT id, tenant_id, connection_id, provider, merchant_id,
                                  display_name, enabled, config_version
                             FROM integration_merchant_credentials
                            WHERE tenant_id = $1 AND enabled = TRUE
                              AND data_scope = 'tenant_product' AND tenant_product_id = $2
                            ORDER BY provider, merchant_id"#
                    }
                    (Some(_), None) => {
                        r#"SELECT id, tenant_id, connection_id, provider, merchant_id,
                                  display_name, enabled, config_version
                             FROM integration_merchant_credentials
                            WHERE tenant_id = $1 AND enabled = TRUE
                              AND data_scope = 'tenant'
                            ORDER BY provider, merchant_id"#
                    }
                    _ => {
                        r#"SELECT id, tenant_id, connection_id, provider, merchant_id,
                                  display_name, enabled, config_version
                             FROM integration_merchant_credentials
                            WHERE data_scope = 'deployment' AND enabled = TRUE
                            ORDER BY provider, merchant_id"#
                    }
                };
                let mut merchant_query = sqlx::query(merchant_sql);
                if let Some(tenant) = tenant {
                    merchant_query = merchant_query.bind(tenant);
                }
                if let Some(product) = product {
                    merchant_query = merchant_query.bind(product);
                }
                let merchant_rows = merchant_query
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_error)?;
                let trust_rows = sqlx::query(
                    r#"SELECT id, provider, scope, scope_id, key_id, secret_ref,
                              EXTRACT(EPOCH FROM valid_from)::bigint AS valid_from_unix,
                              CASE WHEN valid_until IS NULL THEN NULL
                                   ELSE EXTRACT(EPOCH FROM valid_until)::bigint END
                                   AS valid_until_unix,
                              enabled
                         FROM integration_provider_trust_keys
                        WHERE enabled = TRUE
                        ORDER BY provider, key_id"#,
                )
                .fetch_all(self.db.pool())
                .await
                .map_err(map_error)?;

                let mut applications = Vec::with_capacity(application_rows.len());
                for row in application_rows {
                    applications.push(application_row(row)?);
                }
                let mut merchants = Vec::with_capacity(merchant_rows.len());
                for row in merchant_rows {
                    merchants.push(merchant_row(row)?);
                }
                let mut trust_keys = Vec::with_capacity(trust_rows.len());
                for row in trust_rows {
                    trust_keys.push(trust_row(row)?);
                }
                Ok(IntegrationSnapshot {
                    generation: applications
                        .iter()
                        .map(|application| application.config_version)
                        .chain(merchants.iter().map(|merchant| merchant.config_version))
                        .max()
                        .unwrap_or(1),
                    applications,
                    merchants,
                    trust_keys,
                })
            })
        }

        fn load_application<'a>(
            &'a self,
            id: &'a ApplicationId,
        ) -> IntegrationFuture<'a, Option<IntegrationApplication>> {
            Box::pin(async move {
                let row = sqlx::query(
                    r#"SELECT id, tenant_id, connection_id, provider, app_type,
                              app_id, display_name, enabled, config_version
                         FROM integration_applications
                        WHERE id = $1 AND enabled = TRUE"#,
                )
                .bind(id.as_str())
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_error)?;
                row.map(application_row).transpose()
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgIntegrationCatalog;
