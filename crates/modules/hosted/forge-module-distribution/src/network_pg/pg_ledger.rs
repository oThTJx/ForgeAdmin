use super::*;

#[async_trait]
impl CommissionLedger for PgMemberDistribution {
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
        let prefix = filter
            .source_id_prefix
            .as_ref()
            .map(|value| format!("{value}%"));
        let rows = sqlx::query(
            "SELECT * FROM distribution_commission
             WHERE ($1::text IS NULL OR tenant_id=$1)
               AND ($2::text IS NULL OR receiver_id=$2)
               AND ($3::text IS NULL OR status=$3)
               AND ($4::text IS NULL OR kind=$4)
               AND ($5::text IS NULL OR source_module=$5)
               AND ($6::text IS NULL OR source_id LIKE $6)
             ORDER BY created_at_unix_ms DESC
             LIMIT $7 OFFSET $8",
        )
        .bind(&filter.tenant_id)
        .bind(&filter.receiver_id)
        .bind(&filter.status)
        .bind(filter.kind.map(|kind| kind.as_str()))
        .bind(&filter.source_module)
        .bind(&prefix)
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
}
