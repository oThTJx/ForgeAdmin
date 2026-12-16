//! Host-provided tenant feature gate over the runtime product registry.

use forge_admin_runtime::{FeatureGate, SharedFeatureGate};
use forge_module_system::{SharedCatalog, SharedProductRegistry, TenantScope};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

struct Inner {
    products: SharedProductRegistry,
    catalog: SharedCatalog,
    scope: TenantScope,
}

/// Configured after the boot product registry exists; unconfigured = deny.
pub struct HostFeatureGate {
    inner: OnceLock<Inner>,
}

impl HostFeatureGate {
    pub fn new() -> Self {
        Self {
            inner: OnceLock::new(),
        }
    }

    pub fn configure(
        &self,
        products: SharedProductRegistry,
        catalog: SharedCatalog,
        scope: TenantScope,
    ) {
        let _ = self.inner.set(Inner {
            products,
            catalog,
            scope,
        });
    }
}

impl Default for HostFeatureGate {
    fn default() -> Self {
        Self::new()
    }
}

impl FeatureGate for HostFeatureGate {
    fn enabled<'a>(
        &'a self,
        tenant_id: &'a str,
        feature_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            let Some(inner) = self.inner.get() else {
                return false;
            };
            if matches!(inner.scope, TenantScope::Single) {
                return inner.products.hosted().enabled.contains(feature_id);
            }
            if inner
                .products
                .ensure_fresh(std::time::Duration::from_secs(5))
                .await
                .is_err()
            {
                return false;
            }
            let product_ids = inner
                .catalog
                .list_tenant_products(tenant_id.to_string())
                .await
                .unwrap_or_default();
            let catalog = inner.products.snapshot();
            catalog
                .entitled_features(
                    &product_ids,
                    &inner.scope,
                    inner.products.apps(),
                    inner.products.hosted(),
                )
                .contains(feature_id)
        })
    }
}

pub fn shared(gate: Arc<HostFeatureGate>) -> SharedFeatureGate {
    gate
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::ApplicationSurface;
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use forge_module_system::{
        AppCatalog, HostedFeatures, MemoryCatalog, Product, ProductRegistry, TenantRecord,
        TenantStatus, TenantStore,
    };
    use std::collections::BTreeMap;

    async fn fixture() -> (HostFeatureGate, Arc<MemoryCatalog>) {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.distribution")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        ];
        let surface = |owner: &str| {
            (
                owner.to_string(),
                ApplicationSurface {
                    title: owner.into(),
                    title_i18n: BTreeMap::new(),
                    icon: None,
                    sort: 1,
                    home_path: "/x".into(),
                    includes: forge_admin_runtime::ShellIncludes::default(),
                },
            )
        };
        let apps = Arc::new(
            AppCatalog::build(
                &descriptors,
                &[surface("forge.module.system"), surface("forge.module.mall")],
            )
            .expect("apps"),
        );
        let hosted = HostedFeatures::build(&descriptors, apps.as_ref()).expect("hosted");
        let store = Arc::new(MemoryCatalog::default());
        store
            .update_tenant_with_products(
                TenantRecord {
                    id: "t1".into(),
                    name: "T1".into(),
                    status: TenantStatus::Active,
                    description: None,
                    created_at: 0,
                    updated_at: 0,
                },
                vec!["commerce".into()],
                Vec::new(),
            )
            .await
            .expect("tenant");
        let registry = Arc::new(
            ProductRegistry::load(
                store.clone(),
                apps,
                Arc::new(forge_module_system::AppShellIndex::default()),
                hosted,
                vec![
                    Product {
                        id: "commerce".into(),
                        title: "Commerce".into(),
                        title_i18n: BTreeMap::new(),
                        apps: vec!["forge.app.mall".into()],
                        includes: Vec::new(),
                        features: vec!["forge.module.distribution".into()],
                        ..Default::default()
                    },
                    Product {
                        id: "content".into(),
                        title: "Content".into(),
                        title_i18n: BTreeMap::new(),
                        apps: vec!["forge.app.mall".into()],
                        includes: Vec::new(),
                        features: Vec::new(),
                        ..Default::default()
                    },
                ],
            )
            .await
            .expect("registry"),
        );
        let gate = HostFeatureGate::new();
        gate.configure(registry, store.clone(), TenantScope::Multi);
        (gate, store)
    }

    #[tokio::test]
    async fn gate_reflects_product_features() {
        let (gate, store) = fixture().await;
        assert!(
            gate.enabled("t1", "forge.module.distribution").await,
            "commerce installs distribution"
        );
        store
            .update_tenant_with_products(
                TenantRecord {
                    id: "t1".into(),
                    name: "T1".into(),
                    status: TenantStatus::Active,
                    description: None,
                    created_at: 0,
                    updated_at: 0,
                },
                vec!["content".into()],
                Vec::new(),
            )
            .await
            .expect("switch product");
        assert!(
            !gate.enabled("t1", "forge.module.distribution").await,
            "content does not install distribution"
        );
    }
}
