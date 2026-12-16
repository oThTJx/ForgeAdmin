use super::*;
use forge_module_distribution_api::{DistributionLevel, LevelProgress, LevelRules};

async fn default_level_id(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
) -> Result<Option<String>, ApiError> {
    let row = sqlx::query(
        "SELECT id FROM distribution_level
         WHERE tenant_id=$1 AND is_default=true AND enabled=true LIMIT 1",
    )
    .bind(tenant_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_err)?;
    Ok(row.map(|row| row.get("id")))
}

impl PgMemberDistribution {
    pub(super) async fn level_metrics(
        &self,
        tenant_id: &str,
        member_id: &str,
        max_depth: i32,
    ) -> Result<LevelProgress, ApiError> {
        let sums = sqlx::query(
            "SELECT
               COALESCE(SUM(amount_cents - reversed_cents), 0)::bigint AS commission,
               COALESCE(SUM(CASE WHEN kind='order' THEN base_cents ELSE 0 END), 0)::bigint AS team_sales
             FROM distribution_commission
             WHERE tenant_id=$1 AND receiver_id=$2",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?;
        let direct_invites: i64 = sqlx::query(
            "SELECT COUNT(*)::bigint FROM distribution_member
             WHERE tenant_id=$1 AND inviter_id=$2 AND status='active'",
        )
        .bind(tenant_id)
        .bind(member_id)
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?
        .get(0);
        let team_size: i64 = sqlx::query(
            "WITH RECURSIVE team(member_id, depth) AS (
               SELECT member_id, 1 FROM distribution_member
                WHERE tenant_id=$1 AND inviter_id=$2
               UNION ALL
               SELECT m.member_id, t.depth + 1
                 FROM distribution_member m
                 JOIN team t ON m.inviter_id = t.member_id AND m.tenant_id = $1
                WHERE t.depth < $3
             )
             SELECT COUNT(*)::bigint FROM team",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(max_depth)
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?
        .get(0);
        Ok(LevelProgress {
            commission_cents: sums.get("commission"),
            team_sales_cents: sums.get("team_sales"),
            direct_invites,
            team_size,
        })
    }
}

#[async_trait]
impl LevelRules for PgMemberDistribution {
    async fn list_levels(&self, tenant_id: &str) -> Result<Vec<DistributionLevel>, ApiError> {
        let rows = sqlx::query("SELECT * FROM distribution_level WHERE tenant_id=$1 ORDER BY rank")
            .bind(tenant_id)
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
        Ok(rows.iter().map(level_from).collect())
    }

    async fn upsert_level(&self, level: DistributionLevel) -> Result<DistributionLevel, ApiError> {
        level.validate()?;
        let provided_id = if level.id.trim().is_empty() {
            None
        } else {
            Some(level.id.clone())
        };
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        if let Some(provided) = provided_id.as_deref() {
            let owner: Option<String> =
                sqlx::query("SELECT tenant_id FROM distribution_level WHERE id=$1")
                    .bind(provided)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(map_err)?
                    .map(|row| row.get("tenant_id"));
            if let Some(owner) = owner {
                if owner != level.tenant_id {
                    return Err(ApiError::Conflict(
                        "level id belongs to another tenant".into(),
                    ));
                }
            }
        }
        let id = match provided_id.clone() {
            Some(id) => id,
            None => sqlx::query(
                "SELECT id FROM distribution_level
                 WHERE tenant_id=$1 AND rank=$2 LIMIT 1",
            )
            .bind(&level.tenant_id)
            .bind(level.rank)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .map(|row| row.get::<String, _>("id"))
            .unwrap_or_else(|| id("dlv")),
        };
        let rank_taken: Option<String> = sqlx::query(
            "SELECT id FROM distribution_level
             WHERE tenant_id=$1 AND rank=$2 AND id<>$3 LIMIT 1",
        )
        .bind(&level.tenant_id)
        .bind(level.rank)
        .bind(&id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .map(|row| row.get("id"));
        if rank_taken.is_some() {
            return Err(ApiError::Conflict("level rank already used".into()));
        }
        let now = now_ms();
        if level.is_default {
            sqlx::query(
                "UPDATE distribution_level SET is_default=false
                 WHERE tenant_id=$1 AND id<>$2",
            )
            .bind(&level.tenant_id)
            .bind(&id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        }
        let updated = sqlx::query(
            "UPDATE distribution_level SET
               name=$3, rank=$4, enabled=$5, is_default=$6,
               first_bps=$7, second_bps=$8, first_cents=$9, second_cents=$10,
               self_bps=$11, self_cents=$12, invite_reward_cents=$13,
               min_commission_cents=$14, min_team_sales_cents=$15,
               min_direct_invites=$16, min_team_size=$17, updated_at_unix_ms=$18
             WHERE tenant_id=$1 AND id=$2
             RETURNING *",
        )
        .bind(&level.tenant_id)
        .bind(&id)
        .bind(&level.name)
        .bind(level.rank)
        .bind(level.enabled)
        .bind(level.is_default)
        .bind(level.first_bps)
        .bind(level.second_bps)
        .bind(level.first_cents)
        .bind(level.second_cents)
        .bind(level.self_bps)
        .bind(level.self_cents)
        .bind(level.invite_reward_cents)
        .bind(level.min_commission_cents)
        .bind(level.min_team_sales_cents)
        .bind(level.min_direct_invites)
        .bind(level.min_team_size)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?;
        let row = match updated {
            Some(row) => row,
            None => sqlx::query(
                "INSERT INTO distribution_level
                 (id,tenant_id,name,rank,enabled,is_default,first_bps,second_bps,first_cents,second_cents,self_bps,self_cents,invite_reward_cents,min_commission_cents,min_team_sales_cents,min_direct_invites,min_team_size,updated_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)
                 RETURNING *",
            )
            .bind(&id)
            .bind(&level.tenant_id)
            .bind(&level.name)
            .bind(level.rank)
            .bind(level.enabled)
            .bind(level.is_default)
            .bind(level.first_bps)
            .bind(level.second_bps)
            .bind(level.first_cents)
            .bind(level.second_cents)
            .bind(level.self_bps)
            .bind(level.self_cents)
            .bind(level.invite_reward_cents)
            .bind(level.min_commission_cents)
            .bind(level.min_team_sales_cents)
            .bind(level.min_direct_invites)
            .bind(level.min_team_size)
            .bind(now)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_err)?,
        };
        tx.commit().await.map_err(map_err)?;
        Ok(level_from(&row))
    }

    async fn delete_level(&self, tenant_id: &str, level_id: &str) -> Result<(), ApiError> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let row = sqlx::query(
            "SELECT is_default FROM distribution_level
             WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant_id)
        .bind(level_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(ApiError::NotFound)?;
        if row.get::<bool, _>("is_default") {
            return Err(ApiError::Conflict(
                "the default level cannot be deleted".into(),
            ));
        }
        let in_use: i64 = sqlx::query(
            "SELECT COUNT(*)::bigint FROM distribution_member
             WHERE tenant_id=$1 AND level_id=$2",
        )
        .bind(tenant_id)
        .bind(level_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get(0);
        if in_use > 0 {
            return Err(ApiError::Conflict(
                "level is assigned to distributors".into(),
            ));
        }
        let catalog_referenced: i64 = sqlx::query(
            "SELECT COUNT(*)::bigint FROM distribution_catalog_rule
             WHERE tenant_id=$1 AND level_id=$2",
        )
        .bind(tenant_id)
        .bind(level_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?
        .get(0);
        if catalog_referenced > 0 {
            return Err(ApiError::Conflict(
                "level is referenced by product/SKU rules".into(),
            ));
        }
        sqlx::query("DELETE FROM distribution_level WHERE tenant_id=$1 AND id=$2")
            .bind(tenant_id)
            .bind(level_id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        Ok(())
    }

    async fn set_member_level(
        &self,
        tenant_id: &str,
        member_id: &str,
        level_id: Option<&str>,
    ) -> Result<Distributor, ApiError> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let resolved = match level_id {
            Some(level_id) => {
                sqlx::query("SELECT id FROM distribution_level WHERE tenant_id=$1 AND id=$2")
                    .bind(tenant_id)
                    .bind(level_id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(map_err)?
                    .map(|row| row.get::<String, _>("id"))
                    .ok_or(ApiError::NotFound)?
            }
            None => default_level_id(&mut tx, tenant_id)
                .await?
                .ok_or_else(|| ApiError::Conflict("no default level configured".into()))?,
        };
        let row = sqlx::query(
            "UPDATE distribution_member
             SET level_id=$3, level_manual=true, level_changed_at_unix_ms=$4
             WHERE tenant_id=$1 AND member_id=$2
             RETURNING *",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(&resolved)
        .bind(now_ms())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(ApiError::NotFound)?;
        tx.commit().await.map_err(map_err)?;
        Ok(distributor_from(&row))
    }

    async fn clear_manual_level(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Distributor, ApiError> {
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let default = default_level_id(&mut tx, tenant_id)
            .await?
            .ok_or_else(|| ApiError::Conflict("no default level configured".into()))?;
        let row = sqlx::query(
            "UPDATE distribution_member
             SET level_id=$3, level_manual=false, level_changed_at_unix_ms=$4
             WHERE tenant_id=$1 AND member_id=$2
             RETURNING *",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(&default)
        .bind(now_ms())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?
        .ok_or(ApiError::NotFound)?;
        tx.commit().await.map_err(map_err)?;
        Ok(distributor_from(&row))
    }

    async fn evaluate_member(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Distributor, ApiError> {
        let rule = self.rule(tenant_id).await?;
        let member =
            sqlx::query("SELECT * FROM distribution_member WHERE tenant_id=$1 AND member_id=$2")
                .bind(tenant_id)
                .bind(member_id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?
                .map(|row| distributor_from(&row))
                .ok_or(ApiError::NotFound)?;
        if member.level_manual {
            return Ok(member);
        }
        let metrics = self
            .level_metrics(tenant_id, member_id, rule.max_depth)
            .await?;
        let levels = self.list_levels(tenant_id).await?;
        let Some(target) = crate::policy::target_level(&levels, &metrics) else {
            return Ok(member);
        };
        if member.level_id.as_deref() == Some(target.id.as_str()) {
            return Ok(member);
        }
        let row = sqlx::query(
            "UPDATE distribution_member
             SET level_id=$3, level_changed_at_unix_ms=$4
             WHERE tenant_id=$1 AND member_id=$2
             RETURNING *",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(&target.id)
        .bind(now_ms())
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?;
        Ok(distributor_from(&row))
    }
}
