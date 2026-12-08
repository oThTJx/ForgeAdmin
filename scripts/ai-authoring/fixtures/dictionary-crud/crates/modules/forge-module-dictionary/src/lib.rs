//! Fixture shape: simple dictionary CRUD Module (not compiled into the workspace).
//!
//! Live product references: `forge-module-orders` (single resource) and
//! `forge-module-crm` (multi-resource + migrations).

use forge_admin_runtime::{
    i18n_map, AdminFieldSpec, AdminResourceContribution, AdminResourceSpec, MenuContribution,
    MenuSeed, PermissionContribution, ResourceProviderContribution,
};
use forge_kernel::module::{Module, ModuleDescriptor, ModuleRegistrar, ModuleResult};

pub const MODULE_ID: &str = "forge.module.dictionary";
pub const RESOURCE_ID: &str = "dictionary.types";

fn resource_definition() -> AdminResourceSpec {
    AdminResourceSpec::new(RESOURCE_ID, "dictionary.types.access")
        .owner(MODULE_ID)
        .entries(["admin"])
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("code").required())
        .field(AdminFieldSpec::text("name").required())
        .field(AdminFieldSpec::int("sort"))
}

fn menu_seeds() -> Vec<MenuSeed> {
    vec![MenuSeed {
        id: "system.dictionary".into(),
        parent_id: None,
        title: "字典".into(),
        title_i18n: i18n_map("字典", "Dictionary"),
        path: Some("/system/dicts".into()),
        component_key: Some("system.dicts".into()),
        permission: Some("dictionary.types.access".into()),
        menu_type: "menu".into(),
        sort: 50,
        owner_id: MODULE_ID.into(),
    icon: Some("ri:book-2-line".into()),
    ..MenuSeed::default()
    }]
}

pub struct DictionaryModule;

impl DictionaryModule {
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version("0.1.0")
            .expect("semver")
            .provides("admin.dictionary")
    }
}

impl Module for DictionaryModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        // CRUD spine: AdminResource + ResourceProvider (+ permissions/menus).
        // Host pairs providers with specs; fixture marks the Contribution slot.
        registrar.contribute_merge(
            AdminResourceContribution::from_resources(vec![resource_definition()]),
            |dst, src| dst.merge(src),
        )?;
        let _providers = ResourceProviderContribution::default();
        registrar.contribute_merge(
            PermissionContribution::from_codes(["dictionary.types.access"]),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            MenuContribution::from_seeds(menu_seeds()),
            |dst, src| dst.merge(src),
        )?;
        Ok(())
    }
}
