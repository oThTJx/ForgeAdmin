use super::*;

#[async_trait]
impl WithdrawalService for MemoryMemberDistribution {
    async fn request_withdraw(
        &self,
        tenant_id: &str,
        member_id: &str,
        amount_cents: i64,
        channel: &str,
        account_name: &str,
        account_no: &str,
    ) -> Result<Withdrawal, ApiError> {
        let scoped = self.scoped();
        self.release_due(now_ms()).await?;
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
        let mut withdrawals = scoped.withdrawals.lock().expect("withdrawals");
        let mut accounts = scoped.accounts.lock().expect("accounts");
        let account = account_for(&mut accounts, tenant_id, member_id);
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
            created_at_unix_ms: now_ms(),
            decided_at_unix_ms: None,
        };
        account.available_cents -= amount_cents;
        account.version += 1;
        account.updated_at_unix_ms = now_ms();
        scoped
            .ledger
            .lock()
            .expect("ledger")
            .push(DistributionLedgerEntry {
                id: id("dled"),
                tenant_id: tenant_id.to_string(),
                member_id: member_id.to_string(),
                kind: "withdraw_apply".into(),
                amount_cents: -amount_cents,
                commission_id: None,
                withdrawal_id: Some(withdrawal.id.clone()),
                note: Some(format!("fee {}", fee)),
                created_at_unix_ms: now_ms(),
            });
        withdrawals.insert(withdrawal.id.clone(), withdrawal.clone());
        Ok(withdrawal)
    }

    async fn withdrawals(&self, filter: WithdrawalFilter) -> Result<Vec<Withdrawal>, ApiError> {
        let scoped = self.scoped();
        let mut rows: Vec<Withdrawal> = scoped
            .withdrawals
            .lock()
            .expect("withdrawals")
            .values()
            .filter(|row| {
                filter
                    .tenant_id
                    .as_deref()
                    .map(|tenant| row.tenant_id == tenant)
                    .unwrap_or(true)
            })
            .filter(|row| {
                filter
                    .member_id
                    .as_deref()
                    .map(|member| row.member_id == member)
                    .unwrap_or(true)
            })
            .filter(|row| {
                filter
                    .status
                    .as_deref()
                    .map(|status| row.status == status)
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.created_at_unix_ms));
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(50).max(1) as usize;
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

    async fn decide_withdraw(
        &self,
        tenant_id: &str,
        withdrawal_id: &str,
        approve: bool,
        operator: &str,
        note: Option<&str>,
    ) -> Result<Withdrawal, ApiError> {
        let scoped = self.scoped();
        let mut withdrawals = scoped.withdrawals.lock().expect("withdrawals");
        let withdrawal = withdrawals
            .get_mut(withdrawal_id)
            .filter(|row| row.tenant_id == tenant_id)
            .ok_or(ApiError::NotFound)?;
        if withdrawal.status != "pending" {
            return Err(ApiError::Conflict("withdrawal is already decided".into()));
        }
        withdrawal.status = if approve { "approved" } else { "rejected" }.into();
        withdrawal.operator = Some(operator.to_string());
        withdrawal.note = note.map(str::to_string);
        withdrawal.decided_at_unix_ms = Some(now_ms());
        if !approve {
            let mut accounts = scoped.accounts.lock().expect("accounts");
            let account = account_for(&mut accounts, &withdrawal.tenant_id, &withdrawal.member_id);
            account.available_cents += withdrawal.amount_cents;
            account.version += 1;
            account.updated_at_unix_ms = now_ms();
            scoped
                .ledger
                .lock()
                .expect("ledger")
                .push(DistributionLedgerEntry {
                    id: id("dled"),
                    tenant_id: withdrawal.tenant_id.clone(),
                    member_id: withdrawal.member_id.clone(),
                    kind: "withdraw_reject".into(),
                    amount_cents: withdrawal.amount_cents,
                    commission_id: None,
                    withdrawal_id: Some(withdrawal.id.clone()),
                    note: note.map(str::to_string),
                    created_at_unix_ms: now_ms(),
                });
        }
        Ok(withdrawal.clone())
    }

    async fn mark_withdraw_paid(
        &self,
        tenant_id: &str,
        withdrawal_id: &str,
        operator: &str,
        external_ref: &str,
    ) -> Result<Withdrawal, ApiError> {
        let scoped = self.scoped();
        let mut withdrawals = scoped.withdrawals.lock().expect("withdrawals");
        let withdrawal = withdrawals
            .get_mut(withdrawal_id)
            .filter(|row| row.tenant_id == tenant_id)
            .ok_or(ApiError::NotFound)?;
        if withdrawal.status != "approved" {
            return Err(ApiError::Conflict(
                "withdrawal must be approved first".into(),
            ));
        }
        withdrawal.status = "paid".into();
        withdrawal.operator = Some(operator.to_string());
        withdrawal.external_ref = Some(external_ref.to_string());
        let mut accounts = scoped.accounts.lock().expect("accounts");
        let account = account_for(&mut accounts, &withdrawal.tenant_id, &withdrawal.member_id);
        account.withdrawn_cents += withdrawal.amount_cents;
        account.version += 1;
        account.updated_at_unix_ms = now_ms();
        Ok(withdrawal.clone())
    }
}
