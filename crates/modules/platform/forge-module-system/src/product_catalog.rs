//! Boot-time product catalog: tenant entitlement over applications (ADR-030).

use crate::app_catalog::AppCatalog;
use crate::catalog::{CatalogStore, MemoryCatalog};
use crate::tenant::TenantScope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// Postgres NOTIFY channel for cross-instance catalog refresh.
pub const PRODUCT_CATALOG_CHANNEL: &str = "forge_product_catalog";

/// One sellable product: a named set of business applications.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductInclude {
    /// Application whose optional shell packs this product narrows.
    pub app_key: String,
    /// Optional pack ids the product disables for this application.
    #[serde(default)]
    pub disabled: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Product {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub sort: i32,
    #[serde(default)]
    pub home_path: String,
    pub apps: Vec<String>,
    #[serde(default)]
    pub includes: Vec<ProductInclude>,
    /// Hosted module ids installed by this product (host app must be in `apps`).
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub capability_menu_ids: Vec<String>,
}

/// Enabled Hosted modules and every declared host application.
#[derive(Debug, Clone, Default)]
pub struct HostedFeatures {
    pub enabled: BTreeSet<String>,
    /// Hosted module id -> its host application keys (`forge.app.*`), sorted.
    pub host_apps: BTreeMap<String, Vec<String>>,
}

impl HostedFeatures {
    pub fn build(
        descriptors: &[forge_kernel::module::ModuleDescriptor],
        apps: &AppCatalog,
    ) -> Result<Self, String> {
        use crate::app_catalog::{app_key_for_module, app_key_for_owner, PLATFORM_APP_KEY};
        use forge_kernel::module::ModuleKind;

        let describe_map: BTreeMap<&str, &forge_kernel::module::ModuleDescriptor> = descriptors
            .iter()
            .map(|descriptor| (descriptor.id.as_str(), descriptor))
            .collect();
        let describe = |id: &str| describe_map.get(id).map(|d| (*d).clone());

        let mut enabled = BTreeSet::new();
        let mut host_apps = BTreeMap::new();
        for descriptor in descriptors {
            if descriptor.module_kind != ModuleKind::Hosted {
                continue;
            }
            if descriptor.hosts.is_empty() {
                return Err(format!(
                    "hosted module `{}` must declare at least one host",
                    descriptor.id
                ));
            }
            let mut keys = BTreeSet::new();
            for host in &descriptor.hosts {
                if host == &descriptor.id {
                    return Err(format!(
                        "hosted module `{}` cannot host itself",
                        descriptor.id
                    ));
                }
                let host_descriptor = describe(host.as_str()).ok_or_else(|| {
                    format!(
                        "hosted module `{}`: host `{}` is not compiled",
                        descriptor.id, host
                    )
                })?;
                let host_app = match host_descriptor.module_kind {
                    ModuleKind::App => app_key_for_module(host.as_str())
                        .or_else(|| app_key_for_owner(host.as_str(), describe).ok().flatten())
                        .ok_or_else(|| {
                            format!(
                                "hosted module `{}`: host `{}` derives no application key",
                                descriptor.id, host
                            )
                        })?,
                    ModuleKind::Platform => PLATFORM_APP_KEY.to_string(),
                    ModuleKind::Hosted | ModuleKind::Internal => {
                        return Err(format!(
                            "hosted module `{}`: host `{}` must be App/Platform (chains are not supported)",
                            descriptor.id, host
                        ));
                    }
                };
                if host_app != PLATFORM_APP_KEY && apps.get(&host_app).is_none() {
                    return Err(format!(
                        "hosted module `{}`: host application `{host_app}` is not in the catalog",
                        descriptor.id
                    ));
                }
                keys.insert(host_app);
            }
            if keys.is_empty() {
                return Err(format!(
                    "hosted module `{}` resolves no host application",
                    descriptor.id
                ));
            }
            enabled.insert(descriptor.id.as_str().to_string());
            host_apps.insert(
                descriptor.id.as_str().to_string(),
                keys.into_iter().collect(),
            );
        }
        Ok(Self { enabled, host_apps })
    }

    pub fn host_apps_of(&self, feature: &str) -> &[String] {
        self.host_apps
            .get(feature)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

/// Immutable product definitions validated against [`AppCatalog`] at boot.
#[derive(Debug, Clone, Default)]
pub struct ProductCatalog {
    entries: Vec<Product>,
    by_id: BTreeMap<String, usize>,
}

impl Product {
    pub fn validate(&self, apps: &AppCatalog) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("product: empty id".into());
        }
        if self.apps.is_empty() {
            return Err(format!("product `{}`: empty apps", self.id));
        }
        let mut seen_entitled = BTreeSet::new();
        for app in &self.apps {
            apps.get(app)
                .ok_or_else(|| format!("product `{}`: unknown app `{app}`", self.id))?;
            if !seen_entitled.insert(app.clone()) {
                return Err(format!("product `{}`: duplicate app `{app}`", self.id));
            }
        }
        let mut seen_apps = BTreeSet::new();
        for include in &self.includes {
            if include.app_key.trim().is_empty() {
                return Err(format!("product `{}`: include with empty app_key", self.id));
            }
            if !self.apps.iter().any(|app| app == &include.app_key) {
                return Err(format!(
                    "product `{}`: include app `{}` is not entitled by the product",
                    self.id, include.app_key
                ));
            }
            if !seen_apps.insert(include.app_key.clone()) {
                return Err(format!(
                    "product `{}`: duplicate include for `{}`",
                    self.id, include.app_key
                ));
            }
            let mut seen_packs = BTreeSet::new();
            for pack in &include.disabled {
                if pack.trim().is_empty() {
                    return Err(format!(
                        "product `{}`: empty disabled pack for `{}`",
                        self.id, include.app_key
                    ));
                }
                if !seen_packs.insert(pack.clone()) {
                    return Err(format!(
                        "product `{}`: duplicate disabled pack `{pack}`",
                        self.id
                    ));
                }
            }
        }
        let mut seen_caps = BTreeSet::new();
        for menu_id in &self.capability_menu_ids {
            if menu_id.trim().is_empty() {
                return Err(format!("product `{}`: empty capability menu id", self.id));
            }
            if !seen_caps.insert(menu_id.clone()) {
                return Err(format!(
                    "product `{}`: duplicate capability menu `{menu_id}`",
                    self.id
                ));
            }
        }
        Ok(())
    }

    /// Hosted features must be enabled and their host app entitled by the product.
    pub fn validate_features(&self, hosted: &HostedFeatures) -> Result<(), String> {
        let mut seen_features = BTreeSet::new();
        for feature in &self.features {
            if !hosted.enabled.contains(feature) {
                return Err(format!(
                    "product `{}`: hosted feature `{feature}` is not enabled in this deployment",
                    self.id
                ));
            }
            if !seen_features.insert(feature.clone()) {
                return Err(format!(
                    "product `{}`: duplicate feature `{feature}`",
                    self.id
                ));
            }
            let host_apps = hosted.host_apps_of(feature);
            if host_apps.is_empty() {
                return Err(format!(
                    "product `{}`: feature `{feature}` resolves no host app",
                    self.id
                ));
            }
            let entitled = host_apps.iter().any(|host_app| {
                host_app == crate::app_catalog::PLATFORM_APP_KEY
                    || self.apps.iter().any(|app| app == host_app)
            });
            if !entitled {
                return Err(format!(
                    "product `{}`: feature `{feature}` host apps {:?} not entitled by `apps`",
                    self.id, host_apps
                ));
            }
        }
        Ok(())
    }

    pub fn validate_includes(&self, index: &crate::AppShellIndex) -> Result<(), String> {
        for include in &self.includes {
            let view = index.get(&include.app_key).ok_or_else(|| {
                format!(
                    "product `{}`: include app `{}` has no shell",
                    self.id, include.app_key
                )
            })?;
            for pack_id in &include.disabled {
                let pack = view
                    .packs
                    .iter()
                    .find(|pack| pack.pack_id == *pack_id)
                    .ok_or_else(|| {
                        format!(
                            "product `{}`: include pack `{pack_id}` is not in `{}` shell",
                            self.id, include.app_key
                        )
                    })?;
                if pack.required {
                    return Err(format!(
                        "product `{}`: required pack `{pack_id}` cannot be disabled",
                        self.id
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Mutable runtime authority over product definitions.
pub struct ProductRegistry {
    store: Arc<dyn CatalogStore>,
    apps: Arc<AppCatalog>,
    shell_index: Arc<crate::AppShellIndex>,
    hosted: HostedFeatures,
    current: RwLock<Arc<ProductCatalog>>,
    loaded_version: AtomicU64,
    last_version_check: Mutex<Instant>,
}

pub type SharedProductRegistry = Arc<ProductRegistry>;

impl ProductRegistry {
    pub async fn load(
        store: Arc<dyn CatalogStore>,
        apps: Arc<AppCatalog>,
        shell_index: Arc<crate::AppShellIndex>,
        hosted: HostedFeatures,
        seed: Vec<Product>,
    ) -> Result<Self, String> {
        if store.list_products().await?.is_empty() {
            for product in seed {
                product.validate(&apps)?;
                product.validate_features(&hosted)?;
                product.validate_includes(&shell_index)?;
                store.upsert_product(product).await?;
            }
        }
        let products = store.list_products().await?;
        let catalog = ProductCatalog::build(products, &apps)?;
        catalog.validate_features(&hosted)?;
        catalog.validate_includes(&shell_index)?;
        let version = store.product_catalog_version().await?;
        Ok(Self {
            store,
            apps,
            shell_index,
            hosted,
            current: RwLock::new(Arc::new(catalog)),
            loaded_version: AtomicU64::new(version),
            last_version_check: Mutex::new(Instant::now()),
        })
    }

    /// Snapshot-only construction for tests/hosts that build products in code.
    pub fn from_catalog(catalog: ProductCatalog) -> Self {
        Self {
            store: Arc::new(MemoryCatalog::default()),
            apps: Arc::new(AppCatalog::default()),
            shell_index: Arc::new(crate::AppShellIndex::default()),
            hosted: HostedFeatures::default(),
            current: RwLock::new(Arc::new(catalog)),
            loaded_version: AtomicU64::new(0),
            last_version_check: Mutex::new(Instant::now()),
        }
    }

    pub fn snapshot(&self) -> Arc<ProductCatalog> {
        self.current.read().expect("poison").clone()
    }

    /// Refresh the snapshot from the database when the catalog version changed.
    ///
    /// `max_age` throttles the version probe so multi-instance deployments pick
    /// up edits within that window without a DB read on every request. Returns
    /// `true` when a reload happened (callers should drop derived caches).
    /// Reload unconditionally (LISTEN/NOTIFY fast path).
    pub async fn reload_now(&self) -> Result<(), String> {
        self.reload().await
    }

    pub async fn ensure_fresh(&self, max_age: Duration) -> Result<bool, String> {
        {
            let mut last = self.last_version_check.lock().expect("poison");
            if last.elapsed() < max_age {
                return Ok(false);
            }
            *last = Instant::now();
        }
        let version = self.store.product_catalog_version().await?;
        if version == self.loaded_version.load(Ordering::Relaxed) {
            return Ok(false);
        }
        self.reload().await?;
        Ok(true)
    }

    pub fn apps(&self) -> &AppCatalog {
        &self.apps
    }

    pub fn shell_index(&self) -> &crate::AppShellIndex {
        &self.shell_index
    }

    pub fn hosted(&self) -> &HostedFeatures {
        &self.hosted
    }

    pub async fn upsert(&self, mut product: Product) -> Result<(), String> {
        product.validate(&self.apps)?;
        product.validate_features(&self.hosted)?;
        product.validate_includes(&self.shell_index)?;
        product.apps.sort();
        product.includes.sort_by(|a, b| a.app_key.cmp(&b.app_key));
        for include in &mut product.includes {
            include.disabled.sort();
        }
        self.store.upsert_product(product).await?;
        self.reload().await
    }

    pub async fn delete(&self, id: String) -> Result<(), String> {
        if self.store.product_in_use(id.clone()).await? {
            return Err("product_in_use".into());
        }
        self.store.delete_product(id).await?;
        self.reload().await
    }

    async fn reload(&self) -> Result<(), String> {
        let products = self.store.list_products().await?;
        let catalog = ProductCatalog::build(products, &self.apps)?;
        catalog.validate_features(&self.hosted)?;
        catalog.validate_includes(&self.shell_index)?;
        *self.current.write().expect("poison") = Arc::new(catalog);
        let version = self.store.product_catalog_version().await?;
        self.loaded_version.store(version, Ordering::Relaxed);
        Ok(())
    }
}

impl ProductCatalog {
    pub fn build(products: Vec<Product>, apps: &AppCatalog) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut by_id = BTreeMap::new();
        for product in products {
            product.validate(apps)?;
            if by_id.contains_key(&product.id) {
                return Err(format!("duplicate product `{}`", product.id));
            }
            by_id.insert(product.id.clone(), entries.len());
            entries.push(product);
        }
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        let by_id = entries
            .iter()
            .enumerate()
            .map(|(index, product)| (product.id.clone(), index))
            .collect();
        Ok(Self { entries, by_id })
    }

    pub fn get(&self, id: &str) -> Option<&Product> {
        self.by_id.get(id).map(|index| &self.entries[*index])
    }

    pub fn entries(&self) -> &[Product] {
        &self.entries
    }

    /// Validate product include overrides against the boot shell index.
    pub fn validate_includes(&self, index: &crate::AppShellIndex) -> Result<(), String> {
        for product in &self.entries {
            product.validate_includes(index)?;
        }
        Ok(())
    }

    pub fn validate_features(&self, hosted: &HostedFeatures) -> Result<(), String> {
        for product in &self.entries {
            product.validate_features(hosted)?;
        }
        Ok(())
    }

    /// Optional packs disabled for `app_key` by the tenant's products.
    ///
    /// A pack is disabled only when every product that entitles the app lists
    /// it as disabled; products without an override keep the shell default.
    pub fn disabled_packs(
        &self,
        product_ids: &[String],
        app_key: &str,
        view: &crate::AppShellView,
    ) -> BTreeSet<String> {
        let includers: Vec<&Product> = product_ids
            .iter()
            .filter_map(|id| self.get(id))
            .filter(|product| product.apps.iter().any(|app| app == app_key))
            .collect();
        if includers.is_empty() {
            return BTreeSet::new();
        }
        let mut disabled = BTreeSet::new();
        for pack in view.packs.iter().filter(|pack| !pack.required) {
            let all_disable = includers.iter().all(|product| {
                product.includes.iter().any(|include| {
                    include.app_key == app_key
                        && include.disabled.iter().any(|id| id == &pack.pack_id)
                })
            });
            if all_disable {
                disabled.insert(pack.pack_id.clone());
            }
        }
        disabled
    }

    /// Hosted features the tenant may use under `scope`.
    ///
    /// Single mode uses every enabled Hosted module. Multi mode unions the
    /// assigned products' features and requires the host app to be entitled.
    pub fn entitled_features(
        &self,
        product_ids: &[String],
        scope: &TenantScope,
        apps: &AppCatalog,
        hosted: &HostedFeatures,
    ) -> BTreeSet<String> {
        let entitled_apps = self.entitled(product_ids, scope, apps);
        let mut features: BTreeSet<String> = match scope {
            TenantScope::Single => hosted.enabled.clone(),
            TenantScope::Multi => product_ids
                .iter()
                .filter_map(|id| self.get(id))
                .flat_map(|product| product.features.iter().cloned())
                .collect(),
        };
        features.retain(|feature| {
            hosted.host_apps.get(feature).is_some_and(|host_apps| {
                host_apps
                    .iter()
                    .any(|host_app| entitled_apps.contains(host_app.as_str()))
            })
        });
        features
    }

    /// Apps the tenant may see under `scope` for its product assignments.
    ///
    /// Single-tenant mode entitles every catalog app. Multi-tenant mode returns
    /// the union of the assigned products' apps; unknown ids contribute nothing.
    pub fn entitled(
        &self,
        product_ids: &[String],
        scope: &TenantScope,
        apps: &AppCatalog,
    ) -> BTreeSet<String> {
        match scope {
            TenantScope::Single => apps.keys().map(str::to_string).collect(),
            TenantScope::Multi => {
                let mut entitled = BTreeSet::new();
                for id in product_ids {
                    match self.get(id.trim()) {
                        Some(product) => entitled.extend(product.apps.iter().cloned()),
                        None => tracing::warn!(
                            product_id = %id,
                            "tenant product is unknown in ProductCatalog; skipped"
                        ),
                    }
                }
                entitled
            }
        }
    }
}
