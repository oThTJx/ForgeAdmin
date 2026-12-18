use super::*;
use forge_module_distribution_api::{
    CommissionMode, RegionAgent, RegionAgentFilter, RegionAgents, RegionLevel,
};

fn region_agent_from(row: &sqlx::postgres::PgRow) -> RegionAgent {
    let level_raw: String = row.get("region_level");
    let mode_raw: Option<String> = row.get("mode");
    RegionAgent {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        region_level: RegionLevel::parse(&level_raw).unwrap_or(RegionLevel::Province),
        region_code: row.get("region_code"),
        member_id: row.get("member_id"),
        enabled: row.get("enabled"),
        mode: mode_raw.and_then(|raw| CommissionMode::parse(&raw).ok()),
        bps: row.get("bps"),
        cents: row.get("cents"),
        updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
    }
}

pub(super) async fn load_region_agents_tx(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
) -> Result<Vec<RegionAgent>, ApiError> {
    let rows = sqlx::query(
        "SELECT * FROM distribution_region_agent
         WHERE tenant_id=$1 AND enabled=true",
    )
    .bind(tenant_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(map_err)?;
    Ok(rows.iter().map(region_agent_from).collect())
}

pub(super) fn find_region_agent<'a>(
    agents: &'a [RegionAgent],
    level: RegionLevel,
    code: &str,
) -> Option<&'a RegionAgent> {
    agents
        .iter()
        .find(|row| row.region_level == level && row.region_code == code && row.enabled)
}

#[async_trait]
impl RegionAgents for PgMemberDistribution {
    async fn list_region_agents(
        &self,
        filter: RegionAgentFilter,
    ) -> Result<Vec<RegionAgent>, ApiError> {
        let rows = sqlx::query(
            "SELECT * FROM distribution_region_agent
             WHERE ($1::text IS NULL OR tenant_id=$1)
               AND ($2::text IS NULL OR region_level=$2)
               AND ($3::text IS NULL OR region_code=$3)
               AND ($4::text IS NULL OR member_id=$4)
             ORDER BY region_level, region_code
             LIMIT $5 OFFSET $6",
        )
        .bind(filter.tenant_id.as_deref())
        .bind(filter.region_level.map(|level| level.as_str()))
        .bind(filter.region_code.as_deref())
        .bind(filter.member_id.as_deref())
        .bind(filter.limit.unwrap_or(100).clamp(1, 500))
        .bind(filter.offset.unwrap_or(0).max(0))
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(region_agent_from).collect())
    }

    async fn upsert_region_agent(&self, agent: RegionAgent) -> Result<RegionAgent, ApiError> {
        agent.validate()?;
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let member = sqlx::query(
            "SELECT status FROM distribution_member WHERE tenant_id=$1 AND member_id=$2",
        )
        .bind(&agent.tenant_id)
        .bind(&agent.member_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?;
        if member
            .map(|row| row.get::<String, _>("status") != "active")
            .unwrap_or(true)
        {
            return Err(ApiError::Conflict(
                "region agent must be an active distributor".into(),
            ));
        }
        let row = sqlx::query(
            "INSERT INTO distribution_region_agent
             (id,tenant_id,region_level,region_code,member_id,enabled,mode,bps,cents,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
             ON CONFLICT (tenant_id, tenant_product_id, region_level, region_code) DO UPDATE SET
               member_id=EXCLUDED.member_id,
               enabled=EXCLUDED.enabled,
               mode=EXCLUDED.mode,
               bps=EXCLUDED.bps,
               cents=EXCLUDED.cents,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms
             RETURNING *",
        )
        .bind(id("dreg"))
        .bind(&agent.tenant_id)
        .bind(agent.region_level.as_str())
        .bind(&agent.region_code)
        .bind(&agent.member_id)
        .bind(agent.enabled)
        .bind(agent.mode.map(|mode| mode.as_str()))
        .bind(agent.bps)
        .bind(agent.cents)
        .bind(now_ms())
        .fetch_one(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;
        Ok(region_agent_from(&row))
    }

    async fn delete_region_agent(&self, tenant_id: &str, id: &str) -> Result<(), ApiError> {
        let result =
            sqlx::query("DELETE FROM distribution_region_agent WHERE tenant_id=$1 AND id=$2")
                .bind(tenant_id)
                .bind(id)
                .execute(self.pool())
                .await
                .map_err(map_err)?;
        if result.rows_affected() == 0 {
            return Err(ApiError::NotFound);
        }
        Ok(())
    }
}
