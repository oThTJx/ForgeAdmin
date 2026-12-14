//! PostgreSQL member distribution store (feature `postgres`).

#![cfg(feature = "postgres")]

use async_trait::async_trait;
use forge_data_postgres::PgDatabase;
use forge_module_distribution_api::{
    ApiError, CommissionFilter, CommissionRecord, DistributionAccount, DistributionHooks,
    DistributionLedgerEntry, DistributionOverview, DistributionRule, Distributor,
    DistributorAdminView, DistributorFilter, MemberDistributionService, Withdrawal,
    WithdrawalFilter,
};
use sqlx::{PgPool, Postgres, Row, Transaction};
use std::sync::Mutex;
use uuid::Uuid;

use forge_module_distribution_api::{CommissionAccrual, CommissionLedger, DistributionRules, DistributorService, ReferralNetwork, WithdrawalService};

mod pg_rules;
mod pg_distributors;
mod pg_network;
mod pg_accrual;
mod pg_ledger;
mod pg_withdrawals;

impl MemberDistributionService for PgMemberDistribution {}


fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn id(prefix: &str) -> String {
    format!("{prefix}_{}", Uuid::new_v4().simple())
}

fn map_err(error: sqlx::Error) -> ApiError {
    ApiError::Internal(error.to_string())
}

fn rule_from(row: &sqlx::postgres::PgRow) -> DistributionRule {
    DistributionRule {
        tenant_id: row.get("tenant_id"),
        enabled: row.get("enabled"),
        first_bps: row.get("first_bps"),
        second_bps: row.get("second_bps"),
        max_depth: row.get("max_depth"),
        frozen_days: row.get("frozen_days"),
        min_withdraw_cents: row.get("min_withdraw_cents"),
        withdraw_fee_bps: row.get("withdraw_fee_bps"),
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn distributor_from(row: &sqlx::postgres::PgRow) -> Distributor {
    Distributor {
        tenant_id: row.get("tenant_id"),
        member_id: row.get("member_id"),
        invite_code: row.get("invite_code"),
        inviter_id: row.get("inviter_id"),
        depth: row.get("depth"),
        status: row.get("status"),
        joined_at_unix_ms: row.get::<i64, _>("joined_at_unix_ms") as u64,
    }
}

fn account_from(row: &sqlx::postgres::PgRow) -> DistributionAccount {
    DistributionAccount {
        tenant_id: row.get("tenant_id"),
        member_id: row.get("member_id"),
        frozen_cents: row.get("frozen_cents"),
        available_cents: row.get("available_cents"),
        withdrawn_cents: row.get("withdrawn_cents"),
        version: row.get::<i64, _>("version") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn commission_from(row: &sqlx::postgres::PgRow) -> CommissionRecord {
    CommissionRecord {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        source_module: row.get("source_module"),
        source_id: row.get("source_id"),
        buyer_id: row.get("buyer_id"),
        receiver_id: row.get("receiver_id"),
        tier: row.get("tier"),
        base_cents: row.get("base_cents"),
        bps: row.get("bps"),
        amount_cents: row.get("amount_cents"),
        reversed_cents: row.get("reversed_cents"),
        status: row.get("status"),
        available_at_unix_ms: row.get::<i64, _>("available_at_unix_ms") as u64,
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

fn ledger_from(row: &sqlx::postgres::PgRow) -> DistributionLedgerEntry {
    DistributionLedgerEntry {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        member_id: row.get("member_id"),
        kind: row.get("kind"),
        amount_cents: row.get("amount_cents"),
        commission_id: row.get("commission_id"),
        withdrawal_id: row.get("withdrawal_id"),
        note: row.get("note"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
    }
}

fn withdrawal_from(row: &sqlx::postgres::PgRow) -> Withdrawal {
    Withdrawal {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        member_id: row.get("member_id"),
        amount_cents: row.get("amount_cents"),
        fee_cents: row.get("fee_cents"),
        net_cents: row.get("net_cents"),
        status: row.get("status"),
        channel: row.get("channel"),
        account_name: row.get("account_name"),
        account_no: row.get("account_no"),
        operator: row.get("operator"),
        note: row.get("note"),
        external_ref: row.get("external_ref"),
        created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
        decided_at_unix_ms: row
            .get::<Option<i64>, _>("decided_at_unix_ms")
            .map(|value| value as u64),
    }
}

async fn load_rule(pool: &PgPool, tenant_id: &str) -> Result<DistributionRule, ApiError> {
    let row = sqlx::query(
        "SELECT * FROM distribution_rule
         WHERE tenant_id=$1 OR tenant_id IS NULL
         ORDER BY (tenant_id IS NOT NULL) DESC LIMIT 1",
    )
    .bind(tenant_id)
    .fetch_optional(pool)
    .await
    .map_err(map_err)?;
    Ok(row
        .as_ref()
        .map(rule_from)
        .unwrap_or_else(|| DistributionRule::default_for(Some(tenant_id.to_string()))))
}

async fn load_rule_tx(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
) -> Result<DistributionRule, ApiError> {
    let row = sqlx::query(
        "SELECT * FROM distribution_rule
         WHERE tenant_id=$1 OR tenant_id IS NULL
         ORDER BY (tenant_id IS NOT NULL) DESC LIMIT 1",
    )
    .bind(tenant_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_err)?;
    Ok(row
        .as_ref()
        .map(rule_from)
        .unwrap_or_else(|| DistributionRule::default_for(Some(tenant_id.to_string()))))
}

async fn ensure_account_tx(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
    member_id: &str,
) -> Result<DistributionAccount, ApiError> {
    sqlx::query(
        "INSERT INTO distribution_account (tenant_id, member_id)
         VALUES ($1,$2) ON CONFLICT (tenant_id, member_id) DO NOTHING",
    )
    .bind(tenant_id)
    .bind(member_id)
    .execute(&mut **tx)
    .await
    .map_err(map_err)?;
    let row = sqlx::query(
        "SELECT * FROM distribution_account WHERE tenant_id=$1 AND member_id=$2 FOR UPDATE",
    )
    .bind(tenant_id)
    .bind(member_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(map_err)?;
    Ok(account_from(&row))
}

fn new_invite_code() -> String {
    id("D").chars().take(9).collect::<String>().to_uppercase()
}

pub struct PgMemberDistribution {
    db: PgDatabase,
    hooks: Mutex<DistributionHooks>,
}

impl PgMemberDistribution {
    pub fn new(db: PgDatabase) -> Self {
        Self {
            db,
            hooks: Mutex::new(DistributionHooks::default()),
        }
    }

    pub fn shared(db: PgDatabase) -> std::sync::Arc<dyn MemberDistributionService> {
        std::sync::Arc::new(Self::new(db))
    }

    fn pool(&self) -> &PgPool {
        self.db.pool()
    }

    fn effective_bps(&self, total_cents: i64, base_bps: i32) -> i32 {
        let hooks = self.hooks.lock().expect("hooks");
        let mut items: Vec<_> = hooks.iter().collect();
        items.sort_by(|a, b| {
            a.priority()
                .cmp(&b.priority())
                .then_with(|| a.code().cmp(b.code()))
        });
        let mut bps = base_bps.max(0) as u32;
        for hook in items {
            bps = hook.commission_bps(total_cents, bps);
        }
        bps as i32
    }
}
