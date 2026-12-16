//! Settings-backed application access policy.

use forge_module_settings::SettingsService;
use forge_module_system::AppAccessPolicy;
use std::sync::Arc;

pub fn build(settings: Arc<SettingsService>) -> Arc<dyn AppAccessPolicy> {
    Arc::new(HostAppPolicy(settings))
}

/// Host adapter over the single settings surface for `ui.multi_app.enabled`.
#[derive(Clone)]
struct HostAppPolicy(Arc<SettingsService>);

impl AppAccessPolicy for HostAppPolicy {
    fn multi_app_enabled<'a>(
        &'a self,
        tenant: Option<&'a str>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, String>> + Send + 'a>>
    {
        Box::pin(async move {
            let tenant = tenant
                .map(forge_kernel::core::TenantId::new)
                .transpose()
                .map_err(|e| e.to_string())?;
            self.0
                .bool("ui.multi_app.enabled", tenant.as_ref())
                .await
                .map_err(|e| e.to_string())
        })
    }
}
