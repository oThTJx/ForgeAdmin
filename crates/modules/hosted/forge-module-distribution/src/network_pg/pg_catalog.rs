use super::*;
use forge_module_distribution_api::{
    CatalogRuleFilter, CatalogRules, CatalogSubjectKind, DistributionCatalogRule,
};

#[async_trait]
impl CatalogRules for PgMemberDistribution {
    async fn list_catalog_rules(
        &self,
        filter: CatalogRuleFilter,
    ) -> Result<Vec<DistributionCatalogRule>, ApiError> {
        let limit = filter.limit.unwrap_or(100).clamp(1, 500);
        let offset = filter.offset.unwrap_or(0).max(0);
        let rows = sqlx::query(
            "SELECT * FROM distribution_catalog_rule
             WHERE ($1::text IS NULL OR tenant_id=$1)
               AND ($2::text IS NULL OR source_module=$2)
               AND ($3::text IS NULL OR subject_kind=$3)
               AND ($4::text IS NULL OR subject_id=$4)
               AND ($5::text IS NULL OR level_id=$5)
             ORDER BY source_module, subject_kind, subject_id, level_id NULLS FIRST
             LIMIT $6 OFFSET $7",
        )
        .bind(filter.tenant_id.as_deref())
        .bind(filter.source_module.as_deref())
        .bind(filter.subject_kind.map(|kind| kind.as_str()))
        .bind(filter.subject_id.as_deref())
        .bind(filter.level_id.as_deref())
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(catalog_from).collect())
    }

    async fn upsert_catalog_rule(
        &self,
        rule: DistributionCatalogRule,
    ) -> Result<DistributionCatalogRule, ApiError> {
        rule.validate()?;
        let now = now_ms();
        let id = if rule.id.trim().is_empty() {
            id("dcat")
        } else {
            rule.id.clone()
        };
        let row = sqlx::query(
            "INSERT INTO distribution_catalog_rule
             (id,tenant_id,source_module,subject_kind,subject_id,level_id,enabled,mode,first_bps,second_bps,first_cents,second_cents,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
             ON CONFLICT (tenant_id, tenant_product_id, source_module, subject_kind, subject_id, level_id) DO UPDATE SET
               enabled=EXCLUDED.enabled,
               mode=EXCLUDED.mode,
               first_bps=EXCLUDED.first_bps,
               second_bps=EXCLUDED.second_bps,
               first_cents=EXCLUDED.first_cents,
               second_cents=EXCLUDED.second_cents,
               updated_at_unix_ms=EXCLUDED.updated_at_unix_ms
             RETURNING *",
        )
        .bind(&id)
        .bind(&rule.tenant_id)
        .bind(&rule.source_module)
        .bind(rule.subject_kind.as_str())
        .bind(&rule.subject_id)
        .bind(rule.level_id.as_deref())
        .bind(rule.enabled)
        .bind(rule.mode.as_str())
        .bind(rule.first_bps)
        .bind(rule.second_bps)
        .bind(rule.first_cents)
        .bind(rule.second_cents)
        .bind(now)
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?;
        Ok(catalog_from(&row))
    }

    async fn delete_catalog_rule(
        &self,
        tenant_id: &str,
        source_module: &str,
        subject_kind: CatalogSubjectKind,
        subject_id: &str,
        level_id: Option<&str>,
    ) -> Result<(), ApiError> {
        let result = sqlx::query(
            "DELETE FROM distribution_catalog_rule
             WHERE tenant_id=$1 AND source_module=$2 AND subject_kind=$3 AND subject_id=$4
               AND level_id IS NOT DISTINCT FROM $5",
        )
        .bind(tenant_id)
        .bind(source_module)
        .bind(subject_kind.as_str())
        .bind(subject_id)
        .bind(level_id)
        .execute(self.pool())
        .await
        .map_err(map_err)?;
        if result.rows_affected() == 0 {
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
        let row = sqlx::query(
            "SELECT * FROM distribution_catalog_rule
             WHERE tenant_id=$1 AND source_module=$2 AND subject_kind=$3 AND subject_id=$4
               AND level_id IS NOT DISTINCT FROM $5",
        )
        .bind(tenant_id)
        .bind(source_module)
        .bind(subject_kind.as_str())
        .bind(subject_id)
        .bind(level_id)
        .fetch_optional(self.pool())
        .await
        .map_err(map_err)?;
        Ok(row.as_ref().map(catalog_from))
    }
}
