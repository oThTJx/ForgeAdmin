//! Orders business module (ADR-021).
//!
//! Host feature: `orders` (default on).

use forge_admin_runtime::{
    i18n_map, mount_resource_crud, AdminActionSpec, AdminFieldSpec, AdminResourceContribution,
    AdminResourceSpec, MenuContribution, MenuSeed, PermissionContribution, PermissionPolicy,
    ResourceDataProvider,
};
use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};
use forge_data::{Executor, Statement};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_web::{Router, RouterContribution};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.orders";
pub const RESOURCE_ID: &str = "orders";

/// Columns used by [`TableResourceProvider`] and resource field policy.
pub const ORDERS_COLUMNS: &[&str] = &[
    "id", "title", "qty", "owner_id", "site", "dept_id", "deleted", "version",
];

pub fn resource_definition() -> AdminResourceSpec {
    let mut spec = AdminResourceSpec::new(RESOURCE_ID, "orders.access")
        .owner(MODULE_ID)
        .entries(["admin"])
        .soft_delete("deleted")
        .optimistic_lock("version")
        .action(AdminActionSpec::record("create").permission("orders.create"))
        .action(AdminActionSpec::record("update").permission("orders.update"))
        .action(AdminActionSpec::record("delete").permission("orders.delete"))
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("title").required())
        .field(AdminFieldSpec::int("qty"))
        .field(AdminFieldSpec::text("owner_id"))
        .field(AdminFieldSpec::text("site"))
        .field(AdminFieldSpec::text("dept_id"))
        .field(AdminFieldSpec::bool("deleted").read_only())
        .scope("dept", "orders.scope.dept")
        .scope("all", "orders.scope.all");
    spec.views = ResourceViews {
        list: ViewSpec {
            kind: ViewKind::List,
            enabled: true,
            component_key: None,
            fields: vec![
                "id".into(),
                "title".into(),
                "qty".into(),
                "site".into(),
                "owner_id".into(),
                "dept_id".into(),
                "version".into(),
            ],
            labels: None,
        },
        create: ViewSpec {
            kind: ViewKind::Create,
            enabled: true,
            component_key: None,
            fields: vec![
                "title".into(),
                "qty".into(),
                "site".into(),
                "owner_id".into(),
                "dept_id".into(),
            ],
            labels: None,
        },
        edit: ViewSpec {
            kind: ViewKind::Edit,
            enabled: true,
            component_key: None,
            fields: vec![
                "title".into(),
                "qty".into(),
                "site".into(),
                "owner_id".into(),
                "dept_id".into(),
                "version".into(),
            ],
            labels: None,
        },
        detail: ViewSpec {
            kind: ViewKind::Detail,
            enabled: true,
            component_key: None,
            fields: ORDERS_COLUMNS.iter().map(|s| (*s).to_string()).collect(),
            labels: None,
        },
    };
    spec
}

fn permission_codes() -> Vec<&'static str> {
    vec![
        "orders.access",
        "orders.create",
        "orders.update",
        "orders.delete",
        "orders.scope.all",
        "orders.scope.dept",
    ]
}

fn menu_seeds() -> Vec<MenuSeed> {
    vec![MenuSeed {
        id: "biz.orders".into(),
        parent_id: None,
        title: "订单".into(),
        title_i18n: i18n_map("订单", "Orders"),
        path: Some("/biz/orders".into()),
        component_key: Some("biz.orders".into()),
        permission: Some("orders.access".into()),
        menu_type: "menu".into(),
        sort: 40,
        owner_id: MODULE_ID.into(),
    }]
}

fn routes() -> Router {
    mount_resource_crud::<PermissionPolicy>("/admin/orders", RESOURCE_ID)
}

pub struct OrdersModule {
    provider: Arc<dyn ResourceDataProvider>,
}

impl OrdersModule {
    pub fn new(provider: Arc<dyn ResourceDataProvider>) -> Self {
        Self { provider }
    }

    pub fn provider(&self) -> Arc<dyn ResourceDataProvider> {
        self.provider.clone()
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

impl Module for OrdersModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .provides("biz.orders")
            .requires("admin.system")
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        registrar.contribute_merge(MenuContribution::from_seeds(menu_seeds()), |dst, src| {
            dst.merge(src)
        })?;
        registrar.contribute_merge(
            PermissionContribution::from_codes(permission_codes()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            AdminResourceContribution::from_resources(vec![resource_definition()]),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(RouterContribution::from_router(routes()), |dst, src| {
            dst.merge(src)
        })?;
        Ok(())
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
