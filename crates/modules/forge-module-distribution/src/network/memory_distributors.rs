use super::*;

#[async_trait]
impl DistributorService for MemoryMemberDistribution {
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
}
