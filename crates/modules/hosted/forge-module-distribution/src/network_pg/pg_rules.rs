use super::*;

#[async_trait]
impl DistributionRules for PgMemberDistribution {
    async fn rule(&self, tenant_id: &str) -> Result<DistributionRule, ApiError> {
        load_rule(self.pool(), tenant_id).await
    }

    async fn upsert_rule(&self, mut rule: DistributionRule) -> Result<DistributionRule, ApiError> {
        rule.validate()?;
        let id = id("dr");
        let now = now_ms();
        sqlx::query(
            "INSERT INTO distribution_rule
             (id,tenant_id,enabled,commission_mode,first_bps,second_bps,first_cents,second_cents,self_purchase_enabled,self_bps,self_cents,invite_reward_cents,region_bps,region_cents,max_depth,frozen_days,min_withdraw_cents,withdraw_fee_bps,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)
             ON CONFLICT (tenant_product_id, COALESCE(tenant_id, ''::text)) DO UPDATE SET
               enabled=EXCLUDED.enabled, commission_mode=EXCLUDED.commission_mode,
               first_bps=EXCLUDED.first_bps, second_bps=EXCLUDED.second_bps,
               first_cents=EXCLUDED.first_cents, second_cents=EXCLUDED.second_cents,
               self_purchase_enabled=EXCLUDED.self_purchase_enabled,
               self_bps=EXCLUDED.self_bps, self_cents=EXCLUDED.self_cents,
               invite_reward_cents=EXCLUDED.invite_reward_cents,
               region_bps=EXCLUDED.region_bps,
               region_cents=EXCLUDED.region_cents,
               max_depth=EXCLUDED.max_depth,
               frozen_days=EXCLUDED.frozen_days,
               min_withdraw_cents=EXCLUDED.min_withdraw_cents,
               withdraw_fee_bps=EXCLUDED.withdraw_fee_bps,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&id)
        .bind(&rule.tenant_id)
        .bind(rule.enabled)
        .bind(rule.commission_mode.as_str())
        .bind(rule.first_bps)
        .bind(rule.second_bps)
        .bind(rule.first_cents)
        .bind(rule.second_cents)
        .bind(rule.self_purchase_enabled)
        .bind(rule.self_bps)
        .bind(rule.self_cents)
        .bind(rule.invite_reward_cents)
        .bind(rule.region_bps)
        .bind(rule.region_cents)
        .bind(rule.max_depth)
        .bind(rule.frozen_days)
        .bind(rule.min_withdraw_cents)
        .bind(rule.withdraw_fee_bps)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        rule.updated_at_unix_ms = now as u64;
        Ok(rule)
    }

    fn install_hooks(&self, hooks: DistributionHooks) -> Result<(), ApiError> {
        *self.hooks.lock().expect("hooks") = hooks;
        Ok(())
    }
}
