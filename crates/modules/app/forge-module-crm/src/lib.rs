//! CRM business module (ADR-021).
//!
//! Host feature: `crm` (default on).

use forge_admin_runtime::{
    MenuSurface,
    belongs_to_labeled, button_seed, has_many_writable, i18n_map,
    AdminActionSpec, AdminFieldSpec, AdminResourceContribution, AdminResourceSpec, ColumnType,
    MenuContribution, MenuSeed, MigrationContribution, MigrationFragment, PermissionContribution,
    ResourceDataProvider, ResourceProviderContribution,
    TableResourceProvider,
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

pub const MODULE_ID: &str = "forge.module.crm";

const SCHEMA_BASELINE: &str = include_str!("migrations/0001_baseline.sql");

fn crm_views(list: &[&str], form: &[&str]) -> ResourceViews {
    ResourceViews {
        list: ViewSpec {
            kind: ViewKind::List,
            enabled: true,
            component_key: None,
            fields: list.iter().map(|s| (*s).to_string()).collect(),
            labels: None,
        },
        create: ViewSpec {
            kind: ViewKind::Create,
            enabled: true,
            component_key: None,
            fields: form.iter().map(|s| (*s).to_string()).collect(),
            labels: None,
        },
        edit: ViewSpec {
            kind: ViewKind::Edit,
            enabled: true,
            component_key: None,
            fields: form.iter().map(|s| (*s).to_string()).collect(),
            labels: None,
        },
        detail: ViewSpec {
            kind: ViewKind::Detail,
            enabled: true,
            component_key: None,
            fields: list.iter().map(|s| (*s).to_string()).collect(),
            labels: None,
        },
    }
}

fn crm_base(id: &str) -> AdminResourceSpec {
    AdminResourceSpec::new(id, format!("{id}.access"))
        .owner(MODULE_ID)
        .entries(["admin"])
        .soft_delete("deleted")
        .optimistic_lock("version")
        .action(AdminActionSpec::record("create").permission(format!("{id}.create")))
        .action(AdminActionSpec::record("update").permission(format!("{id}.update")))
        .action(AdminActionSpec::record("delete").permission(format!("{id}.delete")))
        .field(AdminFieldSpec::text("id").required().read_only())
        // Always present under ADR-031; stamped `default` in single, actor tenant in multi.
        .field(AdminFieldSpec::text("tenant_id").read_only())
        .field(AdminFieldSpec::bool("deleted").read_only())
    // `optimistic_lock("version")` already inserts the int version field.
}

fn table_provider(
    db: Arc<dyn Executor>,
    table: &str,
    columns: &[&str],
    ints: &[(&str, ColumnType)],
) -> TableResourceProvider {
    let mut types: Vec<(String, ColumnType)> = vec![
        ("deleted".to_string(), ColumnType::Bool),
        ("version".to_string(), ColumnType::Int),
    ];
    types.extend(ints.iter().map(|(k, v)| ((*k).to_string(), *v)));
    TableResourceProvider::new(db, table, "id", columns.iter().copied()).with_column_types(types)
}

fn provider(
    db: Arc<dyn Executor>,
    table: &str,
    columns: &[&str],
    ints: &[(&str, ColumnType)],
) -> Arc<dyn ResourceDataProvider> {
    Arc::new(table_provider(db, table, columns, ints))
}

/// Build Postgres-backed providers for all CRM resources.
fn providers_from_db(db: Arc<dyn Executor>) -> CrmProviders {
    CrmProviders {
        customers: provider(
            db.clone(),
            "crm_customers",
            &[
                "id",
                "name",
                "industry",
                "owner_id",
                "dept_id",
                "status",
                "tenant_id",
                "deleted",
                "version",
            ],
            &[],
        ),
        contacts: provider(
            db.clone(),
            "crm_contacts",
            &[
                "id",
                "customer_id",
                "name",
                "phone",
                "email",
                "owner_id",
                "dept_id",
                "tenant_id",
                "deleted",
                "version",
            ],
            &[],
        ),
        opportunities: provider(
            db.clone(),
            "crm_opportunities",
            &[
                "id",
                "customer_id",
                "title",
                "amount",
                "stage",
                "owner_id",
                "dept_id",
                "tenant_id",
                "deleted",
                "version",
            ],
            &[("amount", ColumnType::Int)],
        ),
        activities: provider(
            db.clone(),
            "crm_activities",
            &[
                "id",
                "customer_id",
                "opportunity_id",
                "kind",
                "subject",
                "due_at",
                "owner_id",
                "tenant_id",
                "deleted",
                "version",
            ],
            &[],
        ),
        products: provider(
            db,
            "crm_products",
            &[
                "id",
                "sku",
                "name",
                "price",
                "unit",
                "owner_id",
                "dept_id",
                "tenant_id",
                "deleted",
                "version",
            ],
            &[("price", ColumnType::Int)],
        ),
    }
}

#[derive(Clone)]
pub struct CrmProviders {
    pub customers: Arc<dyn ResourceDataProvider>,
    pub contacts: Arc<dyn ResourceDataProvider>,
    pub opportunities: Arc<dyn ResourceDataProvider>,
    pub activities: Arc<dyn ResourceDataProvider>,
    pub products: Arc<dyn ResourceDataProvider>,
}

pub struct CrmModule {
    db: Arc<dyn Executor>,
}

impl CrmModule {
    /// Host injects the shared Executor; this module builds its own CRUD providers.
    pub fn new(db: Arc<dyn Executor>) -> Self {
        Self { db }
    }
}

/// Idempotent demo rows for one tenant/product scope (run after host
/// migrations, inside that scope's context).
pub async fn seed_sample(
    db: &dyn Executor,
    tenant_id: &str,
    tenant_product_id: &str,
) -> Result<(), String> {
    let default_statements = [
        "INSERT INTO crm_customers (id, name, industry, owner_id, dept_id, status, tenant_id, tenant_product_id)
         VALUES ('c1', 'Acme Manufacturing', 'manufacturing', 'admin', 'root', 'active', $1, $2)
         ON CONFLICT (id) DO UPDATE SET tenant_id = EXCLUDED.tenant_id,
           tenant_product_id = EXCLUDED.tenant_product_id",
        "INSERT INTO crm_contacts (id, customer_id, name, phone, email, owner_id, dept_id, tenant_id, tenant_product_id)
         VALUES ('ct1', 'c1', 'Alice Chen', '13800000000', 'alice@acme.example', 'admin', 'root', $1, $2)
         ON CONFLICT (id) DO UPDATE SET tenant_id = EXCLUDED.tenant_id,
           tenant_product_id = EXCLUDED.tenant_product_id",
        "INSERT INTO crm_opportunities (id, customer_id, title, amount, stage, owner_id, dept_id, tenant_id, tenant_product_id)
         VALUES ('o1', 'c1', 'Annual maintenance', 120000, 'propose', 'admin', 'root', $1, $2)
         ON CONFLICT (id) DO UPDATE SET tenant_id = EXCLUDED.tenant_id,
           tenant_product_id = EXCLUDED.tenant_product_id",
        "INSERT INTO crm_activities (id, customer_id, opportunity_id, kind, subject, due_at, owner_id, tenant_id, tenant_product_id)
         VALUES ('a1', 'c1', 'o1', 'meeting', 'Kickoff call', '2026-12-01', 'admin', $1, $2)
         ON CONFLICT (id) DO UPDATE SET tenant_id = EXCLUDED.tenant_id,
           tenant_product_id = EXCLUDED.tenant_product_id",
        "INSERT INTO crm_products (id, sku, name, price, unit, owner_id, dept_id, tenant_id, tenant_product_id)
         VALUES ('p1', 'SVC-YEAR', 'Yearly support', 50000, 'yr', 'admin', 'root', $1, $2)
         ON CONFLICT (id) DO UPDATE SET tenant_id = EXCLUDED.tenant_id,
           tenant_product_id = EXCLUDED.tenant_product_id",
    ];
    let tenant_b_statements = [
        "INSERT INTO crm_customers (id, name, industry, owner_id, dept_id, status, tenant_id, tenant_product_id)
         VALUES ('c-tenant-b', 'Tenant B Co', 'services', 'tenant_b_admin', 'root-tenant-b', 'active', $1, $2)
         ON CONFLICT (id) DO UPDATE SET tenant_id = EXCLUDED.tenant_id,
           tenant_product_id = EXCLUDED.tenant_product_id",
    ];
    let statements: &[&str] = match tenant_id {
        "default" => &default_statements,
        "tenant-b" => &tenant_b_statements,
        _ => &[],
    };
    for sql in statements {
        db.execute(Statement::new(
            *sql,
            vec![
                forge_data::Value::String(tenant_id.to_string()),
                forge_data::Value::String(tenant_product_id.to_string()),
            ],
        ))
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn permission_codes() -> Vec<String> {
    [
        "customers",
        "contacts",
        "opportunities",
        "activities",
        "products",
    ]
    .into_iter()
    .flat_map(|r| {
        [
            format!("{r}.access"),
            format!("{r}.create"),
            format!("{r}.update"),
            format!("{r}.delete"),
        ]
    })
    .collect()
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    permission_codes()
}

/// CRM application picker metadata (not a navigation menu).
pub fn application_surface() -> forge_admin_runtime::ApplicationSurface {
    forge_admin_runtime::ApplicationSurface {
        title: "客户".into(),
        title_i18n: i18n_map("客户", "CRM"),
        icon: Some("ri:contacts-line".into()),
        sort: 30,
        home_path: "/biz/crm/workbench".into(),
        includes: forge_admin_runtime::ShellIncludes {
            required: &["identity.staff", "dict.shared"],
            optional: &[],
        },
    }
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    let owner = MODULE_ID;
    let mut menus = vec![
        MenuSeed {
            id: "biz.crm.workbench".into(),
            parent_id: None,
            title: "工作台".into(),
            title_i18n: i18n_map("工作台", "Workbench"),
            path: Some("/biz/crm/workbench".into()),
            component_key: Some("biz.crm.workbench".into()),
            permission: Some("customers.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 0,
            owner_id: owner.into(),
            icon: Some("ri:dashboard-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "biz.crm".into(),
            parent_id: None,
            title: "CRM".into(),
            title_i18n: i18n_map("客户关系", "CRM"),
            path: None,
            component_key: None,
            // Directories structure navigation only; codes ride on leaves/buttons.
            permission: None,
            menu_type: "dir".into(),
            surface: Some(MenuSurface::Capability),
            sort: 30,
            owner_id: owner.into(),
            icon: Some("ri:contacts-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "biz.crm.customers".into(),
            parent_id: Some("biz.crm".into()),
            title: "客户".into(),
            title_i18n: i18n_map("客户", "Customers"),
            path: Some("/biz/crm/customers".into()),
            component_key: Some("biz.crm.customers".into()),
            permission: Some("customers.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 1,
            owner_id: owner.into(),
            icon: Some("ri:user-star-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "biz.crm.contacts".into(),
            parent_id: Some("biz.crm".into()),
            title: "联系人".into(),
            title_i18n: i18n_map("联系人", "Contacts"),
            path: Some("/biz/crm/contacts".into()),
            component_key: Some("biz.crm.contacts".into()),
            permission: Some("contacts.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 2,
            owner_id: owner.into(),
            icon: Some("ri:contacts-book-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "biz.crm.opportunities".into(),
            parent_id: Some("biz.crm".into()),
            title: "商机".into(),
            title_i18n: i18n_map("商机", "Opportunities"),
            path: Some("/biz/crm/opportunities".into()),
            component_key: Some("biz.crm.opportunities".into()),
            permission: Some("opportunities.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 3,
            owner_id: owner.into(),
            icon: Some("ri:funds-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "biz.crm.activities".into(),
            parent_id: Some("biz.crm".into()),
            title: "跟进".into(),
            title_i18n: i18n_map("跟进", "Activities"),
            path: Some("/biz/crm/activities".into()),
            component_key: Some("biz.crm.activities".into()),
            permission: Some("activities.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 4,
            owner_id: owner.into(),
            icon: Some("ri:calendar-check-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "biz.crm.products".into(),
            parent_id: Some("biz.crm".into()),
            title: "产品".into(),
            title_i18n: i18n_map("产品", "Products"),
            path: Some("/biz/crm/products".into()),
            component_key: Some("biz.crm.products".into()),
            permission: Some("products.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 5,
            owner_id: owner.into(),
            icon: Some("ri:box-3-line".into()),
            ..MenuSeed::default()
        },
    ];
    menus.push(button_seed(
        "biz.crm.customers",
        "customers.create",
        "新建客户",
        "Create customer",
        1,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.customers",
        "customers.update",
        "编辑客户",
        "Update customer",
        2,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.customers",
        "customers.delete",
        "删除客户",
        "Delete customer",
        3,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.contacts",
        "contacts.create",
        "新建联系人",
        "Create contact",
        1,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.contacts",
        "contacts.update",
        "编辑联系人",
        "Update contact",
        2,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.contacts",
        "contacts.delete",
        "删除联系人",
        "Delete contact",
        3,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.opportunities",
        "opportunities.create",
        "新建商机",
        "Create opportunity",
        1,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.opportunities",
        "opportunities.update",
        "编辑商机",
        "Update opportunity",
        2,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.opportunities",
        "opportunities.delete",
        "删除商机",
        "Delete opportunity",
        3,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.activities",
        "activities.create",
        "新建跟进",
        "Create activity",
        1,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.activities",
        "activities.update",
        "编辑跟进",
        "Update activity",
        2,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.activities",
        "activities.delete",
        "删除跟进",
        "Delete activity",
        3,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.products",
        "products.create",
        "新建产品",
        "Create product",
        1,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.products",
        "products.update",
        "编辑产品",
        "Update product",
        2,
        owner,
            MenuSurface::Capability,
        ));
    menus.push(button_seed(
        "biz.crm.products",
        "products.delete",
        "删除产品",
        "Delete product",
        3,
        owner,
            MenuSurface::Capability,
        ));
    menus
}

pub fn resource_definitions() -> Vec<AdminResourceSpec> {
    let mut customers = crm_base("customers")
        .field(AdminFieldSpec::text("name").required())
        .field(AdminFieldSpec::text("industry"))
        .field(AdminFieldSpec::text("owner_id"))
        .field(AdminFieldSpec::text("dept_id"))
        .field(
            AdminFieldSpec::new("status", FieldKind::Enum).with_validation(FieldValidation {
                enum_values: vec!["active".into(), "inactive".into()],
                ..Default::default()
            }),
        )
        .relation(has_many_writable(
            "contacts",
            "id",
            "contacts",
            "customer_id",
        ))
        .relation(has_many_writable(
            "opportunities",
            "id",
            "opportunities",
            "customer_id",
        ))
        .relation(has_many_writable(
            "activities",
            "id",
            "activities",
            "customer_id",
        ));
    customers.views = crm_views(
        &[
            "id",
            "name",
            "industry",
            "status",
            "owner_id",
            "dept_id",
            "tenant_id",
            "version",
        ],
        &["name", "industry", "owner_id", "dept_id", "status"],
    );

    let mut contacts = crm_base("contacts")
        .field(AdminFieldSpec::text("customer_id").required())
        .field(AdminFieldSpec::text("name").required())
        .field(AdminFieldSpec::text("phone"))
        .field(AdminFieldSpec::text("email"))
        .field(AdminFieldSpec::text("owner_id"))
        .field(AdminFieldSpec::text("dept_id"))
        .relation(belongs_to_labeled("customer_id", "customers", "id", "name"));
    contacts.views = crm_views(
        &[
            "id",
            "customer_id",
            "name",
            "phone",
            "email",
            "owner_id",
            "dept_id",
            "tenant_id",
            "version",
        ],
        &[
            "customer_id",
            "name",
            "phone",
            "email",
            "owner_id",
            "dept_id",
        ],
    );

    let mut opportunities = crm_base("opportunities")
        .field(AdminFieldSpec::text("customer_id").required())
        .field(AdminFieldSpec::text("title").required())
        .field(AdminFieldSpec::int("amount"))
        .field(
            AdminFieldSpec::new("stage", FieldKind::Enum).with_validation(FieldValidation {
                enum_values: vec![
                    "qualify".into(),
                    "propose".into(),
                    "negotiate".into(),
                    "won".into(),
                    "lost".into(),
                ],
                ..Default::default()
            }),
        )
        .field(AdminFieldSpec::text("owner_id"))
        .field(AdminFieldSpec::text("dept_id"))
        .relation(belongs_to_labeled("customer_id", "customers", "id", "name"))
        .relation(has_many_writable(
            "activities",
            "id",
            "activities",
            "opportunity_id",
        ));
    opportunities.views = crm_views(
        &[
            "id",
            "customer_id",
            "title",
            "amount",
            "stage",
            "owner_id",
            "dept_id",
            "tenant_id",
            "version",
        ],
        &[
            "customer_id",
            "title",
            "amount",
            "stage",
            "owner_id",
            "dept_id",
        ],
    );

    // `crm_activities` has no dept column: dept-type data scopes stay closed for
    // this resource (policy denies when the dept field is undeclared); `self`
    // scopes work through `owner_id`.
    let mut activities = crm_base("activities")
        .field(AdminFieldSpec::text("customer_id"))
        .field(AdminFieldSpec::text("opportunity_id"))
        .field(AdminFieldSpec::text("kind"))
        .field(AdminFieldSpec::text("subject").required())
        .field(AdminFieldSpec::text("due_at"))
        .field(AdminFieldSpec::text("owner_id"))
        .relation(belongs_to_labeled("customer_id", "customers", "id", "name"))
        .relation(belongs_to_labeled(
            "opportunity_id",
            "opportunities",
            "id",
            "title",
        ));
    activities.views = crm_views(
        &[
            "id",
            "customer_id",
            "opportunity_id",
            "kind",
            "subject",
            "due_at",
            "owner_id",
            "tenant_id",
            "version",
        ],
        &[
            "customer_id",
            "opportunity_id",
            "kind",
            "subject",
            "due_at",
            "owner_id",
        ],
    );

    let mut products = crm_base("products")
        .field(AdminFieldSpec::text("sku").required())
        .field(AdminFieldSpec::text("name").required())
        .field(AdminFieldSpec::int("price"))
        .field(AdminFieldSpec::text("unit"))
        .field(AdminFieldSpec::text("owner_id"))
        .field(AdminFieldSpec::text("dept_id"));
    products.views = crm_views(
        &[
            "id",
            "sku",
            "name",
            "price",
            "unit",
            "owner_id",
            "dept_id",
            "tenant_id",
            "version",
        ],
        &["sku", "name", "price", "unit", "owner_id", "dept_id"],
    );

    vec![customers, contacts, opportunities, activities, products]
}

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        1,
        "schema-baseline",
        SCHEMA_BASELINE,
    )]
}

pub fn migration_contribution() -> MigrationContribution {
    MigrationContribution::from_fragments(MODULE_ID, migration_fragments())
}

impl CrmModule {
    /// Catalog / preflight descriptor (no live providers required).
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID).module_kind(forge_kernel::module::ModuleKind::App)
            .try_version(env!("CARGO_PKG_VERSION"))
            .expect("CARGO_PKG_VERSION must be valid semver")
            .provides("biz.crm")
            .requires("admin.system")
    }
}

pub fn build(exec: forge_data::SharedExecutor) -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(CrmModule::new(exec.0)))
}

impl Module for CrmModule {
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

impl ContributedModule for CrmModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let providers = providers_from_db(self.db.clone());
        let defs = resource_definitions();
        let provider_map = [
            (defs[0].id.clone(), providers.customers.clone()),
            (defs[1].id.clone(), providers.contacts.clone()),
            (defs[2].id.clone(), providers.opportunities.clone()),
            (defs[3].id.clone(), providers.activities.clone()),
            (defs[4].id.clone(), providers.products.clone()),
        ]
        .into_iter()
        .collect();

        // CRUD HTTP is mounted by the host after AdminRuntime exists (SharedAdmin state).
        Ok(ModuleContributions {
            migrations: migration_contribution(),
            providers: ResourceProviderContribution::from_map(provider_map),
            menus: MenuContribution::from_seeds(contributed_menu_seeds()),
            permissions: PermissionContribution::from_codes(permission_codes()),
            resources: AdminResourceContribution::from_resources(defs),
            application_surfaces: forge_admin_runtime::ApplicationSurfaceContribution {
                surfaces: vec![(MODULE_ID.into(), application_surface())],
            },
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec![
                        "/admin/customers".into(),
                        "/admin/contacts".into(),
                        "/admin/opportunities".into(),
                        "/admin/activities".into(),
                        "/admin/products".into(),
                    ],
                }],
            },
            ..ModuleContributions::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::{secure_query, AdminPrincipal, PermissionPolicy, UserQuery};
    use forge_data::{MemoryDatabase, Value as DataValue};

    #[test]
    fn surface_includes_match_spec() {
        let s = application_surface();
        assert_eq!(s.includes.required, &["identity.staff", "dict.shared"]);
        assert!(s.includes.optional.is_empty());
    }

    #[test]
    fn soft_delete_filter_binds_boolean() {
        let db: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
        let provider = table_provider(
            db,
            "crm_customers",
            &[
                "id", "name", "industry", "owner_id", "dept_id", "status", "deleted", "version",
            ],
            &[],
        );
        let principal = AdminPrincipal::new("admin", ["customers.access"])
            .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"))
            .with_entry("admin");
        let spec = resource_definitions()
            .into_iter()
            .find(|r| r.id == "customers")
            .expect("customers spec");
        let mut query = UserQuery::new("customers");
        query.filters.insert("deleted".into(), "false".into());
        let secured = secure_query(&PermissionPolicy::new(), &principal, &spec, query)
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
}
