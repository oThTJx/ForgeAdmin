//! PostgreSQL storage for entitlement snapshots (W7-2).

use super::*;
use crate::entitlement::{EntitlementSnapshot, EntitlementStatus};
use std::collections::{BTreeMap, BTreeSet};

impl PgCatalog {
    pub async fn save_entitlement(&self, snapshot: &EntitlementSnapshot) -> CatalogResult<()> {
        let features: Vec<String> = snapshot.features.iter().cloned().collect();
        let quotas: BTreeMap<String, u64> = snapshot.quotas.clone();
        sqlx::query(
            "INSERT INTO forge_tenant_entitlements
                (tenant_id, tenant_product_id, features, quotas, trial_ends_at_unix, status, updated_at_unix)
             SELECT i.tenant_id, $1, $2, $3, $4, $5, $6
             FROM forge_tenant_product_instances i
             WHERE i.id = $1
             ON CONFLICT (tenant_product_id) DO UPDATE SET
                tenant_id = EXCLUDED.tenant_id,
                features = EXCLUDED.features,
                quotas = EXCLUDED.quotas,
                trial_ends_at_unix = EXCLUDED.trial_ends_at_unix,
                status = EXCLUDED.status,
                updated_at_unix = EXCLUDED.updated_at_unix",
        )
        .bind(&snapshot.tenant_product_id)
        .bind(serde_json::json!(features))
        .bind(serde_json::json!(quotas))
        .bind(snapshot.trial_ends_at_unix.map(|value| value as i64))
        .bind(status_str(snapshot.status))
        .bind(forge_auth::unix_now() as i64)
        .execute(self.db.pool())
        .await
        .map_err(catalog_db)?;
        Ok(())
    }

    pub async fn entitlement_snapshot(
        &self,
        tenant_product_id: &str,
    ) -> CatalogResult<Option<EntitlementSnapshot>> {
        use sqlx::Row;
        let row = sqlx::query(
            "SELECT features, quotas, trial_ends_at_unix, status
             FROM forge_tenant_entitlements WHERE tenant_product_id = $1",
        )
        .bind(tenant_product_id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(catalog_db)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let features: JsonValue = row.try_get("features").map_err(map)?;
        let quotas: JsonValue = row.try_get("quotas").map_err(map)?;
        let status: String = row.try_get("status").map_err(map)?;
        Ok(Some(EntitlementSnapshot {
            tenant_product_id: tenant_product_id.to_string(),
            features: serde_json::from_value::<Vec<String>>(features)
                .map_err(|error| error.to_string())?
                .into_iter()
                .collect::<BTreeSet<String>>(),
            quotas: serde_json::from_value::<BTreeMap<String, u64>>(quotas)
                .map_err(|error| error.to_string())?,
            trial_ends_at_unix: row
                .try_get::<Option<i64>, _>("trial_ends_at_unix")
                .map_err(map)?
                .map(|value| value as u64),
            status: parse_status(&status),
        }))
    }
}

fn status_str(status: EntitlementStatus) -> &'static str {
    match status {
        EntitlementStatus::Active => "active",
        EntitlementStatus::Trial => "trial",
        EntitlementStatus::Suspended => "suspended",
        EntitlementStatus::Expired => "expired",
    }
}

/// Unknown wire values fail closed to `Suspended`, never to `Active`.
fn parse_status(raw: &str) -> EntitlementStatus {
    match raw {
        "active" => EntitlementStatus::Active,
        "trial" => EntitlementStatus::Trial,
        "expired" => EntitlementStatus::Expired,
        _ => EntitlementStatus::Suspended,
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_status, status_str};
    use crate::entitlement::EntitlementStatus;

    #[test]
    fn status_roundtrips_and_unknown_fails_closed() {
        for status in [
            EntitlementStatus::Active,
            EntitlementStatus::Trial,
            EntitlementStatus::Suspended,
            EntitlementStatus::Expired,
        ] {
            assert_eq!(parse_status(status_str(status)), status);
        }
        assert_eq!(parse_status("bogus"), EntitlementStatus::Suspended);
    }
}
