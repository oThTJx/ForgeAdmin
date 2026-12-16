//! Payment runtime reload bridge for integration config changes (feature `module-payment`).

use std::sync::Arc;

struct HostPaymentConfigChange {
    store: Arc<dyn forge_module_payment::PaymentStore>,
    runtime: Arc<forge_module_payment::PaymentRuntime>,
    loader: Arc<forge_module_payment::PaymentRuntimeLoader>,
}

pub fn config_change(
    store: Arc<dyn forge_module_payment::PaymentStore>,
    runtime: Arc<forge_module_payment::PaymentRuntime>,
    loader: Arc<forge_module_payment::PaymentRuntimeLoader>,
) -> Arc<dyn forge_module_integrations::IntegrationConfigChange> {
    Arc::new(HostPaymentConfigChange {
        store,
        runtime,
        loader,
    })
}

#[async_trait::async_trait]
impl forge_module_integrations::IntegrationConfigChange for HostPaymentConfigChange {
    async fn apply(&self, tenant_id: Option<&str>) -> Result<(), String> {
        match tenant_id {
            Some(tenant_id) => self
                .loader
                .reload(&self.runtime, tenant_id)
                .await
                .map(|_| ())
                .map_err(|error| error.to_string()),
            None => {
                let mut tenants: std::collections::BTreeSet<_> =
                    self.runtime.tenants().await.into_iter().collect();
                tenants.extend(
                    self.store
                        .list_tenant_ids()
                        .await
                        .map_err(|error| format!("payment tenant discovery: {error}"))?,
                );
                for tenant_id in tenants {
                    self.loader
                        .reload(&self.runtime, &tenant_id)
                        .await
                        .map_err(|error| error.to_string())?;
                }
                Ok(())
            }
        }
    }
}
