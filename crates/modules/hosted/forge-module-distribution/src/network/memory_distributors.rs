use super::*;
use crate::policy::default_level_for;
use forge_module_distribution_api::{CommissionKind, CommissionMode, LevelRules};

#[async_trait]
impl DistributorService for MemoryMemberDistribution {
    async fn ensure_distributor(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Distributor, ApiError> {
        let scoped = self.scoped();
        if member_id.trim().is_empty() {
            return Err(ApiError::Invalid("member_id required".into()));
        }
        let rule = self.rule(tenant_id).await?;
        if !rule.enabled {
            return Err(ApiError::Conflict("distribution is disabled".into()));
        }
        let default_level = {
            let levels = scoped.levels.lock().expect("levels");
            crate::policy::default_level_for(&levels, tenant_id).map(|row| row.id.clone())
        };
        let mut members = scoped.members.lock().expect("members");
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
            level_id: default_level,
            level_manual: false,
            level_changed_at_unix_ms: 0,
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
        let scoped = self.scoped();
        let rule = self.rule(tenant_id).await?;
        if !rule.enabled {
            return Err(ApiError::Conflict("distribution is disabled".into()));
        }
        let code = invite_code.trim().to_uppercase();
        if code.is_empty() {
            return Err(ApiError::Invalid("invite_code required".into()));
        }
        let levels = scoped.levels.lock().expect("levels").clone();
        let default_level = default_level_for(&levels, tenant_id).map(|row| row.id.clone());
        let (distributor, inviter, newly_bound, chain) = {
            let mut members = scoped.members.lock().expect("members");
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
            if let Some(existing) = members.get_mut(&key) {
                if existing.inviter_id.as_deref() == Some(inviter.member_id.as_str()) {
                    (existing.clone(), inviter, false, Vec::new())
                } else if existing.inviter_id.is_some() {
                    return Err(ApiError::Conflict("member already has an inviter".into()));
                } else {
                    existing.inviter_id = Some(inviter.member_id.clone());
                    existing.depth = depth;
                    if existing.level_id.is_none() {
                        existing.level_id = default_level.clone();
                    }
                    (existing.clone(), inviter, true, Vec::new())
                }
            } else {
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
                    inviter_id: Some(inviter.member_id.clone()),
                    depth,
                    status: "active".into(),
                    level_id: default_level.clone(),
                    level_manual: false,
                    level_changed_at_unix_ms: 0,
                    joined_at_unix_ms: now_ms(),
                };
                members.insert(key, distributor.clone());
                (distributor, inviter, true, Vec::new())
            }
        };
        let mut chain = chain;
        if newly_bound {
            let inviter_level = crate::policy::level_for_member(&levels, &inviter).cloned();
            let reward = inviter_level
                .as_ref()
                .and_then(|row| row.invite_reward_cents)
                .unwrap_or(rule.invite_reward_cents);
            self.pay_invite_reward(
                tenant_id,
                &inviter.member_id,
                member_id,
                inviter_level.as_ref().map(|row| row.id.clone()),
                reward,
                rule.frozen_days,
            )?;
            chain.push(inviter.member_id.clone());
            let mut cursor = inviter.inviter_id.clone();
            let mut steps = 0;
            while let Some(current) = cursor {
                chain.push(current.clone());
                steps += 1;
                if steps >= rule.max_depth {
                    break;
                }
                cursor = scoped
                    .members
                    .lock()
                    .expect("members")
                    .get(&(tenant_id.to_string(), current.clone()))
                    .and_then(|row| row.inviter_id.clone());
            }
        }
        for id in chain {
            let _ = self.evaluate_member(tenant_id, &id).await;
        }
        Ok(distributor)
    }

    async fn distributor(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Option<Distributor>, ApiError> {
        let scoped = self.scoped();
        let found = scoped
            .members
            .lock()
            .expect("members")
            .get(&(tenant_id.to_string(), member_id.to_string()))
            .cloned();
        Ok(found)
    }

    async fn overview(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<DistributionOverview, ApiError> {
        let scoped = self.scoped();
        self.release_due(now_ms()).await?;
        let distributor = self
            .distributor(tenant_id, member_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let rule = self.rule(tenant_id).await?;
        let (level, next_level) = {
            let levels = scoped.levels.lock().expect("levels");
            let current = crate::policy::level_for_member(&levels, &distributor).cloned();
            let next = current.as_ref().and_then(|current| {
                levels
                    .iter()
                    .filter(|row| {
                        row.tenant_id == tenant_id && row.enabled && row.rank > current.rank
                    })
                    .min_by_key(|row| row.rank)
                    .cloned()
            });
            (current, next)
        };
        let account = scoped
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
        let direct_count = scoped
            .members
            .lock()
            .expect("members")
            .values()
            .filter(|row| {
                row.tenant_id == tenant_id && row.inviter_id.as_deref() == Some(member_id)
            })
            .count() as i64;
        let progress = self.level_metrics(tenant_id, member_id, rule.max_depth);
        Ok(DistributionOverview {
            distributor,
            account: account.clone(),
            rule,
            level,
            next_level,
            progress,
            direct_count,
            team_count: team.len() as i64,
            pending_cents: account.frozen_cents,
        })
    }
}

impl MemoryMemberDistribution {
    fn pay_invite_reward(
        &self,
        tenant_id: &str,
        inviter_id: &str,
        invitee_id: &str,
        inviter_level_id: Option<String>,
        reward_cents: i64,
        frozen_days: i64,
    ) -> Result<(), ApiError> {
        let scoped = self.scoped();
        if reward_cents <= 0 {
            return Ok(());
        }
        let mut commissions = scoped.commissions.lock().expect("commissions");
        if commissions.iter().any(|row| {
            row.tenant_id == tenant_id
                && row.source_module == "distribution"
                && row.source_id == invitee_id
                && row.receiver_id == inviter_id
                && row.kind == CommissionKind::Invite
        }) {
            return Ok(());
        }
        let now = now_ms();
        let frozen = frozen_days > 0;
        let available_at = now.saturating_add((frozen_days.max(0) as u64) * 86_400_000);
        let commission = CommissionRecord {
            id: id("com"),
            tenant_id: tenant_id.to_string(),
            source_module: "distribution".into(),
            source_id: invitee_id.to_string(),
            buyer_id: invitee_id.to_string(),
            receiver_id: inviter_id.to_string(),
            kind: CommissionKind::Invite,
            tier: 0,
            level_id: inviter_level_id,
            commission_mode: Some(CommissionMode::Fixed),
            region_level: None,
            quantity: 1,
            base_cents: 0,
            bps: 0,
            amount_cents: reward_cents,
            reversed_cents: 0,
            status: if frozen { "frozen" } else { "available" }.into(),
            product_id: None,
            sku_id: None,
            available_at_unix_ms: if frozen { available_at } else { now },
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        let mut accounts = scoped.accounts.lock().expect("accounts");
        let account = account_for(&mut accounts, tenant_id, inviter_id);
        if frozen {
            account.frozen_cents += reward_cents;
        } else {
            account.available_cents += reward_cents;
        }
        account.version += 1;
        account.updated_at_unix_ms = now;
        scoped
            .ledger
            .lock()
            .expect("ledger")
            .push(DistributionLedgerEntry {
                id: id("dled"),
                tenant_id: tenant_id.to_string(),
                member_id: inviter_id.to_string(),
                kind: if frozen {
                    "commission_frozen".into()
                } else {
                    "commission_available".into()
                },
                amount_cents: reward_cents,
                commission_id: Some(commission.id.clone()),
                withdrawal_id: None,
                note: Some(format!("invite {invitee_id}")),
                created_at_unix_ms: now,
            });
        commissions.push(commission);
        Ok(())
    }
}
