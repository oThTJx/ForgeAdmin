//! Hosted business messaging module (business SMS/email outbound config).
//!
//! Core inbox / system transactional channel stay in the Platform messaging
//! module. This Hosted module owns business outbound connections in the explicit
//! `deployment` (platform self-use), `tenant` (explicit tenant-level) or
//! `tenant_product` (product instance, pinned to the stable `tenant_product_id`)
//! scope with no cross-scope fallback.

use forge_admin_runtime::{
    button_seed, i18n_map, MenuContribution, MenuSeed, MenuSurface, MigrationContribution,
    MigrationFragment, PermissionContribution,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleKind, ModuleResult,
    ModuleShutdownContext,
};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.messaging_business";

pub mod routes;
pub mod store;

pub use routes::{protected_routes, BusinessHttpState};
pub use store::{BusinessConfigStore, ExecutorBusinessConfigStore, MemoryBusinessConfigStore};

/// Permission codes owned by this Module. Control (deployment) and capability
/// (tenant) surfaces use distinct codes so role/product trees never mix them.
pub const PERMISSION_CODES: &[&str] = &[
    "messaging.business.access",
    "messaging.business.manage",
    "messaging.business.deployment.access",
    "messaging.business.deployment.manage",
];

const SCHEMA_BASELINE: &str = include_str!("migrations/0001_baseline.sql");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BusinessConfigScope {
    Deployment,
    Tenant,
    TenantProduct,
}

impl BusinessConfigScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deployment => "deployment",
            Self::Tenant => "tenant",
            Self::TenantProduct => "tenant_product",
        }
    }
}

/// One business outbound config row.
///
/// `tenant_id` is `None` only for deployment. `tenant_product_id` is set only for
/// `tenant_product` rows (keyed on the stable tenant-product instance id plus
/// its tenant id).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BusinessMessageConfig {
    pub id: String,
    pub data_scope: BusinessConfigScope,
    pub tenant_id: Option<String>,
    #[serde(default)]
    pub tenant_product_id: Option<String>,
    pub kind: String,
    pub provider_key: String,
    pub enabled: bool,
    pub config_json: serde_json::Value,
}

fn non_empty_scope_id(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|id| !id.is_empty())
}

impl BusinessMessageConfig {
    pub fn validate_scope(&self) -> Result<(), String> {
        let tenant = non_empty_scope_id(self.tenant_id.as_deref());
        let tenant_product = non_empty_scope_id(self.tenant_product_id.as_deref());
        match self.data_scope {
            BusinessConfigScope::Deployment => {
                if self.tenant_id.is_some() {
                    return Err("deployment business config takes no tenant".into());
                }
                if self.tenant_product_id.is_some() {
                    return Err("deployment business config takes no tenant_product".into());
                }
            }
            BusinessConfigScope::Tenant => {
                if tenant.is_none() {
                    return Err("tenant business config requires tenant_id".into());
                }
                if self.tenant_product_id.is_some() {
                    return Err("tenant business config takes no tenant_product".into());
                }
            }
            BusinessConfigScope::TenantProduct => {
                if tenant.is_none() {
                    return Err("tenant_product business config requires tenant_id".into());
                }
                if tenant_product.is_none() {
                    return Err(
                        "tenant_product business config requires tenant_product_id".into(),
                    );
                }
            }
        }
        Ok(())
    }
}

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(1, "schema-baseline", SCHEMA_BASELINE)]
}

pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .module_kind(ModuleKind::Hosted)
        .hosted_by(["forge.module.system", "forge.module.mall"])
        .provides("messaging.business")
}

struct MessagingBusinessModule {
    store: Arc<dyn BusinessConfigStore>,
}

impl Module for MessagingBusinessModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

/// Menu seeds contributed by this Module (host fixtures / coverage tests).
pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    menu_seeds()
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    PERMISSION_CODES.iter().map(|code| (*code).to_string()).collect()
}

fn menu_seeds() -> Vec<MenuSeed> {
    let owner = MODULE_ID;
    vec![
        MenuSeed {
            id: "system.infra.messaging_business".into(),
            parent_id: None,
            title: "业务消息通道（平台自用）".into(),
            title_i18n: i18n_map(
                "业务消息通道（平台自用）",
                "Business messaging (platform)",
            ),
            path: Some("/system/infra/messaging-business".into()),
            component_key: Some("system.infra.messaging_business".into()),
            permission: Some("messaging.business.deployment.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 47,
            owner_id: owner.into(),
            icon: Some("ri:message-3-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "ops.messaging.business".into(),
            parent_id: None,
            title: "业务消息通道".into(),
            title_i18n: i18n_map("业务消息通道", "Business messaging"),
            path: Some("/ops/messaging-business".into()),
            component_key: Some("ops.messaging.business".into()),
            permission: Some("messaging.business.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 46,
            owner_id: owner.into(),
            icon: Some("ri:message-3-line".into()),
            ..MenuSeed::default()
        },
        button_seed(
            "system.infra.messaging_business",
            "messaging.business.deployment.manage",
            "管理平台业务消息配置",
            "Manage platform business messaging",
            1,
            owner,
            MenuSurface::Control,
        ),
        button_seed(
            "ops.messaging.business",
            "messaging.business.manage",
            "管理业务消息配置",
            "Manage business messaging",
            1,
            owner,
            MenuSurface::Capability,
        ),
    ]
}

impl ContributedModule for MessagingBusinessModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let state = BusinessHttpState {
            store: self.store.clone(),
        };
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(
                MODULE_ID,
                migration_fragments(),
            ),
            menus: MenuContribution::from_seeds(menu_seeds()),
            permissions: PermissionContribution::from_codes(PERMISSION_CODES.iter().copied()),
            protected_routes: protected_routes(state),
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec!["/admin/messaging-business".into()],
                }],
            },
            ..ModuleContributions::default()
        })
    }
}

pub fn build() -> ModuleResult<Arc<dyn ContributedModule>> {
    build_with_store(MemoryBusinessConfigStore::shared())
}

pub fn build_with_store(
    store: Arc<dyn BusinessConfigStore>,
) -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(MessagingBusinessModule { store }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_is_multi_host_hosted_and_separate_from_core() {
        let d = catalog_descriptor();
        assert_eq!(d.module_kind, ModuleKind::Hosted);
        assert!(d.hosts.iter().any(|h| h.as_str() == "forge.module.system"));
        assert!(d.hosts.iter().any(|h| h.as_str() == "forge.module.mall"));
        assert_eq!(d.id.as_str(), "forge.module.messaging_business");
    }

    #[test]
    fn scope_validation_rejects_cross_scope_rows() {
        let base = BusinessMessageConfig {
            id: "b1".into(),
            data_scope: BusinessConfigScope::Deployment,
            tenant_id: None,
            tenant_product_id: None,
            kind: "sms".into(),
            provider_key: "aliyun".into(),
            enabled: true,
            config_json: serde_json::json!({}),
        };
        assert!(base.validate_scope().is_ok());
        let mut bad = base.clone();
        bad.tenant_id = Some("acme".into());
        assert!(bad.validate_scope().is_err());
        let mut bad_product = base.clone();
        bad_product.tenant_product_id = Some("tp-1".into());
        assert!(bad_product.validate_scope().is_err());
        let tenant_ok = BusinessMessageConfig {
            data_scope: BusinessConfigScope::Tenant,
            tenant_id: Some("acme".into()),
            ..base.clone()
        };
        assert!(tenant_ok.validate_scope().is_ok());
        let mut tenant_bad = tenant_ok.clone();
        tenant_bad.tenant_id = None;
        assert!(tenant_bad.validate_scope().is_err());
        let mut tenant_with_product = tenant_ok;
        tenant_with_product.tenant_product_id = Some("tp-1".into());
        assert!(tenant_with_product.validate_scope().is_err());
        let product_ok = BusinessMessageConfig {
            data_scope: BusinessConfigScope::TenantProduct,
            tenant_id: Some("acme".into()),
            tenant_product_id: Some("tp-1".into()),
            ..base.clone()
        };
        assert!(product_ok.validate_scope().is_ok());
        let mut product_no_tenant = product_ok.clone();
        product_no_tenant.tenant_id = None;
        assert!(product_no_tenant.validate_scope().is_err());
        let mut product_no_instance = product_ok;
        product_no_instance.tenant_product_id = None;
        assert!(product_no_instance.validate_scope().is_err());
        let mut product_blank_instance = base;
        product_blank_instance.data_scope = BusinessConfigScope::TenantProduct;
        product_blank_instance.tenant_id = Some("acme".into());
        product_blank_instance.tenant_product_id = Some("  ".into());
        assert!(product_blank_instance.validate_scope().is_err());
    }

    #[test]
    fn menus_are_split_into_control_and_capability_with_owned_codes() {
        let seeds = contributed_menu_seeds();
        let by_id = |id: &str| {
            seeds
                .iter()
                .find(|seed| seed.id == id)
                .unwrap_or_else(|| panic!("missing menu seed {id}"))
        };

        let control = by_id("system.infra.messaging_business");
        assert_eq!(control.owner_id, MODULE_ID);
        assert_eq!(control.surface, Some(MenuSurface::Control));
        assert_eq!(
            control.component_key.as_deref(),
            Some("system.infra.messaging_business")
        );
        assert_eq!(
            control.permission.as_deref(),
            Some("messaging.business.deployment.access")
        );
        assert_eq!(control.path.as_deref(), Some("/system/infra/messaging-business"));

        let capability = by_id("ops.messaging.business");
        assert_eq!(capability.owner_id, MODULE_ID);
        assert_eq!(capability.surface, Some(MenuSurface::Capability));
        assert_eq!(
            capability.component_key.as_deref(),
            Some("ops.messaging.business")
        );
        assert_eq!(
            capability.permission.as_deref(),
            Some("messaging.business.access")
        );
        assert_eq!(capability.path.as_deref(), Some("/ops/messaging-business"));

        let component_keys: Vec<_> = seeds
            .iter()
            .filter_map(|seed| seed.component_key.as_deref())
            .collect();
        assert!(!component_keys.contains(&"ops.messaging.campaigns"));
        let permissions: Vec<_> = seeds
            .iter()
            .filter_map(|seed| seed.permission.as_deref())
            .collect();
        assert!(!permissions.iter().any(|code| code.starts_with("messaging.campaign.")));

        let published = contributed_permission_codes();
        for code in permissions {
            assert!(published.iter().any(|p| p == code), "unpublished {code}");
        }
        for seed in &seeds {
            assert!(seed.surface.is_some(), "seed {} missing surface", seed.id);
            assert_eq!(seed.owner_id, MODULE_ID);
        }
        let ids: std::collections::BTreeSet<_> = seeds.iter().map(|seed| seed.id.as_str()).collect();
        assert_eq!(ids.len(), seeds.len(), "duplicate menu ids");
    }

    #[test]
    fn contributed_module_publishes_module_owned_permissions() {
        let module = build_with_store(MemoryBusinessConfigStore::shared()).expect("build");
        let contrib = module.contribute().expect("contribute");
        let codes: std::collections::BTreeSet<_> = contrib.permissions.codes.iter().cloned().collect();
        for code in PERMISSION_CODES {
            assert!(codes.contains(*code), "missing permission {code}");
            assert!(!code.starts_with("messaging.campaign."));
        }
    }
}
