//! Boot-time product catalog: tenant entitlement over applications (ADR-030).

use crate::app_catalog::AppCatalog;
use crate::tenant::TenantScope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// One sellable product: a named set of business applications.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Product {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    pub apps: Vec<String>,
}

/// Immutable product definitions validated against [`AppCatalog`] at boot.
#[derive(Debug, Clone, Default)]
pub struct ProductCatalog {
    entries: Vec<Product>,
    by_id: BTreeMap<String, usize>,
}

pub type SharedProductCatalog = std::sync::Arc<ProductCatalog>;

impl ProductCatalog {
    pub fn build(products: Vec<Product>, apps: &AppCatalog) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut by_id = BTreeMap::new();
        for product in products {
            if product.id.trim().is_empty() {
                return Err("product: empty id".into());
            }
            if product.apps.is_empty() {
                return Err(format!("product `{}`: empty apps", product.id));
            }
            for app in &product.apps {
                let entry = apps.get(app).ok_or_else(|| {
                    format!("product `{}`: unknown app `{app}`", product.id)
                })?;
                if entry.platform {
                    return Err(format!(
                        "product `{}`: platform app `{app}` is implicit",
                        product.id
                    ));
                }
            }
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

    /// Apps the tenant may see under `scope` for `product_id`.
    ///
    /// Single-tenant mode entitles every catalog app. Multi-tenant mode returns
    /// the product's apps, or empty when unbound / unknown.
    pub fn entitled(
        &self,
        product_id: Option<&str>,
        scope: &TenantScope,
        apps: &AppCatalog,
    ) -> BTreeSet<String> {
        match scope {
            TenantScope::Single => apps.keys().map(str::to_string).collect(),
            TenantScope::Multi => match product_id.map(str::trim).filter(|id| !id.is_empty()) {
                None => BTreeSet::new(),
                Some(id) => match self.get(id) {
                    Some(product) => product.apps.iter().cloned().collect(),
                    None => {
                        tracing::warn!(
                            product_id = %id,
                            "tenant product_id is unknown in ProductCatalog; entitlement empty"
                        );
                        BTreeSet::new()
                    }
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_catalog::AppCatalog;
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
        }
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
    fn platform_app_fails() {
        let apps = catalog();
        assert!(
            ProductCatalog::build(vec![product("p", &["forge.app.platform"])], &apps).is_err()
        );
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
        assert!(entitled_app_keys(&products, &TenantScope::Multi, None, &apps).is_empty());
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
            entitled_app_keys(&products, &TenantScope::Multi, Some("commerce.suite"), &apps);
        assert_eq!(
            keys.into_iter().collect::<Vec<_>>(),
            vec!["forge.app.mall".to_string()]
        );
    }

    #[test]
    fn single_mode_is_all_apps() {
        let apps = catalog();
        let products = ProductCatalog::build(vec![], &apps).unwrap();
        let keys = entitled_app_keys(&products, &TenantScope::Single, None, &apps);
        assert_eq!(keys.len(), apps.entries().len());
    }

    #[test]
    fn unknown_product_is_empty() {
        let apps = catalog();
        let products = ProductCatalog::build(vec![], &apps).unwrap();
        assert!(entitled_app_keys(&products, &TenantScope::Multi, Some("gone"), &apps).is_empty());
    }
}
