//! Cross-tenant read model and audit archiving (W8-1).
//!
//! Platform analytics may only read projections; tenant/product surfaces keep
//! reading business tables directly. Archiving copies rows first and only then
//! allows deleting the hot rows after the retention window.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadConsumer {
    PlatformAnalytics,
    TenantProduct,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadModelError {
    ProjectionMissing,
    InvalidRetention,
}

impl ReadModelError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ProjectionMissing => "read_model_projection_missing",
            Self::InvalidRetention => "archive_invalid_retention",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadPlan {
    pub tables: Vec<&'static str>,
    pub reason: &'static str,
}

pub const PROJECTION_TABLES: &[&str] = &["forge_read_model_tenant", "forge_read_model_product"];

pub const BUSINESS_TABLES: &[&str] = &[
    "forge_tenants",
    "forge_user_tenants",
    "forge_tenant_product_instances",
];

/// Resolve which tables a consumer is allowed to read.
pub fn plan_reads(
    consumer: ReadConsumer,
    projection_available: bool,
) -> Result<ReadPlan, ReadModelError> {
    match consumer {
        ReadConsumer::PlatformAnalytics => {
            if !projection_available {
                // Fail closed: never fall back to tenant business tables.
                return Err(ReadModelError::ProjectionMissing);
            }
            Ok(ReadPlan {
                tables: PROJECTION_TABLES.to_vec(),
                reason: "platform analytics reads projections only",
            })
        }
        ReadConsumer::TenantProduct => Ok(ReadPlan {
            tables: BUSINESS_TABLES.to_vec(),
            reason: "tenant surfaces read their own business tables",
        }),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivePlan {
    pub hot_table: &'static str,
    pub archive_table: String,
    pub cutoff_unix: u64,
    pub retention_days: u64,
}

impl ArchivePlan {
    /// Hot rows may only be deleted once a copy exists in the archive.
    pub fn may_delete_hot(&self, archived_rows: u64) -> bool {
        archived_rows > 0
    }
}

pub fn archive_plan(
    hot_table: &'static str,
    now_unix: u64,
    retention_days: u64,
) -> Result<ArchivePlan, ReadModelError> {
    if retention_days == 0 {
        return Err(ReadModelError::InvalidRetention);
    }
    let cutoff = now_unix.saturating_sub(retention_days.saturating_mul(86_400));
    Ok(ArchivePlan {
        hot_table,
        archive_table: format!("{hot_table}_archive"),
        cutoff_unix: cutoff,
        retention_days,
    })
}

/// One row of the tenant projection. The projection is platform analytics'
/// only input, so it carries counts rather than business rows.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReadModelTenant {
    pub tenant_id: String,
    pub name: String,
    pub status: String,
    pub members: u64,
    pub updated_at_unix: u64,
}

/// One product-instance row of the platform projection.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReadModelProduct {
    pub id: String,
    pub tenant_id: String,
    pub product_id: String,
    pub status: String,
    pub updated_at_unix: u64,
}

/// Build projection rows from catalog reads. Pure: the job only calls this and
/// then upserts each row, so the aggregation is testable without a database.
pub fn project_tenants(
    tenants: &[crate::catalog::TenantRecord],
    membership_counts: &std::collections::BTreeMap<String, u64>,
    now_unix: u64,
) -> Vec<ReadModelTenant> {
    tenants
        .iter()
        .map(|tenant| ReadModelTenant {
            tenant_id: tenant.id.clone(),
            name: tenant.name.clone(),
            status: tenant.status.as_str().to_string(),
            members: membership_counts.get(&tenant.id).copied().unwrap_or(0),
            updated_at_unix: now_unix,
        })
        .collect()
}

/// Build product projection rows; every instance keeps its own stable id so the
/// upsert stays idempotent across refreshes.
pub fn project_products(
    instances: &[crate::catalog::TenantProductInstance],
    now_unix: u64,
) -> Vec<ReadModelProduct> {
    instances
        .iter()
        .map(|instance| ReadModelProduct {
            id: instance.id.clone(),
            tenant_id: instance.tenant_id.clone(),
            product_id: instance.product_id.clone(),
            status: instance.status.as_str().to_string(),
            updated_at_unix: now_unix,
        })
        .collect()
}
