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
            Some(tenant_id) => {
                let mut scopes: std::collections::BTreeSet<Option<String>> = self
                    .runtime
                    .scope_targets()
                    .await
                    .into_iter()
                    .filter(|(tenant, _)| tenant == tenant_id)
                    .map(|(_, product)| product)
                    .collect();
                scopes.insert(forge_module_payment::PaymentRuntime::product_scope_for_context(
                    tenant_id,
                ));
                for product_id in scopes {
                    self.loader
                        .reload_scope(&self.runtime, tenant_id, product_id)
                        .await
                        .map_err(|error| error.to_string())?;
                }
                Ok(())
            }
            None => {
                let mut targets: std::collections::BTreeSet<(String, Option<String>)> =
                    self.runtime.scope_targets().await.into_iter().collect();
                for tenant_id in self
                    .store
                    .list_tenant_ids()
                    .await
                    .map_err(|error| format!("payment tenant discovery: {error}"))?
                {
                    targets.insert((tenant_id, None));
                }
                for (tenant_id, product_id) in targets {
                    self.loader
                        .reload_scope(&self.runtime, &tenant_id, product_id)
                        .await
                        .map_err(|error| error.to_string())?;
                }
                Ok(())
            }
        }
    }
}
