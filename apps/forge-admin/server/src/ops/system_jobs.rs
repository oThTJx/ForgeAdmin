//! Scheduled system jobs: read-model projection and tenant retention.
//!
//! Both handlers talk to a port so the job logic is testable without Postgres;
//! the host supplies the PG adapters.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_jobs::{JobError, JobFuture, JobHandler, JobInvokeContext};
use forge_module_system::read_model::{project_products, project_tenants};
use forge_module_system::tenant_lifecycle::purge_plan;
use forge_module_system::read_model::ReadModelTenant;
use forge_module_system::{CatalogStore, PgCatalog};

pub const READ_MODEL_JOB: &str = "system.read_model.project";
pub const TENANT_PURGE_JOB: &str = "system.tenant.purge";

pub trait TenantProjectionPort: Send + Sync {
    fn project_all(
        &self,
        now_unix: u64,
    ) -> Pin<Box<dyn Future<Output = Result<usize, String>> + Send + '_>>;
}

pub trait TenantPurgePort: Send + Sync {
    /// Tenant ids a retention pass may purge, in a stable order.
    fn due<'a>(
        &'a self,
        now_unix: u64,
        retention_days: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<String>, String>> + Send + 'a>>;

    fn purge<'a>(
        &'a self,
        tenant_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
}

pub struct TenantProjectionJob {
    port: Arc<dyn TenantProjectionPort>,
}

impl TenantProjectionJob {
    pub fn new(port: Arc<dyn TenantProjectionPort>) -> Self {
        Self { port }
    }

    pub async fn run_once(&self) -> Result<serde_json::Value, String> {
        let rows = self.port.project_all(now_unix()).await?;
        tracing::info!(rows, "read-model projection complete");
        Ok(serde_json::json!({ "projected": rows }))
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(0)
}

impl JobHandler for TenantProjectionJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { self.run_once().await.map_err(JobError::Failed) })
    }
}

/// Retention pass. `apply = false` (the default payload) only reports what would
/// be purged, so a misconfigured schedule cannot delete tenants.
pub struct TenantPurgeJob {
    port: Arc<dyn TenantPurgePort>,
    retention_days: u64,
    apply: bool,
}

impl TenantPurgeJob {
    pub fn new(port: Arc<dyn TenantPurgePort>, retention_days: u64, apply: bool) -> Self {
        Self {
            port,
            retention_days,
            apply,
        }
    }

    pub async fn run_once(&self) -> Result<serde_json::Value, String> {
        let now = now_unix();
        let due = self.port.due(now, self.retention_days).await?;
        let mut purged = Vec::new();
        if self.apply {
            for tenant_id in &due {
                self.port.purge(tenant_id).await?;
                purged.push(tenant_id.clone());
            }
        }
        tracing::info!(
            due = due.len(),
            purged = purged.len(),
            apply = self.apply,
            "tenant retention pass"
        );
        Ok(serde_json::json!({
            "due": due,
            "purged": purged,
            "applied": self.apply,
        }))
    }
}

impl JobHandler for TenantPurgeJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { self.run_once().await.map_err(JobError::Failed) })
    }
}

/// PG adapter for the projection port: tenants plus active member counts.
pub struct PgTenantProjection {
    pg: Arc<PgCatalog>,
    catalog: Arc<dyn CatalogStore>,
}

impl PgTenantProjection {
    pub fn new(pg: Arc<PgCatalog>, catalog: Arc<dyn CatalogStore>) -> Self {
        Self { pg, catalog }
    }
}

impl TenantProjectionPort for PgTenantProjection {
    fn project_all(
        &self,
        now_unix: u64,
    ) -> Pin<Box<dyn Future<Output = Result<usize, String>> + Send + '_>> {
        Box::pin(async move {
            let tenants = self.catalog.list_tenants().await?;
            let mut counts = std::collections::BTreeMap::new();
            for tenant in &tenants {
                let memberships = self
                    .catalog
                    .list_memberships_for_tenant(tenant.id.clone())
                    .await?;
                let active = memberships
                    .iter()
                    .filter(|row| row.status == forge_module_system::MembershipStatus::Active)
                    .count() as u64;
                counts.insert(tenant.id.clone(), active);
            }
            let rows: Vec<ReadModelTenant> = project_tenants(&tenants, &counts, now_unix);
            let mut written = rows.len();
            for row in rows {
                self.pg
                    .upsert_read_model_tenant(row)
                    .await
                    .map_err(|error| error.to_string())?;
            }
            // Product half of the projection: same refresh, same idempotent upsert.
            let mut instances = Vec::new();
            for tenant in &tenants {
                instances.extend(
                    self.catalog
                        .list_tenant_product_instances(tenant.id.clone())
                        .await?,
                );
            }
            for row in project_products(&instances, now_unix) {
                self.pg
                    .upsert_read_model_product(row)
                    .await
                    .map_err(|error| error.to_string())?;
                written += 1;
            }
            Ok(written)
        })
    }
}

/// PG adapter for retention: the catalog decides which tenants are due and the
/// delete itself goes through the same catalog API the admin routes use.
pub struct PgTenantPurge {
    catalog: Arc<dyn CatalogStore>,
}

impl PgTenantPurge {
    pub fn new(catalog: Arc<dyn CatalogStore>) -> Self {
        Self { catalog }
    }
}

impl TenantPurgePort for PgTenantPurge {
    fn due<'a>(
        &'a self,
        now_unix: u64,
        retention_days: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<String>, String>> + Send + 'a>> {
        Box::pin(async move {
            let tenants = self.catalog.list_tenants().await?;
            Ok(purge_plan(&tenants, now_unix, retention_days))
        })
    }

    fn purge<'a>(
        &'a self,
        tenant_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            self.catalog.delete_tenant(tenant_id.to_string()).await?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct FakePurge {
        due: Vec<String>,
        purged: Mutex<Vec<String>>,
    }

    impl TenantPurgePort for FakePurge {
        fn due<'a>(
            &'a self,
            _now_unix: u64,
            _retention_days: u64,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<String>, String>> + Send + 'a>> {
            Box::pin(async move { Ok(self.due.clone()) })
        }

        fn purge<'a>(
            &'a self,
            tenant_id: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
            self.purged
                .lock()
                .expect("purged")
                .push(tenant_id.to_string());
            Box::pin(async move { Ok(()) })
        }
    }

    #[tokio::test]
    async fn purge_only_reports_unless_apply_is_on() {
        let port = Arc::new(FakePurge {
            due: vec!["t-expired".into()],
            purged: Mutex::new(Vec::new()),
        });
        let report = TenantPurgeJob::new(port.clone(), 30, false)
            .run_once()
            .await
            .unwrap();
        assert_eq!(report["due"], serde_json::json!(["t-expired"]));
        assert_eq!(report["purged"], serde_json::json!([]));
        assert!(port.purged.lock().unwrap().is_empty());

        let report = TenantPurgeJob::new(port.clone(), 30, true)
            .run_once()
            .await
            .unwrap();
        assert_eq!(report["purged"], serde_json::json!(["t-expired"]));
        assert_eq!(*port.purged.lock().unwrap(), vec!["t-expired".to_string()]);
    }

    struct FakeProjection;

    impl TenantProjectionPort for FakeProjection {
        fn project_all(
            &self,
            _now_unix: u64,
        ) -> Pin<Box<dyn Future<Output = Result<usize, String>> + Send + '_>> {
            Box::pin(async { Ok(3) })
        }
    }

    #[tokio::test]
    async fn projection_reports_the_written_row_count() {
        let report = TenantProjectionJob::new(Arc::new(FakeProjection))
            .run_once()
            .await
            .unwrap();
        assert_eq!(report["projected"], serde_json::json!(3));
    }
}
