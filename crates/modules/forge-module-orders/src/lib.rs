//! Orders business module (ADR-021).
//!
//! Host feature: `orders` (default on).

mod lifecycle;
pub mod payment_bridge;

pub use lifecycle::{
    register_lifecycle_actions, transition as order_status_transition, CancelAction, MarkPaidAction,
};

use forge_admin_runtime::{
    button_seed, i18n_map, mount_resource_crud, AdminActionSpec, AdminFieldSpec,
    AdminResourceContribution, AdminResourceSpec, ColumnType, MenuContribution, MenuSeed,
    MigrationContribution, MigrationFragment, PermissionContribution, PermissionPolicy,
    ResourceDataProvider, ResourceProviderContribution, SharedAdmin, TableResourceProvider,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_contracts::admin::{FieldKind, FieldValidation, ResourceViews, ViewKind, ViewSpec};
use forge_data::{Executor, Statement};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.orders";
pub const RESOURCE_ID: &str = "orders";

/// Columns used by [`TableResourceProvider`] and resource field policy.
pub const ORDERS_COLUMNS: &[&str] = &[
    "id",
    "title",
    "qty",
    "owner_id",
    "site",
    "dept_id",
    "tenant_id",
    "amount_minor",
    "currency",
    "status",
    "deleted",
    "version",
];

const TENANT_ID_SQL: &str = "ALTER TABLE orders ADD COLUMN IF NOT EXISTS tenant_id TEXT;
UPDATE orders SET tenant_id = 'default' WHERE tenant_id IS NULL;";

const STATUS_SQL: &str = "ALTER TABLE orders ADD COLUMN IF NOT EXISTS status TEXT NOT NULL DEFAULT 'draft';
UPDATE orders SET status = 'draft' WHERE status IS NULL OR status = '';
ALTER TABLE orders DROP CONSTRAINT IF EXISTS orders_status_check;
ALTER TABLE orders ADD CONSTRAINT orders_status_check CHECK (status IN ('draft', 'paid', 'cancelled'));";

const PAYMENT_AMOUNT_SQL: &str = "ALTER TABLE orders ADD COLUMN IF NOT EXISTS amount_minor BIGINT;
ALTER TABLE orders ADD COLUMN IF NOT EXISTS currency TEXT NOT NULL DEFAULT 'CNY';
ALTER TABLE orders DROP CONSTRAINT IF EXISTS orders_amount_positive;
ALTER TABLE orders ADD CONSTRAINT orders_amount_positive
    CHECK (amount_minor IS NULL OR amount_minor > 0);
ALTER TABLE orders DROP CONSTRAINT IF EXISTS orders_currency_check;
ALTER TABLE orders ADD CONSTRAINT orders_currency_check
    CHECK (currency ~ '^[A-Z]{3}$');";

fn status_field() -> AdminFieldSpec {
    let mut field = AdminFieldSpec::new("status", FieldKind::Enum)
        .required()
        .read_only()
        .with_validation(FieldValidation {
            enum_values: vec!["draft".into(), "paid".into(), "cancelled".into()],
            ..Default::default()
        });
    field.default = Some(serde_json::json!("draft"));
    field
}

pub fn resource_definition() -> AdminResourceSpec {
    let mut spec = AdminResourceSpec::new(RESOURCE_ID, "orders.access")
        .owner(MODULE_ID)
        .entries(["admin"])
        .soft_delete("deleted")
        .optimistic_lock("version")
        .action(AdminActionSpec::record("create").permission("orders.create"))
        .action(AdminActionSpec::record("update").permission("orders.update"))
        .action(AdminActionSpec::record("delete").permission("orders.delete"))
        .action(
            AdminActionSpec::record("mark_paid")
                .permission("orders.mark_paid")
                .require_audit(),
        )
        .action(
            AdminActionSpec::record("cancel")
                .permission("orders.cancel")
                .require_audit(),
        )
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("title").required())
        .field(AdminFieldSpec::int("qty").with_validation(FieldValidation {
            min: Some(1.0),
            max: Some(1_000_000.0),
            ..Default::default()
        }))
        .field(AdminFieldSpec::text("owner_id"))
        .field(AdminFieldSpec::text("site"))
        .field(AdminFieldSpec::text("dept_id"))
        // Nullable when tenant mode is off; stamped from principal when required.
        .field(AdminFieldSpec::text("tenant_id").read_only())
        .field(
            AdminFieldSpec::int("amount_minor")
                .required()
                .with_validation(FieldValidation {
                    min: Some(1.0),
                    ..Default::default()
                }),
        )
        .field(AdminFieldSpec::text("currency").required())
        .field(status_field())
        .field(AdminFieldSpec::bool("deleted").read_only());
    spec.views = ResourceViews {
        list: ViewSpec {
            kind: ViewKind::List,
            enabled: true,
            component_key: None,
            fields: vec![
                "id".into(),
                "title".into(),
                "qty".into(),
                "status".into(),
                "site".into(),
                "owner_id".into(),
                "dept_id".into(),
                "tenant_id".into(),
                "amount_minor".into(),
                "currency".into(),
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
                "amount_minor".into(),
                "currency".into(),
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
                "amount_minor".into(),
                "currency".into(),
                "status".into(),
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

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "orders-tenant-id", TENANT_ID_SQL),
        MigrationFragment::new(2, "orders-status", STATUS_SQL),
        MigrationFragment::new(3, "orders-status-history", lifecycle::STATUS_HISTORY_SQL),
        MigrationFragment::new(4, "orders-payment-amount", PAYMENT_AMOUNT_SQL),
    ]
}

fn permission_codes() -> Vec<&'static str> {
    vec![
        "orders.access",
        "orders.create",
        "orders.update",
        "orders.delete",
        "orders.mark_paid",
        "orders.cancel",
    ]
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    permission_codes().into_iter().map(str::to_string).collect()
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    let mut menus = vec![MenuSeed {
        id: "biz.orders".into(),
        parent_id: Some("business".into()),
        title: "订单".into(),
        title_i18n: i18n_map("订单", "Orders"),
        path: Some("/biz/orders".into()),
        component_key: Some("biz.orders".into()),
        permission: Some("orders.access".into()),
        menu_type: "menu".into(),
        sort: 10,
        owner_id: MODULE_ID.into(),
        icon: Some("ri:shopping-cart-line".into()),
        ..MenuSeed::default()
    }];
    // `orders.access` rides on the page node; every other published code needs a
    // button node so the role editor can grant it (coverage test enforces this).
    menus.push(button_seed(
        "biz.orders",
        "orders.create",
        "新建订单",
        "Create order",
        1,
        MODULE_ID,
    ));
    menus.push(button_seed(
        "biz.orders",
        "orders.update",
        "编辑订单",
        "Update order",
        2,
        MODULE_ID,
    ));
    menus.push(button_seed(
        "biz.orders",
        "orders.delete",
        "删除订单",
        "Delete order",
        3,
        MODULE_ID,
    ));
    menus.push(button_seed(
        "biz.orders",
        "orders.mark_paid",
        "标记已支付",
        "Mark paid",
        4,
        MODULE_ID,
    ));
    menus.push(button_seed(
        "biz.orders",
        "orders.cancel",
        "取消订单",
        "Cancel order",
        5,
        MODULE_ID,
    ));
    menus
}

/// CRUD router for host mounting after [`AdminRuntime`] is built (`.with_state(admin)`).
pub fn routes() -> axum::Router<SharedAdmin<PermissionPolicy>> {
    mount_resource_crud::<PermissionPolicy>("/admin/orders", RESOURCE_ID)
}

pub struct OrdersModule {
    db: Arc<dyn Executor>,
}

impl OrdersModule {
    /// Host injects the shared Executor; this module builds its own CRUD provider.
    pub fn new(db: Arc<dyn Executor>) -> Self {
        Self { db }
    }

    pub fn build_provider(db: Arc<dyn Executor>) -> Arc<dyn ResourceDataProvider> {
        Arc::new(
            TableResourceProvider::new(db, "orders", "id", ORDERS_COLUMNS.iter().copied())
                .with_column_types([
                    ("qty", ColumnType::Int),
                    ("deleted", ColumnType::Bool),
                    ("version", ColumnType::Int),
                ]),
        )
    }
}

/// Idempotent demo rows for local / CI (schema comes from host frozen migrations).
///
/// Includes a two-tenant host sample (`default` + `tenant-b`) for
/// `FORGE_TENANT_MODE=required` isolation evidence.
pub async fn seed_sample(db: &dyn Executor) -> Result<(), String> {
    db.execute(Statement::new(
        "INSERT INTO orders
            (id, title, qty, owner_id, site, dept_id, tenant_id, amount_minor, currency, status)
         VALUES
           ('o1', 'Sample order', 1, 'admin', 'hq', 'root', 'default', 10000, 'CNY', 'draft'),
           ('o-tenant-b', 'Tenant B sample', 1, 'tenant_b_admin', 'hq', 'root', 'tenant-b', 10000, 'CNY', 'draft')
         ON CONFLICT (id) DO NOTHING",
        vec![],
    ))
    .await
    .map_err(|e| e.to_string())?;
    // Upgrade legacy NULL tenant on the default sample row when re-seeded.
    db.execute(Statement::new(
        "UPDATE orders SET tenant_id = 'default' WHERE id = 'o1' AND tenant_id IS NULL",
        vec![],
    ))
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

impl OrdersModule {
    /// Catalog / preflight descriptor (no live provider required).
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version(env!("CARGO_PKG_VERSION"))
            .expect("CARGO_PKG_VERSION must be valid semver")
            .provides("biz.orders")
            .provides("jobs.orders")
            .requires("admin.system")
            .requires("jobs.queue")
    }
}

pub fn build(exec: forge_data::SharedExecutor) -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(OrdersModule::new(exec.0)))
}

impl Module for OrdersModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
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

impl ContributedModule for OrdersModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let provider = Self::build_provider(self.db.clone());
        // CRUD HTTP is mounted by the host after AdminRuntime exists (SharedAdmin state).
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            providers: ResourceProviderContribution::single(RESOURCE_ID, provider),
            menus: MenuContribution::from_seeds(contributed_menu_seeds()),
            permissions: PermissionContribution::from_codes(permission_codes()),
            resources: AdminResourceContribution::from_resources(vec![resource_definition()]),
            ..ModuleContributions::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::{secure_query, AdminPrincipal, PermissionPolicy, UserQuery};
    use forge_data::{MemoryDatabase, Value as DataValue};
    use forge_kernel::module::Module;

    #[test]
    fn resource_declares_soft_delete_optimistic_lock_and_scope_columns() {
        let spec = resource_definition();
        assert_eq!(spec.id, RESOURCE_ID);
        assert_eq!(spec.soft_delete_field.as_deref(), Some("deleted"));
        assert_eq!(spec.version_field.as_deref(), Some("version"));
        // Data scope is role attrs (`data_scope`), not resource scope metadata.
        assert!(
            spec.scopes.is_empty(),
            "unexpected scopes: {:?}",
            spec.scopes
        );
        for field in ["owner_id", "dept_id"] {
            assert!(
                spec.fields.iter().any(|f| f.key == field),
                "record scope needs {field} declared"
            );
        }
        for code in permission_codes() {
            assert!(
                code.starts_with("orders."),
                "permission codes must use orders.* shape: {code}"
            );
        }
        let menu = &contributed_menu_seeds()[0];
        assert_eq!(menu.component_key.as_deref(), Some("biz.orders"));
        assert_eq!(menu.owner_id, MODULE_ID);
        assert!(!menu.title_i18n.is_empty());
    }

    #[test]
    fn soft_delete_filter_binds_boolean() {
        let db: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
        let provider =
            TableResourceProvider::new(db, "orders", "id", ORDERS_COLUMNS.iter().copied())
                .with_column_types([
                    ("qty", ColumnType::Int),
                    ("deleted", ColumnType::Bool),
                    ("version", ColumnType::Int),
                ]);
        let principal = AdminPrincipal::new("admin", ["orders.access"])
            .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"))
            .with_entry("admin");
        let mut query = UserQuery::new(RESOURCE_ID);
        query.filters.insert("deleted".into(), "false".into());
        let secured = secure_query(
            &PermissionPolicy::new(),
            &principal,
            &resource_definition(),
            query,
        )
        .expect("secured query");
        let statement = provider.list_statement(&secured);
        assert!(
            statement
                .parameters
                .iter()
                .any(|value| matches!(value, DataValue::Bool(false))),
            "soft-delete filter must bind BOOLEAN, got {:?}",
            statement.parameters
        );
    }

    #[test]
    fn register_contributes_resource_menu_and_permissions() {
        let db: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
        let module = OrdersModule::new(db);
        assert_eq!(module.descriptor().id.0, MODULE_ID);

        let contributions = module.contribute().expect("orders contributions");
        assert!(contributions
            .resources
            .resources
            .iter()
            .any(|r| r.id == RESOURCE_ID));
        assert!(contributions
            .menus
            .seeds
            .iter()
            .any(|s| s.id == "biz.orders"));
        assert!(contributions
            .permissions
            .codes
            .iter()
            .any(|c| c == "orders.access"));
        assert!(contributions.providers.providers.contains_key(RESOURCE_ID));
    }
}
