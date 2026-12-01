//! Hand-written sample business plugin — template for AI/human plugins.
//!
//! Lives under `apps/forge-admin/plugins/` (host-owned, not `crates/`). The host injects the data
//! provider so the same plugin works against memory (tests) or Postgres
//! (`TableResourceProvider`) without code changes.
//!
//! Disable in the product host with `--no-default-features` / omit feature `orders`.

use forge_admin_runtime::{
    mount_resource_crud, PermissionPolicy, ResourceDataProvider, ResourceDefinition,
};
use forge_data::{Executor, Statement};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_plugin_api::{
    i18n_map, merge_admin_bag, ContributionDescriptor, ContributionKind, MenuSeed, PluginManifest,
    PluginModule,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const PLUGIN_ID: &str = "forge.plugin.orders";
pub const RESOURCE_ID: &str = "orders";

/// Columns used by [`TableResourceProvider`] and resource field policy.
pub const ORDERS_COLUMNS: &[&str] = &[
    "id", "title", "qty", "owner_id", "site", "dept_id", "deleted", "version",
];

fn orders_resource() -> ResourceDefinition {
    ResourceDefinition::new(RESOURCE_ID, "orders.access")
        .action("create", "orders.create")
        .action("update", "orders.update")
        .action("delete", "orders.delete")
        .fields(ORDERS_COLUMNS.iter().copied())
        .soft_delete("deleted")
        .optimistic_lock("version")
        .entries(["admin"])
}

pub struct OrdersPlugin {
    provider: Arc<dyn ResourceDataProvider>,
}

impl OrdersPlugin {
    pub fn new(provider: Arc<dyn ResourceDataProvider>) -> Self {
        Self { provider }
    }
}

/// Idempotent demo row for local / CI (schema comes from host frozen migrations).
pub async fn seed_sample(db: &dyn Executor) -> Result<(), String> {
    db.execute(Statement::new(
        "INSERT INTO orders (id, title, qty, owner_id, site, dept_id)
         VALUES ('o1', 'Sample order', 1, 'admin', 'hq', 'root')
         ON CONFLICT (id) DO NOTHING",
        vec![],
    ))
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn orders_descriptors() -> Vec<ContributionDescriptor> {
    let mut out = vec![
        ContributionDescriptor::owned(PLUGIN_ID, ContributionKind::Menu, "biz.orders"),
        ContributionDescriptor::owned(PLUGIN_ID, ContributionKind::Resource, RESOURCE_ID),
        ContributionDescriptor::owned(PLUGIN_ID, ContributionKind::Route, "GET /admin/orders"),
    ];
    for code in [
        "orders.access",
        "orders.create",
        "orders.update",
        "orders.delete",
        "orders.scope.all",
        "orders.scope.dept",
    ] {
        out.push(ContributionDescriptor::owned(
            PLUGIN_ID,
            ContributionKind::Permission,
            code,
        ));
    }
    out
}

fn orders_manifest() -> PluginManifest {
    let mut m = PluginManifest::native(PLUGIN_ID, env!("CARGO_PKG_VERSION"));
    m.capabilities = vec![
        "menu".into(),
        "permission".into(),
        "resource".into(),
        "route".into(),
    ];
    m
}

impl PluginModule for OrdersPlugin {
    fn manifest(&self) -> PluginManifest {
        orders_manifest()
    }

    fn descriptors(&self) -> Vec<ContributionDescriptor> {
        orders_descriptors()
    }
}

impl Module for OrdersPlugin {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(PLUGIN_ID)
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        let provider = self.provider.clone();
        merge_admin_bag(registrar, move |bag| {
            bag.record_contributions(orders_descriptors());
            bag.push_permissions([
                "orders.access",
                "orders.create",
                "orders.update",
                "orders.delete",
                "orders.scope.all",
                "orders.scope.dept",
            ]);
            bag.push_menus([MenuSeed {
                id: "biz.orders".into(),
                parent_id: None,
                title: "订单".into(),
                title_i18n: i18n_map("订单", "Orders"),
                path: Some("/biz/orders".into()),
                component_key: Some("biz.orders".into()),
                permission: Some("orders.access".into()),
                menu_type: "menu".into(),
                sort: 40,
                plugin_id: PLUGIN_ID.into(),
            }]);
            bag.push_resource(orders_resource(), provider);
            bag.merge_router(mount_resource_crud::<PermissionPolicy>(
                "/admin/orders",
                RESOURCE_ID,
            ));
        })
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
