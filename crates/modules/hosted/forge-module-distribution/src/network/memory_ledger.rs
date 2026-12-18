use super::*;

#[async_trait]
impl CommissionLedger for MemoryMemberDistribution {
    async fn release_due(&self, now_unix_ms: u64) -> Result<usize, ApiError> {
        let scoped = self.scoped();
        let mut commissions = scoped.commissions.lock().expect("commissions");
        let mut accounts = scoped.accounts.lock().expect("accounts");
        let mut ledger = scoped.ledger.lock().expect("ledger");
        let now = now_ms();
        let mut released = 0;
        for commission in commissions.iter_mut().filter(|row| {
            row.status == "frozen"
                && row.available_at_unix_ms > 0
                && row.available_at_unix_ms <= now_unix_ms
        }) {
            let amount = commission.amount_cents - commission.reversed_cents;
            if amount <= 0 {
                commission.status = "cancelled".into();
                continue;
            }
            commission.status = "available".into();
            commission.updated_at_unix_ms = now;
            let account = account_for(
                &mut accounts,
                &commission.tenant_id,
                &commission.receiver_id,
            );
            account.frozen_cents -= amount;
            account.available_cents += amount;
            account.version += 1;
            account.updated_at_unix_ms = now;
            ledger.push(DistributionLedgerEntry {
                id: id("dled"),
                tenant_id: commission.tenant_id.clone(),
                member_id: commission.receiver_id.clone(),
                kind: "commission_release".into(),
                amount_cents: amount,
                commission_id: Some(commission.id.clone()),
                withdrawal_id: None,
                note: None,
                created_at_unix_ms: now,
            });
            released += 1;
        }
        Ok(released)
    }

    async fn commissions(
        &self,
        filter: CommissionFilter,
    ) -> Result<Vec<CommissionRecord>, ApiError> {
        let scoped = self.scoped();
        let mut rows: Vec<CommissionRecord> = scoped
            .commissions
            .lock()
            .expect("commissions")
            .iter()
            .filter(|row| {
                filter
                    .tenant_id
                    .as_deref()
                    .map(|tenant| row.tenant_id == tenant)
                    .unwrap_or(true)
            })
            .filter(|row| {
                filter
                    .receiver_id
                    .as_deref()
                    .map(|receiver| row.receiver_id == receiver)
                    .unwrap_or(true)
            })
            .filter(|row| {
                filter
                    .status
                    .as_deref()
                    .map(|status| row.status == status)
                    .unwrap_or(true)
            })
            .filter(|row| filter.kind.map(|kind| row.kind == kind).unwrap_or(true))
            .filter(|row| {
                filter
                    .source_module
                    .as_deref()
                    .map(|source| row.source_module == source)
                    .unwrap_or(true)
            })
            .filter(|row| {
                filter
                    .source_id_prefix
                    .as_deref()
                    .map(|prefix| row.source_id.starts_with(prefix))
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.created_at_unix_ms));
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(50).max(1) as usize;
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

    async fn ledger(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Vec<DistributionLedgerEntry>, ApiError> {
        let scoped = self.scoped();
        let mut rows: Vec<DistributionLedgerEntry> = scoped
            .ledger
            .lock()
            .expect("ledger")
            .iter()
            .filter(|row| row.tenant_id == tenant_id && row.member_id == member_id)
            .cloned()
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.created_at_unix_ms));
        Ok(rows)
    }
}
