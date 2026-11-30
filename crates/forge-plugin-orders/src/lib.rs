//! Hand-written sample business plugin — template for AI/human plugins.

use forge_admin::{mount_resource_crud, MemoryJsonStore, PermissionPolicy, ResourceDefinition};
use forge_module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult, ModuleShutdownContext,
};
use forge_plugin_api::{merge_admin_bag, MenuSeed};
use serde_json::json;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const PLUGIN_ID: &str = "forge.plugin.orders";
pub const RESOURCE_ID: &str = "orders";

fn orders_resource() -> ResourceDefinition {
    ResourceDefinition::new(RESOURCE_ID, "orders.access")
        .action("create", "orders.create")
        .action("update", "orders.update")
        .action("delete", "orders.delete")
        .fields(["id", "title", "qty", "owner_id", "site"])
        .entries(["admin"])
}

pub struct OrdersPlugin {
    store: Arc<MemoryJsonStore>,
}

impl Default for OrdersPlugin {
    fn default() -> Self {
        let store = Arc::new(MemoryJsonStore::new());
        store.insert_json(
            "o1",
            json!({"id":"o1","title":"Sample order","qty":1,"owner_id":"admin","site":"hq"}),
        );
        Self { store }
    }
}

impl OrdersPlugin {
    pub fn new(store: Arc<MemoryJsonStore>) -> Self {
        Self { store }
    }
}

impl Module for OrdersPlugin {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(PLUGIN_ID)
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        let store = self.store.clone();
        merge_admin_bag(registrar, move |bag| {
            bag.push_permissions([
                "orders.access",
                "orders.create",
                "orders.update",
                "orders.delete",
                "orders.scope.all",
            ]);
            bag.push_menus([MenuSeed {
                id: "biz.orders".into(),
                parent_id: None,
                title: "订单".into(),
                path: Some("/biz/orders".into()),
                component_key: Some("biz.orders".into()),
                permission: Some("orders.access".into()),
                menu_type: "menu".into(),
                sort: 40,
                plugin_id: PLUGIN_ID.into(),
            }]);
            bag.push_resource(orders_resource(), store);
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
