use super::*;

#[async_trait]
impl DistributionRules for MemoryMemberDistribution {
    async fn rule(&self, tenant_id: &str) -> Result<DistributionRule, ApiError> {
        Ok(rule_for(&self.rules.lock().expect("rules"), tenant_id))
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

    fn install_hooks(&self, hooks: DistributionHooks) -> Result<(), ApiError> {
        *self.hooks.lock().expect("hooks") = hooks;
        Ok(())
    }
}
