use super::*;

#[async_trait]
impl DistributorService for PgMemberDistribution {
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
}
