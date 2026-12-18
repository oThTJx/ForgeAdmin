use super::*;
use crate::policy::default_level_for;
use forge_module_distribution_api::{CommissionKind, DistributionLevel, LevelProgress, LevelRules};

impl MemoryMemberDistribution {
    pub(super) fn level_metrics(
        &self,
        tenant_id: &str,
        member_id: &str,
        max_depth: i32,
    ) -> LevelProgress {
        let scoped = self.scoped();
        let (commission_cents, team_sales_cents) = {
            let commissions = scoped.commissions.lock().expect("commissions");
            let mut commission = 0i64;
            let mut team_sales = 0i64;
            for row in commissions
                .iter()
                .filter(|row| row.tenant_id == tenant_id && row.receiver_id == member_id)
            {
                commission += row.amount_cents - row.reversed_cents;
                if row.kind == CommissionKind::Order {
                    team_sales += row.base_cents.max(0);
                }
            }
            (commission, team_sales)
        };
        let members = scoped.members.lock().expect("members");
        let direct_invites = members
            .values()
            .filter(|row| {
                row.tenant_id == tenant_id
                    && row.status == "active"
                    && row.inviter_id.as_deref() == Some(member_id)
            })
            .count() as i64;
        let mut frontier = vec![member_id.to_string()];
        let mut team_size = 0i64;
        for _ in 0..max_depth.max(1) {
            let mut next = Vec::new();
            for parent in frontier.iter() {
                for row in members.values().filter(|row| {
                    row.tenant_id == tenant_id && row.inviter_id.as_deref() == Some(parent.as_str())
                }) {
                    team_size += 1;
                    next.push(row.member_id.clone());
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        LevelProgress {
            commission_cents,
            team_sales_cents,
            direct_invites,
            team_size,
        }
    }
}

#[async_trait]
impl LevelRules for MemoryMemberDistribution {
    async fn list_levels(&self, tenant_id: &str) -> Result<Vec<DistributionLevel>, ApiError> {
        let scoped = self.scoped();
        let mut rows: Vec<_> = scoped
            .levels
            .lock()
            .expect("levels")
            .iter()
            .filter(|row| row.tenant_id == tenant_id)
            .cloned()
            .collect();
        rows.sort_by_key(|row| row.rank);
        Ok(rows)
    }

    async fn upsert_level(&self, level: DistributionLevel) -> Result<DistributionLevel, ApiError> {
        let scoped = self.scoped();
        level.validate()?;
        let mut levels = scoped.levels.lock().expect("levels");
        let now = now_ms();
        let provided_id = if level.id.trim().is_empty() {
            None
        } else {
            Some(level.id.clone())
        };
        if let Some(provided) = provided_id.as_deref() {
            if levels
                .iter()
                .any(|row| row.id == provided && row.tenant_id != level.tenant_id)
            {
                return Err(ApiError::Conflict(
                    "level id belongs to another tenant".into(),
                ));
            }
        }
        let target_id = provided_id.clone().unwrap_or_else(|| id("dlv"));
        if levels.iter().any(|row| {
            row.tenant_id == level.tenant_id && row.rank == level.rank && row.id != target_id
        }) {
            return Err(ApiError::Conflict("level rank already used".into()));
        }
        if level.is_default {
            for row in levels
                .iter_mut()
                .filter(|row| row.tenant_id == level.tenant_id && row.id != target_id)
            {
                row.is_default = false;
            }
        }
        let existing_index = levels
            .iter()
            .position(|row| row.tenant_id == level.tenant_id && row.id == target_id)
            .or_else(|| {
                provided_id.is_none().then(|| {
                    levels
                        .iter()
                        .position(|row| row.tenant_id == level.tenant_id && row.rank == level.rank)
                })?
            });
        if let Some(index) = existing_index {
            let existing = &mut levels[index];
            existing.rank = level.rank;
            existing.name = level.name;
            existing.enabled = level.enabled;
            existing.is_default = level.is_default;
            existing.first_bps = level.first_bps;
            existing.second_bps = level.second_bps;
            existing.first_cents = level.first_cents;
            existing.second_cents = level.second_cents;
            existing.self_bps = level.self_bps;
            existing.self_cents = level.self_cents;
            existing.invite_reward_cents = level.invite_reward_cents;
            existing.min_commission_cents = level.min_commission_cents;
            existing.min_team_sales_cents = level.min_team_sales_cents;
            existing.min_direct_invites = level.min_direct_invites;
            existing.min_team_size = level.min_team_size;
            existing.updated_at_unix_ms = now;
            return Ok(existing.clone());
        }
        let stored = DistributionLevel {
            id: target_id,
            updated_at_unix_ms: now,
            ..level
        };
        levels.push(stored.clone());
        Ok(stored)
    }

    async fn delete_level(&self, tenant_id: &str, level_id: &str) -> Result<(), ApiError> {
        let scoped = self.scoped();
        let mut levels = scoped.levels.lock().expect("levels");
        let Some(row) = levels
            .iter()
            .find(|row| row.tenant_id == tenant_id && row.id == level_id)
        else {
            return Err(ApiError::NotFound);
        };
        if row.is_default {
            return Err(ApiError::Conflict(
                "the default level cannot be deleted".into(),
            ));
        }
        let in_use = scoped
            .members
            .lock()
            .expect("members")
            .values()
            .any(|member| {
                member.tenant_id == tenant_id && member.level_id.as_deref() == Some(level_id)
            });
        if in_use {
            return Err(ApiError::Conflict(
                "level is assigned to distributors".into(),
            ));
        }
        let catalog_referenced = scoped
            .catalog
            .lock()
            .expect("catalog")
            .iter()
            .any(|row| row.tenant_id == tenant_id && row.level_id.as_deref() == Some(level_id));
        if catalog_referenced {
            return Err(ApiError::Conflict(
                "level is referenced by product/SKU rules".into(),
            ));
        }
        levels.retain(|row| !(row.tenant_id == tenant_id && row.id == level_id));
        Ok(())
    }

    async fn set_member_level(
        &self,
        tenant_id: &str,
        member_id: &str,
        level_id: Option<&str>,
    ) -> Result<Distributor, ApiError> {
        let scoped = self.scoped();
        let resolved = match level_id {
            Some(level_id) => scoped
                .levels
                .lock()
                .expect("levels")
                .iter()
                .find(|row| row.tenant_id == tenant_id && row.id == level_id)
                .map(|row| row.id.clone())
                .ok_or(ApiError::NotFound)?,
            None => default_level_for(&scoped.levels.lock().expect("levels"), tenant_id)
                .map(|row| row.id.clone())
                .ok_or_else(|| ApiError::Conflict("no default level configured".into()))?,
        };
        let mut members = scoped.members.lock().expect("members");
        let member = members
            .get_mut(&(tenant_id.to_string(), member_id.to_string()))
            .ok_or(ApiError::NotFound)?;
        member.level_id = Some(resolved);
        member.level_manual = true;
        member.level_changed_at_unix_ms = now_ms();
        Ok(member.clone())
    }

    async fn clear_manual_level(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Distributor, ApiError> {
        let scoped = self.scoped();
        let default = default_level_for(&scoped.levels.lock().expect("levels"), tenant_id)
            .map(|row| row.id.clone())
            .ok_or_else(|| ApiError::Conflict("no default level configured".into()))?;
        let mut members = scoped.members.lock().expect("members");
        let member = members
            .get_mut(&(tenant_id.to_string(), member_id.to_string()))
            .ok_or(ApiError::NotFound)?;
        member.level_id = Some(default);
        member.level_manual = false;
        member.level_changed_at_unix_ms = now_ms();
        Ok(member.clone())
    }

    async fn evaluate_member(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Distributor, ApiError> {
        let scoped = self.scoped();
        let rule = self.rule(tenant_id).await?;
        let levels = scoped.levels.lock().expect("levels").clone();
        {
            let members = scoped.members.lock().expect("members");
            let member = members
                .get(&(tenant_id.to_string(), member_id.to_string()))
                .ok_or(ApiError::NotFound)?;
            if member.level_manual {
                return Ok(member.clone());
            }
        }
        let metrics = self.level_metrics(tenant_id, member_id, rule.max_depth);
        let Some(target) = crate::policy::target_level(&levels, &metrics) else {
            let members = scoped.members.lock().expect("members");
            return members
                .get(&(tenant_id.to_string(), member_id.to_string()))
                .cloned()
                .ok_or(ApiError::NotFound);
        };
        let mut members = scoped.members.lock().expect("members");
        let member = members
            .get_mut(&(tenant_id.to_string(), member_id.to_string()))
            .ok_or(ApiError::NotFound)?;
        if member.level_id.as_deref() != Some(target.id.as_str()) {
            member.level_id = Some(target.id.clone());
            member.level_changed_at_unix_ms = now_ms();
        }
        Ok(member.clone())
    }
}
