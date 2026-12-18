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
        let default_level = sqlx::query(
            "SELECT id FROM distribution_level
             WHERE tenant_id=$1 AND is_default=true AND enabled=true LIMIT 1",
        )
        .bind(tenant_id)
        .fetch_optional(self.pool())
        .await
        .map_err(map_err)?
        .map(|row| row.get::<String, _>("id"));
        for _ in 0..5 {
            let code = new_invite_code();
            let row = sqlx::query(
                "INSERT INTO distribution_member
                 (tenant_id,member_id,invite_code,depth,status,level_id,joined_at_unix_ms)
                 VALUES ($1,$2,$3,1,'active',$4,$5)
                 ON CONFLICT DO NOTHING
                 RETURNING *",
            )
            .bind(tenant_id)
            .bind(member_id)
            .bind(&code)
            .bind(default_level.as_deref())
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
        let default_level = sqlx::query(
            "SELECT * FROM distribution_level
             WHERE tenant_id=$1 AND is_default=true AND enabled=true LIMIT 1",
        )
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?;
        let existing = sqlx::query(
            "SELECT * FROM distribution_member WHERE tenant_id=$1 AND member_id=$2 FOR UPDATE",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?;
        let (distributor, newly_bound) = if let Some(existing) = existing {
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
                 SET inviter_id=$3, depth=$4, status='active',
                     level_id=COALESCE(level_id, $5)
                 WHERE tenant_id=$1 AND member_id=$2
                 RETURNING *",
            )
            .bind(tenant_id)
            .bind(member_id)
            .bind(&inviter.member_id)
            .bind(depth)
            .bind(default_level.as_ref().map(|row| row.get::<String, _>("id")))
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?;
            (distributor_from(&row), true)
        } else {
            let code = new_invite_code();
            let row = sqlx::query(
                "INSERT INTO distribution_member
                 (tenant_id,member_id,invite_code,inviter_id,depth,status,level_id,joined_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,'active',$6,$7)
                 RETURNING *",
            )
            .bind(tenant_id)
            .bind(member_id)
            .bind(code)
            .bind(&inviter.member_id)
            .bind(depth)
            .bind(default_level.as_ref().map(|row| row.get::<String, _>("id")))
            .bind(now_ms())
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?;
            (distributor_from(&row), true)
        };
        if newly_bound {
            let inviter_level = match inviter.level_id.as_deref() {
                Some(level_id) => {
                    sqlx::query("SELECT * FROM distribution_level WHERE tenant_id=$1 AND id=$2")
                        .bind(tenant_id)
                        .bind(level_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(map_err)?
                }
                None => default_level,
            };
            let inviter_level_id = inviter_level.as_ref().map(|row| row.get::<String, _>("id"));
            let reward = inviter_level
                .as_ref()
                .and_then(|row| row.get::<Option<i64>, _>("invite_reward_cents"))
                .unwrap_or(rule.invite_reward_cents);
            if reward > 0 {
                let now = now_ms();
                let frozen = rule.frozen_days > 0;
                let available_at = if frozen {
                    now + rule.frozen_days.max(0) * 86_400_000
                } else {
                    now
                };
                let inserted = sqlx::query(
                    "INSERT INTO distribution_commission
                     (id,tenant_id,source_module,source_id,buyer_id,receiver_id,kind,tier,level_id,commission_mode,region_level,quantity,base_cents,bps,amount_cents,reversed_cents,status,product_id,sku_id,available_at_unix_ms,created_at_unix_ms,updated_at_unix_ms)
                     VALUES ($1,$2,'distribution',$3,$3,$4,'invite',0,$5,'fixed',NULL,1,0,0,$6,0,$7,NULL,NULL,$8,$9,$9)
                     ON CONFLICT (tenant_id, tenant_product_id, source_module, source_id, receiver_id, kind, tier, region_level) DO NOTHING
                     RETURNING id",
                )
                .bind(id("com"))
                .bind(tenant_id)
                .bind(member_id)
                .bind(&inviter.member_id)
                .bind(&inviter_level_id)
                .bind(reward)
                .bind(if frozen { "frozen" } else { "available" })
                .bind(available_at)
                .bind(now)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?;
                if inserted.is_some() {
                    ensure_account_tx(&mut tx, tenant_id, &inviter.member_id).await?;
                    if frozen {
                        sqlx::query(
                            "UPDATE distribution_account
                             SET frozen_cents=frozen_cents+$3, version=version+1, updated_at_unix_ms=$4
                             WHERE tenant_id=$1 AND member_id=$2",
                        )
                        .bind(tenant_id)
                        .bind(&inviter.member_id)
                        .bind(reward)
                        .bind(now)
                        .execute(&mut *tx)
                        .await
                        .map_err(map_err)?;
                    } else {
                        sqlx::query(
                            "UPDATE distribution_account
                             SET available_cents=available_cents+$3, version=version+1, updated_at_unix_ms=$4
                             WHERE tenant_id=$1 AND member_id=$2",
                        )
                        .bind(tenant_id)
                        .bind(&inviter.member_id)
                        .bind(reward)
                        .bind(now)
                        .execute(&mut *tx)
                        .await
                        .map_err(map_err)?;
                    }
                    sqlx::query(
                        "INSERT INTO distribution_ledger
                         (id,tenant_id,member_id,kind,amount_cents,commission_id,withdrawal_id,note,created_at_unix_ms)
                         VALUES ($1,$2,$3,$4,$5,NULL,NULL,$6,$7)",
                    )
                    .bind(id("dled"))
                    .bind(tenant_id)
                    .bind(&inviter.member_id)
                    .bind(if frozen {
                        "commission_frozen"
                    } else {
                        "commission_available"
                    })
                    .bind(reward)
                    .bind(format!("invite {member_id}"))
                    .bind(now)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_err)?;
                }
            }
        }
        tx.commit().await.map_err(map_err)?;
        if newly_bound {
            let mut chain = Vec::new();
            let mut cursor = distributor.inviter_id.clone();
            let mut steps = 0;
            while let Some(current) = cursor {
                chain.push(current.clone());
                steps += 1;
                if steps >= rule.max_depth {
                    break;
                }
                let row = sqlx::query(
                    "SELECT inviter_id FROM distribution_member
                     WHERE tenant_id=$1 AND member_id=$2",
                )
                .bind(tenant_id)
                .bind(&current)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?;
                cursor = row.and_then(|row| row.get::<Option<String>, _>("inviter_id"));
            }
            for id in chain {
                let _ = self.evaluate_member(tenant_id, &id).await;
            }
        }
        Ok(distributor)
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
        let distributor = self
            .distributor(tenant_id, member_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let rule = self.rule(tenant_id).await?;
        let levels = self.list_levels(tenant_id).await?;
        let level = crate::policy::level_for_member(&levels, &distributor).cloned();
        let next_level = level.as_ref().and_then(|current| {
            levels
                .iter()
                .filter(|row| row.enabled && row.rank > current.rank)
                .min_by_key(|row| row.rank)
                .cloned()
        });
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
        let progress = self
            .level_metrics(tenant_id, member_id, rule.max_depth)
            .await?;
        Ok(DistributionOverview {
            distributor,
            account: account.clone(),
            rule,
            level,
            next_level,
            progress,
            direct_count,
            team_count,
            pending_cents: account.frozen_cents,
        })
    }
}
