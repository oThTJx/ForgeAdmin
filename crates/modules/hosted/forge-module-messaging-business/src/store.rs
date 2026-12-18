//! Explicit-scope business messaging config store
//! (deployment / tenant / tenant_product, no fallback).

use crate::{BusinessConfigScope, BusinessMessageConfig};
use async_trait::async_trait;
use forge_data::{Executor, Row, Statement, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Explicit scope key: `(scope, tenant_id, tenant_product_id)`.
pub type ScopeKey = (BusinessConfigScope, Option<String>, Option<String>);

/// Row key: the explicit scope key plus `kind` and `provider_key`.
type ConfigKey = (ScopeKey, String, String);

fn scope_key(
    scope: BusinessConfigScope,
    tenant_id: Option<&str>,
    tenant_product_id: Option<&str>,
) -> Result<ScopeKey, String> {
    let tenant = tenant_id.map(str::trim).filter(|id| !id.is_empty());
    let tenant_product = tenant_product_id.map(str::trim).filter(|id| !id.is_empty());
    match scope {
        BusinessConfigScope::Deployment => {
            if tenant_id.is_some() {
                return Err("deployment scope takes no tenant".into());
            }
            if tenant_product_id.is_some() {
                return Err("deployment scope takes no tenant_product".into());
            }
            Ok((scope, None, None))
        }
        BusinessConfigScope::Tenant => {
            let tenant = tenant.ok_or_else(|| "tenant scope requires tenant_id".to_string())?;
            if tenant_product_id.is_some() {
                return Err("tenant scope takes no tenant_product".into());
            }
            Ok((scope, Some(tenant.to_string()), None))
        }
        BusinessConfigScope::TenantProduct => {
            let tenant =
                tenant.ok_or_else(|| "tenant_product scope requires tenant_id".to_string())?;
            let tenant_product = tenant_product
                .ok_or_else(|| "tenant_product scope requires tenant_product_id".to_string())?;
            Ok((
                scope,
                Some(tenant.to_string()),
                Some(tenant_product.to_string()),
            ))
        }
    }
}

#[async_trait]
pub trait BusinessConfigStore: Send + Sync {
    async fn list(
        &self,
        scope: BusinessConfigScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
    ) -> Result<Vec<BusinessMessageConfig>, String>;
    async fn get(
        &self,
        scope: BusinessConfigScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
        kind: &str,
        provider_key: &str,
    ) -> Result<Option<BusinessMessageConfig>, String>;
    async fn upsert(&self, config: BusinessMessageConfig) -> Result<BusinessMessageConfig, String>;
    async fn delete(
        &self,
        scope: BusinessConfigScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
        kind: &str,
        provider_key: &str,
    ) -> Result<bool, String>;
}

#[derive(Clone, Default)]
pub struct MemoryBusinessConfigStore {
    rows: Arc<Mutex<BTreeMap<ConfigKey, BusinessMessageConfig>>>,
}

impl MemoryBusinessConfigStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<dyn BusinessConfigStore> {
        Arc::new(Self::new())
    }
}

fn key_for(config: &BusinessMessageConfig) -> Result<ConfigKey, String> {
    config.validate_scope()?;
    if config.kind.trim().is_empty() || config.provider_key.trim().is_empty() {
        return Err("business messaging config requires kind and provider_key".into());
    }
    let scope = scope_key(
        config.data_scope,
        config.tenant_id.as_deref(),
        config.tenant_product_id.as_deref(),
    )?;
    Ok((
        scope,
        config.kind.trim().to_string(),
        config.provider_key.trim().to_string(),
    ))
}

#[async_trait]
impl BusinessConfigStore for MemoryBusinessConfigStore {
    async fn list(
        &self,
        scope: BusinessConfigScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
    ) -> Result<Vec<BusinessMessageConfig>, String> {
        let scope = scope_key(scope, tenant_id, tenant_product_id)?;
        let rows = self.rows.lock().expect("poison");
        Ok(rows
            .iter()
            .filter(|((row_scope, _, _), _)| row_scope == &scope)
            .map(|(_, row)| row.clone())
            .collect())
    }

    async fn get(
        &self,
        scope: BusinessConfigScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
        kind: &str,
        provider_key: &str,
    ) -> Result<Option<BusinessMessageConfig>, String> {
        let scope = scope_key(scope, tenant_id, tenant_product_id)?;
        let rows = self.rows.lock().expect("poison");
        Ok(rows
            .get(&(
                scope,
                kind.trim().to_string(),
                provider_key.trim().to_string(),
            ))
            .cloned())
    }

    async fn upsert(&self, config: BusinessMessageConfig) -> Result<BusinessMessageConfig, String> {
        let key = key_for(&config)?;
        self.rows
            .lock()
            .expect("poison")
            .insert(key, config.clone());
        Ok(config)
    }

    async fn delete(
        &self,
        scope: BusinessConfigScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
        kind: &str,
        provider_key: &str,
    ) -> Result<bool, String> {
        let scope = scope_key(scope, tenant_id, tenant_product_id)?;
        Ok(self
            .rows
            .lock()
            .expect("poison")
            .remove(&(
                scope,
                kind.trim().to_string(),
                provider_key.trim().to_string(),
            ))
            .is_some())
    }
}

fn text_col(row: &Row, name: &str) -> Result<String, String> {
    match row.get(name) {
        Some(Value::String(value)) => Ok(value.clone()),
        Some(other) => Err(format!("invalid business config column {name}: {other:?}")),
        None => Err(format!("missing business config column {name}")),
    }
}

fn opt_text_col(row: &Row, name: &str) -> Result<Option<String>, String> {
    match row.get(name) {
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(Value::Null) | None => Ok(None),
        Some(other) => Err(format!("invalid business config column {name}: {other:?}")),
    }
}

fn json_col(row: &Row) -> Result<serde_json::Value, String> {
    match row.get("config_json") {
        Some(Value::Json(value)) => Ok(value.clone()),
        Some(Value::String(value)) => serde_json::from_str(value).map_err(|e| e.to_string()),
        Some(Value::Null) | None => Ok(serde_json::json!({})),
        Some(other) => Err(format!("invalid config_json: {other:?}")),
    }
}

fn row_to_config(row: &Row) -> Result<BusinessMessageConfig, String> {
    let data_scope = match text_col(row, "data_scope")?.as_str() {
        "deployment" => BusinessConfigScope::Deployment,
        "tenant" => BusinessConfigScope::Tenant,
        "tenant_product" => BusinessConfigScope::TenantProduct,
        other => return Err(format!("invalid data_scope {other}")),
    };
    let config = BusinessMessageConfig {
        id: text_col(row, "id")?,
        data_scope,
        tenant_id: opt_text_col(row, "tenant_id")?,
        tenant_product_id: opt_text_col(row, "tenant_product_id")?,
        kind: text_col(row, "kind")?,
        provider_key: text_col(row, "provider_key")?,
        enabled: matches!(row.get("enabled"), Some(Value::Bool(true))),
        config_json: json_col(row)?,
    };
    config.validate_scope()?;
    Ok(config)
}

/// Executor-backed store (`forge_messaging_business_config`).
pub struct ExecutorBusinessConfigStore {
    executor: Arc<dyn Executor>,
}

impl ExecutorBusinessConfigStore {
    pub fn new(executor: Arc<dyn Executor>) -> Self {
        Self { executor }
    }

    pub fn shared(executor: Arc<dyn Executor>) -> Arc<dyn BusinessConfigStore> {
        Arc::new(Self::new(executor))
    }
}

#[async_trait]
impl BusinessConfigStore for ExecutorBusinessConfigStore {
    async fn list(
        &self,
        scope: BusinessConfigScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
    ) -> Result<Vec<BusinessMessageConfig>, String> {
        let (row_scope, tenant, tenant_product) = scope_key(scope, tenant_id, tenant_product_id)?;
        let rows = self
            .executor
            .fetch_all(Statement::new(
                "SELECT id, data_scope, tenant_id, tenant_product_id, kind, provider_key, enabled, config_json
                 FROM forge_messaging_business_config
                 WHERE data_scope = $1
                   AND (($2::text IS NULL AND tenant_id IS NULL) OR tenant_id = $2)
                   AND (($3::text IS NULL AND tenant_product_id IS NULL) OR tenant_product_id = $3)
                 ORDER BY kind, provider_key",
                vec![
                    Value::String(row_scope.as_str().to_string()),
                    tenant.map(Value::String).unwrap_or(Value::Null),
                    tenant_product.map(Value::String).unwrap_or(Value::Null),
                ],
            ))
            .await
            .map_err(|e| e.to_string())?;
        rows.iter().map(row_to_config).collect()
    }

    async fn get(
        &self,
        scope: BusinessConfigScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
        kind: &str,
        provider_key: &str,
    ) -> Result<Option<BusinessMessageConfig>, String> {
        let (row_scope, tenant, tenant_product) = scope_key(scope, tenant_id, tenant_product_id)?;
        let row = self
            .executor
            .fetch_one(Statement::new(
                "SELECT id, data_scope, tenant_id, tenant_product_id, kind, provider_key, enabled, config_json
                 FROM forge_messaging_business_config
                 WHERE data_scope = $1
                   AND (($2::text IS NULL AND tenant_id IS NULL) OR tenant_id = $2)
                   AND (($3::text IS NULL AND tenant_product_id IS NULL) OR tenant_product_id = $3)
                   AND kind = $4 AND provider_key = $5
                 LIMIT 1",
                vec![
                    Value::String(row_scope.as_str().to_string()),
                    tenant.map(Value::String).unwrap_or(Value::Null),
                    tenant_product.map(Value::String).unwrap_or(Value::Null),
                    Value::String(kind.trim().to_string()),
                    Value::String(provider_key.trim().to_string()),
                ],
            ))
            .await
            .map_err(|e| e.to_string())?;
        row.as_ref().map(row_to_config).transpose()
    }

    async fn upsert(&self, config: BusinessMessageConfig) -> Result<BusinessMessageConfig, String> {
        key_for(&config)?;
        let (row_scope, tenant, tenant_product) = scope_key(
            config.data_scope,
            config.tenant_id.as_deref(),
            config.tenant_product_id.as_deref(),
        )?;
        self.executor
            .execute(Statement::new(
                "INSERT INTO forge_messaging_business_config
                   (id, data_scope, tenant_id, tenant_product_id, kind, provider_key, enabled, config_json)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                 ON CONFLICT (data_scope, tenant_id, tenant_product_id, kind, provider_key) DO UPDATE SET
                   enabled = EXCLUDED.enabled,
                   config_json = EXCLUDED.config_json,
                   updated_at = NOW()",
                vec![
                    Value::String(config.id.clone()),
                    Value::String(row_scope.as_str().to_string()),
                    tenant.map(Value::String).unwrap_or(Value::Null),
                    tenant_product.map(Value::String).unwrap_or(Value::Null),
                    Value::String(config.kind.clone()),
                    Value::String(config.provider_key.clone()),
                    Value::Bool(config.enabled),
                    Value::Json(config.config_json.clone()),
                ],
            ))
            .await
            .map_err(|e| e.to_string())?;
        Ok(config)
    }

    async fn delete(
        &self,
        scope: BusinessConfigScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
        kind: &str,
        provider_key: &str,
    ) -> Result<bool, String> {
        let (row_scope, tenant, tenant_product) = scope_key(scope, tenant_id, tenant_product_id)?;
        let result = self
            .executor
            .execute(Statement::new(
                "DELETE FROM forge_messaging_business_config
                 WHERE data_scope = $1
                   AND (($2::text IS NULL AND tenant_id IS NULL) OR tenant_id = $2)
                   AND (($3::text IS NULL AND tenant_product_id IS NULL) OR tenant_product_id = $3)
                   AND kind = $4 AND provider_key = $5",
                vec![
                    Value::String(row_scope.as_str().to_string()),
                    tenant.map(Value::String).unwrap_or(Value::Null),
                    tenant_product.map(Value::String).unwrap_or(Value::Null),
                    Value::String(kind.trim().to_string()),
                    Value::String(provider_key.trim().to_string()),
                ],
            ))
            .await
            .map_err(|e| e.to_string())?;
        Ok(result.rows_affected > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config(
        scope: BusinessConfigScope,
        tenant: Option<&str>,
        tenant_product: Option<&str>,
        provider: &str,
    ) -> BusinessMessageConfig {
        BusinessMessageConfig {
            id: format!("cfg-{provider}"),
            data_scope: scope,
            tenant_id: tenant.map(str::to_string),
            tenant_product_id: tenant_product.map(str::to_string),
            kind: "sms".into(),
            provider_key: provider.into(),
            enabled: true,
            config_json: json!({}),
        }
    }

    #[tokio::test]
    async fn deployment_tenant_and_tenant_product_scopes_never_cross_fallback() {
        let store = MemoryBusinessConfigStore::new();
        store
            .upsert(config(
                BusinessConfigScope::Deployment,
                None,
                None,
                "aliyun",
            ))
            .await
            .unwrap();
        assert!(store
            .get(
                BusinessConfigScope::Tenant,
                Some("acme"),
                None,
                "sms",
                "aliyun"
            )
            .await
            .unwrap()
            .is_none());
        assert!(store
            .get(
                BusinessConfigScope::TenantProduct,
                Some("acme"),
                Some("tp-1"),
                "sms",
                "aliyun"
            )
            .await
            .unwrap()
            .is_none());
        store
            .upsert(config(
                BusinessConfigScope::Tenant,
                Some("acme"),
                None,
                "aliyun",
            ))
            .await
            .unwrap();
        store
            .upsert(config(
                BusinessConfigScope::TenantProduct,
                Some("acme"),
                Some("tp-1"),
                "aliyun",
            ))
            .await
            .unwrap();
        assert!(store
            .get(BusinessConfigScope::Deployment, None, None, "sms", "aliyun")
            .await
            .unwrap()
            .is_some());
        assert!(store
            .get(
                BusinessConfigScope::Tenant,
                Some("acme"),
                None,
                "sms",
                "aliyun"
            )
            .await
            .unwrap()
            .is_some());
        let tp1 = store
            .get(
                BusinessConfigScope::TenantProduct,
                Some("acme"),
                Some("tp-1"),
                "sms",
                "aliyun",
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(tp1.tenant_product_id.as_deref(), Some("tp-1"));
        // Sibling product instance and plain tenant never see the tp-1 row.
        assert!(store
            .get(
                BusinessConfigScope::TenantProduct,
                Some("acme"),
                Some("tp-2"),
                "sms",
                "aliyun"
            )
            .await
            .unwrap()
            .is_none());
        assert!(store
            .get(
                BusinessConfigScope::TenantProduct,
                Some("globex"),
                Some("tp-1"),
                "sms",
                "aliyun"
            )
            .await
            .unwrap()
            .is_none());
        assert!(store
            .get(
                BusinessConfigScope::Tenant,
                Some("other"),
                None,
                "sms",
                "aliyun"
            )
            .await
            .unwrap()
            .is_none());

        // Listing each scope returns only its own row.
        assert_eq!(
            store
                .list(BusinessConfigScope::Deployment, None, None)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .list(BusinessConfigScope::Tenant, Some("acme"), None)
                .await
                .unwrap()
                .len(),
            1
        );
        let tp1_rows = store
            .list(
                BusinessConfigScope::TenantProduct,
                Some("acme"),
                Some("tp-1"),
            )
            .await
            .unwrap();
        assert_eq!(tp1_rows.len(), 1);
        assert_eq!(tp1_rows[0].tenant_product_id.as_deref(), Some("tp-1"));
        assert!(store
            .list(
                BusinessConfigScope::TenantProduct,
                Some("acme"),
                Some("tp-2")
            )
            .await
            .unwrap()
            .is_empty());

        // Deletes are scope-exact.
        assert!(!store
            .delete(
                BusinessConfigScope::TenantProduct,
                Some("acme"),
                Some("tp-2"),
                "sms",
                "aliyun"
            )
            .await
            .unwrap());
        assert!(store
            .delete(
                BusinessConfigScope::Tenant,
                Some("acme"),
                None,
                "sms",
                "aliyun"
            )
            .await
            .unwrap());
        assert!(store
            .get(
                BusinessConfigScope::TenantProduct,
                Some("acme"),
                Some("tp-1"),
                "sms",
                "aliyun"
            )
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn deployment_rows_reject_tenant_id() {
        let store = MemoryBusinessConfigStore::new();
        let err = store
            .upsert(config(
                BusinessConfigScope::Deployment,
                Some("acme"),
                None,
                "sms",
            ))
            .await
            .unwrap_err();
        assert!(err.contains("no tenant"));
    }

    #[tokio::test]
    async fn tenant_product_rows_require_tenant_and_instance() {
        let store = MemoryBusinessConfigStore::new();
        let err = store
            .upsert(config(
                BusinessConfigScope::TenantProduct,
                Some("acme"),
                None,
                "sms",
            ))
            .await
            .unwrap_err();
        assert!(err.contains("tenant_product_id"));
        let err = store
            .upsert(config(
                BusinessConfigScope::TenantProduct,
                None,
                Some("tp-1"),
                "sms",
            ))
            .await
            .unwrap_err();
        assert!(err.contains("tenant_id"));
        let err = store
            .upsert(config(
                BusinessConfigScope::Tenant,
                Some("acme"),
                Some("tp-1"),
                "sms",
            ))
            .await
            .unwrap_err();
        assert!(err.contains("no tenant_product"));
    }
}
