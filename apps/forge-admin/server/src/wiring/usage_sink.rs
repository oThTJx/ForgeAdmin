//! Process-wide usage sink backed by the catalog (W7-3 outlet wiring).

use forge_admin_runtime::usage::{self, UsageEvent, UsageSink};
use forge_module_system::PgCatalog;
use std::sync::Arc;

struct CatalogUsageSink {
    catalog: Arc<PgCatalog>,
}

impl UsageSink for CatalogUsageSink {
    fn record(&self, event: UsageEvent) {
        // Outlets are synchronous: persist best-effort on the runtime.
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let catalog = self.catalog.clone();
            handle.spawn(async move {
                if let Err(error) = catalog.record_usage(&event).await {
                    tracing::warn!(%error, metric = %event.metric, "usage event not recorded");
                }
            });
        } else {
            tracing::warn!(
                metric = %event.metric,
                "usage event dropped: no async runtime"
            );
        }
    }
}

pub fn install(catalog: Arc<PgCatalog>) {
    if !usage::install_global_sink(Arc::new(CatalogUsageSink { catalog })) {
        tracing::warn!("usage sink already installed; keeping the first one");
    }
}
