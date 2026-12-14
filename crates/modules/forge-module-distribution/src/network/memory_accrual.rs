use super::*;

#[async_trait]
impl CommissionAccrual for MemoryMemberDistribution {
    async fn on_paid(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        source_module: &str,
        source_id: &str,
        base_cents: i64,
    ) -> Result<Vec<CommissionRecord>, ApiError> {
        let rule = self.rule(tenant_id).await?;
        if !rule.enabled || base_cents <= 0 {
            return Ok(Vec::new());
        }
        let members = self.members.lock().expect("members");
        let Some(buyer) = members.get(&(tenant_id.to_string(), buyer_id.to_string())) else {
            return Ok(Vec::new());
        };
        let Some(first) = buyer
            .inviter_id
            .as_ref()
            .and_then(|id| members.get(&(tenant_id.to_string(), id.clone())))
        else {
            return Ok(Vec::new());
        };
        let second = first
            .inviter_id
            .as_ref()
            .and_then(|id| members.get(&(tenant_id.to_string(), id.clone())));
        let first_bps = self.effective_bps(base_cents, rule.first_bps);
        let second_bps = if rule.first_bps > 0 {
            (rule.second_bps as i64 * first_bps as i64 / rule.first_bps as i64) as i32
        } else {
            rule.second_bps
        };
        let mut candidates = vec![(1, first, first_bps)];
        if let Some(second) = second {
            candidates.push((2, second, second_bps));
        }
        let mut commissions = self.commissions.lock().expect("commissions");
        let mut accounts = self.accounts.lock().expect("accounts");
        let mut ledger = self.ledger.lock().expect("ledger");
        let mut created = Vec::new();
        let now = now_ms();
        for (tier, receiver, bps) in candidates {
            if bps <= 0 || receiver.status != "active" {
                continue;
            }
            if commissions.iter().any(|row| {
                row.tenant_id == tenant_id
                    && row.source_module == source_module
                    && row.source_id == source_id
                    && row.receiver_id == receiver.member_id
                    && row.tier == tier
            }) {
                continue;
            }
            let amount = base_cents.saturating_mul(bps as i64) / 10_000;
            if amount <= 0 {
                continue;
            }
            let frozen = rule.frozen_days > 0;
            let available_at = now.saturating_add((rule.frozen_days.max(0) as u64) * 86_400_000);
            let commission = CommissionRecord {
                id: id("com"),
                tenant_id: tenant_id.to_string(),
                source_module: source_module.to_string(),
                source_id: source_id.to_string(),
                buyer_id: buyer_id.to_string(),
                receiver_id: receiver.member_id.clone(),
                tier,
                base_cents,
                bps,
                amount_cents: amount,
                reversed_cents: 0,
                status: if frozen { "frozen" } else { "available" }.into(),
                available_at_unix_ms: if frozen { available_at } else { now },
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
            };
            let account = account_for(&mut accounts, tenant_id, &receiver.member_id);
            if frozen {
                account.frozen_cents += amount;
            } else {
                account.available_cents += amount;
            }
            account.version += 1;
            account.updated_at_unix_ms = now;
            ledger.push(DistributionLedgerEntry {
                id: id("dled"),
                tenant_id: tenant_id.to_string(),
                member_id: receiver.member_id.clone(),
                kind: if frozen {
                    "commission_frozen".into()
                } else {
                    "commission_available".into()
                },
                amount_cents: amount,
                commission_id: Some(commission.id.clone()),
                withdrawal_id: None,
                note: Some(format!("{source_module}:{source_id} tier {tier}")),
                created_at_unix_ms: now,
            });
            commissions.push(commission.clone());
            created.push(commission);
        }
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
        let mut commissions = self.commissions.lock().expect("commissions");
        let mut accounts = self.accounts.lock().expect("accounts");
        let mut ledger = self.ledger.lock().expect("ledger");
        let now = now_ms();
        let mut adjusted = 0;
        for commission in commissions.iter_mut().filter(|row| {
            row.tenant_id == tenant_id
                && row.source_module == source_module
                && row.source_id == source_id
                && row.status != "cancelled"
        }) {
            let remaining = commission.amount_cents - commission.reversed_cents;
            if remaining <= 0 || commission.base_cents <= 0 {
                continue;
            }
            let was_frozen = commission.status == "frozen";
            let reverse = (commission.amount_cents.saturating_mul(refund_cents)
                / commission.base_cents)
                .min(remaining);
            if reverse <= 0 {
                continue;
            }
            commission.reversed_cents += reverse;
            commission.updated_at_unix_ms = now;
            if commission.reversed_cents >= commission.amount_cents {
                commission.status = "cancelled".into();
            }
            let account = account_for(&mut accounts, tenant_id, &commission.receiver_id);
            if was_frozen {
                account.frozen_cents -= reverse;
            } else {
                account.available_cents -= reverse;
            }
            account.version += 1;
            account.updated_at_unix_ms = now;
            ledger.push(DistributionLedgerEntry {
                id: id("dled"),
                tenant_id: tenant_id.to_string(),
                member_id: commission.receiver_id.clone(),
                kind: "commission_refund".into(),
                amount_cents: -reverse,
                commission_id: Some(commission.id.clone()),
                withdrawal_id: None,
                note: Some(format!("refund {source_module}:{source_id}")),
                created_at_unix_ms: now,
            });
            adjusted += 1;
        }
        Ok(adjusted)
    }
}
