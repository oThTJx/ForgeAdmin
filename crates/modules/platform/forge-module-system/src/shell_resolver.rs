//! Tenant-aware effective shell resolution (product include overrides).
//!
//! The boot [`AppShellIndex`](crate::AppShellIndex) describes each application's
//! base shell. A tenant's products may narrow optional packs; this resolver
//! applies those overrides and caches the result briefly. Product assignment
//! changes invalidate the cache and already revoke sessions.

use crate::app_shell_index::AppShellView;
use crate::catalog::CatalogStore;
use crate::product_catalog::SharedProductRegistry;
use crate::tenant::TenantScope;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct ShellResolver {
    index: Arc<crate::AppShellIndex>,
    products: SharedProductRegistry,
    catalog: Arc<dyn CatalogStore>,
    scope: TenantScope,
    ttl: Duration,
    cache: Mutex<HashMap<(String, String), (Instant, ResolvedShell)>>,
}

/// Effective shell plus the tenant's installed Hosted features.
#[derive(Debug, Clone, Default)]
pub struct ResolvedShell {
    pub view: Option<AppShellView>,
    pub features: std::collections::BTreeSet<String>,
}

pub type SharedShellResolver = Arc<ShellResolver>;

impl ShellResolver {
    pub fn new(
        index: Arc<crate::AppShellIndex>,
        products: SharedProductRegistry,
        catalog: Arc<dyn CatalogStore>,
        scope: TenantScope,
        ttl: Duration,
    ) -> Self {
        Self {
            index,
            products,
            catalog,
            scope,
            ttl,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Drop every cached shell (product composition changed).
    pub fn clear(&self) {
        self.cache.lock().expect("poison").clear();
    }

    /// Drop cached shells for one tenant (product assignment changed).
    pub fn invalidate_tenant(&self, tenant_id: &str) {
        self.cache
            .lock()
            .expect("poison")
            .retain(|(tenant, _), _| tenant != tenant_id);
    }

    /// Route prefixes of the product shell: platform (base) ∪ product apps ∪
    /// Hosted features entitled on the product.
    /// `None` means the product is not in the catalog (fail closed upstream).
    pub async fn resolve_product_scope(
        &self,
        tenant: Option<&str>,
        product_id: &str,
    ) -> Result<Option<Vec<String>>, String> {
        let Some(product) = self.products.snapshot().get(product_id).cloned() else {
            return Ok(None);
        };
        let mut prefixes = std::collections::BTreeSet::new();
        let mut app_keys: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        app_keys.insert(crate::PLATFORM_APP_KEY.to_string());
        app_keys.extend(product.apps.iter().cloned());
        for app_key in &app_keys {
            let resolved = self.resolve(tenant, app_key).await?;
            if let Some(view) = resolved.view {
                prefixes.extend(view.allowed_route_prefixes);
            }
        }
        Ok(Some(prefixes.into_iter().collect()))
    }

    /// Effective shell for `app_key` under the tenant's product assignments.
    ///
    /// Returns `None` when the application has no shell in the boot index.
    pub async fn resolve(
        &self,
        tenant: Option<&str>,
        app_key: &str,
    ) -> Result<ResolvedShell, String> {
        let Some(base) = self.index.get(app_key).cloned() else {
            return Ok(ResolvedShell::default());
        };
        if matches!(self.scope, TenantScope::Single) {
            return Ok(ResolvedShell {
                view: Some(base),
                features: self.products.hosted().enabled.clone(),
            });
        }
        if self.products.ensure_fresh(Duration::from_secs(5)).await? {
            self.clear();
        }
        let tenant_key = tenant.unwrap_or_default().to_string();
        let cache_key = (tenant_key.clone(), app_key.to_string());
        {
            let cache = self.cache.lock().expect("poison");
            if let Some((at, resolved)) = cache.get(&cache_key) {
                if at.elapsed() < self.ttl {
                    return Ok(resolved.clone());
                }
            }
        }
        let product_ids = match tenant {
            Some(tenant) => self
                .catalog
                .list_tenant_products(tenant.to_string())
                .await?,
            None => Vec::new(),
        };
        let catalog = self.products.snapshot();
        let features = catalog.entitled_features(
            &product_ids,
            &self.scope,
            self.products.apps(),
            self.products.hosted(),
        );
        let disabled = catalog.disabled_packs(&product_ids, app_key, &base);
        let resolved = ResolvedShell {
            view: Some(base.effective(&disabled, &features)),
            features,
        };
        self.cache
            .lock()
            .expect("poison")
            .insert(cache_key, (Instant::now(), resolved.clone()));
        Ok(resolved)
    }

    pub fn is_hosted_owner(&self, owner_id: &str) -> bool {
        self.products.hosted().enabled.contains(owner_id)
    }

    /// True when a Hosted module lists the platform application among its hosts.
    pub fn hosted_platform_hosts(&self, owner_id: &str) -> bool {
        self.products
            .hosted()
            .host_apps_of(owner_id)
            .iter()
            .any(|app| app == crate::PLATFORM_APP_KEY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_catalog::AppCatalog;
    use crate::app_shell_index::AppShellIndex;
    use crate::catalog::{
        MemoryCatalog, TenantRecord, TenantStatus, TenantStore,
    };
    use crate::product_catalog::{Product, ProductCatalog, ProductRegistry};
    use forge_admin_runtime::{
        AdminRouteScope, ApplicationSurface, MenuSeed, ShellIncludes, ShellPack,
    };
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use std::collections::BTreeMap;

    async fn fixture() -> (
        MemoryCatalog,
        ProductCatalog,
        AppShellIndex,
        AppCatalog,
    ) {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
        ];
        let surface = |owner: &str, includes: ShellIncludes| {
            (
                owner.to_string(),
                ApplicationSurface {
                    title: owner.into(),
                    title_i18n: BTreeMap::new(),
                    icon: None,
                    sort: 1,
                    home_path: "/x".into(),
                    includes,
                },
            )
        };
        let surfaces = vec![
            surface("forge.module.system", ShellIncludes::default()),
            surface(
                "forge.module.mall",
                ShellIncludes {
                    required: &[],
                    optional: &["content.editorial"],
                },
            ),
            surface("forge.module.cms", ShellIncludes::default()),
        ];
        let apps = AppCatalog::build(&descriptors, &surfaces).unwrap();
        let packs = vec![ShellPack {
            id: "content.editorial".into(),
            title: "Content".into(),
            title_i18n: BTreeMap::new(),
            provider_id: "forge.module.cms".into(),
            menu_ids: vec!["content.cms".into()],
            route_prefixes: vec!["/admin/cms".into()],
            sort: 10,
        }];
        let scopes = vec![
            AdminRouteScope {
                owner_id: "forge.module.mall".into(),
                prefixes: vec!["/admin/mall".into()],
            },
            AdminRouteScope {
                owner_id: "forge.module.cms".into(),
                prefixes: vec!["/admin/cms".into()],
            },
        ];
        let seeds = vec![MenuSeed {
            id: "content.cms".into(),
            owner_id: "forge.module.cms".into(),
            ..Default::default()
        }];
        let index = AppShellIndex::build(&apps, &descriptors, &surfaces, &packs, &scopes, &seeds)
            .unwrap();
        let products = ProductCatalog::build(
            vec![
                Product {
                    id: "commerce".into(),
                    title: "Commerce".into(),
                    title_i18n: BTreeMap::new(),
                    apps: vec!["forge.app.mall".into()],
                    includes: vec![],
                    features: Vec::new(),
                    ..Default::default()
                },
                Product {
                    id: "commerce-lite".into(),
                    title: "Commerce Lite".into(),
                    title_i18n: BTreeMap::new(),
                    apps: vec!["forge.app.mall".into()],
                    includes: vec![crate::product_catalog::ProductInclude {
                        app_key: "forge.app.mall".into(),
                        disabled: vec!["content.editorial".into()],
                    }],
                    features: Vec::new(),
                    ..Default::default()
                },
            ],
            &apps,
        )
        .unwrap();
        let catalog = MemoryCatalog::default();
        catalog
            .update_tenant_with_products(
                TenantRecord {
                    id: "t1".into(),
                    name: "T1".into(),
                    status: TenantStatus::Active,
                    description: None,
                    created_at: 0,
                    updated_at: 0,
                },
                vec!["commerce-lite".into()],
            )
            .await
            .unwrap();
        (catalog, products, index, apps)
    }

    #[tokio::test]
    async fn product_include_override_removes_pack_prefix() {
        let (catalog, products, index, _apps) = fixture().await;
        products.validate_includes(&index).expect("includes");
        let resolver = ShellResolver::new(
            Arc::new(index),
            Arc::new(ProductRegistry::from_catalog(products)),
            Arc::new(catalog),
            TenantScope::Multi,
            Duration::from_secs(60),
        );
        let view = resolver
            .resolve(Some("t1"), "forge.app.mall")
            .await
            .unwrap()
            .view
            .expect("mall shell");
        assert!(!view
            .allowed_route_prefixes
            .contains(&"/admin/cms".to_string()));
        assert!(view
            .allowed_route_prefixes
            .contains(&"/admin/mall".to_string()));
    }

    #[tokio::test]
    async fn single_mode_uses_base_shell() {
        let (catalog, products, index, _apps) = fixture().await;
        products.validate_includes(&index).expect("includes");
        let resolver = ShellResolver::new(
            Arc::new(index),
            Arc::new(ProductRegistry::from_catalog(products)),
            Arc::new(catalog),
            TenantScope::Single,
            Duration::from_secs(60),
        );
        let view = resolver
            .resolve(None, "forge.app.mall")
            .await
            .unwrap()
            .view
            .expect("mall shell");
        assert!(view
            .allowed_route_prefixes
            .contains(&"/admin/cms".to_string()));
    }
}
