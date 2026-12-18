//! Settings persistence port + executor-backed and in-memory adapters.
//!
//! Production reads/writes go through `forge_data::Executor` (driver-neutral),
//! so the settings module never links a database driver itself.

use async_trait::async_trait;
use forge_contracts::settings::SettingsScope;
use forge_data::{Executor, Row, Statement, Value};
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::service::{SettingsError, SettingsResult};

/// Key of one stored settings row: scope, tenant, tenant product, key.
pub type SettingsRowKey = (String, Option<String>, Option<String>, String);

/// One stored settings row.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsRow {
    pub id: String,
    pub scope: SettingsScope,
    pub tenant_id: Option<String>,
    pub tenant_product_id: Option<String>,
    pub key: String,
    pub value: JsonValue,
    pub remark: Option<String>,
    pub updated_at_unix_ms: u64,
}

/// Persistence port owned by the settings module.
#[async_trait]
pub trait SettingsStore: Send + Sync {
    async fn read(
        &self,
        scope: SettingsScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
        key: &str,
    ) -> SettingsResult<Option<SettingsRow>>;

    async fn list(&self) -> SettingsResult<Vec<SettingsRow>>;

    /// Insert or replace one row and bump the DB-backed revision.
    /// Returns the new revision.
    async fn upsert(&self, row: SettingsRow) -> SettingsResult<u64>;

    /// Current revision (DB-backed in production).
    async fn revision(&self) -> SettingsResult<u64>;
}

fn storage(error: impl std::fmt::Display) -> SettingsError {
    SettingsError::Storage(error.to_string())
}

fn json_value(value: &Value) -> JsonValue {
    match value {
        Value::Null => JsonValue::Null,
        Value::Bool(inner) => JsonValue::Bool(*inner),
        Value::I64(inner) => JsonValue::from(*inner),
        Value::F64(inner) => JsonValue::from(*inner),
        Value::String(inner) => JsonValue::String(inner.clone()),
        Value::Json(inner) => inner.clone(),
    }
}

fn data_value(value: &JsonValue) -> Value {
    Value::Json(value.clone())
}

fn text_column(row: &Row, name: &str) -> SettingsResult<String> {
    match row.get(name) {
        Some(Value::String(value)) => Ok(value.clone()),
        Some(Value::Null) | None => Err(storage(format!("settings row missing `{name}`"))),
        Some(other) => Err(storage(format!(
            "settings row `{name}` has unexpected value {other:?}"
        ))),
    }
}

fn optional_text_column(row: &Row, name: &str) -> SettingsResult<Option<String>> {
    match row.get(name) {
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(Value::Null) | None => Ok(None),
        Some(other) => Err(storage(format!(
            "settings row `{name}` has unexpected value {other:?}"
        ))),
    }
}

fn int_column(row: &Row, name: &str) -> SettingsResult<u64> {
    match row.get(name) {
        Some(Value::I64(value)) if *value >= 0 => Ok(*value as u64),
        Some(Value::Null) | None => Ok(0),
        Some(other) => Err(storage(format!(
            "settings row `{name}` has unexpected value {other:?}"
        ))),
    }
}

fn scope_from_row(row: &Row) -> SettingsResult<SettingsScope> {
    match text_column(row, "scope")?.as_str() {
        "deployment" => Ok(SettingsScope::Deployment),
        "tenant" => Ok(SettingsScope::Tenant),
        "tenant_product" => Ok(SettingsScope::TenantProduct),
        other => Err(storage(format!("invalid settings scope `{other}`"))),
    }
}

fn row_from_data(row: &Row) -> SettingsResult<SettingsRow> {
    Ok(SettingsRow {
        id: text_column(row, "id")?,
        scope: scope_from_row(row)?,
        tenant_id: optional_text_column(row, "tenant_id")?,
        tenant_product_id: optional_text_column(row, "tenant_product_id")?,
        key: text_column(row, "key")?,
        value: match row.get("value") {
            Some(value) => json_value(value),
            None => JsonValue::Null,
        },
        remark: optional_text_column(row, "remark")?,
        updated_at_unix_ms: int_column(row, "updated_at_unix_ms")?,
    })
}

/// In-memory store for unit tests and database-less profiles.
#[derive(Default)]
pub struct MemorySettingsStore {
    rows: Mutex<BTreeMap<SettingsRowKey, SettingsRow>>,
    revision: AtomicU64,
}

impl MemorySettingsStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<dyn SettingsStore> {
        Arc::new(Self::new())
    }
}

fn row_key(
    scope: SettingsScope,
    tenant_id: Option<&str>,
    tenant_product_id: Option<&str>,
    key: &str,
) -> (String, Option<String>, Option<String>, String) {
    (
        scope.as_str().to_string(),
        tenant_id.map(str::to_string),
        tenant_product_id.map(str::to_string),
        key.to_string(),
    )
}

#[async_trait]
impl SettingsStore for MemorySettingsStore {
    async fn read(
        &self,
        scope: SettingsScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
        key: &str,
    ) -> SettingsResult<Option<SettingsRow>> {
        Ok(self
            .rows
            .lock()
            .expect("settings store")
            .get(&row_key(scope, tenant_id, tenant_product_id, key))
            .cloned())
    }

    async fn list(&self) -> SettingsResult<Vec<SettingsRow>> {
        Ok(self
            .rows
            .lock()
            .expect("settings store")
            .values()
            .cloned()
            .collect())
    }

    async fn upsert(&self, mut row: SettingsRow) -> SettingsResult<u64> {
        let key = row_key(
            row.scope,
            row.tenant_id.as_deref(),
            row.tenant_product_id.as_deref(),
            &row.key,
        );
        let mut rows = self.rows.lock().expect("settings store");
        if let Some(existing) = rows.get(&key) {
            row.id = existing.id.clone();
        }
        rows.insert(key, row);
        Ok(self.revision.fetch_add(1, Ordering::SeqCst) + 1)
    }

    async fn revision(&self) -> SettingsResult<u64> {
        Ok(self.revision.load(Ordering::SeqCst))
    }
}

/// Executor-backed store (`forge_settings` + `forge_settings_revision`).
pub struct ExecutorSettingsStore {
    executor: Arc<dyn Executor>,
}

impl ExecutorSettingsStore {
    pub fn new(executor: Arc<dyn Executor>) -> Self {
        Self { executor }
    }

    pub fn shared(executor: Arc<dyn Executor>) -> Arc<dyn SettingsStore> {
        Arc::new(Self::new(executor))
    }
}

#[async_trait]
impl SettingsStore for ExecutorSettingsStore {
    async fn read(
        &self,
        scope: SettingsScope,
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
        key: &str,
    ) -> SettingsResult<Option<SettingsRow>> {
        let row = self
            .executor
            .fetch_one(Statement::new(
                "SELECT id, scope, tenant_id, tenant_product_id, key, value, remark,
                        updated_at_unix_ms
                 FROM forge_settings
                 WHERE scope = $1 AND key = $2
                   AND (($3::text IS NULL AND tenant_id IS NULL) OR tenant_id = $3)
                   AND (($4::text IS NULL AND tenant_product_id IS NULL) OR tenant_product_id = $4)
                 LIMIT 1",
                vec![
                    Value::String(scope.as_str().to_string()),
                    Value::String(key.to_string()),
                    tenant_id
                        .map(|tenant| Value::String(tenant.to_string()))
                        .unwrap_or(Value::Null),
                    tenant_product_id
                        .map(|product| Value::String(product.to_string()))
                        .unwrap_or(Value::Null),
                ],
            ))
            .await
            .map_err(storage)?;
        row.as_ref().map(row_from_data).transpose()
    }

    async fn list(&self) -> SettingsResult<Vec<SettingsRow>> {
        let rows = self
            .executor
            .fetch_all(Statement::new(
                "SELECT id, scope, tenant_id, tenant_product_id, key, value, remark,
                        updated_at_unix_ms
                 FROM forge_settings
                 ORDER BY key ASC, scope ASC, tenant_id ASC, tenant_product_id ASC",
                Vec::new(),
            ))
            .await
            .map_err(storage)?;
        rows.iter().map(row_from_data).collect()
    }

    async fn upsert(&self, row: SettingsRow) -> SettingsResult<u64> {
        self.executor
            .execute(Statement::new(
                "INSERT INTO forge_settings
                   (id, scope, tenant_id, tenant_product_id, key, value, remark,
                    updated_at_unix_ms)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                 ON CONFLICT (scope, tenant_id, tenant_product_id, key) DO UPDATE SET
                   value = EXCLUDED.value,
                   remark = EXCLUDED.remark,
                   updated_at_unix_ms = EXCLUDED.updated_at_unix_ms",
                vec![
                    Value::String(row.id),
                    Value::String(row.scope.as_str().to_string()),
                    row.tenant_id.map(Value::String).unwrap_or(Value::Null),
                    row.tenant_product_id
                        .map(Value::String)
                        .unwrap_or(Value::Null),
                    Value::String(row.key),
                    data_value(&row.value),
                    row.remark.map(Value::String).unwrap_or(Value::Null),
                    Value::I64(row.updated_at_unix_ms as i64),
                ],
            ))
            .await
            .map_err(storage)?;
        let bumped = self
            .executor
            .fetch_one(Statement::new(
                "UPDATE forge_settings_revision
                 SET revision = revision + 1, updated_at_unix_ms = $1
                 WHERE id = 'settings'
                 RETURNING revision",
                vec![Value::I64(row.updated_at_unix_ms as i64)],
            ))
            .await
            .map_err(storage)?
            .ok_or_else(|| storage("settings revision row is missing"))?;
        int_column(&bumped, "revision")
    }

    async fn revision(&self) -> SettingsResult<u64> {
        let row = self
            .executor
            .fetch_one(Statement::new(
                "SELECT revision FROM forge_settings_revision WHERE id = 'settings'",
                Vec::new(),
            ))
            .await
            .map_err(storage)?;
        match row {
            Some(row) => int_column(&row, "revision"),
            None => Ok(0),
        }
    }
}
