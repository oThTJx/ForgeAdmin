use super::*;

#[async_trait]
impl WithdrawalService for PgMemberDistribution {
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
        ensure_account_tx(&mut tx, tenant_id, member_id).await?;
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
        let debited = sqlx::query(
            "UPDATE distribution_account
             SET available_cents=available_cents-$3, version=version+1, updated_at_unix_ms=$4
             WHERE tenant_id=$1 AND member_id=$2 AND available_cents >= $3",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(amount_cents)
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(map_err)?;
        if debited.rows_affected() != 1 {
            return Err(ApiError::Conflict(
                "insufficient available commission".into(),
            ));
        }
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
        tenant_id: &str,
        withdrawal_id: &str,
        approve: bool,
        operator: &str,
        note: Option<&str>,
    ) -> Result<Withdrawal, ApiError> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query(
            "SELECT * FROM distribution_withdrawal WHERE id=$1 AND tenant_id=$2 FOR UPDATE",
        )
            .bind(withdrawal_id)
            .bind(tenant_id)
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
        let row = sqlx::query("SELECT * FROM distribution_withdrawal WHERE id=$1 AND tenant_id=$2")
            .bind(withdrawal_id)
            .bind(tenant_id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(withdrawal_from(&row))
    }

    async fn mark_withdraw_paid(
        &self,
        tenant_id: &str,
        withdrawal_id: &str,
        operator: &str,
        external_ref: &str,
    ) -> Result<Withdrawal, ApiError> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query(
            "SELECT * FROM distribution_withdrawal WHERE id=$1 AND tenant_id=$2 FOR UPDATE",
        )
            .bind(withdrawal_id)
            .bind(tenant_id)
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
        let row = sqlx::query("SELECT * FROM distribution_withdrawal WHERE id=$1 AND tenant_id=$2")
            .bind(withdrawal_id)
            .bind(tenant_id)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
        Ok(withdrawal_from(&row))
    }
}
