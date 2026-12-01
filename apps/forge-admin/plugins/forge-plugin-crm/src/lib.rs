//! Real 3–5 table business plugin (CRM) for product-side STANDARDS acceptance.
//!
//! Tables: customers, contacts, opportunities, activities, products.
//! Schema via [`AdminPluginBag::push_migration`] (version ≥ 100).
//!
//! Host feature: `crm` (default on). Disable with `--no-default-features`
//! or omit the feature while keeping `orders`.

use forge_admin_runtime::{
    mount_resource_crud, ColumnType, PermissionPolicy, ResourceDataProvider, ResourceDefinition,
    TableResourceProvider,
};
use forge_data::{Executor, Statement};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_plugin_api::{
    i18n_map, merge_admin_bag, ContributionDescriptor, ContributionKind, MenuSeed,
    MigrationFragment, PluginManifest, PluginModule,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const PLUGIN_ID: &str = "forge.plugin.crm";

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS crm_customers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    industry TEXT,
    owner_id TEXT,
    dept_id TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    version BIGINT NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS crm_contacts (
    id TEXT PRIMARY KEY,
    customer_id TEXT NOT NULL,
    name TEXT NOT NULL,
    phone TEXT,
    email TEXT,
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    version BIGINT NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS crm_contacts_customer_idx ON crm_contacts(customer_id);
CREATE TABLE IF NOT EXISTS crm_opportunities (
    id TEXT PRIMARY KEY,
    customer_id TEXT NOT NULL,
    title TEXT NOT NULL,
    amount BIGINT NOT NULL DEFAULT 0,
    stage TEXT NOT NULL DEFAULT 'qualify',
    owner_id TEXT,
    dept_id TEXT,
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    version BIGINT NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS crm_opportunities_customer_idx ON crm_opportunities(customer_id);
CREATE TABLE IF NOT EXISTS crm_activities (
    id TEXT PRIMARY KEY,
    customer_id TEXT,
    opportunity_id TEXT,
    kind TEXT NOT NULL DEFAULT 'call',
    subject TEXT NOT NULL,
    due_at TEXT,
    owner_id TEXT,
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    version BIGINT NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS crm_products (
    id TEXT PRIMARY KEY,
    sku TEXT NOT NULL,
    name TEXT NOT NULL,
    price BIGINT NOT NULL DEFAULT 0,
    unit TEXT NOT NULL DEFAULT 'ea',
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    version BIGINT NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX IF NOT EXISTS crm_products_sku_uidx ON crm_products(sku) WHERE deleted = FALSE;
"#;

/// Contacts/products need the scope columns every CRM row is filtered by.
pub const SCOPE_COLUMNS_SQL: &str = r#"
ALTER TABLE crm_contacts ADD COLUMN IF NOT EXISTS owner_id TEXT;
ALTER TABLE crm_contacts ADD COLUMN IF NOT EXISTS dept_id TEXT;
UPDATE crm_contacts c
   SET owner_id = cu.owner_id,
       dept_id = cu.dept_id
  FROM crm_customers cu
 WHERE c.owner_id IS NULL AND cu.id = c.customer_id;
ALTER TABLE crm_products ADD COLUMN IF NOT EXISTS owner_id TEXT;
ALTER TABLE crm_products ADD COLUMN IF NOT EXISTS dept_id TEXT;
"#;

fn resource(id: &str, fields: &[&str], soft: bool) -> ResourceDefinition {
    let mut def = ResourceDefinition::new(id, format!("{id}.access"))
        .action("create", format!("{id}.create"))
        .action("update", format!("{id}.update"))
        .action("delete", format!("{id}.delete"))
        .fields(fields.iter().copied())
        .optimistic_lock("version")
        .entries(["admin"]);
    if soft {
        def = def.soft_delete("deleted");
    }
    def
}

fn table_provider(
    db: Arc<dyn Executor>,
    table: &str,
    columns: &[&str],
    ints: &[(&str, ColumnType)],
) -> TableResourceProvider {
    // `deleted`/`version` are appended by the runtime as string filters
    // (soft delete, optimistic lock), so they must bind with their real SQL
    // column types or Postgres rejects `boolean = text`.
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
pub fn providers_from_db(db: Arc<dyn Executor>) -> CrmProviders {
    CrmProviders {
        customers: provider(
            db.clone(),
            "crm_customers",
            &[
                "id", "name", "industry", "owner_id", "dept_id", "status", "deleted", "version",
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
                "deleted",
                "version",
            ],
            &[],
        ),
        products: provider(
            db,
            "crm_products",
            &[
                "id", "sku", "name", "price", "unit", "owner_id", "dept_id", "deleted", "version",
            ],
            &[("price", ColumnType::Int)],
        ),
    }
}

pub struct CrmProviders {
    pub customers: Arc<dyn ResourceDataProvider>,
    pub contacts: Arc<dyn ResourceDataProvider>,
    pub opportunities: Arc<dyn ResourceDataProvider>,
    pub activities: Arc<dyn ResourceDataProvider>,
    pub products: Arc<dyn ResourceDataProvider>,
}

pub struct CrmPlugin {
    providers: CrmProviders,
}

impl CrmPlugin {
    pub fn new(providers: CrmProviders) -> Self {
        Self { providers }
    }
}

/// Idempotent demo rows (run after plugin migrations).
pub async fn seed_sample(db: &dyn Executor) -> Result<(), String> {
    let stmts = [
        "INSERT INTO crm_customers (id, name, industry, owner_id, dept_id, status)
         VALUES ('c1', 'Acme Manufacturing', 'manufacturing', 'admin', 'root', 'active')
         ON CONFLICT (id) DO NOTHING",
        "INSERT INTO crm_contacts (id, customer_id, name, phone, email, owner_id, dept_id)
         VALUES ('ct1', 'c1', 'Alice Chen', '13800000000', 'alice@acme.example', 'admin', 'root')
         ON CONFLICT (id) DO NOTHING",
        "INSERT INTO crm_opportunities (id, customer_id, title, amount, stage, owner_id, dept_id)
         VALUES ('o1', 'c1', 'Annual maintenance', 120000, 'propose', 'admin', 'root')
         ON CONFLICT (id) DO NOTHING",
        "INSERT INTO crm_activities (id, customer_id, opportunity_id, kind, subject, due_at, owner_id)
         VALUES ('a1', 'c1', 'o1', 'meeting', 'Kickoff call', '2026-12-01', 'admin')
         ON CONFLICT (id) DO NOTHING",
        "INSERT INTO crm_products (id, sku, name, price, unit, owner_id, dept_id)
         VALUES ('p1', 'SVC-YEAR', 'Yearly support', 50000, 'yr', 'admin', 'root')
         ON CONFLICT (id) DO NOTHING",
    ];
    for sql in stmts {
        db.execute(Statement::new(sql, vec![]))
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn crm_descriptors() -> Vec<ContributionDescriptor> {
    let mut out = Vec::new();
    for menu in [
        "biz.crm",
        "biz.crm.customers",
        "biz.crm.contacts",
        "biz.crm.opportunities",
        "biz.crm.activities",
        "biz.crm.products",
    ] {
        out.push(ContributionDescriptor::owned(
            PLUGIN_ID,
            ContributionKind::Menu,
            menu,
        ));
    }
    for resource in [
        "customers",
        "contacts",
        "opportunities",
        "activities",
        "products",
    ] {
        out.push(ContributionDescriptor::owned(
            PLUGIN_ID,
            ContributionKind::Resource,
            resource,
        ));
        for action in [
            "access",
            "create",
            "update",
            "delete",
            "scope.all",
            "scope.dept",
        ] {
            out.push(ContributionDescriptor::owned(
                PLUGIN_ID,
                ContributionKind::Permission,
                format!("{resource}.{action}"),
            ));
        }
        out.push(ContributionDescriptor::owned(
            PLUGIN_ID,
            ContributionKind::Route,
            format!("GET /admin/{resource}"),
        ));
    }
    out.push(ContributionDescriptor::owned(
        PLUGIN_ID,
        ContributionKind::Migration,
        format!("{PLUGIN_ID}:100"),
    ));
    out.push(ContributionDescriptor::owned(
        PLUGIN_ID,
        ContributionKind::Migration,
        format!("{PLUGIN_ID}:101"),
    ));
    out
}

fn crm_manifest() -> PluginManifest {
    let mut m = PluginManifest::native(PLUGIN_ID, env!("CARGO_PKG_VERSION"));
    m.capabilities = vec![
        "menu".into(),
        "permission".into(),
        "resource".into(),
        "route".into(),
        "migration".into(),
    ];
    m
}

impl PluginModule for CrmPlugin {
    fn manifest(&self) -> PluginManifest {
        crm_manifest()
    }

    fn descriptors(&self) -> Vec<ContributionDescriptor> {
        crm_descriptors()
    }
}

impl Module for CrmPlugin {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(PLUGIN_ID)
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        let p = &self.providers;
        let customers = p.customers.clone();
        let contacts = p.contacts.clone();
        let opportunities = p.opportunities.clone();
        let activities = p.activities.clone();
        let products = p.products.clone();

        merge_admin_bag(registrar, move |bag| {
            bag.record_contributions(crm_descriptors());
            bag.push_migration(MigrationFragment {
                plugin_id: PLUGIN_ID.into(),
                version: 100,
                name: "crm-init".into(),
                sql: SCHEMA_SQL,
            });
            bag.push_migration(MigrationFragment {
                plugin_id: PLUGIN_ID.into(),
                version: 101,
                name: "crm-scope-columns".into(),
                sql: SCOPE_COLUMNS_SQL,
            });

            let perms = [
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
                    format!("{r}.scope.all"),
                    format!("{r}.scope.dept"),
                ]
            });
            bag.push_permissions(perms);

            bag.push_menus([
                MenuSeed {
                    id: "biz.crm".into(),
                    parent_id: None,
                    title: "CRM".into(),
                    title_i18n: i18n_map("客户关系", "CRM"),
                    path: None,
                    component_key: None,
                    permission: Some("customers.access".into()),
                    menu_type: "dir".into(),
                    sort: 35,
                    plugin_id: PLUGIN_ID.into(),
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
                    sort: 1,
                    plugin_id: PLUGIN_ID.into(),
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
                    sort: 2,
                    plugin_id: PLUGIN_ID.into(),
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
                    sort: 3,
                    plugin_id: PLUGIN_ID.into(),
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
                    sort: 4,
                    plugin_id: PLUGIN_ID.into(),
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
                    sort: 5,
                    plugin_id: PLUGIN_ID.into(),
                },
            ]);

            bag.push_resource(
                resource(
                    "customers",
                    &[
                        "id", "name", "industry", "owner_id", "dept_id", "status", "deleted",
                        "version",
                    ],
                    true,
                ),
                customers,
            );
            bag.push_resource(
                resource(
                    "contacts",
                    &[
                        "id",
                        "customer_id",
                        "name",
                        "phone",
                        "email",
                        "owner_id",
                        "dept_id",
                        "deleted",
                        "version",
                    ],
                    true,
                ),
                contacts,
            );
            bag.push_resource(
                resource(
                    "opportunities",
                    &[
                        "id",
                        "customer_id",
                        "title",
                        "amount",
                        "stage",
                        "owner_id",
                        "dept_id",
                        "deleted",
                        "version",
                    ],
                    true,
                ),
                opportunities,
            );
            bag.push_resource(
                resource(
                    "activities",
                    &[
                        "id",
                        "customer_id",
                        "opportunity_id",
                        "kind",
                        "subject",
                        "due_at",
                        "owner_id",
                        "deleted",
                        "version",
                    ],
                    true,
                ),
                activities,
            );
            bag.push_resource(
                resource(
                    "products",
                    &[
                        "id", "sku", "name", "price", "unit", "owner_id", "dept_id", "deleted",
                        "version",
                    ],
                    true,
                ),
                products,
            );

            bag.merge_router(
                mount_resource_crud::<PermissionPolicy>("/admin/customers", "customers")
                    .merge(mount_resource_crud::<PermissionPolicy>(
                        "/admin/contacts",
                        "contacts",
                    ))
                    .merge(mount_resource_crud::<PermissionPolicy>(
                        "/admin/opportunities",
                        "opportunities",
                    ))
                    .merge(mount_resource_crud::<PermissionPolicy>(
                        "/admin/activities",
                        "activities",
                    ))
                    .merge(mount_resource_crud::<PermissionPolicy>(
                        "/admin/products",
                        "products",
                    )),
            );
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

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::{secure_query, AdminPrincipal, PermissionPolicy, UserQuery};
    use forge_data::{MemoryDatabase, Value as DataValue};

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
        let principal = AdminPrincipal::new("admin", ["customers.access", "customers.scope.all"])
            .with_entry("admin");
        let resource = resource(
            "customers",
            &[
                "id", "name", "industry", "owner_id", "dept_id", "status", "deleted", "version",
            ],
            true,
        );
        let mut query = UserQuery::new("customers");
        query.filters.insert("deleted".into(), "false".into());
        let secured = secure_query(&PermissionPolicy::new(), &principal, &resource, query)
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
