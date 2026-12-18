use super::*;
use forge_module_distribution_api::{
    CatalogRuleFilter, CatalogRules, CatalogSubjectKind, DistributionCatalogRule,
};

fn same_key(row: &DistributionCatalogRule, rule: &DistributionCatalogRule) -> bool {
    row.tenant_id == rule.tenant_id
        && row.source_module == rule.source_module
        && row.subject_kind == rule.subject_kind
        && row.subject_id == rule.subject_id
        && row.level_id == rule.level_id
}

#[async_trait]
impl CatalogRules for MemoryMemberDistribution {
    async fn list_catalog_rules(
        &self,
        filter: CatalogRuleFilter,
    ) -> Result<Vec<DistributionCatalogRule>, ApiError> {
        let scoped = self.scoped();
        let catalog = scoped.catalog.lock().expect("catalog");
        let mut rows: Vec<_> = catalog
            .iter()
            .filter(|row| {
                filter
                    .tenant_id
                    .as_ref()
                    .map(|t| &row.tenant_id == t)
                    .unwrap_or(true)
                    && filter
                        .source_module
                        .as_ref()
                        .map(|s| &row.source_module == s)
                        .unwrap_or(true)
                    && filter
                        .subject_kind
                        .map(|k| row.subject_kind == k)
                        .unwrap_or(true)
                    && filter
                        .subject_id
                        .as_ref()
                        .map(|s| &row.subject_id == s)
                        .unwrap_or(true)
                    && filter
                        .level_id
                        .as_ref()
                        .map(|level| row.level_id.as_deref() == Some(level.as_str()))
                        .unwrap_or(true)
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            (
                &a.source_module,
                a.subject_kind.as_str(),
                &a.subject_id,
                &a.level_id,
            )
                .cmp(&(
                    &b.source_module,
                    b.subject_kind.as_str(),
                    &b.subject_id,
                    &b.level_id,
                ))
        });
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(100).clamp(1, 500) as usize;
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

    async fn upsert_catalog_rule(
        &self,
        rule: DistributionCatalogRule,
    ) -> Result<DistributionCatalogRule, ApiError> {
        let scoped = self.scoped();
        rule.validate()?;
        let mut catalog = scoped.catalog.lock().expect("catalog");
        let now = now_ms();
        if let Some(existing) = catalog.iter_mut().find(|row| same_key(row, &rule)) {
            existing.enabled = rule.enabled;
            existing.mode = rule.mode;
            existing.first_bps = rule.first_bps;
            existing.second_bps = rule.second_bps;
            existing.first_cents = rule.first_cents;
            existing.second_cents = rule.second_cents;
            existing.updated_at_unix_ms = now;
            return Ok(existing.clone());
        }
        let stored = DistributionCatalogRule {
            id: if rule.id.trim().is_empty() {
                id("dcat")
            } else {
                rule.id
            },
            updated_at_unix_ms: now,
            ..rule
        };
        catalog.push(stored.clone());
        Ok(stored)
    }

    async fn delete_catalog_rule(
        &self,
        tenant_id: &str,
        source_module: &str,
        subject_kind: CatalogSubjectKind,
        subject_id: &str,
        level_id: Option<&str>,
    ) -> Result<(), ApiError> {
        let scoped = self.scoped();
        let mut catalog = scoped.catalog.lock().expect("catalog");
        let before = catalog.len();
        catalog.retain(|row| {
            !(row.tenant_id == tenant_id
                && row.source_module == source_module
                && row.subject_kind == subject_kind
                && row.subject_id == subject_id
                && row.level_id.as_deref() == level_id)
        });
        if catalog.len() == before {
            return Err(ApiError::NotFound);
        }
        Ok(())
    }

    async fn catalog_rule(
        &self,
        tenant_id: &str,
        source_module: &str,
        subject_kind: CatalogSubjectKind,
        subject_id: &str,
        level_id: Option<&str>,
    ) -> Result<Option<DistributionCatalogRule>, ApiError> {
        let scoped = self.scoped();
        let catalog = scoped.catalog.lock().expect("catalog");
        Ok(catalog
            .iter()
            .find(|row| {
                row.tenant_id == tenant_id
                    && row.source_module == source_module
                    && row.subject_kind == subject_kind
                    && row.subject_id == subject_id
                    && row.level_id.as_deref() == level_id
            })
            .cloned())
    }
}
