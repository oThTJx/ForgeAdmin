use crate::vault::ConnectionStore;
use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationCatalog, IntegrationFuture,
    IntegrationSnapshot, MerchantCredential, ProviderTrustKey,
};
#[cfg(feature = "postgres")]
use forge_module_integrations_api::{
    IntegrationApplicationType, MerchantCredentialId, ProviderKey, TrustKeyScope,
    TrustedKeyVersionId,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::Mutex;

#[async_trait::async_trait]
pub trait IntegrationAdminStore: Send + Sync {
    async fn list_applications(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<IntegrationApplication>, String>;
    async fn upsert_application(
        &self,
        application: IntegrationApplication,
        secrets: BTreeMap<String, Option<String>>,
    ) -> Result<IntegrationApplication, String>;
    async fn list_merchants(&self, tenant_id: &str) -> Result<Vec<MerchantCredential>, String>;
    async fn upsert_merchant(
        &self,
        merchant: MerchantCredential,
        secrets: BTreeMap<String, Option<String>>,
    ) -> Result<MerchantCredential, String>;
    async fn list_trust_keys(&self, tenant_id: &str) -> Result<Vec<ProviderTrustKey>, String>;
    async fn upsert_trust_key(&self, key: ProviderTrustKey) -> Result<ProviderTrustKey, String>;
}

pub struct MemoryIntegrationAdminStore {
    connection_store: Arc<dyn ConnectionStore>,
    snapshot: Mutex<IntegrationSnapshot>,
}

impl MemoryIntegrationAdminStore {
    pub fn new(connection_store: Arc<dyn ConnectionStore>) -> Self {
        Self {
            connection_store,
            snapshot: Mutex::new(IntegrationSnapshot::default()),
        }
    }
}

#[async_trait::async_trait]
impl IntegrationAdminStore for MemoryIntegrationAdminStore {
    async fn list_applications(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<IntegrationApplication>, String> {
        Ok(self
            .snapshot
            .lock()
            .await
            .applications
            .iter()
            .filter(|application| application.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn upsert_application(
        &self,
        mut application: IntegrationApplication,
        secrets: BTreeMap<String, Option<String>>,
    ) -> Result<IntegrationApplication, String> {
        let connection = self
            .connection_store
            .upsert(
                &format!("application:{}", application.id),
                "integration_application",
                application.enabled,
                serde_json::json!({
                    "provider": application.provider.as_str(),
                    "app_type": application.app_type.as_str(),
                    "app_id": application.app_id,
                    "display_name": application.display_name,
                }),
                secrets,
            )
            .await?;
        application.connection_id = connection.id;
        let mut snapshot = self.snapshot.lock().await;
        if let Some(existing) = snapshot
            .applications
            .iter_mut()
            .find(|existing| existing.id == application.id)
        {
            *existing = application.clone();
        } else {
            snapshot.applications.push(application.clone());
        }
        snapshot.validate().map_err(|error| error.to_string())?;
        Ok(application)
    }

    async fn list_merchants(&self, tenant_id: &str) -> Result<Vec<MerchantCredential>, String> {
        Ok(self
            .snapshot
            .lock()
            .await
            .merchants
            .iter()
            .filter(|merchant| merchant.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn upsert_merchant(
        &self,
        mut merchant: MerchantCredential,
        secrets: BTreeMap<String, Option<String>>,
    ) -> Result<MerchantCredential, String> {
        let connection = self
            .connection_store
            .upsert(
                &format!("merchant:{}", merchant.id),
                "integration_merchant",
                merchant.enabled,
                serde_json::json!({
                    "provider": merchant.provider.as_str(),
                    "merchant_id": merchant.merchant_id,
                    "display_name": merchant.display_name,
                }),
                secrets,
            )
            .await?;
        merchant.connection_id = connection.id;
        let mut snapshot = self.snapshot.lock().await;
        if let Some(existing) = snapshot
            .merchants
            .iter_mut()
            .find(|existing| existing.id == merchant.id)
        {
            *existing = merchant.clone();
        } else {
            snapshot.merchants.push(merchant.clone());
        }
        snapshot.validate().map_err(|error| error.to_string())?;
        Ok(merchant)
    }

    async fn upsert_trust_key(&self, key: ProviderTrustKey) -> Result<ProviderTrustKey, String> {
        let mut snapshot = self.snapshot.lock().await;
        snapshot.trust_keys.retain(|existing| existing.id != key.id);
        snapshot.trust_keys.push(key.clone());
        snapshot.validate().map_err(|error| error.to_string())?;
        Ok(key)
    }

    async fn list_trust_keys(&self, tenant_id: &str) -> Result<Vec<ProviderTrustKey>, String> {
        let snapshot = self.snapshot.lock().await;
        let application_ids: std::collections::BTreeSet<_> = snapshot
            .applications
            .iter()
            .filter(|application| application.tenant_id == tenant_id)
            .map(|application| application.id.as_str())
            .collect();
        let merchant_ids: std::collections::BTreeSet<_> = snapshot
            .merchants
            .iter()
            .filter(|merchant| merchant.tenant_id == tenant_id)
            .map(|merchant| merchant.id.as_str())
            .collect();
        Ok(snapshot
            .trust_keys
            .iter()
            .filter(|key| match key.scope {
                forge_module_integrations_api::TrustKeyScope::Provider => true,
                forge_module_integrations_api::TrustKeyScope::Application => key
                    .scope_id
                    .as_deref()
                    .is_some_and(|id| application_ids.contains(id)),
                forge_module_integrations_api::TrustKeyScope::Merchant => key
                    .scope_id
                    .as_deref()
                    .is_some_and(|id| merchant_ids.contains(id)),
            })
            .cloned()
            .collect())
    }
}

impl IntegrationCatalog for MemoryIntegrationAdminStore {
    fn load_snapshot<'a>(
        &'a self,
        tenant_id: &'a str,
    ) -> IntegrationFuture<'a, IntegrationSnapshot> {
        let tenant_id = tenant_id.to_string();
        Box::pin(async move {
            let mut snapshot = self.snapshot.lock().await.clone();
            snapshot
                .applications
                .retain(|application| application.tenant_id == tenant_id);
            snapshot
                .merchants
                .retain(|merchant| merchant.tenant_id == tenant_id);
            Ok(snapshot)
        })
    }

    fn load_application<'a>(
        &'a self,
        id: &'a ApplicationId,
    ) -> IntegrationFuture<'a, Option<IntegrationApplication>> {
        let id = id.clone();
        Box::pin(async move { Ok(self.snapshot.lock().await.application(&id).cloned()) })
    }
}

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;
    use sqlx::Row;

    pub struct PgIntegrationAdminStore {
        db: PgDatabase,
        connections: Arc<dyn ConnectionStore>,
    }

    impl PgIntegrationAdminStore {
        pub fn new(db: PgDatabase, connections: Arc<dyn ConnectionStore>) -> Self {
            Self { db, connections }
        }
    }

    fn app_type(raw: &str) -> Result<IntegrationApplicationType, String> {
        match raw {
            "wechat_oa" => Ok(IntegrationApplicationType::WechatOfficialAccount),
            "wechat_mnp" => Ok(IntegrationApplicationType::WechatMiniProgram),
            "wechat_app" => Ok(IntegrationApplicationType::WechatMobileApp),
            "alipay_app" => Ok(IntegrationApplicationType::AlipayApplication),
            other => Err(format!("unknown application type `{other}`")),
        }
    }

    fn map_err(error: sqlx::Error) -> String {
        error.to_string()
    }

    #[async_trait::async_trait]
    impl IntegrationAdminStore for PgIntegrationAdminStore {
        async fn list_applications(
            &self,
            tenant_id: &str,
        ) -> Result<Vec<IntegrationApplication>, String> {
            let rows = sqlx::query(
                r#"SELECT id, tenant_id, connection_id, provider, app_type, app_id,
                          display_name, enabled, config_version
                     FROM integration_applications WHERE tenant_id = $1 ORDER BY app_type, app_id"#,
            )
            .bind(tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_err)?;
            rows.into_iter()
                .map(|row| {
                    Ok(IntegrationApplication {
                        id: ApplicationId::parse(row.try_get::<String, _>("id").map_err(map_err)?)
                            .map_err(|error| error.to_string())?,
                        tenant_id: row.try_get("tenant_id").map_err(map_err)?,
                        connection_id: row.try_get("connection_id").map_err(map_err)?,
                        provider: ProviderKey::parse(
                            row.try_get::<String, _>("provider").map_err(map_err)?,
                        )
                        .map_err(|error| error.to_string())?,
                        app_type: app_type(
                            &row.try_get::<String, _>("app_type").map_err(map_err)?,
                        )?,
                        app_id: row.try_get("app_id").map_err(map_err)?,
                        display_name: row.try_get("display_name").map_err(map_err)?,
                        enabled: row.try_get("enabled").map_err(map_err)?,
                        config_version: row.try_get::<i64, _>("config_version").map_err(map_err)?
                            as u64,
                    })
                })
                .collect()
        }

        async fn upsert_application(
            &self,
            mut application: IntegrationApplication,
            secrets: BTreeMap<String, Option<String>>,
        ) -> Result<IntegrationApplication, String> {
            let connection = self
                .connections
                .upsert(
                    &format!("application:{}", application.id),
                    "integration_application",
                    application.enabled,
                    serde_json::json!({
                        "provider": application.provider.as_str(),
                        "app_type": application.app_type.as_str(),
                        "app_id": application.app_id,
                        "display_name": application.display_name,
                    }),
                    secrets,
                )
                .await?;
            application.connection_id = connection.id;
            sqlx::query(
                r#"INSERT INTO integration_applications
                     (id, tenant_id, connection_id, provider, app_type, app_id,
                      display_name, enabled, config_version)
                   VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
                   ON CONFLICT (id) DO UPDATE SET
                     tenant_id = EXCLUDED.tenant_id,
                     connection_id = EXCLUDED.connection_id,
                     provider = EXCLUDED.provider,
                     app_type = EXCLUDED.app_type,
                     app_id = EXCLUDED.app_id,
                     display_name = EXCLUDED.display_name,
                     enabled = EXCLUDED.enabled,
                     config_version = EXCLUDED.config_version,
                     updated_at = NOW()"#,
            )
            .bind(application.id.as_str())
            .bind(&application.tenant_id)
            .bind(&application.connection_id)
            .bind(application.provider.as_str())
            .bind(application.app_type.as_str())
            .bind(&application.app_id)
            .bind(&application.display_name)
            .bind(application.enabled)
            .bind(application.config_version as i64)
            .execute(self.db.pool())
            .await
            .map_err(map_err)?;
            Ok(application)
        }

        async fn list_merchants(&self, tenant_id: &str) -> Result<Vec<MerchantCredential>, String> {
            let rows = sqlx::query(
                r#"SELECT id, tenant_id, connection_id, provider, merchant_id,
                          display_name, enabled, config_version
                     FROM integration_merchant_credentials
                    WHERE tenant_id = $1 ORDER BY provider, merchant_id"#,
            )
            .bind(tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_err)?;
            rows.into_iter()
                .map(|row| {
                    Ok(MerchantCredential {
                        id: MerchantCredentialId::parse(
                            row.try_get::<String, _>("id").map_err(map_err)?,
                        )
                        .map_err(|error| error.to_string())?,
                        tenant_id: row.try_get("tenant_id").map_err(map_err)?,
                        connection_id: row.try_get("connection_id").map_err(map_err)?,
                        provider: ProviderKey::parse(
                            row.try_get::<String, _>("provider").map_err(map_err)?,
                        )
                        .map_err(|error| error.to_string())?,
                        merchant_id: row.try_get("merchant_id").map_err(map_err)?,
                        display_name: row.try_get("display_name").map_err(map_err)?,
                        enabled: row.try_get("enabled").map_err(map_err)?,
                        config_version: row.try_get::<i64, _>("config_version").map_err(map_err)?
                            as u64,
                    })
                })
                .collect()
        }

        async fn upsert_merchant(
            &self,
            mut merchant: MerchantCredential,
            secrets: BTreeMap<String, Option<String>>,
        ) -> Result<MerchantCredential, String> {
            let connection = self
                .connections
                .upsert(
                    &format!("merchant:{}", merchant.id),
                    "integration_merchant",
                    merchant.enabled,
                    serde_json::json!({
                        "provider": merchant.provider.as_str(),
                        "merchant_id": merchant.merchant_id,
                        "display_name": merchant.display_name,
                    }),
                    secrets,
                )
                .await?;
            merchant.connection_id = connection.id;
            sqlx::query(
                r#"INSERT INTO integration_merchant_credentials
                     (id, tenant_id, connection_id, provider, merchant_id,
                      display_name, enabled, config_version)
                   VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                   ON CONFLICT (id) DO UPDATE SET
                     tenant_id = EXCLUDED.tenant_id,
                     connection_id = EXCLUDED.connection_id,
                     provider = EXCLUDED.provider,
                     merchant_id = EXCLUDED.merchant_id,
                     display_name = EXCLUDED.display_name,
                     enabled = EXCLUDED.enabled,
                     config_version = EXCLUDED.config_version,
                     updated_at = NOW()"#,
            )
            .bind(merchant.id.as_str())
            .bind(&merchant.tenant_id)
            .bind(&merchant.connection_id)
            .bind(merchant.provider.as_str())
            .bind(&merchant.merchant_id)
            .bind(&merchant.display_name)
            .bind(merchant.enabled)
            .bind(merchant.config_version as i64)
            .execute(self.db.pool())
            .await
            .map_err(map_err)?;
            Ok(merchant)
        }

        async fn upsert_trust_key(
            &self,
            key: ProviderTrustKey,
        ) -> Result<ProviderTrustKey, String> {
            sqlx::query(
                r#"INSERT INTO integration_provider_trust_keys
                     (id, provider, scope, scope_id, key_id, secret_ref,
                      valid_from, valid_until, enabled)
                   VALUES ($1,$2,$3,$4,$5,$6,to_timestamp($7),to_timestamp($8),$9)
                   ON CONFLICT (id) DO UPDATE SET
                     provider = EXCLUDED.provider,
                     scope = EXCLUDED.scope,
                     scope_id = EXCLUDED.scope_id,
                     key_id = EXCLUDED.key_id,
                     secret_ref = EXCLUDED.secret_ref,
                     valid_from = EXCLUDED.valid_from,
                     valid_until = EXCLUDED.valid_until,
                     enabled = EXCLUDED.enabled,
                     updated_at = NOW()"#,
            )
            .bind(key.id.as_str())
            .bind(key.provider.as_str())
            .bind(format!("{:?}", key.scope).to_lowercase())
            .bind(&key.scope_id)
            .bind(&key.key_id)
            .bind(&key.secret_ref)
            .bind(key.valid_from_unix as i64)
            .bind(key.valid_until_unix.map(|value| value as i64))
            .bind(key.enabled)
            .execute(self.db.pool())
            .await
            .map_err(map_err)?;
            Ok(key)
        }

        async fn list_trust_keys(&self, tenant_id: &str) -> Result<Vec<ProviderTrustKey>, String> {
            let rows = sqlx::query(
                r#"SELECT id, provider, scope, scope_id, key_id, secret_ref,
                          EXTRACT(EPOCH FROM valid_from)::bigint AS valid_from_unix,
                          CASE WHEN valid_until IS NULL THEN NULL
                               ELSE EXTRACT(EPOCH FROM valid_until)::bigint END
                                   AS valid_until_unix,
                          enabled
                     FROM integration_provider_trust_keys
                    WHERE scope = 'provider'
                       OR (scope = 'application' AND scope_id IN (
                            SELECT id FROM integration_applications WHERE tenant_id = $1
                       ))
                       OR (scope = 'merchant' AND scope_id IN (
                            SELECT id FROM integration_merchant_credentials WHERE tenant_id = $1
                       ))
                    ORDER BY provider, key_id"#,
            )
            .bind(tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_err)?;
            rows.into_iter()
                .map(|row| {
                    let scope = match row.try_get::<String, _>("scope").map_err(map_err)?.as_str()
                    {
                        "provider" => TrustKeyScope::Provider,
                        "application" => TrustKeyScope::Application,
                        "merchant" => TrustKeyScope::Merchant,
                        other => return Err(format!("unknown trust key scope `{other}`")),
                    };
                    Ok(ProviderTrustKey {
                        id: TrustedKeyVersionId::parse(
                            row.try_get::<String, _>("id").map_err(map_err)?,
                        )
                        .map_err(|error| error.to_string())?,
                        provider: ProviderKey::parse(
                            row.try_get::<String, _>("provider").map_err(map_err)?,
                        )
                        .map_err(|error| error.to_string())?,
                        scope,
                        scope_id: row.try_get("scope_id").map_err(map_err)?,
                        key_id: row.try_get("key_id").map_err(map_err)?,
                        secret_ref: row.try_get("secret_ref").map_err(map_err)?,
                        valid_from_unix: row
                            .try_get::<i64, _>("valid_from_unix")
                            .map_err(map_err)?
                            .max(0) as u64,
                        valid_until_unix: row
                            .try_get::<Option<i64>, _>("valid_until_unix")
                            .map_err(map_err)?
                            .map(|value| value.max(0) as u64),
                        enabled: row.try_get("enabled").map_err(map_err)?,
                    })
                })
                .collect()
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgIntegrationAdminStore;
