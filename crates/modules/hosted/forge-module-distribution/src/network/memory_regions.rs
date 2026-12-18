use super::*;
use forge_module_distribution_api::{RegionAgent, RegionAgentFilter, RegionAgents, RegionLevel};

pub(super) fn region_agent<'a>(
    agents: &'a [RegionAgent],
    tenant_id: &str,
    region_level: RegionLevel,
    region_code: &str,
) -> Option<&'a RegionAgent> {
    agents.iter().find(|row| {
        row.tenant_id == tenant_id
            && row.region_level == region_level
            && row.region_code == region_code
            && row.enabled
    })
}

#[async_trait]
impl RegionAgents for MemoryMemberDistribution {
    async fn list_region_agents(
        &self,
        filter: RegionAgentFilter,
    ) -> Result<Vec<RegionAgent>, ApiError> {
        let scoped = self.scoped();
        let mut rows: Vec<_> = scoped
            .region_agents
            .lock()
            .expect("region agents")
            .iter()
            .filter(|row| {
                filter
                    .tenant_id
                    .as_ref()
                    .map(|tenant| &row.tenant_id == tenant)
                    .unwrap_or(true)
                    && filter
                        .region_level
                        .map(|level| row.region_level == level)
                        .unwrap_or(true)
                    && filter
                        .region_code
                        .as_ref()
                        .map(|code| &row.region_code == code)
                        .unwrap_or(true)
                    && filter
                        .member_id
                        .as_ref()
                        .map(|member| &row.member_id == member)
                        .unwrap_or(true)
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            (a.region_level.as_str(), &a.region_code)
                .cmp(&(b.region_level.as_str(), &b.region_code))
        });
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(100).clamp(1, 500) as usize;
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

    async fn upsert_region_agent(&self, agent: RegionAgent) -> Result<RegionAgent, ApiError> {
        let scoped = self.scoped();
        agent.validate()?;
        let member_exists = scoped
            .members
            .lock()
            .expect("members")
            .get(&(agent.tenant_id.clone(), agent.member_id.clone()))
            .map(|member| member.status == "active")
            .unwrap_or(false);
        if !member_exists {
            return Err(ApiError::Conflict(
                "region agent must be an active distributor".into(),
            ));
        }
        let mut agents = scoped.region_agents.lock().expect("region agents");
        let now = now_ms();
        if let Some(existing) = agents.iter_mut().find(|row| {
            row.tenant_id == agent.tenant_id
                && row.region_level == agent.region_level
                && row.region_code == agent.region_code
        }) {
            existing.member_id = agent.member_id;
            existing.enabled = agent.enabled;
            existing.mode = agent.mode;
            existing.bps = agent.bps;
            existing.cents = agent.cents;
            existing.updated_at_unix_ms = now;
            return Ok(existing.clone());
        }
        let stored = RegionAgent {
            id: if agent.id.trim().is_empty() {
                id("dreg")
            } else {
                agent.id
            },
            updated_at_unix_ms: now,
            ..agent
        };
        agents.push(stored.clone());
        Ok(stored)
    }

    async fn delete_region_agent(&self, tenant_id: &str, id: &str) -> Result<(), ApiError> {
        let scoped = self.scoped();
        let mut agents = scoped.region_agents.lock().expect("region agents");
        let before = agents.len();
        agents.retain(|row| !(row.tenant_id == tenant_id && row.id == id));
        if agents.len() == before {
            return Err(ApiError::NotFound);
        }
        Ok(())
    }
}
