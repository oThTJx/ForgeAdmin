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
use crate::ConnectionScope;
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

fn scope_from_db(
    data_scope: &str,
    tenant_id: Option<String>,
    tenant_product_id: Option<String>,
) -> StoreResult<ConnectionScope> {
    match (data_scope, tenant_id, tenant_product_id) {
        ("deployment", None, None) => Ok(ConnectionScope::Deployment),
        ("deployment", _, _) => {
            Err(AiError::invalid_request("deployment scope takes no tenant"))
        }
        ("tenant", Some(tenant), None) => {
            ConnectionScope::tenant(tenant).map_err(AiError::invalid_request)
        }
        ("tenant", Some(_), Some(_)) => {
            Err(AiError::invalid_request("tenant scope takes no tenant_product_id"))
        }
        ("tenant", None, _) => Err(AiError::invalid_request("tenant scope requires tenant_id")),
        ("tenant_product", Some(tenant), Some(product)) => {
            ConnectionScope::tenant_product(tenant, product).map_err(AiError::invalid_request)
        }
        ("tenant_product", None, _) => {
            Err(AiError::invalid_request("tenant_product scope requires tenant_id"))
        }
        ("tenant_product", _, None) => Err(AiError::invalid_request(
            "tenant_product scope requires tenant_product_id",
        )),
        (other, _, _) => Err(AiError::invalid_request(format!(
            "invalid connection data_scope `{other}`"
        ))),
    }
}


mod lifecycle;
mod connections;
mod deployments;
mod policies;
mod prompts;
mod usage;
mod invocations;
mod media_jobs;
mod budget_ledger;

pub use invocations::PgInvocationSink;
pub use media_jobs::PgMediaJobSink;
pub use budget_ledger::PgBudgetLedger;

#[derive(Clone)]
pub struct ControlPlaneStore {
    db: PgDatabase,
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
               ON CONFLICT (policy_id, window_start_unix_ms, threshold_bps, tenant_product_id) DO NOTHING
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
