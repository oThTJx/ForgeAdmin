//! Member distribution network (3-level tree, 2-tier commission).

use std::collections::BTreeMap;
use std::sync::Mutex;

use async_trait::async_trait;
use forge_module_distribution_api::{
    ApiError, CommissionFilter, CommissionRecord, DistributionAccount, DistributionHooks,
    DistributionLedgerEntry, DistributionOverview, DistributionRule, Distributor,
    DistributorAdminView, DistributorFilter, MemberDistributionService, Withdrawal,
    WithdrawalFilter,
};
use uuid::Uuid;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn id(prefix: &str) -> String {
    format!("{prefix}_{}", Uuid::new_v4().simple())
}

fn rule_for(rules: &BTreeMap<Option<String>, DistributionRule>, tenant: &str) -> DistributionRule {
    rules
        .get(&Some(tenant.to_string()))
        .or_else(|| rules.get(&None))
        .cloned()
        .unwrap_or_else(|| DistributionRule::default_for(Some(tenant.to_string())))
}

fn account_for<'a>(
    accounts: &'a mut BTreeMap<(String, String), DistributionAccount>,
    tenant: &str,
    member: &str,
) -> &'a mut DistributionAccount {
    accounts
        .entry((tenant.to_string(), member.to_string()))
        .or_insert_with(|| DistributionAccount {
            tenant_id: tenant.to_string(),
            member_id: member.to_string(),
            frozen_cents: 0,
            available_cents: 0,
            withdrawn_cents: 0,
            version: 1,
            updated_at_unix_ms: now_ms(),
        })
}

#[derive(Default)]
pub struct MemoryMemberDistribution {
    rules: Mutex<BTreeMap<Option<String>, DistributionRule>>,
    members: Mutex<BTreeMap<(String, String), Distributor>>,
    accounts: Mutex<BTreeMap<(String, String), DistributionAccount>>,
    commissions: Mutex<Vec<CommissionRecord>>,
    ledger: Mutex<Vec<DistributionLedgerEntry>>,
    withdrawals: Mutex<BTreeMap<String, Withdrawal>>,
    hooks: Mutex<DistributionHooks>,
}

impl MemoryMemberDistribution {
    pub fn new() -> Self {
        Self::default()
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
impl MemberDistributionService for MemoryMemberDistribution {
    async fn rule(&self, tenant_id: &str) -> Result<DistributionRule, ApiError> {
        Ok(rule_for(&self.rules.lock().expect("rules"), tenant_id))
    }

    fn install_hooks(&self, hooks: DistributionHooks) -> Result<(), ApiError> {
        *self.hooks.lock().expect("hooks") = hooks;
        Ok(())
    }

    async fn upsert_rule(&self, mut rule: DistributionRule) -> Result<DistributionRule, ApiError> {
        rule.validate()?;
        rule.updated_at_unix_ms = now_ms();
        self.rules
            .lock()
            .expect("rules")
            .insert(rule.tenant_id.clone(), rule.clone());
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
        let mut members = self.members.lock().expect("members");
        if let Some(existing) = members.get(&(tenant_id.to_string(), member_id.to_string())) {
            return Ok(existing.clone());
        }
        let mut code = id("D").chars().take(9).collect::<String>().to_uppercase();
        while members
            .values()
            .any(|row| row.tenant_id == tenant_id && row.invite_code == code)
        {
            code = id("D").chars().take(9).collect::<String>().to_uppercase();
        }
        let distributor = Distributor {
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            invite_code: code,
            inviter_id: None,
            depth: 1,
            status: "active".into(),
            joined_at_unix_ms: now_ms(),
        };
        members.insert(
            (tenant_id.to_string(), member_id.to_string()),
            distributor.clone(),
        );
        Ok(distributor)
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
        let mut members = self.members.lock().expect("members");
        let inviter = members
            .values()
            .find(|row| {
                row.tenant_id == tenant_id && row.invite_code == code && row.status == "active"
            })
            .cloned()
            .ok_or(ApiError::NotFound)?;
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
            cursor = members
                .get(&(tenant_id.to_string(), current))
                .and_then(|row| row.inviter_id.clone());
        }
        let key = (tenant_id.to_string(), member_id.to_string());
        if let Some(existing) = members.get(&key) {
            if existing.inviter_id.as_deref() == Some(inviter.member_id.as_str()) {
                return Ok(existing.clone());
            }
            if existing.inviter_id.is_some() {
                return Err(ApiError::Conflict("member already has an inviter".into()));
            }
        }
        let mut code = id("D").chars().take(9).collect::<String>().to_uppercase();
        while members
            .values()
            .any(|row| row.tenant_id == tenant_id && row.invite_code == code)
        {
            code = id("D").chars().take(9).collect::<String>().to_uppercase();
        }
        let distributor = Distributor {
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            invite_code: code,
            inviter_id: Some(inviter.member_id),
            depth,
            status: "active".into(),
            joined_at_unix_ms: now_ms(),
        };
        members.insert(key, distributor.clone());
        Ok(distributor)
    }

    async fn distributor(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Option<Distributor>, ApiError> {
        Ok(self
            .members
            .lock()
            .expect("members")
            .get(&(tenant_id.to_string(), member_id.to_string()))
            .cloned())
    }

    async fn overview(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<DistributionOverview, ApiError> {
        self.release_due(now_ms()).await?;
        let distributor = self.ensure_distributor(tenant_id, member_id).await?;
        let rule = self.rule(tenant_id).await?;
        let account = self
            .accounts
            .lock()
            .expect("accounts")
            .get(&(tenant_id.to_string(), member_id.to_string()))
            .cloned()
            .unwrap_or_else(|| DistributionAccount {
                tenant_id: tenant_id.to_string(),
                member_id: member_id.to_string(),
                frozen_cents: 0,
                available_cents: 0,
                withdrawn_cents: 0,
                version: 1,
                updated_at_unix_ms: now_ms(),
            });
        let team = self.team(tenant_id, member_id, rule.max_depth).await?;
        let direct_count = self
            .members
            .lock()
            .expect("members")
            .values()
            .filter(|row| {
                row.tenant_id == tenant_id && row.inviter_id.as_deref() == Some(member_id)
            })
            .count() as i64;
        Ok(DistributionOverview {
            distributor,
            account: account.clone(),
            rule,
            direct_count,
            team_count: team.len() as i64,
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
        let members = self.members.lock().expect("members");
        let mut current = vec![member_id.to_string()];
        let mut out = Vec::new();
        for _ in 0..depth {
            let mut next = Vec::new();
            for parent in &current {
                for row in members.values().filter(|row| {
                    row.tenant_id == tenant_id && row.inviter_id.as_deref() == Some(parent.as_str())
                }) {
                    out.push(row.clone());
                    next.push(row.member_id.clone());
                }
            }
            if next.is_empty() {
                break;
            }
            current = next;
        }
        Ok(out)
    }

    async fn distributors(
        &self,
        filter: DistributorFilter,
    ) -> Result<Vec<DistributorAdminView>, ApiError> {
        let members = self.members.lock().expect("members");
        let mut accounts = self.accounts.lock().expect("accounts");
        let needle = filter.query.as_ref().map(|q| q.to_lowercase());
        let mut rows: Vec<DistributorAdminView> = members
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
                    .status
                    .as_deref()
                    .map(|status| row.status == status)
                    .unwrap_or(true)
            })
            .filter(|row| {
                needle.as_ref().is_none_or(|query| {
                    row.member_id.to_lowercase().contains(query)
                        || row.invite_code.to_lowercase().contains(query)
                })
            })
            .map(|row| DistributorAdminView {
                distributor: row.clone(),
                account: account_for(&mut accounts, &row.tenant_id, &row.member_id).clone(),
                inviter_name: row.inviter_id.clone(),
            })
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.distributor.joined_at_unix_ms));
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(50).max(1) as usize;
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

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

    async fn release_due(&self, now_unix_ms: u64) -> Result<usize, ApiError> {
        let mut commissions = self.commissions.lock().expect("commissions");
        let mut accounts = self.accounts.lock().expect("accounts");
        let mut ledger = self.ledger.lock().expect("ledger");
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
        let mut rows: Vec<CommissionRecord> = self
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
        let mut rows: Vec<DistributionLedgerEntry> = self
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

    async fn request_withdraw(
        &self,
        tenant_id: &str,
        member_id: &str,
        amount_cents: i64,
        channel: &str,
        account_name: &str,
        account_no: &str,
    ) -> Result<Withdrawal, ApiError> {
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
        let mut withdrawals = self.withdrawals.lock().expect("withdrawals");
        let mut accounts = self.accounts.lock().expect("accounts");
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
        self.ledger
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
        let mut rows: Vec<Withdrawal> = self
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
        withdrawal_id: &str,
        approve: bool,
        operator: &str,
        note: Option<&str>,
    ) -> Result<Withdrawal, ApiError> {
        let mut withdrawals = self.withdrawals.lock().expect("withdrawals");
        let withdrawal = withdrawals
            .get_mut(withdrawal_id)
            .ok_or(ApiError::NotFound)?;
        if withdrawal.status != "pending" {
            return Err(ApiError::Conflict("withdrawal is already decided".into()));
        }
        withdrawal.status = if approve { "approved" } else { "rejected" }.into();
        withdrawal.operator = Some(operator.to_string());
        withdrawal.note = note.map(str::to_string);
        withdrawal.decided_at_unix_ms = Some(now_ms());
        if !approve {
            let mut accounts = self.accounts.lock().expect("accounts");
            let account = account_for(&mut accounts, &withdrawal.tenant_id, &withdrawal.member_id);
            account.available_cents += withdrawal.amount_cents;
            account.version += 1;
            account.updated_at_unix_ms = now_ms();
            self.ledger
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
        withdrawal_id: &str,
        operator: &str,
        external_ref: &str,
    ) -> Result<Withdrawal, ApiError> {
        let mut withdrawals = self.withdrawals.lock().expect("withdrawals");
        let withdrawal = withdrawals
            .get_mut(withdrawal_id)
            .ok_or(ApiError::NotFound)?;
        if withdrawal.status != "approved" {
            return Err(ApiError::Conflict(
                "withdrawal must be approved first".into(),
            ));
        }
        withdrawal.status = "paid".into();
        withdrawal.operator = Some(operator.to_string());
        withdrawal.external_ref = Some(external_ref.to_string());
        let mut accounts = self.accounts.lock().expect("accounts");
        let account = account_for(&mut accounts, &withdrawal.tenant_id, &withdrawal.member_id);
        account.withdrawn_cents += withdrawal.amount_cents;
        account.version += 1;
        account.updated_at_unix_ms = now_ms();
        Ok(withdrawal.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_module_distribution_api::{CommissionFilter, DistributionRule, WithdrawalFilter};

    async fn enabled_store() -> MemoryMemberDistribution {
        let store = MemoryMemberDistribution::new();
        store
            .upsert_rule(DistributionRule {
                tenant_id: Some("t1".into()),
                enabled: true,
                first_bps: 1000,
                second_bps: 500,
                max_depth: 3,
                frozen_days: 7,
                min_withdraw_cents: 0,
                withdraw_fee_bps: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        store
    }

    #[tokio::test]
    async fn three_level_tree_and_two_tier_commission() {
        let store = enabled_store().await;
        let a = store.ensure_distributor("t1", "A").await.unwrap();
        let b = store.bind("t1", "B", &a.invite_code).await.unwrap();
        let c = store.bind("t1", "C", &b.invite_code).await.unwrap();
        assert_eq!(c.depth, 3);
        assert!(store.bind("t1", "D", &c.invite_code).await.is_err());
        assert!(store.bind("t1", "A", &c.invite_code).await.is_err());

        let commissions = store
            .on_paid("t1", "C", "mall", "ord-1", 10_000)
            .await
            .unwrap();
        assert_eq!(commissions.len(), 2);
        let b_commission = commissions
            .iter()
            .find(|row| row.receiver_id == "B")
            .unwrap();
        let a_commission = commissions
            .iter()
            .find(|row| row.receiver_id == "A")
            .unwrap();
        assert_eq!((b_commission.tier, b_commission.amount_cents), (1, 1000));
        assert_eq!((a_commission.tier, a_commission.amount_cents), (2, 500));
        assert_eq!(
            store
                .overview("t1", "B")
                .await
                .unwrap()
                .account
                .frozen_cents,
            1000
        );
        assert_eq!(
            store
                .on_paid("t1", "C", "mall", "ord-1", 10_000)
                .await
                .unwrap()
                .len(),
            0
        );
    }

    #[tokio::test]
    async fn contribution_hook_scales_both_commission_tiers() {
        use forge_module_distribution_api::DistributionHook;
        use std::sync::Arc;

        struct FlatTwelvePercent;
        impl DistributionHook for FlatTwelvePercent {
            fn code(&self) -> &'static str {
                "flat-1200"
            }
            fn commission_bps(&self, _total_cents: i64, _base_bps: u32) -> u32 {
                1200
            }
        }

        let store = enabled_store().await;
        store
            .install_hooks(DistributionHooks {
                items: vec![Arc::new(FlatTwelvePercent)],
            })
            .unwrap();
        let a = store.ensure_distributor("t1", "A").await.unwrap();
        let b = store.bind("t1", "B", &a.invite_code).await.unwrap();
        store.bind("t1", "C", &b.invite_code).await.unwrap();
        let commissions = store
            .on_paid("t1", "C", "mall", "ord-hook", 10_000)
            .await
            .unwrap();
        let first = commissions
            .iter()
            .find(|row| row.receiver_id == "B")
            .unwrap();
        let second = commissions
            .iter()
            .find(|row| row.receiver_id == "A")
            .unwrap();
        assert_eq!(first.bps, 1200);
        assert_eq!(second.bps, 600);
    }

    #[tokio::test]
    async fn release_refund_and_withdraw_flow() {
        let store = enabled_store().await;
        let a = store.ensure_distributor("t1", "A").await.unwrap();
        let _b = store.bind("t1", "B", &a.invite_code).await.unwrap();
        store
            .on_paid("t1", "B", "mall", "ord-2", 10_000)
            .await
            .unwrap();
        assert_eq!(store.release_due(u64::MAX).await.unwrap(), 1);
        let account = store.overview("t1", "A").await.unwrap().account;
        assert_eq!(account.available_cents, 1000);
        assert_eq!(account.frozen_cents, 0);

        assert_eq!(
            store.on_refund("t1", "mall", "ord-2", 5_000).await.unwrap(),
            1
        );
        let account = store.overview("t1", "A").await.unwrap().account;
        assert_eq!(account.available_cents, 500);
        let records = store
            .commissions(CommissionFilter {
                tenant_id: Some("t1".into()),
                receiver_id: Some("A".into()),
                status: None,
                limit: None,
                offset: None,
            })
            .await
            .unwrap();
        assert_eq!(records[0].reversed_cents, 500);

        let withdrawal = store
            .request_withdraw("t1", "A", 500, "bank", "A", "6222")
            .await
            .unwrap();
        assert_eq!(withdrawal.net_cents, 500);
        let approved = store
            .decide_withdraw(&withdrawal.id, true, "ops", None)
            .await
            .unwrap();
        assert_eq!(approved.status, "approved");
        let paid = store
            .mark_withdraw_paid(&withdrawal.id, "ops", "tx-1")
            .await
            .unwrap();
        assert_eq!(paid.status, "paid");
        let account = store.overview("t1", "A").await.unwrap().account;
        assert_eq!(account.available_cents, 0);
        assert_eq!(account.withdrawn_cents, 500);
        let withdrawals = store
            .withdrawals(WithdrawalFilter {
                tenant_id: Some("t1".into()),
                member_id: Some("A".into()),
                status: None,
                limit: None,
                offset: None,
            })
            .await
            .unwrap();
        assert_eq!(withdrawals.len(), 1);
    }
}
