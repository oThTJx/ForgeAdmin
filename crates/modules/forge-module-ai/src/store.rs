//! PostgreSQL control-plane / ledger stores.
#![cfg(feature = "postgres")]

use std::collections::BTreeMap;

use forge_data_postgres::PgDatabase;
use forge_model::{
    AdmissionPolicyRecord, AttemptRecord, BudgetLease, BudgetLedger, BudgetPolicyRecord,
    BudgetRequest, ControlPlaneCandidate, InvocationFinish, InvocationSink, InvocationStart,
    MediaJobSink, ModelDeployment, PromptDefinition, PromptFragment, PromptRecord, PromptStatus,
    PromptStore, PromptVariable, PromptVersion, ProviderConnection, ProviderCredential,
    RateLimitPolicy, RouteDefinition, RouteTarget, SnapshotStore,
};
use forge_module_ai_api::{
    error_codes, AiError, BillingScheme, MediaJobHandle, MediaJobState, MediaJobStatus, RouteKey,
};
use serde_json::Value;
use sqlx::Row;

use crate::admin_plane::{PromptAdminRecord, PromptVersionView};
use crate::schema::SCHEMA_SQL;

type StoreResult<T> = Result<T, AiError>;

fn map_db(err: sqlx::Error) -> AiError {
    AiError::new(error_codes::AI_INVALID_REQUEST, err.to_string())
}

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn tenant_key(tenant_id: Option<&str>) -> String {
    tenant_id.unwrap_or("").to_string()
}

fn stale() -> AiError {
    AiError::invalid_request("optimistic version conflict")
}

#[derive(Clone)]
pub struct ControlPlaneStore {
    db: PgDatabase,
}

impl ControlPlaneStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> StoreResult<()> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        Ok(())
    }

    pub async fn is_control_plane_empty(&self) -> StoreResult<bool> {
        let (count,): (i64,) = sqlx::query_as(
            "SELECT (
                (SELECT COUNT(*) FROM forge_ai_provider_connection) +
                (SELECT COUNT(*) FROM forge_ai_model_deployment) +
                (SELECT COUNT(*) FROM forge_ai_route)
             )",
        )
        .fetch_one(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(count == 0)
    }

    pub async fn upsert_connection(
        &self,
        conn: &ProviderConnection,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        let now = now_unix_ms();
        match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_provider_connection
                       (id, preset_id, display_name, base_url, enabled, version, created_at_unix_ms, updated_at_unix_ms)
                       VALUES ($1,$2,$3,$4,$5,1,$6,$6)
                       ON CONFLICT (id) DO UPDATE SET
                         preset_id=EXCLUDED.preset_id,
                         display_name=EXCLUDED.display_name,
                         base_url=EXCLUDED.base_url,
                         enabled=EXCLUDED.enabled,
                         version=forge_ai_provider_connection.version+1,
                         updated_at_unix_ms=EXCLUDED.updated_at_unix_ms
                       RETURNING version"#,
                )
                .bind(&conn.id)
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
                       WHERE id=$1 AND version=$7"#,
                )
                .bind(&conn.id)
                .bind(&conn.preset_id)
                .bind(&conn.display_name)
                .bind(&conn.base_url)
                .bind(conn.enabled)
                .bind(now)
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

    pub async fn upsert_deployment(
        &self,
        dep: &ModelDeployment,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        let endpoint = serde_json::to_value(&dep.endpoint)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let capabilities = serde_json::to_value(&dep.capabilities)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let billing = serde_json::to_value(&dep.billing)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let params = serde_json::to_value(&dep.default_params)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let conformance = serde_json::to_value(dep.conformance)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let conformance_str = conformance.as_str().unwrap_or("unknown").to_string();
        match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_model_deployment
                       (id, alias, connection_id, upstream_model, operation, enabled,
                        endpoint, capabilities, billing, default_params, conformance, version)
                       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,1)
                       ON CONFLICT (id) DO UPDATE SET
                         alias=EXCLUDED.alias,
                         connection_id=EXCLUDED.connection_id,
                         upstream_model=EXCLUDED.upstream_model,
                         operation=EXCLUDED.operation,
                         enabled=EXCLUDED.enabled,
                         endpoint=EXCLUDED.endpoint,
                         capabilities=EXCLUDED.capabilities,
                         billing=EXCLUDED.billing,
                         default_params=EXCLUDED.default_params,
                         conformance=EXCLUDED.conformance,
                         version=forge_ai_model_deployment.version+1
                       RETURNING version"#,
                )
                .bind(&dep.id)
                .bind(&dep.alias)
                .bind(&dep.connection_id)
                .bind(&dep.upstream_model)
                .bind(dep.operation.as_str())
                .bind(dep.enabled)
                .bind(endpoint)
                .bind(capabilities)
                .bind(billing)
                .bind(params)
                .bind(conformance_str)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
                Ok(row.get::<i64, _>("version") as u64)
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_model_deployment
                       SET alias=$2, connection_id=$3, upstream_model=$4, operation=$5, enabled=$6,
                           endpoint=$7, capabilities=$8, billing=$9, default_params=$10,
                           conformance=$11, version=version+1
                       WHERE id=$1 AND version=$12"#,
                )
                .bind(&dep.id)
                .bind(&dep.alias)
                .bind(&dep.connection_id)
                .bind(&dep.upstream_model)
                .bind(dep.operation.as_str())
                .bind(dep.enabled)
                .bind(endpoint)
                .bind(capabilities)
                .bind(billing)
                .bind(params)
                .bind(conformance_str)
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

    pub async fn upsert_route(
        &self,
        route: &RouteDefinition,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        let tenant = tenant_key(route.tenant_id.as_deref());
        let requirements = serde_json::to_value(&route.requirements)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let params = serde_json::to_value(&route.params)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let prompt_binding = match &route.prompt_binding {
            Some(b) => {
                Some(serde_json::to_value(b).map_err(|e| AiError::invalid_request(e.to_string()))?)
            }
            None => None,
        };
        let version = match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_route
                       (route_key, tenant_id, owner, operation, requirements, params,
                        prompt_binding, admission_policy_id, budget_policy_id, version)
                       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,1)
                       ON CONFLICT (route_key, tenant_id) DO UPDATE SET
                         owner=EXCLUDED.owner,
                         operation=EXCLUDED.operation,
                         requirements=EXCLUDED.requirements,
                         params=EXCLUDED.params,
                         prompt_binding=EXCLUDED.prompt_binding,
                         admission_policy_id=EXCLUDED.admission_policy_id,
                         budget_policy_id=EXCLUDED.budget_policy_id,
                         version=forge_ai_route.version+1
                       RETURNING version"#,
                )
                .bind(route.key.as_str())
                .bind(&tenant)
                .bind(&route.owner)
                .bind(route.operation.as_str())
                .bind(&requirements)
                .bind(&params)
                .bind(&prompt_binding)
                .bind(&route.admission)
                .bind(&route.budget_policy_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
                row.get::<i64, _>("version") as u64
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_route
                       SET owner=$3, operation=$4, requirements=$5, params=$6,
                           prompt_binding=$7, admission_policy_id=$8, budget_policy_id=$9,
                           version=version+1
                       WHERE route_key=$1 AND tenant_id=$2 AND version=$10"#,
                )
                .bind(route.key.as_str())
                .bind(&tenant)
                .bind(&route.owner)
                .bind(route.operation.as_str())
                .bind(&requirements)
                .bind(&params)
                .bind(&prompt_binding)
                .bind(&route.admission)
                .bind(&route.budget_policy_id)
                .bind(v as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_db)?;
                if res.rows_affected() == 0 {
                    return Err(stale());
                }
                v + 1
            }
        };

        sqlx::query("DELETE FROM forge_ai_route_target WHERE route_key=$1 AND tenant_id=$2")
            .bind(route.key.as_str())
            .bind(&tenant)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;

        for (idx, target) in route.targets.iter().enumerate() {
            let overrides = serde_json::to_value(&target.param_overrides)
                .map_err(|e| AiError::invalid_request(e.to_string()))?;
            sqlx::query(
                r#"INSERT INTO forge_ai_route_target
                   (route_key, tenant_id, position, deployment_id, enabled, param_overrides)
                   VALUES ($1,$2,$3,$4,$5,$6)"#,
            )
            .bind(route.key.as_str())
            .bind(&tenant)
            .bind(idx as i32)
            .bind(&target.deployment_id)
            .bind(target.enabled)
            .bind(overrides)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        }
        Ok(version)
    }

    pub async fn upsert_rate_limit_policy(
        &self,
        id: &str,
        policy: &RateLimitPolicy,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        let json =
            serde_json::to_value(policy).map_err(|e| AiError::invalid_request(e.to_string()))?;
        match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_rate_limit_policy (id, version, policy)
                       VALUES ($1,1,$2)
                       ON CONFLICT (id) DO UPDATE SET
                         policy=EXCLUDED.policy,
                         version=forge_ai_rate_limit_policy.version+1
                       RETURNING version"#,
                )
                .bind(id)
                .bind(json)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
                Ok(row.get::<i64, _>("version") as u64)
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_rate_limit_policy
                       SET policy=$2, version=version+1 WHERE id=$1 AND version=$3"#,
                )
                .bind(id)
                .bind(json)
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

    pub async fn upsert_budget_policy(
        &self,
        record: &BudgetPolicyRecord,
        expected_version: Option<u64>,
    ) -> StoreResult<u64> {
        match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_budget_policy
                       (id, version, tenant_id, route, budget_micros, alert_threshold_bps)
                       VALUES ($1,1,$2,$3,$4,$5)
                       ON CONFLICT (id) DO UPDATE SET
                         tenant_id=EXCLUDED.tenant_id,
                         route=EXCLUDED.route,
                         budget_micros=EXCLUDED.budget_micros,
                         alert_threshold_bps=EXCLUDED.alert_threshold_bps,
                         version=forge_ai_budget_policy.version+1
                       RETURNING version"#,
                )
                .bind(&record.id)
                .bind(&record.tenant_id)
                .bind(&record.route)
                .bind(record.budget_micros as i64)
                .bind(record.alert_threshold_bps.map(|v| v as i32))
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
                Ok(row.get::<i64, _>("version") as u64)
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_budget_policy
                       SET tenant_id=$2, route=$3, budget_micros=$4, alert_threshold_bps=$5,
                           version=version+1
                       WHERE id=$1 AND version=$6"#,
                )
                .bind(&record.id)
                .bind(&record.tenant_id)
                .bind(&record.route)
                .bind(record.budget_micros as i64)
                .bind(record.alert_threshold_bps.map(|v| v as i32))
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

    pub async fn insert_prompt_version(
        &self,
        prompt_key: &str,
        owner: &str,
        version_id: &str,
        status: &str,
        messages: Value,
        content_hash: &str,
        created_by: &str,
    ) -> StoreResult<()> {
        sqlx::query(
            r#"INSERT INTO forge_ai_prompt (prompt_key, owner, variables, version)
               VALUES ($1,$2,'[]'::jsonb,1)
               ON CONFLICT (prompt_key) DO NOTHING"#,
        )
        .bind(prompt_key)
        .bind(owner)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;

        // Draft re-saves are idempotent: keep the first row for a version_id.
        sqlx::query(
            r#"INSERT INTO forge_ai_prompt_version
               (prompt_key, version_id, status, messages, fragments, content_hash, created_by)
               VALUES ($1,$2,$3,$4,'[]'::jsonb,$5,$6)
               ON CONFLICT (prompt_key, version_id) DO NOTHING"#,
        )
        .bind(prompt_key)
        .bind(version_id)
        .bind(status)
        .bind(messages)
        .bind(content_hash)
        .bind(created_by)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(())
    }

    pub async fn publish_prompt_version(
        &self,
        prompt_key: &str,
        version_id: &str,
    ) -> StoreResult<()> {
        let res = sqlx::query(
            r#"UPDATE forge_ai_prompt_version
               SET status='published', published_at_unix_ms=$3
               WHERE prompt_key=$1 AND version_id=$2 AND status='draft'"#,
        )
        .bind(prompt_key)
        .bind(version_id)
        .bind(now_unix_ms())
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request(
                "prompt version not draft or missing",
            ));
        }
        sqlx::query("UPDATE forge_ai_prompt SET active_version=$2 WHERE prompt_key=$1")
            .bind(prompt_key)
            .bind(version_id)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        Ok(())
    }

    pub async fn update_prompt_version_messages(
        &self,
        prompt_key: &str,
        version_id: &str,
        messages: Value,
    ) -> StoreResult<()> {
        let row = sqlx::query(
            "SELECT status FROM forge_ai_prompt_version WHERE prompt_key=$1 AND version_id=$2",
        )
        .bind(prompt_key)
        .bind(version_id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(map_db)?;
        let Some(row) = row else {
            return Err(AiError::invalid_request("prompt version not found"));
        };
        let status: String = row.get("status");
        if status == "published" || status == "archived" {
            return Err(AiError::invalid_request(
                "published prompt versions are immutable",
            ));
        }
        sqlx::query(
            "UPDATE forge_ai_prompt_version SET messages=$3 WHERE prompt_key=$1 AND version_id=$2",
        )
        .bind(prompt_key)
        .bind(version_id)
        .bind(messages)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(())
    }

    pub async fn load_candidate(&self) -> StoreResult<ControlPlaneCandidate> {
        let mut candidate = ControlPlaneCandidate::default();

        let conn_rows = sqlx::query(
            "SELECT id, preset_id, display_name, base_url, enabled FROM forge_ai_provider_connection",
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        for row in conn_rows {
            let id: String = row.get("id");
            candidate.connections.insert(
                id.clone(),
                ProviderConnection {
                    id,
                    preset_id: row.get("preset_id"),
                    display_name: row.get("display_name"),
                    base_url: row.get("base_url"),
                    enabled: row.get("enabled"),
                },
            );
        }

        let dep_rows = sqlx::query(
            r#"SELECT id, alias, connection_id, upstream_model, operation, enabled,
                      endpoint, capabilities, billing, default_params, conformance
               FROM forge_ai_model_deployment"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        for row in dep_rows {
            let id: String = row.get("id");
            let operation: String = row.get("operation");
            let endpoint: Value = row.get("endpoint");
            let capabilities: Value = row.get("capabilities");
            let billing: Value = row.get("billing");
            let default_params: Value = row.get("default_params");
            let conformance: String = row.get("conformance");
            let billing: BillingScheme = serde_json::from_value(billing)
                .map_err(|e| AiError::invalid_request(format!("billing decode: {e}")))?;
            candidate.deployments.insert(
                id.clone(),
                ModelDeployment {
                    id,
                    alias: row.get("alias"),
                    connection_id: row.get("connection_id"),
                    upstream_model: row.get("upstream_model"),
                    operation: serde_json::from_value(Value::String(operation))
                        .map_err(|e| AiError::invalid_request(e.to_string()))?,
                    enabled: row.get("enabled"),
                    endpoint: serde_json::from_value(endpoint)
                        .map_err(|e| AiError::invalid_request(e.to_string()))?,
                    capabilities: serde_json::from_value(capabilities).unwrap_or_default(),
                    billing,
                    default_params: serde_json::from_value(default_params).unwrap_or_default(),
                    conformance: serde_json::from_value(Value::String(conformance))
                        .unwrap_or(forge_model::ConformanceState::Unknown),
                },
            );
        }

        let route_rows = sqlx::query(
            r#"SELECT route_key, tenant_id, owner, operation, requirements, params,
                      prompt_binding, admission_policy_id, budget_policy_id, version
               FROM forge_ai_route"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        for row in route_rows {
            let route_key: String = row.get("route_key");
            let tenant_id: String = row.get("tenant_id");
            let tenant_opt = if tenant_id.is_empty() {
                None
            } else {
                Some(tenant_id.clone())
            };
            let targets = sqlx::query(
                r#"SELECT deployment_id, enabled, param_overrides
                   FROM forge_ai_route_target
                   WHERE route_key=$1 AND tenant_id=$2
                   ORDER BY position"#,
            )
            .bind(&route_key)
            .bind(&tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
            let mut route_targets = Vec::new();
            for t in targets {
                let overrides: Value = t.get("param_overrides");
                route_targets.push(RouteTarget {
                    deployment_id: t.get("deployment_id"),
                    enabled: t.get("enabled"),
                    param_overrides: serde_json::from_value(overrides).unwrap_or_default(),
                });
            }
            let requirements: Value = row.get("requirements");
            let params: Value = row.get("params");
            let prompt_binding: Option<Value> = row.get("prompt_binding");
            let operation: String = row.get("operation");
            let def = RouteDefinition {
                key: RouteKey::parse(&route_key)
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                owner: row.get("owner"),
                operation: serde_json::from_value(Value::String(operation))
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                targets: route_targets,
                prompt_binding: prompt_binding
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                requirements: serde_json::from_value(requirements).unwrap_or_default(),
                params: serde_json::from_value(params).unwrap_or_default(),
                admission: row.get("admission_policy_id"),
                budget_policy_id: row.get("budget_policy_id"),
                version: row.get::<i64, _>("version") as u64,
                tenant_id: tenant_opt.clone(),
            };
            if let Some(tenant) = tenant_opt {
                candidate.routes.insert_tenant(tenant, def);
            } else {
                candidate.routes.insert_global(def);
            }
        }

        let prompt_rows = sqlx::query("SELECT prompt_key, active_version FROM forge_ai_prompt")
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        for row in prompt_rows {
            let key: String = row.get("prompt_key");
            candidate.prompts.by_key.insert(
                key.clone(),
                PromptRecord {
                    key,
                    active_version: row.get("active_version"),
                },
            );
        }

        let rate_rows = sqlx::query("SELECT id, version, policy FROM forge_ai_rate_limit_policy")
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        for row in rate_rows {
            let id: String = row.get("id");
            let policy: Value = row.get("policy");
            candidate.admission_policies.by_id.insert(
                id.clone(),
                AdmissionPolicyRecord {
                    id,
                    version: row.get::<i64, _>("version") as u64,
                    policy: serde_json::from_value(policy).unwrap_or_default(),
                },
            );
        }

        let budget_rows = sqlx::query(
            "SELECT id, version, tenant_id, route, budget_micros, alert_threshold_bps FROM forge_ai_budget_policy",
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        for row in budget_rows {
            let id: String = row.get("id");
            candidate.budget_policies.by_id.insert(
                id.clone(),
                BudgetPolicyRecord {
                    id,
                    version: row.get::<i64, _>("version") as u64,
                    tenant_id: row.get("tenant_id"),
                    route: row.get("route"),
                    budget_micros: row.get::<i64, _>("budget_micros") as u64,
                    alert_threshold_bps: row
                        .get::<Option<i32>, _>("alert_threshold_bps")
                        .map(|v| v as u32),
                },
            );
        }

        Ok(candidate)
    }

    pub async fn publish_candidate(
        &self,
        live: &SnapshotStore,
        candidate: ControlPlaneCandidate,
    ) -> StoreResult<u64> {
        let snapshot = live
            .build(candidate)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let version = snapshot.version;
        live.publish(snapshot);
        sqlx::query(
            r#"INSERT INTO forge_ai_control_plane_meta (id, published_version)
               VALUES (1, $1)
               ON CONFLICT (id) DO UPDATE SET published_version=EXCLUDED.published_version"#,
        )
        .bind(version as i64)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(version)
    }

    pub async fn mark_seed_applied(&self, seed_id: &str, seed_version: u32) -> StoreResult<()> {
        sqlx::query(
            r#"INSERT INTO forge_ai_control_plane_meta (id, published_version, seed_id, seed_version)
               VALUES (1, 0, $1, $2)
               ON CONFLICT (id) DO UPDATE
               SET seed_id=EXCLUDED.seed_id, seed_version=EXCLUDED.seed_version"#,
        )
        .bind(seed_id)
        .bind(seed_version as i32)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(())
    }

    pub async fn load_deployment_billing(&self, id: &str) -> StoreResult<BillingScheme> {
        let row = sqlx::query("SELECT billing FROM forge_ai_model_deployment WHERE id=$1")
            .bind(id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_db)?
            .ok_or_else(|| AiError::invalid_request("deployment not found"))?;
        let billing: Value = row.get("billing");
        serde_json::from_value(billing)
            .map_err(|e| AiError::invalid_request(format!("billing decode: {e}")))
    }

    pub async fn load_prompt_admin(&self) -> StoreResult<BTreeMap<String, PromptAdminRecord>> {
        let prompt_rows =
            sqlx::query("SELECT prompt_key, owner, active_version FROM forge_ai_prompt")
                .fetch_all(self.db.pool())
                .await
                .map_err(map_db)?;
        let mut out = BTreeMap::new();
        for row in prompt_rows {
            let key: String = row.get("prompt_key");
            let versions_rows = sqlx::query(
                r#"SELECT version_id, status, content_hash, messages
                   FROM forge_ai_prompt_version
                   WHERE prompt_key=$1
                   ORDER BY version_id"#,
            )
            .bind(&key)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
            let versions = versions_rows
                .into_iter()
                .map(|v| PromptVersionView {
                    version_id: v.get("version_id"),
                    status: v.get("status"),
                    content_hash: v.get("content_hash"),
                    messages: v.get("messages"),
                })
                .collect();
            out.insert(
                key.clone(),
                PromptAdminRecord {
                    key,
                    owner: row.get("owner"),
                    active_version: row.get("active_version"),
                    versions,
                },
            );
        }
        Ok(out)
    }

    /// Hydrate the gateway [`PromptStore`] from durable prompt tables.
    pub async fn load_prompt_store(&self) -> StoreResult<PromptStore> {
        let rows = sqlx::query(
            r#"SELECT prompt_key, owner, locale, variables, output_schema, active_version
               FROM forge_ai_prompt"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        let mut store = PromptStore::new();
        for row in rows {
            let key: String = row.get("prompt_key");
            let owner: String = row.get("owner");
            let locale: Option<String> = row.try_get("locale").unwrap_or(None);
            let variables: Vec<PromptVariable> =
                serde_json::from_value(row.get("variables")).unwrap_or_default();
            let output_schema: Option<Value> = row.try_get("output_schema").unwrap_or(None);
            let active_version: Option<String> = row.get("active_version");
            store.upsert_definition(PromptDefinition {
                key: key.clone(),
                owner: owner.clone(),
                locale: locale.clone(),
                variables: variables.clone(),
                output_schema: output_schema.clone(),
                active_version: None,
                allow_extra: false,
            });

            let version_rows = sqlx::query(
                r#"SELECT version_id, status, messages, fragments, content_hash, created_by,
                          output_schema, published_at_unix_ms
                   FROM forge_ai_prompt_version
                   WHERE prompt_key=$1"#,
            )
            .bind(&key)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
            for v in version_rows {
                let status_raw: String = v.get("status");
                let version_id: String = v.get("version_id");
                let published_at = v
                    .try_get::<Option<i64>, _>("published_at_unix_ms")
                    .unwrap_or(None)
                    .map(|ms| ms as u64)
                    .unwrap_or(0);
                let draft = PromptVersion {
                    prompt_key: key.clone(),
                    version: version_id.clone(),
                    status: PromptStatus::Draft,
                    messages: serde_json::from_value(v.get("messages")).map_err(|e| {
                        AiError::invalid_request(format!("prompt messages decode: {e}"))
                    })?,
                    fragments: serde_json::from_value(v.get("fragments"))
                        .unwrap_or_else(|_| Vec::<PromptFragment>::new()),
                    content_hash: v.get("content_hash"),
                    created_by: v.get("created_by"),
                    output_schema: v.try_get("output_schema").unwrap_or(None),
                    published_at_unix_ms: None,
                };
                store.put_draft(draft)?;
                if status_raw == "published" {
                    store.publish(&key, &version_id, published_at)?;
                }
            }
            store.upsert_definition(PromptDefinition {
                key,
                owner,
                locale,
                variables,
                output_schema,
                active_version,
                allow_extra: false,
            });
        }
        Ok(store)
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

    pub async fn delete_connection(&self, id: &str) -> StoreResult<()> {
        let res = sqlx::query("DELETE FROM forge_ai_provider_connection WHERE id=$1")
            .bind(id)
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

    pub async fn delete_deployment(&self, id: &str) -> StoreResult<()> {
        let res = sqlx::query("DELETE FROM forge_ai_model_deployment WHERE id=$1")
            .bind(id)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request("deployment not found"));
        }
        Ok(())
    }

    pub async fn delete_route(&self, route_key: &str, tenant_id: Option<&str>) -> StoreResult<()> {
        let tenant = tenant_id.unwrap_or("");
        sqlx::query("DELETE FROM forge_ai_route_target WHERE route_key=$1 AND tenant_id=$2")
            .bind(route_key)
            .bind(tenant)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        let res = sqlx::query("DELETE FROM forge_ai_route WHERE route_key=$1 AND tenant_id=$2")
            .bind(route_key)
            .bind(tenant)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request("route not found"));
        }
        Ok(())
    }

    pub async fn delete_rate_limit_policy(&self, id: &str) -> StoreResult<()> {
        let res = sqlx::query("DELETE FROM forge_ai_rate_limit_policy WHERE id=$1")
            .bind(id)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request("rate limit policy not found"));
        }
        Ok(())
    }

    pub async fn delete_budget_policy(&self, id: &str) -> StoreResult<()> {
        let res = sqlx::query("DELETE FROM forge_ai_budget_policy WHERE id=$1")
            .bind(id)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request("budget policy not found"));
        }
        Ok(())
    }

    pub async fn list_invocations(
        &self,
        route: Option<&str>,
        tenant_id: Option<&str>,
        status: Option<&str>,
        from_unix_ms: Option<i64>,
        to_unix_ms: Option<i64>,
        limit: i64,
        offset: i64,
    ) -> StoreResult<Vec<Value>> {
        let limit = limit.clamp(1, 500);
        let offset = offset.max(0);
        let rows = sqlx::query(
            r#"SELECT invocation_id, request_id, route, operation, control_plane_version,
                      route_version, prompt_snapshot, tenant_id, status, error_code,
                      cost_micros, finish_reason, created_at_unix_ms, finished_at_unix_ms
               FROM forge_ai_invocation
               WHERE ($1::text IS NULL OR route = $1)
                 AND ($2::text IS NULL OR tenant_id = $2)
                 AND ($3::text IS NULL OR status = $3)
                 AND ($4::bigint IS NULL OR created_at_unix_ms >= $4)
                 AND ($5::bigint IS NULL OR created_at_unix_ms <= $5)
               ORDER BY created_at_unix_ms DESC
               LIMIT $6 OFFSET $7"#,
        )
        .bind(route)
        .bind(tenant_id)
        .bind(status)
        .bind(from_unix_ms)
        .bind(to_unix_ms)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let invocation_id: String = row.get("invocation_id");
            let attempts = sqlx::query(
                r#"SELECT attempt_index, deployment_id, credential_id, admission_scope,
                          admission_decision, rate_delayed_ms, status, error_code,
                          latency_ms, outcome_unknown
                   FROM forge_ai_attempt
                   WHERE invocation_id=$1
                   ORDER BY attempt_index"#,
            )
            .bind(&invocation_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
            let attempt_items: Vec<Value> = attempts
                .into_iter()
                .map(|a| {
                    serde_json::json!({
                        "index": a.get::<i32, _>("attempt_index"),
                        "deployment_id": a.get::<String, _>("deployment_id"),
                        "credential_id": a.get::<Option<String>, _>("credential_id"),
                        "admission_scope": a.get::<String, _>("admission_scope"),
                        "admission_decision": a.get::<String, _>("admission_decision"),
                        "rate_delayed_ms": a.get::<i64, _>("rate_delayed_ms"),
                        "status": a.get::<String, _>("status"),
                        "error_code": a.get::<Option<String>, _>("error_code"),
                        "latency_ms": a.get::<i64, _>("latency_ms"),
                        "outcome_unknown": a.get::<bool, _>("outcome_unknown"),
                    })
                })
                .collect();
            let primary = attempt_items.first().cloned();
            items.push(serde_json::json!({
                "id": invocation_id,
                "request_id": row.get::<String, _>("request_id"),
                "route": row.get::<String, _>("route"),
                "operation": row.get::<String, _>("operation"),
                "control_plane_version": row.get::<i64, _>("control_plane_version"),
                "route_version": row.get::<i64, _>("route_version"),
                "prompt_snapshot": row.get::<Value, _>("prompt_snapshot"),
                "tenant_id": row.get::<Option<String>, _>("tenant_id"),
                "status": row.get::<String, _>("status"),
                "error_code": row.get::<Option<String>, _>("error_code"),
                "cost_micros": row.get::<i64, _>("cost_micros"),
                "finish_reason": row.get::<Option<String>, _>("finish_reason"),
                "created_at_unix_ms": row.get::<i64, _>("created_at_unix_ms"),
                "finished_at_unix_ms": row.get::<Option<i64>, _>("finished_at_unix_ms"),
                "deployment_id": primary.as_ref().and_then(|p| p.get("deployment_id").cloned()),
                "admission_decision": primary.as_ref().and_then(|p| p.get("admission_decision").cloned()),
                "rate_delayed_ms": primary.as_ref().and_then(|p| p.get("rate_delayed_ms").cloned()),
                "outcome_unknown": attempt_items.iter().any(|a| a.get("outcome_unknown").and_then(|v| v.as_bool()).unwrap_or(false)),
                "attempts": attempt_items,
                "usage": { "cost_micros": row.get::<i64, _>("cost_micros") },
            }));
        }
        Ok(items)
    }

    pub async fn list_usage(
        &self,
        route: Option<&str>,
        tenant_id: Option<&str>,
        group_by: &str,
        from_day: Option<&str>,
        to_day: Option<&str>,
    ) -> StoreResult<Vec<Value>> {
        let tenant_key = tenant_id.map(|t| tenant_key(Some(t)));
        // Prefer daily rollup when populated; otherwise aggregate from invocations.
        let daily_count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM forge_ai_usage_daily")
            .fetch_one(self.db.pool())
            .await
            .map_err(map_db)?;
        if daily_count.0 > 0 {
            let rows = sqlx::query(
                r#"SELECT day::text AS day, tenant_key, route, deployment_id,
                          input_tokens, output_tokens, cost_micros
                   FROM forge_ai_usage_daily
                   WHERE ($1::text IS NULL OR route = $1)
                     AND ($2::text IS NULL OR tenant_key = $2)
                     AND ($3::text IS NULL OR day >= $3::date)
                     AND ($4::text IS NULL OR day <= $4::date)
                   ORDER BY day DESC"#,
            )
            .bind(route)
            .bind(tenant_key.as_deref())
            .bind(from_day)
            .bind(to_day)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
            return Ok(rows
                .into_iter()
                .map(|row| {
                    let tenant_key: String = row.get("tenant_key");
                    let tenant_id = if tenant_key.is_empty() {
                        Value::Null
                    } else {
                        Value::String(tenant_key)
                    };
                    serde_json::json!({
                        "day": row.get::<String, _>("day"),
                        "tenant_id": tenant_id,
                        "route": row.get::<String, _>("route"),
                        "deployment_id": row.get::<String, _>("deployment_id"),
                        "group_by": group_by,
                        "input_tokens": row.get::<i64, _>("input_tokens"),
                        "output_tokens": row.get::<i64, _>("output_tokens"),
                        "cost_micros": row.get::<i64, _>("cost_micros"),
                    })
                })
                .collect());
        }

        let key_expr = match group_by {
            "route" => "route",
            "model" | "provider" => {
                "(SELECT a.deployment_id FROM forge_ai_attempt a WHERE a.invocation_id = i.invocation_id ORDER BY a.attempt_index LIMIT 1)"
            }
            _ => "to_char(to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC', 'YYYY-MM-DD')",
        };
        let sql = format!(
            r#"SELECT {key_expr} AS bucket,
                      COUNT(*)::bigint AS invocations,
                      COALESCE(SUM(i.cost_micros),0)::bigint AS cost_micros
               FROM forge_ai_invocation i
               WHERE ($1::text IS NULL OR i.route = $1)
                 AND ($2::text IS NULL OR i.tenant_id = $2)
                 AND ($3::bigint IS NULL OR i.created_at_unix_ms >= $3)
                 AND ($4::bigint IS NULL OR i.created_at_unix_ms <= $4)
               GROUP BY 1
               ORDER BY 1 DESC
               LIMIT 500"#
        );
        let from_ms = from_day.and_then(parse_day_start_ms);
        let to_ms = to_day.and_then(parse_day_end_ms);
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(route)
            .bind(tenant_id)
            .bind(from_ms)
            .bind(to_ms)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let bucket: Option<String> = row.get("bucket");
                serde_json::json!({
                    "bucket": bucket,
                    "group_by": group_by,
                    "invocations": row.get::<i64, _>("invocations"),
                    "cost_micros": row.get::<i64, _>("cost_micros"),
                })
            })
            .collect())
    }
}

fn parse_day_start_ms(day: &str) -> Option<i64> {
    // YYYY-MM-DD → unix ms UTC midnight (no chrono dependency).
    let parts: Vec<_> = day.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i32 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    let d: u32 = parts[2].parse().ok()?;
    let days = days_from_civil(y, m, d)?;
    Some(days.saturating_mul(86_400).saturating_mul(1000))
}

fn parse_day_end_ms(day: &str) -> Option<i64> {
    parse_day_start_ms(day).map(|s| s + 86_400_000 - 1)
}

fn days_from_civil(y: i32, m: u32, d: u32) -> Option<i64> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y as i64;
    let m = m as i64;
    let d = d as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let yoe_adj = if m > 2 { yoe } else { yoe - 1 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe_adj * 365 + yoe_adj / 4 - yoe_adj / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[derive(Clone)]
pub struct PgInvocationSink {
    db: PgDatabase,
}

impl PgInvocationSink {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

impl InvocationSink for PgInvocationSink {
    fn start(&self, start: InvocationStart) -> Result<(), AiError> {
        let prompt = serde_json::to_value(&start.prompt_snapshot)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        let pool = self.db.pool().clone();
        let fut = async move {
            sqlx::query(
                r#"INSERT INTO forge_ai_invocation
                   (invocation_id, request_id, route, operation, control_plane_version,
                    route_version, prompt_snapshot, tenant_id, status, created_at_unix_ms)
                   VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'started',$9)"#,
            )
            .bind(&start.invocation_id)
            .bind(&start.request_id)
            .bind(start.route.as_str())
            .bind(start.operation.as_str())
            .bind(start.control_plane_version as i64)
            .bind(start.route_version as i64)
            .bind(prompt)
            .bind(&start.tenant_id)
            .bind(now_unix_ms())
            .execute(&pool)
            .await
            .map_err(map_db)?;
            Ok(())
        };
        futures_executor_block_on(fut)
    }

    fn record_attempt(&self, attempt: AttemptRecord) -> Result<(), AiError> {
        let pool = self.db.pool().clone();
        let fut = async move {
            sqlx::query(
                r#"INSERT INTO forge_ai_attempt
                   (invocation_id, attempt_index, deployment_id, credential_id,
                    admission_scope, admission_decision, rate_delayed_ms, status,
                    error_code, latency_ms, outcome_unknown)
                   VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)"#,
            )
            .bind(&attempt.invocation_id)
            .bind(attempt.attempt_index as i32)
            .bind(&attempt.deployment_id)
            .bind(&attempt.credential_id)
            .bind(&attempt.admission_scope)
            .bind(&attempt.admission_decision)
            .bind(attempt.rate_delayed_ms as i64)
            .bind(&attempt.status)
            .bind(&attempt.error_code)
            .bind(attempt.latency_ms as i64)
            .bind(attempt.outcome_unknown)
            .execute(&pool)
            .await
            .map_err(map_db)?;
            Ok(())
        };
        futures_executor_block_on(fut)
    }

    fn finish(&self, finish: InvocationFinish) -> Result<(), AiError> {
        let pool = self.db.pool().clone();
        let fut = async move {
            // First terminal write wins — ignore duplicate finalization.
            sqlx::query(
                r#"UPDATE forge_ai_invocation
                   SET status=$2, error_code=$3, cost_micros=$4, finish_reason=$5,
                       finished_at_unix_ms=$6
                   WHERE invocation_id=$1
                     AND finished_at_unix_ms IS NULL"#,
            )
            .bind(&finish.invocation_id)
            .bind(&finish.status)
            .bind(&finish.error_code)
            .bind(finish.cost_micros as i64)
            .bind(&finish.finish_reason)
            .bind(now_unix_ms())
            .execute(&pool)
            .await
            .map_err(map_db)?;
            Ok(())
        };
        futures_executor_block_on(fut)
    }

    fn lookup(&self, invocation_id: &str) -> Option<InvocationFinish> {
        let pool = self.db.pool().clone();
        let id = invocation_id.to_string();
        let fut = async move {
            let row = sqlx::query(
                r#"SELECT invocation_id, status, error_code, cost_micros, finish_reason
                     FROM forge_ai_invocation
                    WHERE invocation_id = $1
                      AND finished_at_unix_ms IS NOT NULL"#,
            )
            .bind(&id)
            .fetch_optional(&pool)
            .await
            .ok()??;
            Some(InvocationFinish {
                invocation_id: row.get::<String, _>("invocation_id"),
                status: row.get::<String, _>("status"),
                error_code: row.get::<Option<String>, _>("error_code"),
                cost_micros: row.get::<i64, _>("cost_micros") as u64,
                finish_reason: row.get::<Option<String>, _>("finish_reason"),
            })
        };
        futures_executor_block_on(fut)
    }
}

/// Commit start+attempts+finish in one transaction (test helper / batch path).
impl PgInvocationSink {
    pub async fn commit_invocation_atomic(
        &self,
        start: InvocationStart,
        attempts: Vec<AttemptRecord>,
        finish: InvocationFinish,
    ) -> StoreResult<()> {
        let mut tx = self.db.pool().begin().await.map_err(map_db)?;
        let prompt = serde_json::to_value(&start.prompt_snapshot)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        sqlx::query(
            r#"INSERT INTO forge_ai_invocation
               (invocation_id, request_id, route, operation, control_plane_version,
                route_version, prompt_snapshot, tenant_id, status, created_at_unix_ms)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'started',$9)"#,
        )
        .bind(&start.invocation_id)
        .bind(&start.request_id)
        .bind(start.route.as_str())
        .bind(start.operation.as_str())
        .bind(start.control_plane_version as i64)
        .bind(start.route_version as i64)
        .bind(prompt)
        .bind(&start.tenant_id)
        .bind(now_unix_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_db)?;
        for attempt in attempts {
            sqlx::query(
                r#"INSERT INTO forge_ai_attempt
                   (invocation_id, attempt_index, deployment_id, credential_id,
                    admission_scope, admission_decision, rate_delayed_ms, status,
                    error_code, latency_ms, outcome_unknown)
                   VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)"#,
            )
            .bind(&attempt.invocation_id)
            .bind(attempt.attempt_index as i32)
            .bind(&attempt.deployment_id)
            .bind(&attempt.credential_id)
            .bind(&attempt.admission_scope)
            .bind(&attempt.admission_decision)
            .bind(attempt.rate_delayed_ms as i64)
            .bind(&attempt.status)
            .bind(&attempt.error_code)
            .bind(attempt.latency_ms as i64)
            .bind(attempt.outcome_unknown)
            .execute(&mut *tx)
            .await
            .map_err(map_db)?;
        }
        sqlx::query(
            r#"UPDATE forge_ai_invocation
               SET status=$2, error_code=$3, cost_micros=$4, finish_reason=$5,
                   finished_at_unix_ms=$6
               WHERE invocation_id=$1"#,
        )
        .bind(&finish.invocation_id)
        .bind(&finish.status)
        .bind(&finish.error_code)
        .bind(finish.cost_micros as i64)
        .bind(&finish.finish_reason)
        .bind(now_unix_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_db)?;
        tx.commit().await.map_err(map_db)?;
        Ok(())
    }

    pub async fn attempt_count(&self, invocation_id: &str) -> StoreResult<i64> {
        let (count,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM forge_ai_attempt WHERE invocation_id=$1")
                .bind(invocation_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
        Ok(count)
    }
}

#[derive(Clone)]
pub struct PgMediaJobSink {
    db: PgDatabase,
}

impl PgMediaJobSink {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

impl MediaJobSink for PgMediaJobSink {
    fn create(&self, state: MediaJobState) -> Result<(), AiError> {
        let pool = self.db.pool().clone();
        let fut = async move {
            let output = state
                .output
                .as_ref()
                .map(serde_json::to_value)
                .transpose()
                .map_err(|e| AiError::invalid_request(e.to_string()))?;
            let status = serde_json::to_value(state.status)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "accepted".into());
            sqlx::query(
                r#"INSERT INTO forge_ai_media_job
                   (tenant_key, route, invocation_id, job_id, tenant_id, status, output, error_code, updated_at_unix_ms)
                   VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)"#,
            )
            .bind(tenant_key(state.handle.tenant_id.as_deref()))
            .bind(state.handle.route.as_str())
            .bind(&state.handle.invocation_id)
            .bind(&state.handle.job_id)
            .bind(&state.handle.tenant_id)
            .bind(status)
            .bind(output)
            .bind(&state.error_code)
            .bind(now_unix_ms())
            .execute(&pool)
            .await
            .map_err(map_db)?;
            Ok(())
        };
        futures_executor_block_on(fut)
    }

    fn update(&self, state: MediaJobState) -> Result<(), AiError> {
        let pool = self.db.pool().clone();
        let fut = async move {
            let output = state
                .output
                .as_ref()
                .map(serde_json::to_value)
                .transpose()
                .map_err(|e| AiError::invalid_request(e.to_string()))?;
            let status = serde_json::to_value(state.status)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "running".into());
            let res = sqlx::query(
                r#"UPDATE forge_ai_media_job
                   SET status=$5, output=$6, error_code=$7, updated_at_unix_ms=$8
                   WHERE tenant_key=$1 AND route=$2 AND invocation_id=$3 AND job_id=$4"#,
            )
            .bind(tenant_key(state.handle.tenant_id.as_deref()))
            .bind(state.handle.route.as_str())
            .bind(&state.handle.invocation_id)
            .bind(&state.handle.job_id)
            .bind(status)
            .bind(output)
            .bind(&state.error_code)
            .bind(now_unix_ms())
            .execute(&pool)
            .await
            .map_err(map_db)?;
            if res.rows_affected() == 0 {
                return Err(AiError::invalid_request("unknown media job"));
            }
            Ok(())
        };
        futures_executor_block_on(fut)
    }

    fn get(&self, handle: &MediaJobHandle) -> Result<MediaJobState, AiError> {
        let pool = self.db.pool().clone();
        let handle = handle.clone();
        let fut = async move {
            let row = sqlx::query(
                r#"SELECT tenant_id, route, invocation_id, job_id, status, output, error_code
                   FROM forge_ai_media_job
                   WHERE tenant_key=$1 AND route=$2 AND invocation_id=$3 AND job_id=$4"#,
            )
            .bind(tenant_key(handle.tenant_id.as_deref()))
            .bind(handle.route.as_str())
            .bind(&handle.invocation_id)
            .bind(&handle.job_id)
            .fetch_optional(&pool)
            .await
            .map_err(map_db)?
            .ok_or_else(|| {
                AiError::new(
                    error_codes::AI_INVALID_REQUEST,
                    "media job handle not found for tenant/route",
                )
            })?;
            let status: String = row.get("status");
            let output: Option<Value> = row.get("output");
            Ok(MediaJobState {
                handle: MediaJobHandle {
                    invocation_id: row.get("invocation_id"),
                    job_id: row.get("job_id"),
                    tenant_id: row.get("tenant_id"),
                    route: RouteKey::parse(row.get::<String, _>("route").as_str())
                        .map_err(|e| AiError::invalid_request(e.to_string()))?,
                },
                status: serde_json::from_value(Value::String(status))
                    .unwrap_or(MediaJobStatus::Accepted),
                output: output
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                error_code: row.get("error_code"),
            })
        };
        futures_executor_block_on(fut)
    }
}

#[derive(Clone)]
pub struct PgBudgetLedger {
    db: PgDatabase,
}

impl PgBudgetLedger {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_tenant_window(
        &self,
        tenant_id: &str,
        budget_micros: u64,
    ) -> StoreResult<()> {
        sqlx::query(
            r#"INSERT INTO forge_ai_budget_window (tenant_id, budget_micros, updated_at_unix_ms)
               VALUES ($1,$2,$3)
               ON CONFLICT (tenant_id) DO UPDATE
               SET budget_micros=EXCLUDED.budget_micros, updated_at_unix_ms=EXCLUDED.updated_at_unix_ms"#,
        )
        .bind(tenant_id)
        .bind(budget_micros as i64)
        .bind(now_unix_ms())
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(())
    }
}

impl BudgetLedger for PgBudgetLedger {
    fn reserve(&self, request: &BudgetRequest) -> Result<BudgetLease, AiError> {
        let pool = self.db.pool().clone();
        let request = request.clone();
        futures_executor_block_on(async move {
            let mut tx = pool.begin().await.map_err(map_db)?;
            sqlx::query(
                r#"INSERT INTO forge_ai_budget_window (tenant_id, budget_micros, updated_at_unix_ms)
                   VALUES ($1,$2,$3)
                   ON CONFLICT (tenant_id) DO NOTHING"#,
            )
            .bind(&request.tenant_id)
            .bind(request.budget_micros as i64)
            .bind(now_unix_ms())
            .execute(&mut *tx)
            .await
            .map_err(map_db)?;

            let updated = sqlx::query(
                r#"UPDATE forge_ai_budget_window
                   SET reserved_micros = reserved_micros + $2,
                       updated_at_unix_ms = $3
                   WHERE tenant_id = $1
                     AND spent_micros + reserved_micros + $2 <= budget_micros
                   RETURNING tenant_id"#,
            )
            .bind(&request.tenant_id)
            .bind(request.reserve_micros as i64)
            .bind(now_unix_ms())
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_db)?;
            if updated.is_none() {
                return Err(AiError::new(
                    error_codes::AI_BUDGET_EXCEEDED,
                    format!("tenant `{}` budget exceeded", request.tenant_id),
                ));
            }
            let row = sqlx::query(
                r#"INSERT INTO forge_ai_budget_reservation (tenant_id, reserved_micros, created_at_unix_ms)
                   VALUES ($1,$2,$3) RETURNING reservation_id"#,
            )
            .bind(&request.tenant_id)
            .bind(request.reserve_micros as i64)
            .bind(now_unix_ms())
            .fetch_one(&mut *tx)
            .await
            .map_err(map_db)?;
            tx.commit().await.map_err(map_db)?;
            Ok(BudgetLease {
                tenant_id: request.tenant_id,
                reservation_id: row.get::<i64, _>("reservation_id") as u64,
                reserved_micros: request.reserve_micros,
            })
        })
    }

    fn commit(&self, lease: BudgetLease, actual_micros: u64) {
        let pool = self.db.pool().clone();
        let _ = futures_executor_block_on(async move {
            let mut tx = pool.begin().await.map_err(map_db)?;
            let row = sqlx::query(
                "DELETE FROM forge_ai_budget_reservation WHERE reservation_id=$1 RETURNING reserved_micros",
            )
            .bind(lease.reservation_id as i64)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_db)?;
            if let Some(row) = row {
                let reserved: i64 = row.get("reserved_micros");
                sqlx::query(
                    r#"UPDATE forge_ai_budget_window
                       SET reserved_micros = GREATEST(reserved_micros - $2, 0),
                           spent_micros = spent_micros + $3,
                           updated_at_unix_ms = $4
                       WHERE tenant_id = $1"#,
                )
                .bind(&lease.tenant_id)
                .bind(reserved)
                .bind(actual_micros as i64)
                .bind(now_unix_ms())
                .execute(&mut *tx)
                .await
                .map_err(map_db)?;
            }
            tx.commit().await.map_err(map_db)?;
            Ok::<(), AiError>(())
        });
    }

    fn release(&self, lease: BudgetLease) {
        let pool = self.db.pool().clone();
        let _ = futures_executor_block_on(async move {
            let mut tx = pool.begin().await.map_err(map_db)?;
            let row = sqlx::query(
                "DELETE FROM forge_ai_budget_reservation WHERE reservation_id=$1 RETURNING reserved_micros",
            )
            .bind(lease.reservation_id as i64)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_db)?;
            if let Some(row) = row {
                let reserved: i64 = row.get("reserved_micros");
                sqlx::query(
                    r#"UPDATE forge_ai_budget_window
                       SET reserved_micros = GREATEST(reserved_micros - $2, 0),
                           updated_at_unix_ms = $3
                       WHERE tenant_id = $1"#,
                )
                .bind(&lease.tenant_id)
                .bind(reserved)
                .bind(now_unix_ms())
                .execute(&mut *tx)
                .await
                .map_err(map_db)?;
            }
            tx.commit().await.map_err(map_db)?;
            Ok::<(), AiError>(())
        });
    }

    fn spent_micros(&self, tenant_id: &str) -> u64 {
        let pool = self.db.pool().clone();
        let tenant_id = tenant_id.to_string();
        futures_executor_block_on(async move {
            let row =
                sqlx::query("SELECT spent_micros FROM forge_ai_budget_window WHERE tenant_id=$1")
                    .bind(tenant_id)
                    .fetch_optional(&pool)
                    .await
                    .ok()
                    .flatten();
            row.map(|r| r.get::<i64, _>("spent_micros") as u64)
                .unwrap_or(0)
        })
    }
}

fn futures_executor_block_on<F, T>(fut: F) -> T
where
    F: std::future::Future<Output = T>,
{
    // Prefer existing runtime when called from async tests; fall back to a fresh one.
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(fut)),
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(fut),
    }
}
