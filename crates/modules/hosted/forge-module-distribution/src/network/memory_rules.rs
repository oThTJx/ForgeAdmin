use super::*;

#[async_trait]
impl DistributionRules for MemoryMemberDistribution {
    async fn rule(&self, tenant_id: &str) -> Result<DistributionRule, ApiError> {
        let scoped = self.scoped();
        let rule = rule_for(&scoped.rules.lock().expect("rules"), tenant_id);
        Ok(rule)
    }

    async fn upsert_rule(&self, mut rule: DistributionRule) -> Result<DistributionRule, ApiError> {
        let scoped = self.scoped();
        rule.validate()?;
        rule.updated_at_unix_ms = now_ms();
        scoped
            .rules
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
