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

#[async_trait]
impl MemberDistributionService for PgMemberDistribution {
    async fn rule(&self, tenant_id: &str) -> Result<DistributionRule, ApiError> {
        load_rule(self.pool(), tenant_id).await
    }

    fn install_hooks(&self, hooks: DistributionHooks) -> Result<(), ApiError> {
        *self.hooks.lock().expect("hooks") = hooks;
        Ok(())
    }

    async fn upsert_rule(&self, mut rule: DistributionRule) -> Result<DistributionRule, ApiError> {
        rule.validate()?;
        let id = id("dr");
        let now = now_ms();
        sqlx::query(
            "INSERT INTO distribution_rule
             (id,tenant_id,enabled,first_bps,second_bps,max_depth,frozen_days,min_withdraw_cents,withdraw_fee_bps,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
             ON CONFLICT (COALESCE(tenant_id, ''::text)) DO UPDATE SET
               enabled=EXCLUDED.enabled, first_bps=EXCLUDED.first_bps,
               second_bps=EXCLUDED.second_bps, max_depth=EXCLUDED.max_depth,
               frozen_days=EXCLUDED.frozen_days,
               min_withdraw_cents=EXCLUDED.min_withdraw_cents,
               withdraw_fee_bps=EXCLUDED.withdraw_fee_bps,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&id)
        .bind(&rule.tenant_id)
        .bind(rule.enabled)
        .bind(rule.first_bps)
        .bind(rule.second_bps)
        .bind(rule.max_depth)
        .bind(rule.frozen_days)
        .bind(rule.min_withdraw_cents)
        .bind(rule.withdraw_fee_bps)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        rule.updated_at_unix_ms = now as u64;
        Ok(rule)
    }

    async fn ensure_distributor(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Distributor, ApiError> {
        if member_id.trim().is_empty() {
            return Err(ApiError::Invalid("member_id required".into()));
        }
        let rule = self.rule(tenant_id).await?;
        if !rule.enabled {
            return Err(ApiError::Conflict("distribution is disabled".into()));
        }
        if let Some(existing) = self.distributor(tenant_id, member_id).await? {
            return Ok(existing);
        }
        for _ in 0..5 {
            let code = new_invite_code();
            let row = sqlx::query(
                "INSERT INTO distribution_member
                 (tenant_id,member_id,invite_code,depth,status,joined_at_unix_ms)
                 VALUES ($1,$2,$3,1,'active',$4)
                 ON CONFLICT DO NOTHING
                 RETURNING *",
            )
            .bind(tenant_id)
            .bind(member_id)
            .bind(&code)
            .bind(now_ms())
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
            if let Some(row) = row {
                return Ok(distributor_from(&row));
            }
            if let Some(existing) = self.distributor(tenant_id, member_id).await? {
                return Ok(existing);
            }
        }
        Err(ApiError::Conflict("could not allocate invite code".into()))
    }

    async fn bind(
        &self,
        tenant_id: &str,
        member_id: &str,
        invite_code: &str,
    ) -> Result<Distributor, ApiError> {
        let rule = self.rule(tenant_id).await?;
        if !rule.enabled {
            return Err(ApiError::Conflict("distribution is disabled".into()));
        }
        let code = invite_code.trim().to_uppercase();
        if code.is_empty() {
            return Err(ApiError::Invalid("invite_code required".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let inviter_row = sqlx::query(
            "SELECT * FROM distribution_member
             WHERE tenant_id=$1 AND invite_code=$2 AND status='active'",
        )
        .bind(tenant_id)
        .bind(&code)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(ApiError::NotFound)?;
        let inviter = distributor_from(&inviter_row);
        if inviter.member_id == member_id {
            return Err(ApiError::Conflict("cannot bind yourself".into()));
        }
        let depth = inviter.depth + 1;
        if depth > rule.max_depth {
            return Err(ApiError::Conflict(
                "distribution tree depth exceeded".into(),
            ));
        }
        let mut cursor = Some(inviter.member_id.clone());
        let mut steps = 0;
        while let Some(current) = cursor {
            if current == member_id {
                return Err(ApiError::Conflict("distribution cycle detected".into()));
            }
            steps += 1;
            if steps > 10 {
                return Err(ApiError::Conflict("distribution tree is corrupted".into()));
            }
            let row = sqlx::query(
                "SELECT inviter_id FROM distribution_member
                 WHERE tenant_id=$1 AND member_id=$2",
            )
            .bind(tenant_id)
            .bind(&current)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
            cursor = row.and_then(|row| row.get::<Option<String>, _>("inviter_id"));
        }
        let existing = sqlx::query(
            "SELECT * FROM distribution_member WHERE tenant_id=$1 AND member_id=$2 FOR UPDATE",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?;
        let result = if let Some(existing) = existing {
            let row = distributor_from(&existing);
            if row.inviter_id.as_deref() == Some(inviter.member_id.as_str()) {
                tx.commit().await.map_err(map_err)?;
                return Ok(row);
            }
            if row.inviter_id.is_some() {
                return Err(ApiError::Conflict("member already has an inviter".into()));
            }
            let row = sqlx::query(
                "UPDATE distribution_member
                 SET inviter_id=$3, depth=$4, status='active'
                 WHERE tenant_id=$1 AND member_id=$2
                 RETURNING *",
            )
            .bind(tenant_id)
            .bind(member_id)
            .bind(&inviter.member_id)
            .bind(depth)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?;
            Ok(distributor_from(&row))
        } else {
            let code = new_invite_code();
            let row = sqlx::query(
                "INSERT INTO distribution_member
                 (tenant_id,member_id,invite_code,inviter_id,depth,status,joined_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,'active',$6)
                 RETURNING *",
            )
            .bind(tenant_id)
            .bind(member_id)
            .bind(code)
            .bind(&inviter.member_id)
            .bind(depth)
            .bind(now_ms())
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?;
            Ok(distributor_from(&row))
        };
        tx.commit().await.map_err(map_err)?;
        result
    }

    async fn distributor(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Option<Distributor>, ApiError> {
        let row =
            sqlx::query("SELECT * FROM distribution_member WHERE tenant_id=$1 AND member_id=$2")
                .bind(tenant_id)
                .bind(member_id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?;
        Ok(row.as_ref().map(distributor_from))
    }

    async fn overview(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<DistributionOverview, ApiError> {
        self.release_due(now_ms().max(0) as u64).await?;
        let distributor = self.ensure_distributor(tenant_id, member_id).await?;
        let rule = self.rule(tenant_id).await?;
        let account =
            sqlx::query("SELECT * FROM distribution_account WHERE tenant_id=$1 AND member_id=$2")
                .bind(tenant_id)
                .bind(member_id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?
                .as_ref()
                .map(account_from)
                .unwrap_or_else(|| DistributionAccount {
                    tenant_id: tenant_id.to_string(),
                    member_id: member_id.to_string(),
                    frozen_cents: 0,
                    available_cents: 0,
                    withdrawn_cents: 0,
                    version: 1,
                    updated_at_unix_ms: now_ms() as u64,
                });
        let direct_count: i64 = sqlx::query(
            "SELECT COUNT(*)::bigint FROM distribution_member
             WHERE tenant_id=$1 AND inviter_id=$2",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?
        .get(0);
        let team_count = self.team(tenant_id, member_id, rule.max_depth).await?.len() as i64;
        Ok(DistributionOverview {
            distributor,
            account: account.clone(),
            rule,
            direct_count,
            team_count,
            pending_cents: account.frozen_cents,
        })
    }

    async fn team(
        &self,
        tenant_id: &str,
        member_id: &str,
        depth: i32,
    ) -> Result<Vec<Distributor>, ApiError> {
        let depth = depth.clamp(1, 3);
        let mut current = vec![member_id.to_string()];
        let mut out = Vec::new();
        for _ in 0..depth {
            if current.is_empty() {
                break;
            }
            let rows = sqlx::query(
                "SELECT * FROM distribution_member
                 WHERE tenant_id=$1 AND inviter_id = ANY($2)",
            )
            .bind(tenant_id)
            .bind(&current)
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
            let mut next = Vec::new();
            for row in rows {
                let distributor = distributor_from(&row);
                next.push(distributor.member_id.clone());
                out.push(distributor);
            }
            current = next;
        }
        Ok(out)
    }

    async fn distributors(
        &self,
        filter: DistributorFilter,
    ) -> Result<Vec<DistributorAdminView>, ApiError> {
        let rows = sqlx::query(
            "SELECT m.*, a.frozen_cents, a.available_cents, a.withdrawn_cents, a.version, a.updated_at_unix_ms
             FROM distribution_member m
             LEFT JOIN distribution_account a
               ON a.tenant_id = m.tenant_id AND a.member_id = m.member_id
             WHERE ($1::text IS NULL OR m.tenant_id=$1)
               AND ($2::text IS NULL OR m.status=$2)
               AND ($3::text IS NULL OR m.member_id ILIKE '%' || $3 || '%'
                    OR m.invite_code ILIKE '%' || $3 || '%')
             ORDER BY m.joined_at_unix_ms DESC
             LIMIT $4 OFFSET $5",
        )
        .bind(&filter.tenant_id)
        .bind(&filter.status)
        .bind(&filter.query)
        .bind(filter.limit.unwrap_or(50).max(1))
        .bind(filter.offset.unwrap_or(0).max(0))
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows
            .iter()
            .map(|row| {
                let distributor = distributor_from(row);
                let account = DistributionAccount {
                    tenant_id: distributor.tenant_id.clone(),
                    member_id: distributor.member_id.clone(),
                    frozen_cents: row.get::<Option<i64>, _>("frozen_cents").unwrap_or(0),
                    available_cents: row.get::<Option<i64>, _>("available_cents").unwrap_or(0),
                    withdrawn_cents: row.get::<Option<i64>, _>("withdrawn_cents").unwrap_or(0),
                    version: row.get::<Option<i64>, _>("version").unwrap_or(0) as u64,
                    updated_at_unix_ms: row.get::<Option<i64>, _>("updated_at_unix_ms").unwrap_or(0)
                        as u64,
                };
                DistributorAdminView {
                    inviter_name: distributor.inviter_id.clone(),
                    distributor,
                    account,
                }
            })
            .collect())
    }

    async fn on_paid(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        source_module: &str,
        source_id: &str,
        base_cents: i64,
    ) -> Result<Vec<CommissionRecord>, ApiError> {
        if base_cents <= 0 {
            return Ok(Vec::new());
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let rule = load_rule_tx(&mut tx, tenant_id).await?;
        if !rule.enabled {
            return Ok(Vec::new());
        }
        let buyer = sqlx::query(
            "SELECT inviter_id FROM distribution_member
             WHERE tenant_id=$1 AND member_id=$2",
        )
        .bind(tenant_id)
        .bind(buyer_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?;
        let Some(buyer) = buyer else {
            return Ok(Vec::new());
        };
        let Some(first_id) = buyer.get::<Option<String>, _>("inviter_id") else {
            return Ok(Vec::new());
        };
        let first =
            sqlx::query("SELECT * FROM distribution_member WHERE tenant_id=$1 AND member_id=$2")
                .bind(tenant_id)
                .bind(&first_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?;
        let Some(first) = first else {
            return Ok(Vec::new());
        };
        let first = distributor_from(&first);
        let first_bps = self.effective_bps(base_cents, rule.first_bps);
        let second_bps = if rule.first_bps > 0 {
            (rule.second_bps as i64 * first_bps as i64 / rule.first_bps as i64) as i32
        } else {
            rule.second_bps
        };
        let mut candidates = vec![(1, first.clone(), first_bps)];
        if let Some(second_id) = first.inviter_id.clone() {
            let second = sqlx::query(
                "SELECT * FROM distribution_member WHERE tenant_id=$1 AND member_id=$2",
            )
            .bind(tenant_id)
            .bind(&second_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
            if let Some(second) = second {
                candidates.push((2, distributor_from(&second), second_bps));
            }
        }
        let now = now_ms();
        let mut created = Vec::new();
        for (tier, receiver, bps) in candidates {
            if bps <= 0 || receiver.status != "active" {
                continue;
            }
            let amount = base_cents.saturating_mul(bps as i64) / 10_000;
            if amount <= 0 {
                continue;
            }
            let frozen = rule.frozen_days > 0;
            let available_at = if frozen {
                now + rule.frozen_days * 86_400_000
            } else {
                now
            };
            let row = sqlx::query(
                "INSERT INTO distribution_commission
                 (id,tenant_id,source_module,source_id,buyer_id,receiver_id,tier,base_cents,bps,amount_cents,reversed_cents,status,available_at_unix_ms,created_at_unix_ms,updated_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,0,$11,$12,$13,$13)
                 ON CONFLICT (tenant_id,source_module,source_id,receiver_id,tier) DO NOTHING
                 RETURNING *",
            )
            .bind(id("com"))
            .bind(tenant_id)
            .bind(source_module)
            .bind(source_id)
            .bind(buyer_id)
            .bind(&receiver.member_id)
            .bind(tier)
            .bind(base_cents)
            .bind(bps)
            .bind(amount)
            .bind(if frozen { "frozen" } else { "available" })
            .bind(available_at)
            .bind(now)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
            let Some(row) = row else {
                continue;
            };
            let commission = commission_from(&row);
            if frozen {
                sqlx::query(
                    "INSERT INTO distribution_account (tenant_id, member_id, frozen_cents)
                     VALUES ($1,$2,$3)
                     ON CONFLICT (tenant_id, member_id) DO UPDATE SET
                       frozen_cents=distribution_account.frozen_cents+EXCLUDED.frozen_cents,
                       version=distribution_account.version+1, updated_at_unix_ms=$4",
                )
                .bind(tenant_id)
                .bind(&receiver.member_id)
                .bind(amount)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            } else {
                sqlx::query(
                    "INSERT INTO distribution_account (tenant_id, member_id, available_cents)
                     VALUES ($1,$2,$3)
                     ON CONFLICT (tenant_id, member_id) DO UPDATE SET
                       available_cents=distribution_account.available_cents+EXCLUDED.available_cents,
                       version=distribution_account.version+1, updated_at_unix_ms=$4",
                )
                .bind(tenant_id)
                .bind(&receiver.member_id)
                .bind(amount)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
            sqlx::query(
                "INSERT INTO distribution_ledger
                 (id,tenant_id,member_id,kind,amount_cents,commission_id,withdrawal_id,note,created_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,$6,NULL,$7,$8)",
            )
            .bind(id("dled"))
            .bind(tenant_id)
            .bind(&receiver.member_id)
            .bind(if frozen {
                "commission_frozen"
            } else {
                "commission_available"
            })
            .bind(amount)
            .bind(&commission.id)
            .bind(format!("{source_module}:{source_id} tier {tier}"))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            created.push(commission);
        }
        tx.commit().await.map_err(map_err)?;
        Ok(created)
    }

    async fn on_refund(
        &self,
        tenant_id: &str,
        source_module: &str,
        source_id: &str,
        refund_cents: i64,
    ) -> Result<usize, ApiError> {
        if refund_cents <= 0 {
            return Ok(0);
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let rows = sqlx::query(
            "SELECT * FROM distribution_commission
             WHERE tenant_id=$1 AND source_module=$2 AND source_id=$3
               AND status <> 'cancelled'
             FOR UPDATE",
        )
        .bind(tenant_id)
        .bind(source_module)
        .bind(source_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        let now = now_ms();
        let mut adjusted = 0;
        for row in rows {
            let mut commission = commission_from(&row);
            let remaining = commission.amount_cents - commission.reversed_cents;
            if remaining <= 0 || commission.base_cents <= 0 {
                continue;
            }
            let reverse = (commission.amount_cents.saturating_mul(refund_cents)
                / commission.base_cents)
                .min(remaining);
            if reverse <= 0 {
                continue;
            }
            let was_frozen = commission.status == "frozen";
            commission.reversed_cents += reverse;
            if commission.reversed_cents >= commission.amount_cents {
                commission.status = "cancelled".into();
            }
            commission.updated_at_unix_ms = now as u64;
            sqlx::query(
                "UPDATE distribution_commission
                 SET reversed_cents=$2, status=$3, updated_at_unix_ms=$4
                 WHERE id=$1",
            )
            .bind(&commission.id)
            .bind(commission.reversed_cents)
            .bind(&commission.status)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            if was_frozen {
                sqlx::query(
                    "UPDATE distribution_account
                     SET frozen_cents=frozen_cents-$3, version=version+1, updated_at_unix_ms=$4
                     WHERE tenant_id=$1 AND member_id=$2",
                )
                .bind(tenant_id)
                .bind(&commission.receiver_id)
                .bind(reverse)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            } else {
                sqlx::query(
                    "UPDATE distribution_account
                     SET available_cents=available_cents-$3, version=version+1, updated_at_unix_ms=$4
                     WHERE tenant_id=$1 AND member_id=$2",
                )
                .bind(tenant_id)
                .bind(&commission.receiver_id)
                .bind(reverse)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
            sqlx::query(
                "INSERT INTO distribution_ledger
                 (id,tenant_id,member_id,kind,amount_cents,commission_id,withdrawal_id,note,created_at_unix_ms)
                 VALUES ($1,$2,$3,'commission_refund',$4,$5,NULL,$6,$7)",
            )
            .bind(id("dled"))
            .bind(tenant_id)
            .bind(&commission.receiver_id)
            .bind(-reverse)
            .bind(&commission.id)
            .bind(format!("refund {source_module}:{source_id}"))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            adjusted += 1;
        }
        tx.commit().await.map_err(map_err)?;
        Ok(adjusted)
    }

    async fn release_due(&self, now_unix_ms: u64) -> Result<usize, ApiError> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let rows = sqlx::query(
            "SELECT * FROM distribution_commission
             WHERE status='frozen' AND available_at_unix_ms > 0
               AND available_at_unix_ms <= $1
             FOR UPDATE SKIP LOCKED LIMIT 200",
        )
        .bind(now_unix_ms as i64)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        let now = now_ms();
        let mut released = 0;
        for row in rows {
            let commission = commission_from(&row);
            let amount = commission.amount_cents - commission.reversed_cents;
            if amount <= 0 {
                sqlx::query(
                    "UPDATE distribution_commission SET status='cancelled', updated_at_unix_ms=$2 WHERE id=$1",
                )
                .bind(&commission.id)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
                continue;
            }
            sqlx::query(
                "UPDATE distribution_commission SET status='available', updated_at_unix_ms=$2 WHERE id=$1",
            )
            .bind(&commission.id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            sqlx::query(
                "UPDATE distribution_account
                 SET frozen_cents=frozen_cents-$3, available_cents=available_cents+$3,
                     version=version+1, updated_at_unix_ms=$4
                 WHERE tenant_id=$1 AND member_id=$2",
            )
            .bind(&commission.tenant_id)
            .bind(&commission.receiver_id)
            .bind(amount)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            sqlx::query(
                "INSERT INTO distribution_ledger
                 (id,tenant_id,member_id,kind,amount_cents,commission_id,withdrawal_id,note,created_at_unix_ms)
                 VALUES ($1,$2,$3,'commission_release',$4,$5,NULL,NULL,$6)",
            )
            .bind(id("dled"))
            .bind(&commission.tenant_id)
            .bind(&commission.receiver_id)
            .bind(amount)
            .bind(&commission.id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            released += 1;
        }
        tx.commit().await.map_err(map_err)?;
        Ok(released)
    }

    async fn commissions(
        &self,
        filter: CommissionFilter,
    ) -> Result<Vec<CommissionRecord>, ApiError> {
        let rows = sqlx::query(
            "SELECT * FROM distribution_commission
             WHERE ($1::text IS NULL OR tenant_id=$1)
               AND ($2::text IS NULL OR receiver_id=$2)
               AND ($3::text IS NULL OR status=$3)
             ORDER BY created_at_unix_ms DESC
             LIMIT $4 OFFSET $5",
        )
        .bind(&filter.tenant_id)
        .bind(&filter.receiver_id)
        .bind(&filter.status)
        .bind(filter.limit.unwrap_or(50).max(1))
        .bind(filter.offset.unwrap_or(0).max(0))
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(commission_from).collect())
    }

    async fn ledger(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Vec<DistributionLedgerEntry>, ApiError> {
        let rows = sqlx::query(
            "SELECT * FROM distribution_ledger
             WHERE tenant_id=$1 AND member_id=$2
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(ledger_from).collect())
    }

    async fn request_withdraw(
        &self,
        tenant_id: &str,
        member_id: &str,
        amount_cents: i64,
        channel: &str,
        account_name: &str,
        account_no: &str,
    ) -> Result<Withdrawal, ApiError> {
        self.release_due(now_ms().max(0) as u64).await?;
        let rule = self.rule(tenant_id).await?;
        if !rule.enabled {
            return Err(ApiError::Conflict("distribution is disabled".into()));
        }
        if amount_cents <= 0 || amount_cents < rule.min_withdraw_cents {
            return Err(ApiError::Invalid("withdraw amount below minimum".into()));
        }
        if channel.trim().is_empty()
            || account_name.trim().is_empty()
            || account_no.trim().is_empty()
        {
            return Err(ApiError::Invalid("withdraw account required".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let account = ensure_account_tx(&mut tx, tenant_id, member_id).await?;
        if account.available_cents < amount_cents {
            return Err(ApiError::Conflict(
                "insufficient available commission".into(),
            ));
        }
        let fee = amount_cents.saturating_mul(rule.withdraw_fee_bps as i64) / 10_000;
        let withdrawal = Withdrawal {
            id: id("wd"),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            amount_cents,
            fee_cents: fee,
            net_cents: amount_cents - fee,
            status: "pending".into(),
            channel: channel.trim().to_string(),
            account_name: account_name.trim().to_string(),
            account_no: account_no.trim().to_string(),
            operator: None,
            note: None,
            external_ref: None,
            created_at_unix_ms: now_ms() as u64,
            decided_at_unix_ms: None,
        };
        sqlx::query(
            "UPDATE distribution_account
             SET available_cents=available_cents-$3, version=version+1, updated_at_unix_ms=$4
             WHERE tenant_id=$1 AND member_id=$2",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(amount_cents)
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "INSERT INTO distribution_withdrawal
             (id,tenant_id,member_id,amount_cents,fee_cents,net_cents,status,channel,account_name,account_no,created_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,'pending',$7,$8,$9,$10)",
        )
        .bind(&withdrawal.id)
        .bind(&withdrawal.tenant_id)
        .bind(&withdrawal.member_id)
        .bind(withdrawal.amount_cents)
        .bind(withdrawal.fee_cents)
        .bind(withdrawal.net_cents)
        .bind(&withdrawal.channel)
        .bind(&withdrawal.account_name)
        .bind(&withdrawal.account_no)
        .bind(withdrawal.created_at_unix_ms as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "INSERT INTO distribution_ledger
             (id,tenant_id,member_id,kind,amount_cents,commission_id,withdrawal_id,note,created_at_unix_ms)
             VALUES ($1,$2,$3,'withdraw_apply',$4,NULL,$5,$6,$7)",
        )
        .bind(id("dled"))
        .bind(tenant_id)
        .bind(member_id)
        .bind(-amount_cents)
        .bind(&withdrawal.id)
        .bind(format!("fee {}", fee))
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        Ok(withdrawal)
    }

    async fn withdrawals(&self, filter: WithdrawalFilter) -> Result<Vec<Withdrawal>, ApiError> {
        let rows = sqlx::query(
            "SELECT * FROM distribution_withdrawal
             WHERE ($1::text IS NULL OR tenant_id=$1)
               AND ($2::text IS NULL OR member_id=$2)
               AND ($3::text IS NULL OR status=$3)
             ORDER BY created_at_unix_ms DESC
             LIMIT $4 OFFSET $5",
        )
        .bind(&filter.tenant_id)
        .bind(&filter.member_id)
        .bind(&filter.status)
        .bind(filter.limit.unwrap_or(50).max(1))
        .bind(filter.offset.unwrap_or(0).max(0))
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(withdrawal_from).collect())
    }

    async fn decide_withdraw(
        &self,
        withdrawal_id: &str,
        approve: bool,
        operator: &str,
        note: Option<&str>,
    ) -> Result<Withdrawal, ApiError> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM distribution_withdrawal WHERE id=$1 FOR UPDATE")
            .bind(withdrawal_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(ApiError::NotFound)?;
        let withdrawal = withdrawal_from(&row);
        if withdrawal.status != "pending" {
            return Err(ApiError::Conflict("withdrawal is already decided".into()));
        }
        let status = if approve { "approved" } else { "rejected" };
        sqlx::query(
            "UPDATE distribution_withdrawal
             SET status=$2, operator=$3, note=$4, decided_at_unix_ms=$5
             WHERE id=$1",
        )
        .bind(withdrawal_id)
        .bind(status)
        .bind(operator)
        .bind(note)
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        if !approve {
            sqlx::query(
                "UPDATE distribution_account
                 SET available_cents=available_cents+$3, version=version+1, updated_at_unix_ms=$4
                 WHERE tenant_id=$1 AND member_id=$2",
            )
            .bind(&withdrawal.tenant_id)
            .bind(&withdrawal.member_id)
            .bind(withdrawal.amount_cents)
            .bind(now_ms())
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            sqlx::query(
                "INSERT INTO distribution_ledger
                 (id,tenant_id,member_id,kind,amount_cents,commission_id,withdrawal_id,note,created_at_unix_ms)
                 VALUES ($1,$2,$3,'withdraw_reject',$4,NULL,$5,$6,$7)",
            )
            .bind(id("dled"))
            .bind(&withdrawal.tenant_id)
            .bind(&withdrawal.member_id)
            .bind(withdrawal.amount_cents)
            .bind(withdrawal_id)
            .bind(note)
            .bind(now_ms())
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        }
        tx.commit().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM distribution_withdrawal WHERE id=$1")
            .bind(withdrawal_id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(withdrawal_from(&row))
    }

    async fn mark_withdraw_paid(
        &self,
        withdrawal_id: &str,
        operator: &str,
        external_ref: &str,
    ) -> Result<Withdrawal, ApiError> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM distribution_withdrawal WHERE id=$1 FOR UPDATE")
            .bind(withdrawal_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(ApiError::NotFound)?;
        let withdrawal = withdrawal_from(&row);
        if withdrawal.status != "approved" {
            return Err(ApiError::Conflict(
                "withdrawal must be approved first".into(),
            ));
        }
        sqlx::query(
            "UPDATE distribution_withdrawal
             SET status='paid', operator=$2, external_ref=$3
             WHERE id=$1",
        )
        .bind(withdrawal_id)
        .bind(operator)
        .bind(external_ref)
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        sqlx::query(
            "UPDATE distribution_account
             SET withdrawn_cents=withdrawn_cents+$3, version=version+1, updated_at_unix_ms=$4
             WHERE tenant_id=$1 AND member_id=$2",
        )
        .bind(&withdrawal.tenant_id)
        .bind(&withdrawal.member_id)
        .bind(withdrawal.amount_cents)
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        let row = sqlx::query("SELECT * FROM distribution_withdrawal WHERE id=$1")
            .bind(withdrawal_id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(withdrawal_from(&row))
    }
}
