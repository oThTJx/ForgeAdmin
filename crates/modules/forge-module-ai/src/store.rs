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
use crate::admin_types::{
    AiAttemptView, AiInvocationUsage, AiInvocationView, AiUsageBucket, AiUsageSource,
};
use crate::day::{
    format_unix_ms_rfc3339, month_start_day, now_unix_ms, parse_day_end_ms, parse_day_start_ms,
    previous_utc_day, shift_utc_day, utc_today_yyyy_mm_dd,
};
use crate::overview::{BudgetWindowRow, CostWindow, CostWindows};
use crate::schema::{SCHEMA_SQL, SCHEMA_V2_SQL, SCHEMA_V3_SQL};

type StoreResult<T> = Result<T, AiError>;

fn map_db(err: sqlx::Error) -> AiError {
    AiError::new(error_codes::AI_INVALID_REQUEST, err.to_string())
}

fn nonneg(value: i64) -> u64 {
    value.max(0) as u64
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
        // Baseline is not fully idempotent (sequences). Skip it when already present;
        // always apply incremental fragments which use IF NOT EXISTS.
        let baseline_present: (bool,) = sqlx::query_as(
            "SELECT EXISTS (
                SELECT 1 FROM information_schema.tables
                WHERE table_schema = 'public' AND table_name = 'forge_ai_invocation'
             )",
        )
        .fetch_one(self.db.pool())
        .await
        .map_err(map_db)?;
        if !baseline_present.0 {
            sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
                .execute(self.db.pool())
                .await
                .map_err(map_db)?;
        }
        // Keep test/tooling path aligned with Host `migration_fragments()`.
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_V2_SQL))
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_V3_SQL))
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
    ) -> StoreResult<(Vec<AiInvocationView>, u64)> {
        let limit = limit.clamp(1, 500);
        let offset = offset.max(0);
        let (total,): (i64,) = sqlx::query_as(
            r#"SELECT COUNT(*)::bigint
               FROM forge_ai_invocation
               WHERE ($1::text IS NULL OR route = $1)
                 AND ($2::text IS NULL OR tenant_id = $2)
                 AND ($3::text IS NULL OR status = $3)
                 AND ($4::bigint IS NULL OR created_at_unix_ms >= $4)
                 AND ($5::bigint IS NULL OR created_at_unix_ms <= $5)"#,
        )
        .bind(route)
        .bind(tenant_id)
        .bind(status)
        .bind(from_unix_ms)
        .bind(to_unix_ms)
        .fetch_one(self.db.pool())
        .await
        .map_err(map_db)?;
        let rows = sqlx::query(
            r#"SELECT invocation_id, request_id, route, operation, control_plane_version,
                      route_version, prompt_snapshot, tenant_id, status, error_code,
                      cost_micros, finish_reason, input_tokens, output_tokens, media_units,
                      created_at_unix_ms, finished_at_unix_ms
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

        let invocation_ids: Vec<String> = rows
            .iter()
            .map(|row| row.get::<String, _>("invocation_id"))
            .collect();
        let mut attempts_by_invocation: BTreeMap<String, Vec<AiAttemptView>> = BTreeMap::new();
        if !invocation_ids.is_empty() {
            let attempts = sqlx::query(
                r#"SELECT invocation_id, attempt_index, deployment_id, credential_id,
                          admission_scope, admission_decision, rate_delayed_ms, status,
                          error_code, latency_ms, outcome_unknown
                   FROM forge_ai_attempt
                   WHERE invocation_id = ANY($1)
                   ORDER BY invocation_id, attempt_index"#,
            )
            .bind(&invocation_ids)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
            for attempt in attempts {
                let invocation_id: String = attempt.get("invocation_id");
                attempts_by_invocation
                    .entry(invocation_id)
                    .or_default()
                    .push(AiAttemptView {
                        index: attempt.get::<i32, _>("attempt_index").max(0) as u32,
                        deployment_id: attempt.get("deployment_id"),
                        credential_id: attempt.get("credential_id"),
                        admission_scope: attempt.get("admission_scope"),
                        admission_decision: attempt.get("admission_decision"),
                        rate_delayed_ms: nonneg(attempt.get("rate_delayed_ms")),
                        status: attempt.get("status"),
                        error_code: attempt.get("error_code"),
                        latency_ms: nonneg(attempt.get("latency_ms")),
                        outcome_unknown: attempt.get("outcome_unknown"),
                    });
            }
        }

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let invocation_id: String = row.get("invocation_id");
            let attempts = attempts_by_invocation
                .remove(&invocation_id)
                .unwrap_or_default();
            let status: String = row.get("status");
            let reported = attempts
                .iter()
                .rev()
                .find(|attempt| matches!(attempt.status.as_str(), "ok" | "accepted" | "completed"))
                .or_else(|| attempts.last())
                .cloned();
            let outcome_unknown = attempts.iter().any(|attempt| attempt.outcome_unknown)
                || status == "outcome_unknown";
            let created_at_unix_ms: i64 = row.get("created_at_unix_ms");
            let prompt_snapshot = row
                .get::<Option<serde_json::Value>, _>("prompt_snapshot")
                .and_then(|value| {
                    serde_json::from_value::<forge_model::PromptSnapshot>(value).ok()
                });
            let cost_micros = nonneg(row.get("cost_micros"));
            items.push(AiInvocationView {
                id: invocation_id,
                request_id: row.get("request_id"),
                route: row.get("route"),
                operation: row.get("operation"),
                control_plane_version: nonneg(row.get("control_plane_version")),
                route_version: nonneg(row.get("route_version")),
                prompt_snapshot,
                tenant_id: row.get("tenant_id"),
                status,
                error_code: row.get("error_code"),
                cost_micros,
                finish_reason: row.get("finish_reason"),
                created_at: format_unix_ms_rfc3339(created_at_unix_ms),
                created_at_unix_ms,
                finished_at_unix_ms: row.get("finished_at_unix_ms"),
                deployment_id: reported
                    .as_ref()
                    .map(|attempt| attempt.deployment_id.clone()),
                latency_ms: reported.as_ref().map(|attempt| attempt.latency_ms),
                admission_decision: reported
                    .as_ref()
                    .map(|attempt| attempt.admission_decision.clone()),
                rate_delayed_ms: reported.as_ref().map(|attempt| attempt.rate_delayed_ms),
                outcome_unknown,
                attempts,
                usage: AiInvocationUsage {
                    input_tokens: nonneg(row.get("input_tokens")),
                    output_tokens: nonneg(row.get("output_tokens")),
                    media_units: nonneg(row.get("media_units")),
                    cost_micros,
                },
            });
        }
        Ok((items, nonneg(total)))
    }

    /// One row per budget **policy** (authoritative ceiling), with live window spend
    /// for that policy's tenant scope. Alert only when `alert_threshold_bps` is set.
    pub async fn list_budget_windows(&self) -> StoreResult<Vec<BudgetWindowRow>> {
        let rows = sqlx::query(
            r#"SELECT p.id AS policy_id,
                      p.tenant_id AS policy_tenant_id,
                      p.route AS policy_route,
                      p.budget_micros AS policy_budget_micros,
                      p.alert_threshold_bps,
                      COALESCE(w.spent_micros, 0)::bigint AS spent_micros,
                      COALESCE(w.reserved_micros, 0)::bigint AS reserved_micros
               FROM forge_ai_budget_policy p
               LEFT JOIN forge_ai_budget_window w
                 ON w.tenant_id = COALESCE(p.tenant_id, '')
               ORDER BY p.id"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let budget = row.get::<i64, _>("policy_budget_micros").max(0) as u64;
                let spent = row.get::<i64, _>("spent_micros").max(0) as u64;
                let reserved = row.get::<i64, _>("reserved_micros").max(0) as u64;
                let remaining = budget.saturating_sub(spent.saturating_add(reserved));
                let used_bps = if budget == 0 {
                    0_u64
                } else {
                    ((spent.saturating_add(reserved)) as u128 * 10_000 / budget as u128) as u64
                };
                let policy_id: String = row.get("policy_id");
                let alert_threshold_bps = row.get::<Option<i32>, _>("alert_threshold_bps");
                let alert_hit = alert_threshold_bps
                    .map(|threshold| threshold >= 0 && used_bps >= threshold as u64)
                    .unwrap_or(false);
                BudgetWindowRow {
                    label: policy_id.clone(),
                    policy_id,
                    tenant_id: row.get("policy_tenant_id"),
                    policy_route: row.get("policy_route"),
                    budget_micros: budget,
                    spent_micros: spent,
                    reserved_micros: reserved,
                    remaining_micros: remaining,
                    used_bps,
                    alert_threshold_bps,
                    alert_hit,
                }
            })
            .collect())
    }

    /// Finished-invocation error counts by UTC day.
    /// Errors are terminal statuses the gateway writes on failure paths only.
    async fn error_counts_by_day(
        &self,
        from_day: &str,
        to_day: &str,
    ) -> StoreResult<BTreeMap<String, u64>> {
        let from_ms = parse_day_start_ms(from_day)
            .ok_or_else(|| AiError::invalid_request(format!("invalid from_day `{from_day}`")))?;
        let to_ms = parse_day_end_ms(to_day)
            .ok_or_else(|| AiError::invalid_request(format!("invalid to_day `{to_day}`")))?;
        let rows = sqlx::query(
            r#"SELECT to_char(
                      to_timestamp(created_at_unix_ms/1000.0) AT TIME ZONE 'UTC',
                      'YYYY-MM-DD'
                    ) AS day,
                    COUNT(*)::bigint AS errors
               FROM forge_ai_invocation
               WHERE finished_at_unix_ms IS NOT NULL
                 AND status IN ('failed', 'outcome_unknown')
                 AND created_at_unix_ms >= $1
                 AND created_at_unix_ms <= $2
               GROUP BY 1"#,
        )
        .bind(from_ms)
        .bind(to_ms)
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        let mut out = BTreeMap::new();
        for row in rows {
            let day: String = row.get("day");
            out.insert(day, row.get::<i64, _>("errors").max(0) as u64);
        }
        Ok(out)
    }

    fn summarize_window_from_days(
        from_day: &str,
        to_day: &str,
        by_day: &BTreeMap<String, AiUsageBucket>,
        errors_by_day: &BTreeMap<String, u64>,
        source: AiUsageSource,
    ) -> CostWindow {
        let mut invocations = 0_u64;
        let mut input_tokens = 0_u64;
        let mut output_tokens = 0_u64;
        let mut cost_micros = 0_u64;
        let mut media_units = 0_u64;
        let mut errors = 0_u64;
        let mut day = from_day.to_string();
        loop {
            if let Some(row) = by_day.get(&day) {
                invocations = invocations.saturating_add(row.invocations);
                input_tokens = input_tokens.saturating_add(row.input_tokens);
                output_tokens = output_tokens.saturating_add(row.output_tokens);
                cost_micros = cost_micros.saturating_add(row.cost_micros);
                media_units = media_units.saturating_add(row.media_units);
            }
            errors = errors.saturating_add(*errors_by_day.get(&day).unwrap_or(&0));
            if day.as_str() >= to_day {
                break;
            }
            day = match shift_utc_day(&day, 1) {
                Some(next) => next,
                None => break,
            };
        }
        CostWindow {
            from_day: from_day.to_string(),
            to_day: to_day.to_string(),
            invocations,
            errors,
            error_bps: if invocations == 0 {
                0
            } else {
                (errors as u128 * 10_000 / invocations as u128) as u64
            },
            cost_micros,
            input_tokens,
            output_tokens,
            media_units,
            source,
        }
    }

    /// Operator cost snapshots: closed days via daily rollup (fallback ledger),
    /// today via invocation ledger — same split as `list_usage`.
    pub async fn cost_windows(&self) -> StoreResult<CostWindows> {
        let today = utc_today_yyyy_mm_dd();
        let d7 = shift_utc_day(&today, -6).unwrap_or_else(|| today.clone());
        let d30 = shift_utc_day(&today, -29).unwrap_or_else(|| today.clone());
        let mtd = month_start_day(&today).unwrap_or_else(|| today.clone());
        let span_from = [&d30, &mtd, &d7, &today]
            .into_iter()
            .min()
            .map(|s| (*s).clone())
            .unwrap_or_else(|| today.clone());

        let (items, source) = self
            .list_usage(
                None,
                None,
                "day",
                Some(span_from.as_str()),
                Some(today.as_str()),
            )
            .await?;
        let mut by_day: BTreeMap<String, AiUsageBucket> = BTreeMap::new();
        for item in items {
            let Some(day) = item.bucket.clone() else {
                continue;
            };
            let entry = by_day.entry(day).or_insert_with(|| AiUsageBucket {
                bucket: item.bucket.clone(),
                group_by: item.group_by.clone(),
                invocations: 0,
                input_tokens: 0,
                output_tokens: 0,
                cost_micros: 0,
                media_units: 0,
            });
            entry.invocations = entry.invocations.saturating_add(item.invocations);
            entry.input_tokens = entry.input_tokens.saturating_add(item.input_tokens);
            entry.output_tokens = entry.output_tokens.saturating_add(item.output_tokens);
            entry.cost_micros = entry.cost_micros.saturating_add(item.cost_micros);
            entry.media_units = entry.media_units.saturating_add(item.media_units);
        }
        let errors_by_day = self
            .error_counts_by_day(span_from.as_str(), today.as_str())
            .await?;

        Ok(CostWindows {
            today: Self::summarize_window_from_days(
                &today,
                &today,
                &by_day,
                &errors_by_day,
                source,
            ),
            d7: Self::summarize_window_from_days(&d7, &today, &by_day, &errors_by_day, source),
            d30: Self::summarize_window_from_days(&d30, &today, &by_day, &errors_by_day, source),
            mtd: Self::summarize_window_from_days(&mtd, &today, &by_day, &errors_by_day, source),
        })
    }

    pub async fn list_usage(
        &self,
        route: Option<&str>,
        tenant_id: Option<&str>,
        group_by: &str,
        from_day: Option<&str>,
        to_day: Option<&str>,
    ) -> StoreResult<(Vec<AiUsageBucket>, AiUsageSource)> {
        let today = utc_today_yyyy_mm_dd();
        let yesterday = previous_utc_day(&today).unwrap_or_else(|| today.clone());
        let tenant_key = tenant_id.map(|t| tenant_key(Some(t)));

        let closed_to = match to_day {
            Some(t) if t < today.as_str() => t.to_string(),
            _ => yesterday.clone(),
        };
        let include_closed = from_day
            .map(|f| f.as_bytes() <= closed_to.as_bytes())
            .unwrap_or(true)
            && closed_to.as_str() < today.as_str();
        let include_live = to_day
            .map(|t| t.as_bytes() >= today.as_bytes())
            .unwrap_or(true)
            && from_day
                .map(|f| f.as_bytes() <= today.as_bytes())
                .unwrap_or(true);

        let mut closed = Vec::new();
        let mut closed_from_invocation = false;
        if include_closed {
            closed = self
                .aggregate_usage_daily(
                    route,
                    tenant_key.as_deref(),
                    group_by,
                    from_day,
                    Some(closed_to.as_str()),
                )
                .await?;
            // Before rollup runs (or when the job is down), closed days must not go blank.
            if closed.is_empty() {
                closed = self
                    .aggregate_usage_invocations(
                        route,
                        tenant_id,
                        group_by,
                        from_day,
                        Some(closed_to.as_str()),
                    )
                    .await?;
                closed_from_invocation = true;
            }
        }
        let mut live = Vec::new();
        if include_live {
            live = self
                .aggregate_usage_invocations(
                    route,
                    tenant_id,
                    group_by,
                    Some(today.as_str()),
                    Some(today.as_str()),
                )
                .await?;
        }

        let source = match (closed.is_empty(), live.is_empty(), closed_from_invocation) {
            (false, false, _) => AiUsageSource::Mixed,
            (false, true, true) => AiUsageSource::Invocation,
            (false, true, false) => AiUsageSource::DailyRollup,
            (true, false, _) => AiUsageSource::Invocation,
            (true, true, _) => {
                if include_closed && !include_live && !closed_from_invocation {
                    AiUsageSource::DailyRollup
                } else if include_live && !include_closed {
                    AiUsageSource::Invocation
                } else if closed_from_invocation {
                    AiUsageSource::Invocation
                } else {
                    AiUsageSource::Mixed
                }
            }
        };

        Ok((merge_usage_buckets(closed, live), source))
    }

    async fn aggregate_usage_daily(
        &self,
        route: Option<&str>,
        tenant_key: Option<&str>,
        group_by: &str,
        from_day: Option<&str>,
        to_day: Option<&str>,
    ) -> StoreResult<Vec<AiUsageBucket>> {
        let key_expr = match group_by {
            "route" => "d.route",
            "model" => "d.deployment_id",
            "provider" => {
                "COALESCE((SELECT m.connection_id FROM forge_ai_model_deployment m WHERE m.id = d.deployment_id), d.deployment_id)"
            }
            _ => "d.day::text",
        };
        let sql = format!(
            r#"SELECT {key_expr} AS bucket,
                      COALESCE(SUM(d.invocations),0)::bigint AS invocations,
                      COALESCE(SUM(d.input_tokens),0)::bigint AS input_tokens,
                      COALESCE(SUM(d.output_tokens),0)::bigint AS output_tokens,
                      COALESCE(SUM(d.cost_micros),0)::bigint AS cost_micros,
                      COALESCE(SUM(d.media_units),0)::bigint AS media_units
               FROM forge_ai_usage_daily d
               WHERE ($1::text IS NULL OR d.route = $1)
                 AND ($2::text IS NULL OR d.tenant_key = $2)
                 AND ($3::text IS NULL OR d.day >= $3::date)
                 AND ($4::text IS NULL OR d.day <= $4::date)
               GROUP BY 1
               ORDER BY 1 DESC
               LIMIT 500"#
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(route)
            .bind(tenant_key)
            .bind(from_day)
            .bind(to_day)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        Ok(rows
            .into_iter()
            .map(|row| AiUsageBucket {
                bucket: row.get("bucket"),
                group_by: group_by.to_string(),
                invocations: nonneg(row.get("invocations")),
                input_tokens: nonneg(row.get("input_tokens")),
                output_tokens: nonneg(row.get("output_tokens")),
                cost_micros: nonneg(row.get("cost_micros")),
                media_units: nonneg(row.get("media_units")),
            })
            .collect())
    }

    async fn aggregate_usage_invocations(
        &self,
        route: Option<&str>,
        tenant_id: Option<&str>,
        group_by: &str,
        from_day: Option<&str>,
        to_day: Option<&str>,
    ) -> StoreResult<Vec<AiUsageBucket>> {
        // Prefer a successful/accepted attempt; otherwise the latest attempt; '' if none.
        let attributed_deployment = "COALESCE((
                SELECT a.deployment_id
                FROM forge_ai_attempt a
                WHERE a.invocation_id = i.invocation_id
                ORDER BY
                  CASE WHEN a.status IN ('ok', 'accepted', 'completed') THEN 0 ELSE 1 END,
                  a.attempt_index DESC
                LIMIT 1
            ), '')";
        let key_expr = match group_by {
            "route" => "i.route".to_string(),
            "model" => attributed_deployment.to_string(),
            "provider" => format!(
                "COALESCE((
                    SELECT m.connection_id
                    FROM forge_ai_model_deployment m
                    WHERE m.id = ({attributed_deployment})
                ), ({attributed_deployment}))"
            ),
            _ => "to_char(to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC', 'YYYY-MM-DD')"
                .to_string(),
        };
        let sql = format!(
            r#"SELECT {key_expr} AS bucket,
                      COUNT(*)::bigint AS invocations,
                      COALESCE(SUM(i.input_tokens),0)::bigint AS input_tokens,
                      COALESCE(SUM(i.output_tokens),0)::bigint AS output_tokens,
                      COALESCE(SUM(i.cost_micros),0)::bigint AS cost_micros,
                      COALESCE(SUM(i.media_units),0)::bigint AS media_units
               FROM forge_ai_invocation i
               WHERE i.finished_at_unix_ms IS NOT NULL
                 AND ($1::text IS NULL OR i.route = $1)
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
            .map(|row| AiUsageBucket {
                bucket: row.get("bucket"),
                group_by: group_by.to_string(),
                invocations: nonneg(row.get("invocations")),
                input_tokens: nonneg(row.get("input_tokens")),
                output_tokens: nonneg(row.get("output_tokens")),
                cost_micros: nonneg(row.get("cost_micros")),
                media_units: nonneg(row.get("media_units")),
            })
            .collect())
    }

    /// Idempotent closed-day rollup into `forge_ai_usage_daily` through `through_day` (inclusive).
    ///
    /// Recomputes from `max(existing daily day) - 1` (or epoch on first run) through `through_day`
    /// so late finishes are corrected without rescanning the full history every night.
    pub async fn rollup_usage_daily(&self, through_day: &str) -> StoreResult<u64> {
        let result = sqlx::query(
            r#"
            INSERT INTO forge_ai_usage_daily AS d
                (day, tenant_key, route, deployment_id, invocations, input_tokens, output_tokens, cost_micros, media_units)
            SELECT
                (to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC')::date AS day,
                COALESCE(i.tenant_id, '') AS tenant_key,
                i.route,
                COALESCE(a.deployment_id, ''),
                COUNT(*)::bigint,
                COALESCE(SUM(i.input_tokens),0)::bigint,
                COALESCE(SUM(i.output_tokens),0)::bigint,
                COALESCE(SUM(i.cost_micros),0)::bigint,
                COALESCE(SUM(i.media_units),0)::bigint
            FROM forge_ai_invocation i
            LEFT JOIN LATERAL (
                SELECT deployment_id
                FROM forge_ai_attempt a
                WHERE a.invocation_id = i.invocation_id
                ORDER BY
                  CASE WHEN a.status IN ('ok', 'accepted', 'completed') THEN 0 ELSE 1 END,
                  a.attempt_index DESC
                LIMIT 1
            ) a ON true
            WHERE i.finished_at_unix_ms IS NOT NULL
              AND (to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC')::date <= $1::date
              AND (to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC')::date
                    < (CURRENT_TIMESTAMP AT TIME ZONE 'UTC')::date
              AND (to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC')::date
                    >= COALESCE(
                         (SELECT MAX(day) - 1 FROM forge_ai_usage_daily),
                         DATE '1970-01-01'
                       )
            GROUP BY 1, 2, 3, 4
            ON CONFLICT (day, tenant_key, route, deployment_id) DO UPDATE SET
                invocations = EXCLUDED.invocations,
                input_tokens = EXCLUDED.input_tokens,
                output_tokens = EXCLUDED.output_tokens,
                cost_micros = EXCLUDED.cost_micros,
                media_units = EXCLUDED.media_units
            "#,
        )
        .bind(through_day)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(result.rows_affected())
    }
}

fn merge_usage_buckets(closed: Vec<AiUsageBucket>, live: Vec<AiUsageBucket>) -> Vec<AiUsageBucket> {
    let mut by_bucket: BTreeMap<String, AiUsageBucket> = BTreeMap::new();
    for row in closed.into_iter().chain(live) {
        let key = row.bucket.clone().unwrap_or_default();
        if let Some(existing) = by_bucket.get_mut(&key) {
            existing.invocations = existing.invocations.saturating_add(row.invocations);
            existing.input_tokens = existing.input_tokens.saturating_add(row.input_tokens);
            existing.output_tokens = existing.output_tokens.saturating_add(row.output_tokens);
            existing.cost_micros = existing.cost_micros.saturating_add(row.cost_micros);
            existing.media_units = existing.media_units.saturating_add(row.media_units);
        } else {
            by_bucket.insert(key, row);
        }
    }
    let mut merged: Vec<AiUsageBucket> = by_bucket.into_values().collect();
    merged.sort_by(|a, b| b.bucket.cmp(&a.bucket));
    merged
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
            // First terminal write wins — `accepted` may be revised when a media job settles.
            sqlx::query(
                r#"UPDATE forge_ai_invocation
                   SET status=$2, error_code=$3, cost_micros=$4, finish_reason=$5,
                       finished_at_unix_ms=$6,
                       input_tokens=$7, output_tokens=$8, media_units=$9
                   WHERE invocation_id=$1
                     AND (finished_at_unix_ms IS NULL OR status = 'accepted')"#,
            )
            .bind(&finish.invocation_id)
            .bind(&finish.status)
            .bind(&finish.error_code)
            .bind(finish.cost_micros as i64)
            .bind(&finish.finish_reason)
            .bind(now_unix_ms())
            .bind(finish.input_tokens as i64)
            .bind(finish.output_tokens as i64)
            .bind(finish.media_units as i64)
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
                r#"SELECT invocation_id, status, error_code, cost_micros, finish_reason,
                          input_tokens, output_tokens, media_units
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
                input_tokens: row.get::<i64, _>("input_tokens") as u64,
                output_tokens: row.get::<i64, _>("output_tokens") as u64,
                media_units: row.get::<i64, _>("media_units") as u64,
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
                   finished_at_unix_ms=$6,
                   input_tokens=$7, output_tokens=$8, media_units=$9
               WHERE invocation_id=$1"#,
        )
        .bind(&finish.invocation_id)
        .bind(&finish.status)
        .bind(&finish.error_code)
        .bind(finish.cost_micros as i64)
        .bind(&finish.finish_reason)
        .bind(now_unix_ms())
        .bind(finish.input_tokens as i64)
        .bind(finish.output_tokens as i64)
        .bind(finish.media_units as i64)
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
