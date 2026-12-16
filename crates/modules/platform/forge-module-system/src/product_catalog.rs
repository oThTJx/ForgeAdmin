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

/// How a product bounds the menus of its applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProductMenuMode {
    /// Every current menu of the product's applications.
    #[default]
    All,
    /// Only the menus listed in [`ProductMenuScope`]; each app needs at least one.
    Explicit,
}

/// Explicit menu ceiling for one application of a product.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductMenuScope {
    pub app_key: String,
    #[serde(default)]
    pub menu_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    pub menu_mode: ProductMenuMode,
    #[serde(default)]
    pub menu_scope: Vec<ProductMenuScope>,
}

/// Enabled Hosted modules and their single host application.
#[derive(Debug, Clone, Default)]
pub struct HostedFeatures {
    pub enabled: BTreeSet<String>,
    /// Hosted module id -> host application key (`forge.app.*`).
    pub host_apps: BTreeMap<String, String>,
}

impl HostedFeatures {
    pub fn build(
        descriptors: &[forge_kernel::module::ModuleDescriptor],
        apps: &AppCatalog,
    ) -> Result<Self, String> {
        use crate::app_catalog::app_key_for_owner;
        use forge_kernel::module::ModuleKind;

        let describe_map: BTreeMap<&str, &forge_kernel::module::ModuleDescriptor> = descriptors
            .iter()
            .map(|descriptor| (descriptor.id.as_str(), descriptor))
            .collect();
        let mut describe = |id: &str| describe_map.get(id).map(|d| (*d).clone());

        let mut enabled = BTreeSet::new();
        let mut host_apps = BTreeMap::new();
        for descriptor in descriptors {
            if descriptor.module_kind != ModuleKind::Hosted {
                continue;
            }
            if descriptor.hosts.len() != 1 {
                return Err(format!(
                    "hosted module `{}` must declare exactly one host",
                    descriptor.id
                ));
            }
            let host = &descriptor.hosts[0];
            let host_descriptor = describe(host.as_str()).ok_or_else(|| {
                format!(
                    "hosted module `{}`: host `{}` is not compiled",
                    descriptor.id, host
                )
            })?;
            if !matches!(
                host_descriptor.module_kind,
                ModuleKind::App | ModuleKind::Platform
            ) {
                return Err(format!(
                    "hosted module `{}`: host `{}` must be App/Platform (chains are not supported)",
                    descriptor.id, host
                ));
            }
            let host_app = app_key_for_owner(descriptor.id.as_str(), &mut describe)?
                .ok_or_else(|| {
                    format!(
                        "hosted module `{}` resolves no host application",
                        descriptor.id
                    )
                })?;
            if host_app != crate::app_catalog::PLATFORM_APP_KEY && apps.get(&host_app).is_none() {
                return Err(format!(
                    "hosted module `{}`: host application `{host_app}` is not in the catalog",
                    descriptor.id
                ));
            }
            enabled.insert(descriptor.id.as_str().to_string());
            host_apps.insert(descriptor.id.as_str().to_string(), host_app);
        }
        Ok(Self { enabled, host_apps })
    }
}

/// Immutable product definitions validated against [`AppCatalog`] at boot.
#[derive(Debug, Clone, Default)]
pub struct ProductCatalog {
    entries: Vec<Product>,
    by_id: BTreeMap<String, usize>,
}

impl Product {
    /// Whether this product's menu ceiling contains `menu_id` of `app_key`.
    /// `All` admits every current menu; `Explicit` only the listed ids.
    pub fn allows_menu(&self, app_key: &str, menu_id: &str) -> bool {
        match self.menu_mode {
            ProductMenuMode::All => true,
            ProductMenuMode::Explicit => self.menu_scope.iter().any(|scope| {
                scope.app_key == app_key && scope.menu_ids.iter().any(|id| id == menu_id)
            }),
        }
    }

    /// Explicit menu ids plus their whole subtree and their ancestor
    /// directories.
    ///
    /// The ceiling is configured with pages/leaves, but a node is only a
    /// navigation entry: the **buttons** below it carry the write permission
    /// codes (`system.user.create`, `system.role.update`, …). Selecting a page
    /// therefore selects its button subtree too, or a derived role could grant
    /// the page and none of its actions. Navigation is unaffected: buttons are
    /// grant targets, and the tree builder never renders them.
    ///
    /// The ancestors are structural as well — the tree builder drops a leaf
    /// whose parent dirs are missing.
    ///
    /// A configured id absent from `by_id` contributes nothing (dropped, never
    /// fatal); a malformed parent cycle stops at the first repeat. The result is
    /// a `BTreeSet`, so it is sorted and duplicate-free.
    pub fn expanded_menu_ids(
        &self,
        by_id: &std::collections::HashMap<String, crate::catalog::MenuRecord>,
    ) -> BTreeSet<String> {
        // One child index for the subtree walks: the map arrives flat.
        let mut children: std::collections::HashMap<&str, Vec<&str>> =
            std::collections::HashMap::new();
        for menu in by_id.values() {
            if let Some(parent) = menu.parent_id.as_deref() {
                children.entry(parent).or_default().push(menu.id.as_str());
            }
        }
        let mut out: BTreeSet<String> = BTreeSet::new();
        for start in self
            .menu_scope
            .iter()
            .flat_map(|scope| scope.menu_ids.iter())
        {
            if !by_id.contains_key(start.as_str()) {
                continue;
            }
            // Subtree: the node and every descendant. `out.insert` doubles as the
            // visited set, so a malformed cycle cannot spin.
            let mut queue = vec![start.as_str()];
            while let Some(id) = queue.pop() {
                if !out.insert(id.to_string()) {
                    continue;
                }
                if let Some(kids) = children.get(id) {
                    queue.extend(kids.iter().copied());
                }
            }
            // Ancestors: the structural dirs the tree builder needs.
            let mut seen = BTreeSet::new();
            let mut cursor = by_id.get(start).and_then(|menu| menu.parent_id.clone());
            while let Some(parent) = cursor {
                if !seen.insert(parent.clone()) {
                    break;
                }
                out.insert(parent.clone());
                cursor = by_id
                    .get(&parent)
                    .and_then(|menu| menu.parent_id.clone());
            }
        }
        out
    }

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
        match self.menu_mode {
            ProductMenuMode::All => {
                if !self.menu_scope.is_empty() {
                    return Err(format!(
                        "product `{}`: menu_scope is only valid in explicit mode",
                        self.id
                    ));
                }
            }
            ProductMenuMode::Explicit => {
                let mut scoped_apps = BTreeSet::new();
                for scope in &self.menu_scope {
                    if !self.apps.iter().any(|app| app == &scope.app_key) {
                        return Err(format!(
                            "product `{}`: menu_scope app `{}` is not in the product apps",
                            self.id, scope.app_key
                        ));
                    }
                    if !scoped_apps.insert(scope.app_key.clone()) {
                        return Err(format!(
                            "product `{}`: duplicate menu_scope for `{}`",
                            self.id, scope.app_key
                        ));
                    }
                    if scope.menu_ids.is_empty() {
                        return Err(format!(
                            "product `{}`: product_menu_scope_empty for `{}`",
                            self.id, scope.app_key
                        ));
                    }
                    let mut seen_menus = BTreeSet::new();
                    for menu_id in &scope.menu_ids {
                        if !seen_menus.insert(menu_id.clone()) {
                            return Err(format!(
                                "product `{}`: duplicate menu `{menu_id}` for `{}`",
                                self.id, scope.app_key
                            ));
                        }
                    }
                }
                for app in &self.apps {
                    if !scoped_apps.contains(app) {
                        return Err(format!(
                            "product `{}`: product_menu_scope_empty for `{app}`",
                            self.id
                        ));
                    }
                }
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
                return Err(format!("product `{}`: duplicate feature `{feature}`", self.id));
            }
            let host_app = hosted.host_apps.get(feature).expect("checked enabled");
            if !self.apps.iter().any(|app| app == host_app) {
                return Err(format!(
                    "product `{}`: feature `{feature}` requires host app `{host_app}` in `apps`",
                    self.id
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
            hosted
                .host_apps
                .get(feature)
                .is_some_and(|host_app| entitled_apps.contains(host_app))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_catalog::AppCatalog;
    use crate::catalog::{MemoryCatalog, TenantRecord, TenantStatus, TenantStore};
    use crate::entitlement::entitled_app_keys;
    use crate::tenant::TenantScope;
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};

    fn catalog() -> AppCatalog {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
        ];
        let surface = |owner: &str| {
            (
                owner.to_string(),
                ApplicationSurface {
                    title: owner.into(),
                    title_i18n: Default::default(),
                    icon: None,
                    sort: 1,
                    home_path: "/x".into(),
                    includes: ShellIncludes::default(),
                },
            )
        };
        let surfaces = vec![
            surface("forge.module.system"),
            surface("forge.module.mall"),
            surface("forge.module.cms"),
        ];
        AppCatalog::build(&descriptors, &surfaces).unwrap()
    }

    fn product(id: &str, apps: &[&str]) -> Product {
        Product {
            id: id.into(),
            title: id.into(),
            title_i18n: Default::default(),
            apps: apps.iter().map(|a| (*a).to_string()).collect(),
            includes: Vec::new(),
            features: Vec::new(),
            ..Default::default()
        }
    }

    #[test]
    fn include_app_must_be_entitled() {
        let apps = catalog();
        let mut p = product("p", &["forge.app.mall"]);
        p.includes.push(ProductInclude {
            app_key: "forge.app.cms".into(),
            disabled: vec!["content.editorial".into()],
        });
        assert!(ProductCatalog::build(vec![p], &apps).is_err());
    }

    #[test]
    fn duplicate_include_app_fails() {
        let apps = catalog();
        let mut p = product("p", &["forge.app.mall"]);
        for _ in 0..2 {
            p.includes.push(ProductInclude {
                app_key: "forge.app.mall".into(),
                disabled: vec![],
            });
        }
        assert!(ProductCatalog::build(vec![p], &apps).is_err());
    }

    #[test]
    fn duplicate_id_fails() {
        let apps = catalog();
        assert!(ProductCatalog::build(
            vec![
                product("p", &["forge.app.mall"]),
                product("p", &["forge.app.cms"]),
            ],
            &apps
        )
        .is_err());
    }

    #[test]
    fn unknown_app_fails() {
        let apps = catalog();
        assert!(ProductCatalog::build(vec![product("p", &["forge.app.nope"])], &apps).is_err());
    }

    #[test]
    fn platform_app_can_join_product() {
        let apps = catalog();
        let mut p = product("p", &["forge.app.platform"]);
        p.menu_mode = ProductMenuMode::Explicit;
        p.menu_scope = vec![ProductMenuScope {
            app_key: "forge.app.platform".into(),
            menu_ids: vec!["system.users".into()],
        }];
        assert!(ProductCatalog::build(vec![p], &apps).is_ok());
    }

    #[test]
    fn explicit_mode_with_empty_scope_is_rejected() {
        let apps = catalog();
        let mut p = product("p", &["forge.app.platform"]);
        p.menu_mode = ProductMenuMode::Explicit;
        p.menu_scope = Vec::new();
        assert!(ProductCatalog::build(vec![p], &apps).is_err());
    }

    #[test]
    fn empty_apps_fails() {
        let apps = catalog();
        assert!(ProductCatalog::build(vec![product("p", &[])], &apps).is_err());
    }

    #[test]
    fn multi_without_product_is_empty() {
        let apps = catalog();
        let products =
            ProductCatalog::build(vec![product("p", &["forge.app.mall"])], &apps).unwrap();
        assert!(entitled_app_keys(&products, &TenantScope::Multi, &[], &apps).is_empty());
    }

    #[test]
    fn product_apps_are_entitled() {
        let apps = catalog();
        let products = ProductCatalog::build(
            vec![product("commerce.suite", &["forge.app.mall"])],
            &apps,
        )
        .unwrap();
        let keys =
            entitled_app_keys(&products, &TenantScope::Multi, &["commerce.suite".to_string()], &apps);
        assert_eq!(
            keys.into_iter().collect::<Vec<_>>(),
            vec!["forge.app.mall".to_string()]
        );
    }

    #[test]
    fn multi_union_of_products_is_entitled() {
        let apps = catalog();
        let products = ProductCatalog::build(
            vec![
                product("commerce.suite", &["forge.app.mall"]),
                product("content.suite", &["forge.app.cms"]),
            ],
            &apps,
        )
        .unwrap();
        let keys = entitled_app_keys(
            &products,
            &TenantScope::Multi,
            &["commerce.suite".to_string(), "content.suite".to_string()],
            &apps,
        );
        assert_eq!(
            keys.into_iter().collect::<Vec<_>>(),
            vec!["forge.app.cms".to_string(), "forge.app.mall".to_string()]
        );
    }

    #[tokio::test]
    async fn registry_seeds_empty_store_and_upserts() {
        use std::sync::Arc;
        let apps = catalog();
        let store = Arc::new(MemoryCatalog::default());
        let registry = ProductRegistry::load(
            store,
            Arc::new(apps),
            Arc::new(crate::AppShellIndex::default()),
            HostedFeatures::default(),
            vec![product("commerce.suite", &["forge.app.mall"])],
        )
        .await
        .expect("registry");
        assert_eq!(registry.snapshot().entries().len(), 1);

        registry
            .upsert(product("content.suite", &["forge.app.cms"]))
            .await
            .expect("upsert");
        assert_eq!(registry.snapshot().entries().len(), 2);
    }

    #[tokio::test]
    async fn registry_blocks_delete_when_tenant_uses_product() {
        use std::sync::Arc;
        let apps = catalog();
        let store = MemoryCatalog::default();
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
                vec!["commerce.suite".into()],
            )
            .await
            .unwrap();
        let registry = ProductRegistry::load(
            Arc::new(store),
            Arc::new(apps),
            Arc::new(crate::AppShellIndex::default()),
            HostedFeatures::default(),
            vec![product("commerce.suite", &["forge.app.mall"])],
        )
        .await
        .expect("registry");
        assert!(registry.delete("commerce.suite".into()).await.is_err());
    }

    #[test]
    fn single_mode_is_all_apps() {
        let apps = catalog();
        let products = ProductCatalog::build(vec![], &apps).unwrap();
        let keys = entitled_app_keys(&products, &TenantScope::Single, &[], &apps);
        assert_eq!(keys.len(), apps.entries().len());
    }

    #[test]
    fn unknown_product_is_empty() {
        let apps = catalog();
        let products = ProductCatalog::build(vec![], &apps).unwrap();
        assert!(entitled_app_keys(&products, &TenantScope::Multi, &["gone".to_string()], &apps).is_empty());
    }

    fn hosted_fixture() -> (AppCatalog, HostedFeatures) {
        use forge_kernel::module::{ModuleDescriptor, ModuleKind};
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.distribution")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        ];
        let surface = |owner: &str| {
            (
                owner.to_string(),
                forge_admin_runtime::ApplicationSurface {
                    title: owner.into(),
                    title_i18n: Default::default(),
                    icon: None,
                    sort: 1,
                    home_path: "/x".into(),
                    includes: forge_admin_runtime::ShellIncludes::default(),
                },
            )
        };
        let apps = AppCatalog::build(
            &descriptors,
            &[
                surface("forge.module.system"),
                surface("forge.module.mall"),
                surface("forge.module.cms"),
            ],
        )
        .unwrap();
        let hosted = HostedFeatures::build(&descriptors, &apps).unwrap();
        (apps, hosted)
    }

    #[test]
    fn feature_requires_host_app_in_product() {
        let (apps, hosted) = hosted_fixture();
        let mut p = product("p", &["forge.app.cms"]);
        p.features = vec!["forge.module.distribution".into()];
        let catalog = ProductCatalog::build(vec![p], &apps).unwrap();
        assert!(catalog.validate_features(&hosted).is_err());
    }

    #[test]
    fn unknown_feature_fails() {
        let (apps, hosted) = hosted_fixture();
        let mut p = product("p", &["forge.app.mall"]);
        p.features = vec!["forge.module.unknown".into()];
        let catalog = ProductCatalog::build(vec![p], &apps).unwrap();
        assert!(catalog.validate_features(&hosted).is_err());
    }

    #[test]
    fn feature_with_host_app_passes() {
        let (apps, hosted) = hosted_fixture();
        let mut p = product("p", &["forge.app.mall"]);
        p.features = vec!["forge.module.distribution".into()];
        let catalog = ProductCatalog::build(vec![p], &apps).unwrap();
        catalog.validate_features(&hosted).unwrap();
    }

    #[tokio::test]
    async fn registry_refreshes_from_shared_version() {
        use std::sync::Arc;
        use std::time::Duration;
        let apps = catalog();
        let store = Arc::new(MemoryCatalog::default());
        let registry_a = ProductRegistry::load(
            store.clone(),
            Arc::new(apps),
            Arc::new(crate::AppShellIndex::default()),
            HostedFeatures::default(),
            Vec::new(),
        )
        .await
        .expect("registry a");
        let registry_b = ProductRegistry::load(
            store,
            Arc::new(catalog()),
            Arc::new(crate::AppShellIndex::default()),
            HostedFeatures::default(),
            Vec::new(),
        )
        .await
        .expect("registry b");
        assert!(registry_b.snapshot().entries().is_empty());
        registry_a
            .upsert(product("commerce.suite", &["forge.app.mall"]))
            .await
            .expect("upsert");
        assert!(registry_b
            .ensure_fresh(Duration::from_secs(0))
            .await
            .expect("fresh"));
        assert_eq!(registry_b.snapshot().entries().len(), 1);
    }

    #[tokio::test]
    async fn reload_now_sees_writes_without_polling() {
        use std::sync::Arc;
        let store = Arc::new(MemoryCatalog::default());
        let registry_a = ProductRegistry::load(
            store.clone(),
            Arc::new(catalog()),
            Arc::new(crate::AppShellIndex::default()),
            HostedFeatures::default(),
            Vec::new(),
        )
        .await
        .expect("registry a");
        let registry_b = ProductRegistry::load(
            store,
            Arc::new(catalog()),
            Arc::new(crate::AppShellIndex::default()),
            HostedFeatures::default(),
            Vec::new(),
        )
        .await
        .expect("registry b");
        registry_a
            .upsert(product("commerce.suite", &["forge.app.mall"]))
            .await
            .expect("upsert");
        registry_b.reload_now().await.expect("reload");
        assert_eq!(registry_b.snapshot().entries().len(), 1);
    }
}
