//! PostgreSQL control-plane / ledger stores.
#![cfg(feature = "postgres")]

use std::collections::BTreeMap;

use forge_budget::{
    compute_status, window_start_unix_ms, BudgetAlertRecord, BudgetDeny, BudgetLease, BudgetLedger,
    BudgetLedgerError, BudgetPolicyRecord, BudgetState, BudgetStatusView, BudgetWindow,
    ReserveOutcome, ReserveRequest, DEFAULT_RESERVATION_TTL_MS,
};
use forge_data_postgres::PgDatabase;
use forge_model::{
    AdmissionPolicyRecord, AttemptRecord, ControlPlaneCandidate, InvocationFinish, InvocationSink,
    InvocationStart, MediaJobSink, ModelDeployment, PromptDefinition, PromptFragment, PromptRecord,
    PromptStatus, PromptStore, PromptVariable, PromptVersion, ProviderConnection,
    ProviderCredential, RateLimitPolicy, RouteDefinition, RouteTarget, SnapshotStore,
};
use forge_module_ai_api::{
    error_codes, AiError, BillingScheme, MediaJobHandle, MediaJobState, MediaJobStatus, RouteKey,
};
use serde_json::Value;
use sqlx::{Postgres, Row, Transaction};

use crate::admin_plane::{PromptAdminRecord, PromptVersionView};
use crate::day::{
    month_start_day, parse_day_end_ms, parse_day_start_ms, previous_utc_day, shift_utc_day,
    utc_today_yyyy_mm_dd,
};
use crate::overview::{CostWindow, CostWindows};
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

#[derive(Default, Clone, Copy)]
struct UsageDayTotals {
    invocations: u64,
    input_tokens: u64,
    output_tokens: u64,
    cost_micros: u64,
    media_units: u64,
}

fn json_u64(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Number(n)) => n
            .as_u64()
            .or_else(|| n.as_i64().map(|v| v.max(0) as u64))
            .unwrap_or(0),
        _ => 0,
    }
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
        // One owner, one baseline. Skip DDL when the host migration already
        // applied it; test/tooling databases create the same baseline here.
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
        if route.display_name.trim().is_empty() {
            return Err(AiError::invalid_request("display_name is required"));
        }
        let version = match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_route
                       (route_key, tenant_id, display_name, operation, requirements, params,
                        prompt_binding, admission_policy_id, budget_policy_id, version)
                       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,1)
                       ON CONFLICT (route_key, tenant_id) DO UPDATE SET
                         display_name=EXCLUDED.display_name,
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
                .bind(&route.display_name)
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
                       SET display_name=$3, operation=$4, requirements=$5, params=$6,
                           prompt_binding=$7, admission_policy_id=$8, budget_policy_id=$9,
                           version=version+1
                       WHERE route_key=$1 AND tenant_id=$2 AND version=$10"#,
                )
                .bind(route.key.as_str())
                .bind(&tenant)
                .bind(&route.display_name)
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

        let mut tx = self.db.pool().begin().await.map_err(map_db)?;
        sqlx::query("DELETE FROM forge_ai_route_target WHERE route_key=$1 AND tenant_id=$2")
            .bind(route.key.as_str())
            .bind(&tenant)
            .execute(&mut *tx)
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
            .execute(&mut *tx)
            .await
            .map_err(map_db)?;
        }
        tx.commit().await.map_err(map_db)?;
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
        let thresholds = serde_json::to_value(&record.alert_thresholds_bps)
            .unwrap_or_else(|_| Value::Array(Vec::new()));
        let now = now_unix_ms();
        match expected_version {
            None => {
                let row = sqlx::query(
                    r#"INSERT INTO forge_ai_budget_policy
                       (id, version, name, tenant_id, route, description, budget_window,
                        budget_micros, hard_stop, alert_thresholds_bps, status,
                        created_at_unix_ms, updated_at_unix_ms)
                       VALUES ($1,1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$11)
                       ON CONFLICT (id) DO UPDATE SET
                         name=EXCLUDED.name,
                         tenant_id=EXCLUDED.tenant_id,
                         route=EXCLUDED.route,
                         description=EXCLUDED.description,
                         budget_window=EXCLUDED.budget_window,
                         budget_micros=EXCLUDED.budget_micros,
                         hard_stop=EXCLUDED.hard_stop,
                         alert_thresholds_bps=EXCLUDED.alert_thresholds_bps,
                         status=EXCLUDED.status,
                         updated_at_unix_ms=EXCLUDED.updated_at_unix_ms,
                         version=forge_ai_budget_policy.version+1
                       RETURNING version"#,
                )
                .bind(&record.id)
                .bind(record.name.trim())
                .bind(&record.scope.tenant_id)
                .bind(&record.scope.route)
                .bind(&record.description)
                .bind(record.budget_window.as_str())
                .bind(record.limit_micros as i64)
                .bind(record.hard_stop)
                .bind(&thresholds)
                .bind(record.status.as_str())
                .bind(now)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_db)?;
                Ok(row.get::<i64, _>("version") as u64)
            }
            Some(v) => {
                let res = sqlx::query(
                    r#"UPDATE forge_ai_budget_policy
                       SET name=$2, tenant_id=$3, route=$4, description=$5,
                           budget_window=$6, budget_micros=$7, hard_stop=$8,
                           alert_thresholds_bps=$9, status=$10, updated_at_unix_ms=$11,
                           version=version+1
                       WHERE id=$1 AND version=$12"#,
                )
                .bind(&record.id)
                .bind(record.name.trim())
                .bind(&record.scope.tenant_id)
                .bind(&record.scope.route)
                .bind(&record.description)
                .bind(record.budget_window.as_str())
                .bind(record.limit_micros as i64)
                .bind(record.hard_stop)
                .bind(&thresholds)
                .bind(record.status.as_str())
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

    pub async fn upsert_prompt_header(
        &self,
        prompt_key: &str,
        display_name: &str,
        variables: &[PromptVariable],
    ) -> StoreResult<()> {
        if display_name.trim().is_empty() {
            return Err(AiError::invalid_request("display_name is required"));
        }
        let variables =
            serde_json::to_value(variables).map_err(|e| AiError::invalid_request(e.to_string()))?;
        sqlx::query(
            r#"INSERT INTO forge_ai_prompt (prompt_key, display_name, variables, version)
               VALUES ($1,$2,$3,1)
               ON CONFLICT (prompt_key) DO UPDATE SET
                 display_name = EXCLUDED.display_name,
                 variables = EXCLUDED.variables"#,
        )
        .bind(prompt_key)
        .bind(display_name)
        .bind(variables)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(())
    }

    /// Insert or update a draft version. Published/archived versions are
    /// immutable: the `WHERE` clause makes a conflicting update affect no row
    /// and the caller fails closed.
    pub async fn upsert_prompt_draft(
        &self,
        prompt_key: &str,
        version_id: &str,
        messages: Value,
        content_hash: &str,
        created_by: &str,
    ) -> StoreResult<()> {
        let res = sqlx::query(
            r#"INSERT INTO forge_ai_prompt_version
               (prompt_key, version_id, status, messages, fragments, content_hash, created_by)
               VALUES ($1,$2,'draft',$3,'[]'::jsonb,$4,$5)
               ON CONFLICT (prompt_key, version_id) DO UPDATE SET
                 messages = EXCLUDED.messages,
                 content_hash = EXCLUDED.content_hash
               WHERE forge_ai_prompt_version.status = 'draft'"#,
        )
        .bind(prompt_key)
        .bind(version_id)
        .bind(messages)
        .bind(content_hash)
        .bind(created_by)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        if res.rows_affected() == 0 {
            return Err(AiError::invalid_request(format!(
                "prompt version `{prompt_key}@{version_id}` is not a draft"
            )));
        }
        Ok(())
    }

    /// Seed/bootstrap insert: keeps the first row for a version id.
    pub async fn insert_prompt_version(
        &self,
        prompt_key: &str,
        version_id: &str,
        status: &str,
        messages: Value,
        content_hash: &str,
        created_by: &str,
    ) -> StoreResult<()> {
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
        content_hash: &str,
    ) -> StoreResult<()> {
        let res = sqlx::query(
            r#"UPDATE forge_ai_prompt_version
               SET status='published', published_at_unix_ms=$3, content_hash=$4
               WHERE prompt_key=$1 AND version_id=$2 AND status='draft'"#,
        )
        .bind(prompt_key)
        .bind(version_id)
        .bind(now_unix_ms())
        .bind(content_hash)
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
            r#"SELECT route_key, tenant_id, display_name, operation, requirements, params,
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
            let display_name: String = row.get("display_name");
            let def = RouteDefinition {
                key: RouteKey::parse(&route_key)
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                display_name,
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
            r#"SELECT id, version, name, tenant_id, route, description, budget_window,
                      budget_micros, hard_stop, alert_thresholds_bps, status,
                      created_at_unix_ms, updated_at_unix_ms
               FROM forge_ai_budget_policy"#,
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
                    name: row.get("name"),
                    scope: forge_budget::BudgetScope {
                        tenant_id: row.get("tenant_id"),
                        route: row.get("route"),
                    },
                    budget_window: BudgetWindow::parse(
                        row.get::<String, _>("budget_window").as_str(),
                    )
                    .unwrap_or_default(),
                    limit_micros: row.get::<i64, _>("budget_micros").max(0) as u64,
                    hard_stop: row.get("hard_stop"),
                    alert_thresholds_bps: thresholds_from_value(row.get("alert_thresholds_bps")),
                    status: BudgetState::parse(row.get::<String, _>("status").as_str())
                        .unwrap_or_default(),
                    description: row.get("description"),
                    created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms").max(0) as u64,
                    updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms").max(0) as u64,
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

    pub async fn delete_prompt(&self, prompt_key: &str) -> StoreResult<()> {
        sqlx::query("DELETE FROM forge_ai_prompt_version WHERE prompt_key=$1")
            .bind(prompt_key)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        sqlx::query("DELETE FROM forge_ai_prompt WHERE prompt_key=$1")
            .bind(prompt_key)
            .execute(self.db.pool())
            .await
            .map_err(map_db)?;
        Ok(())
    }

    pub async fn load_resource_versions(
        &self,
    ) -> StoreResult<(BTreeMap<String, u64>, BTreeMap<String, u64>)> {
        let mut connections = BTreeMap::new();
        let conn_rows = sqlx::query("SELECT id, version FROM forge_ai_provider_connection")
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        for row in conn_rows {
            connections.insert(
                row.get::<String, _>("id"),
                row.get::<i64, _>("version") as u64,
            );
        }
        let mut deployments = BTreeMap::new();
        let dep_rows = sqlx::query("SELECT id, version FROM forge_ai_model_deployment")
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        for row in dep_rows {
            deployments.insert(
                row.get::<String, _>("id"),
                row.get::<i64, _>("version") as u64,
            );
        }
        Ok((connections, deployments))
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
        let prompt_rows = sqlx::query(
            "SELECT prompt_key, display_name, active_version, variables FROM forge_ai_prompt",
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        let mut out = BTreeMap::new();
        for row in prompt_rows {
            let key: String = row.get("prompt_key");
            let display_name: String = row.get("display_name");
            let variables: Vec<PromptVariable> =
                serde_json::from_value(row.get("variables")).unwrap_or_default();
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
                    key: key.clone(),
                    display_name,
                    active_version: row.get("active_version"),
                    variables,
                    versions,
                },
            );
        }
        Ok(out)
    }

    /// Hydrate the gateway [`PromptStore`] from durable prompt tables.
    pub async fn load_prompt_store(&self) -> StoreResult<PromptStore> {
        let rows = sqlx::query(
            r#"SELECT prompt_key, locale, variables, output_schema, active_version
               FROM forge_ai_prompt"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        let mut store = PromptStore::new();
        for row in rows {
            let key: String = row.get("prompt_key");
            let locale: Option<String> = row.try_get("locale").unwrap_or(None);
            let variables: Vec<PromptVariable> =
                serde_json::from_value(row.get("variables")).unwrap_or_default();
            let output_schema: Option<Value> = row.try_get("output_schema").unwrap_or(None);
            let active_version: Option<String> = row.get("active_version");
            store.upsert_definition(PromptDefinition {
                key: key.clone(),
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
        operation: Option<&str>,
        from_unix_ms: Option<i64>,
        to_unix_ms: Option<i64>,
        limit: i64,
        offset: i64,
    ) -> StoreResult<(Vec<Value>, i64)> {
        let limit = limit.clamp(1, 500);
        let offset = offset.max(0);
        let (total,): (i64,) = sqlx::query_as(
            r#"SELECT COUNT(*)::bigint
               FROM forge_ai_invocation
               WHERE ($1::text IS NULL OR route = $1)
                 AND ($2::text IS NULL OR tenant_id = $2)
                 AND ($3::text IS NULL OR status = $3)
                 AND ($4::text IS NULL OR operation = $4)
                 AND ($5::bigint IS NULL OR created_at_unix_ms >= $5)
                 AND ($6::bigint IS NULL OR created_at_unix_ms <= $6)"#,
        )
        .bind(route)
        .bind(tenant_id)
        .bind(status)
        .bind(operation)
        .bind(from_unix_ms)
        .bind(to_unix_ms)
        .fetch_one(self.db.pool())
        .await
        .map_err(map_db)?;
        let rows = sqlx::query(
            r#"SELECT invocation_id, request_id, route, operation, control_plane_version,
                      route_version, prompt_snapshot, tenant_id, status, error_code,
                      cost_micros, finish_reason, input_tokens, output_tokens, media_units,
                      created_at_unix_ms, finished_at_unix_ms,
                      to_char(to_timestamp(created_at_unix_ms/1000.0) AT TIME ZONE 'UTC',
                              'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS created_at
               FROM forge_ai_invocation
               WHERE ($1::text IS NULL OR route = $1)
                 AND ($2::text IS NULL OR tenant_id = $2)
                 AND ($3::text IS NULL OR status = $3)
                 AND ($4::text IS NULL OR operation = $4)
                 AND ($5::bigint IS NULL OR created_at_unix_ms >= $5)
                 AND ($6::bigint IS NULL OR created_at_unix_ms <= $6)
               ORDER BY created_at_unix_ms DESC
               LIMIT $7 OFFSET $8"#,
        )
        .bind(route)
        .bind(tenant_id)
        .bind(status)
        .bind(operation)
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
            // Prefer the terminal success attempt (ok/accepted/completed); else latest.
            let reported = attempt_items
                .iter()
                .rev()
                .find(|a| {
                    matches!(
                        a.get("status").and_then(|v| v.as_str()),
                        Some("ok" | "accepted" | "completed")
                    )
                })
                .or_else(|| attempt_items.last())
                .cloned();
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
                "created_at": row.get::<Option<String>, _>("created_at").unwrap_or_default(),
                "created_at_unix_ms": row.get::<i64, _>("created_at_unix_ms"),
                "finished_at_unix_ms": row.get::<Option<i64>, _>("finished_at_unix_ms"),
                "deployment_id": reported.as_ref().and_then(|p| p.get("deployment_id").cloned()),
                "latency_ms": reported.as_ref().and_then(|p| p.get("latency_ms").cloned()),
                "admission_decision": reported.as_ref().and_then(|p| p.get("admission_decision").cloned()),
                "rate_delayed_ms": reported.as_ref().and_then(|p| p.get("rate_delayed_ms").cloned()),
                "outcome_unknown": attempt_items.iter().any(|a| a.get("outcome_unknown").and_then(|v| v.as_bool()).unwrap_or(false))
                    || row.get::<String, _>("status") == "outcome_unknown",
                "attempts": attempt_items,
                "usage": {
                    "input_tokens": row.get::<i64, _>("input_tokens"),
                    "output_tokens": row.get::<i64, _>("output_tokens"),
                    "media_units": row.get::<i64, _>("media_units"),
                    "cost_micros": row.get::<i64, _>("cost_micros"),
                },
            }));
        }
        Ok((items, total))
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
        by_day: &BTreeMap<String, UsageDayTotals>,
        errors_by_day: &BTreeMap<String, u64>,
        source: &'static str,
    ) -> CostWindow {
        let mut totals = UsageDayTotals::default();
        let mut errors = 0_u64;
        let mut day = from_day.to_string();
        loop {
            if let Some(row) = by_day.get(&day) {
                totals.invocations = totals.invocations.saturating_add(row.invocations);
                totals.input_tokens = totals.input_tokens.saturating_add(row.input_tokens);
                totals.output_tokens = totals.output_tokens.saturating_add(row.output_tokens);
                totals.cost_micros = totals.cost_micros.saturating_add(row.cost_micros);
                totals.media_units = totals.media_units.saturating_add(row.media_units);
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
        let invocations = totals.invocations;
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
            cost_micros: totals.cost_micros,
            input_tokens: totals.input_tokens,
            output_tokens: totals.output_tokens,
            media_units: totals.media_units,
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
        let mut by_day: BTreeMap<String, UsageDayTotals> = BTreeMap::new();
        for item in items {
            let day = item
                .get("bucket")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if day.is_empty() {
                continue;
            }
            let entry = by_day.entry(day).or_default();
            entry.invocations = entry
                .invocations
                .saturating_add(json_u64(item.get("invocations")));
            entry.input_tokens = entry
                .input_tokens
                .saturating_add(json_u64(item.get("input_tokens")));
            entry.output_tokens = entry
                .output_tokens
                .saturating_add(json_u64(item.get("output_tokens")));
            entry.cost_micros = entry
                .cost_micros
                .saturating_add(json_u64(item.get("cost_micros")));
            entry.media_units = entry
                .media_units
                .saturating_add(json_u64(item.get("media_units")));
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
    ) -> StoreResult<(Vec<Value>, &'static str)> {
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
            (false, false, _) => "mixed",
            (false, true, true) => "invocation",
            (false, true, false) => "daily_rollup",
            (true, false, _) => "invocation",
            (true, true, _) => {
                if include_closed && !include_live && !closed_from_invocation {
                    "daily_rollup"
                } else if (include_live && !include_closed) || closed_from_invocation {
                    "invocation"
                } else {
                    "mixed"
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
    ) -> StoreResult<Vec<Value>> {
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
                      COALESCE(SUM(d.errors),0)::bigint AS errors,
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
            .map(|row| {
                serde_json::json!({
                    "bucket": row.get::<Option<String>, _>("bucket"),
                    "group_by": group_by,
                    "invocations": row.get::<i64, _>("invocations"),
                    "errors": row.get::<i64, _>("errors"),
                    "input_tokens": row.get::<i64, _>("input_tokens"),
                    "output_tokens": row.get::<i64, _>("output_tokens"),
                    "cost_micros": row.get::<i64, _>("cost_micros"),
                    "media_units": row.get::<i64, _>("media_units"),
                })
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
    ) -> StoreResult<Vec<Value>> {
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
                      COUNT(*) FILTER (
                        WHERE i.status IN ('failed', 'outcome_unknown')
                      )::bigint AS errors,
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
            .map(|row| {
                serde_json::json!({
                    "bucket": row.get::<Option<String>, _>("bucket"),
                    "group_by": group_by,
                    "invocations": row.get::<i64, _>("invocations"),
                    "errors": row.get::<i64, _>("errors"),
                    "input_tokens": row.get::<i64, _>("input_tokens"),
                    "output_tokens": row.get::<i64, _>("output_tokens"),
                    "cost_micros": row.get::<i64, _>("cost_micros"),
                    "media_units": row.get::<i64, _>("media_units"),
                })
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
                (day, tenant_key, route, deployment_id, invocations, errors, input_tokens, output_tokens, cost_micros, media_units)
            SELECT
                (to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC')::date AS day,
                COALESCE(i.tenant_id, '') AS tenant_key,
                i.route,
                COALESCE(a.deployment_id, ''),
                COUNT(*)::bigint,
                COUNT(*) FILTER (
                  WHERE i.status IN ('failed', 'outcome_unknown')
                )::bigint,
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
                errors = EXCLUDED.errors,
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

fn merge_usage_buckets(closed: Vec<Value>, live: Vec<Value>) -> Vec<Value> {
    let mut by_bucket: BTreeMap<String, Value> = BTreeMap::new();
    for row in closed.into_iter().chain(live) {
        let key = row
            .get("bucket")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(existing) = by_bucket.get_mut(&key) {
            for field in [
                "invocations",
                "errors",
                "input_tokens",
                "output_tokens",
                "cost_micros",
                "media_units",
            ] {
                let a = existing.get(field).and_then(|v| v.as_i64()).unwrap_or(0);
                let b = row.get(field).and_then(|v| v.as_i64()).unwrap_or(0);
                existing[field] = serde_json::json!(a.saturating_add(b));
            }
        } else {
            by_bucket.insert(key, row);
        }
    }
    let mut merged: Vec<Value> = by_bucket.into_values().collect();
    merged.sort_by(|a, b| {
        let ab = a.get("bucket").and_then(|v| v.as_str()).unwrap_or_default();
        let bb = b.get("bucket").and_then(|v| v.as_str()).unwrap_or_default();
        bb.cmp(ab)
    });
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
}

impl BudgetLedger for PgBudgetLedger {
    fn reserve(&self, request: ReserveRequest<'_>) -> Result<ReserveOutcome, BudgetLedgerError> {
        let pool = self.db.pool().clone();
        let policy_id = request.policy.id.clone();
        let request_id = request.request_id.to_string();
        let estimated_micros = request.estimated_micros;
        let now_u64 = request.now_unix_ms;
        futures_executor_block_on(async move {
            let estimated = estimated_micros as i64;
            let now = now_u64 as i64;
            let mut tx = pool.begin().await.map_err(ledger_db)?;

            let Some(policy) = sqlx::query(
                r#"SELECT budget_window, budget_micros, hard_stop, alert_thresholds_bps, status
                   FROM forge_ai_budget_policy WHERE id=$1 FOR UPDATE"#,
            )
            .bind(&policy_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ledger_db)?
            else {
                return Err(BudgetLedgerError::Backend(format!(
                    "budget policy `{policy_id}` not found"
                )));
            };

            let window = BudgetWindow::parse(policy.get::<String, _>("budget_window").as_str())
                .unwrap_or_default();
            let limit_micros = policy.get::<i64, _>("budget_micros").max(0) as u64;
            let hard_stop = policy.get::<bool, _>("hard_stop");
            let thresholds = thresholds_from_value(policy.get("alert_thresholds_bps"));
            let window_start = window_start_unix_ms(window, now_u64) as i64;

            if policy.get::<String, _>("status") != "active" {
                tx.commit().await.map_err(ledger_db)?;
                return Ok(ReserveOutcome::Denied(BudgetDeny {
                    policy_id,
                    window_start_unix_ms: window_start.max(0) as u64,
                    limit_micros,
                    spent_micros: 0,
                    reserved_micros: 0,
                    estimated_micros,
                }));
            }

            let existing = sqlx::query(
                r#"SELECT window_start_unix_ms, reserved_micros, status, expires_at_unix_ms
                   FROM forge_ai_budget_reservation
                   WHERE policy_id=$1 AND request_id=$2
                   FOR UPDATE"#,
            )
            .bind(&policy_id)
            .bind(&request_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ledger_db)?;

            if let Some(existing) = &existing {
                let state: String = existing.get("status");
                let expires: i64 = existing.get("expires_at_unix_ms");
                if state == "settled" {
                    tx.commit().await.map_err(ledger_db)?;
                    return Ok(ReserveOutcome::AlreadySettled(lease_from_row(
                        &policy_id,
                        &request_id,
                        existing,
                    )));
                }
                if state == "reserved" && expires > now {
                    tx.commit().await.map_err(ledger_db)?;
                    return Ok(ReserveOutcome::Reserved(lease_from_row(
                        &policy_id,
                        &request_id,
                        existing,
                    )));
                }
            }

            sqlx::query(
                r#"UPDATE forge_ai_budget_reservation SET status='released'
                   WHERE policy_id=$1 AND status='reserved' AND expires_at_unix_ms <= $2"#,
            )
            .bind(&policy_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(ledger_db)?;

            sqlx::query(
                r#"INSERT INTO forge_ai_budget_ledger
                   (policy_id, window_start_unix_ms, spent_micros, updated_at_unix_ms)
                   VALUES ($1,$2,0,$3)
                   ON CONFLICT (policy_id, window_start_unix_ms) DO NOTHING"#,
            )
            .bind(&policy_id)
            .bind(window_start)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(ledger_db)?;

            let spent = sqlx::query(
                r#"SELECT spent_micros FROM forge_ai_budget_ledger
                   WHERE policy_id=$1 AND window_start_unix_ms=$2
                   FOR UPDATE"#,
            )
            .bind(&policy_id)
            .bind(window_start)
            .fetch_one(&mut *tx)
            .await
            .map_err(ledger_db)?
            .get::<i64, _>("spent_micros")
            .max(0) as u64;

            let reserved = sqlx::query(
                r#"SELECT COALESCE(SUM(reserved_micros),0)::bigint AS reserved
                   FROM forge_ai_budget_reservation
                   WHERE policy_id=$1 AND window_start_unix_ms=$2
                     AND status='reserved' AND expires_at_unix_ms > $3"#,
            )
            .bind(&policy_id)
            .bind(window_start)
            .bind(now)
            .fetch_one(&mut *tx)
            .await
            .map_err(ledger_db)?
            .get::<i64, _>("reserved")
            .max(0) as u64;

            let pressure = spent.saturating_add(reserved);
            if hard_stop && pressure.saturating_add(estimated_micros) > limit_micros {
                emit_alerts(
                    &mut tx,
                    &policy_id,
                    window_start,
                    pressure,
                    limit_micros,
                    &thresholds,
                    now,
                )
                .await?;
                tx.commit().await.map_err(ledger_db)?;
                return Ok(ReserveOutcome::Denied(BudgetDeny {
                    policy_id,
                    window_start_unix_ms: window_start.max(0) as u64,
                    limit_micros,
                    spent_micros: spent,
                    reserved_micros: reserved,
                    estimated_micros,
                }));
            }

            let expires = now.saturating_add(DEFAULT_RESERVATION_TTL_MS as i64);
            if existing.is_some() {
                sqlx::query(
                    r#"UPDATE forge_ai_budget_reservation
                       SET window_start_unix_ms=$3, reserved_micros=$4,
                           status='reserved', expires_at_unix_ms=$5
                       WHERE policy_id=$1 AND request_id=$2"#,
                )
                .bind(&policy_id)
                .bind(&request_id)
                .bind(window_start)
                .bind(estimated)
                .bind(expires)
                .execute(&mut *tx)
                .await
                .map_err(ledger_db)?;
            } else {
                sqlx::query(
                    r#"INSERT INTO forge_ai_budget_reservation
                       (policy_id, request_id, window_start_unix_ms, reserved_micros,
                        status, expires_at_unix_ms, created_at_unix_ms)
                       VALUES ($1,$2,$3,$4,'reserved',$5,$6)"#,
                )
                .bind(&policy_id)
                .bind(&request_id)
                .bind(window_start)
                .bind(estimated)
                .bind(expires)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(ledger_db)?;
            }

            tx.commit().await.map_err(ledger_db)?;
            Ok(ReserveOutcome::Reserved(BudgetLease {
                policy_id,
                request_id,
                window_start_unix_ms: window_start.max(0) as u64,
                reserved_micros: estimated_micros,
            }))
        })
    }

    fn settle(
        &self,
        lease: &BudgetLease,
        actual_micros: u64,
        now_unix_ms: u64,
    ) -> Result<(), BudgetLedgerError> {
        let pool = self.db.pool().clone();
        let policy_id = lease.policy_id.clone();
        let request_id = lease.request_id.clone();
        futures_executor_block_on(async move {
            let actual = actual_micros as i64;
            let now = now_unix_ms as i64;
            let mut tx = pool.begin().await.map_err(ledger_db)?;
            let Some(row) = sqlx::query(
                r#"SELECT window_start_unix_ms, status
                   FROM forge_ai_budget_reservation
                   WHERE policy_id=$1 AND request_id=$2
                   FOR UPDATE"#,
            )
            .bind(&policy_id)
            .bind(&request_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ledger_db)?
            else {
                tx.commit().await.map_err(ledger_db)?;
                return Ok(());
            };
            if row.get::<String, _>("status") == "settled" {
                tx.commit().await.map_err(ledger_db)?;
                return Ok(());
            }

            let window_start: i64 = row.get("window_start_unix_ms");
            sqlx::query(
                r#"INSERT INTO forge_ai_budget_ledger
                   (policy_id, window_start_unix_ms, spent_micros, updated_at_unix_ms)
                   VALUES ($1,$2,$3,$4)
                   ON CONFLICT (policy_id, window_start_unix_ms) DO UPDATE SET
                     spent_micros = forge_ai_budget_ledger.spent_micros
                                    + EXCLUDED.spent_micros,
                     updated_at_unix_ms = EXCLUDED.updated_at_unix_ms"#,
            )
            .bind(&policy_id)
            .bind(window_start)
            .bind(actual)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(ledger_db)?;
            sqlx::query(
                r#"UPDATE forge_ai_budget_reservation
                   SET status='settled', reserved_micros=0
                   WHERE policy_id=$1 AND request_id=$2"#,
            )
            .bind(&policy_id)
            .bind(&request_id)
            .execute(&mut *tx)
            .await
            .map_err(ledger_db)?;

            if let Some(policy) = sqlx::query(
                "SELECT budget_micros, alert_thresholds_bps FROM forge_ai_budget_policy WHERE id=$1",
            )
            .bind(&policy_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ledger_db)?
            {
                let spent = sqlx::query(
                    r#"SELECT spent_micros FROM forge_ai_budget_ledger
                       WHERE policy_id=$1 AND window_start_unix_ms=$2"#,
                )
                .bind(&policy_id)
                .bind(window_start)
                .fetch_one(&mut *tx)
                .await
                .map_err(ledger_db)?
                .get::<i64, _>("spent_micros")
                .max(0) as u64;
                let limit = policy.get::<i64, _>("budget_micros").max(0) as u64;
                let thresholds = thresholds_from_value(policy.get("alert_thresholds_bps"));
                emit_alerts(
                    &mut tx,
                    &policy_id,
                    window_start,
                    spent,
                    limit,
                    &thresholds,
                    now,
                )
                .await?;
            }

            tx.commit().await.map_err(ledger_db)?;
            Ok(())
        })
    }

    fn release(&self, lease: &BudgetLease) -> Result<(), BudgetLedgerError> {
        let pool = self.db.pool().clone();
        let policy_id = lease.policy_id.clone();
        let request_id = lease.request_id.clone();
        futures_executor_block_on(async move {
            sqlx::query(
                r#"UPDATE forge_ai_budget_reservation
                   SET status='released', reserved_micros=0
                   WHERE policy_id=$1 AND request_id=$2 AND status='reserved'"#,
            )
            .bind(&policy_id)
            .bind(&request_id)
            .execute(&pool)
            .await
            .map_err(ledger_db)?;
            Ok(())
        })
    }

    fn snapshot(
        &self,
        policy: &BudgetPolicyRecord,
        now_unix_ms: u64,
    ) -> Result<BudgetStatusView, BudgetLedgerError> {
        let pool = self.db.pool().clone();
        let policy = policy.clone();
        futures_executor_block_on(async move {
            let window_start = window_start_unix_ms(policy.budget_window, now_unix_ms) as i64;
            let spent = sqlx::query(
                r#"SELECT spent_micros FROM forge_ai_budget_ledger
                   WHERE policy_id=$1 AND window_start_unix_ms=$2"#,
            )
            .bind(&policy.id)
            .bind(window_start)
            .fetch_optional(&pool)
            .await
            .map_err(ledger_db)?
            .map(|row| row.get::<i64, _>("spent_micros").max(0) as u64)
            .unwrap_or(0);
            let reserved = sqlx::query(
                r#"SELECT COALESCE(SUM(reserved_micros),0)::bigint AS reserved
                   FROM forge_ai_budget_reservation
                   WHERE policy_id=$1 AND window_start_unix_ms=$2
                     AND status='reserved' AND expires_at_unix_ms > $3"#,
            )
            .bind(&policy.id)
            .bind(window_start)
            .bind(now_unix_ms as i64)
            .fetch_one(&pool)
            .await
            .map_err(ledger_db)?
            .get::<i64, _>("reserved")
            .max(0) as u64;
            Ok(compute_status(&policy, spent, reserved, now_unix_ms))
        })
    }

    fn active_reservation_count(&self, policy_id: &str) -> Result<u64, BudgetLedgerError> {
        let pool = self.db.pool().clone();
        let policy_id = policy_id.to_string();
        futures_executor_block_on(async move {
            let count = sqlx::query(
                r#"SELECT COUNT(*)::bigint AS count FROM forge_ai_budget_reservation
                   WHERE policy_id=$1 AND status='reserved' AND expires_at_unix_ms > $2"#,
            )
            .bind(policy_id)
            .bind(now_unix_ms())
            .fetch_one(&pool)
            .await
            .map_err(ledger_db)?
            .get::<i64, _>("count")
            .max(0);
            Ok(count as u64)
        })
    }

    fn alerts(&self, limit: usize) -> Result<Vec<BudgetAlertRecord>, BudgetLedgerError> {
        let pool = self.db.pool().clone();
        futures_executor_block_on(async move {
            let rows = sqlx::query(
                r#"SELECT e.policy_id, p.name AS policy_name, p.tenant_id, p.route,
                          e.window_start_unix_ms, e.threshold_bps, e.spent_micros,
                          e.created_at_unix_ms
                   FROM forge_ai_budget_alert_event e
                   JOIN forge_ai_budget_policy p ON p.id = e.policy_id
                   ORDER BY e.created_at_unix_ms DESC, e.policy_id
                   LIMIT $1"#,
            )
            .bind(limit.max(1) as i64)
            .fetch_all(&pool)
            .await
            .map_err(ledger_db)?;
            Ok(rows
                .into_iter()
                .map(|row| BudgetAlertRecord {
                    policy_id: row.get("policy_id"),
                    policy_name: row.get("policy_name"),
                    tenant_id: row.get("tenant_id"),
                    route: row.get("route"),
                    window_start_unix_ms: row.get::<i64, _>("window_start_unix_ms").max(0) as u64,
                    threshold_bps: row.get::<i32, _>("threshold_bps").max(0) as u32,
                    spent_micros: row.get::<i64, _>("spent_micros").max(0) as u64,
                    created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms").max(0) as u64,
                })
                .collect())
        })
    }
}

fn ledger_db(err: sqlx::Error) -> BudgetLedgerError {
    BudgetLedgerError::Backend(err.to_string())
}

fn thresholds_from_value(value: Value) -> Vec<u32> {
    serde_json::from_value::<Vec<u32>>(value)
        .unwrap_or_else(|_| forge_budget::DEFAULT_ALERT_THRESHOLDS_BPS.to_vec())
}

fn lease_from_row(policy_id: &str, request_id: &str, row: &sqlx::postgres::PgRow) -> BudgetLease {
    BudgetLease {
        policy_id: policy_id.to_string(),
        request_id: request_id.to_string(),
        window_start_unix_ms: row.get::<i64, _>("window_start_unix_ms").max(0) as u64,
        reserved_micros: row.get::<i64, _>("reserved_micros").max(0) as u64,
    }
}

async fn emit_alerts(
    tx: &mut Transaction<'_, Postgres>,
    policy_id: &str,
    window_start_unix_ms: i64,
    spent_micros: u64,
    limit_micros: u64,
    thresholds: &[u32],
    now_unix_ms: i64,
) -> Result<(), BudgetLedgerError> {
    if limit_micros == 0 {
        return Ok(());
    }
    let ratio_bps = u128::from(spent_micros) * 10_000 / u128::from(limit_micros);
    for threshold in thresholds {
        if ratio_bps < u128::from(*threshold) {
            continue;
        }
        let inserted = sqlx::query(
            r#"INSERT INTO forge_ai_budget_alert_event
               (policy_id, window_start_unix_ms, threshold_bps, spent_micros, created_at_unix_ms)
               VALUES ($1,$2,$3,$4,$5)
               ON CONFLICT (policy_id, window_start_unix_ms, threshold_bps) DO NOTHING
               RETURNING threshold_bps"#,
        )
        .bind(policy_id)
        .bind(window_start_unix_ms)
        .bind(*threshold as i32)
        .bind(spent_micros as i64)
        .bind(now_unix_ms)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ledger_db)?;
        if inserted.is_some() {
            tracing::warn!(
                policy_id,
                threshold_bps = *threshold,
                spent_micros,
                "budget threshold crossed"
            );
        }
    }
    Ok(())
}

fn futures_executor_block_on<F, T>(fut: F) -> T
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::CurrentThread => {
            std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("runtime")
                    .block_on(fut)
            })
            .join()
            .expect("blocking persistence thread")
        }
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(fut)),
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(fut),
    }
}
