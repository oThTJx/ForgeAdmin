//! Hand-written sample business extension — CRM (5 tables).
//!
//! Lives under `apps/forge-admin/extensions/` (host-owned, not `crates/`).
//! Schema is owned by host frozen migrations (versions 100/101); this crate
//! only seeds demo rows and registers menus/resources/routes.
//!
//! Host feature: `crm` (default on). Disable with `--no-default-features`
//! or omit the feature while keeping `orders`.

use forge_admin_runtime::{
    belongs_to_labeled, has_many_writable, i18n_map, mount_resource_crud, AdminActionSpec,
    AdminFieldSpec, AdminResourceSpec, ColumnType, MenuSeed, PermissionPolicy,
    ResourceDataProvider, TableResourceProvider,
};
use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};
use forge_data::{Executor, Statement};
use forge_extension_api::{ContributionDescriptor, ContributionKind, Extension, ExtensionManifest};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_web::Router;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const EXTENSION_ID: &str = "forge.extension.crm";

/// Host migration version 100 body (kept here so the host can embed it).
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

/// Host migration version 101 body.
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
        .owner(EXTENSION_ID)
        .entries(["admin"])
        .soft_delete("deleted")
        .optimistic_lock("version")
        .action(AdminActionSpec::record("create").permission(format!("{id}.create")))
        .action(AdminActionSpec::record("update").permission(format!("{id}.update")))
        .action(AdminActionSpec::record("delete").permission(format!("{id}.delete")))
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::bool("deleted").read_only())
        .field(AdminFieldSpec::int("version").read_only())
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

#[derive(Clone)]
pub struct CrmProviders {
    pub customers: Arc<dyn ResourceDataProvider>,
    pub contacts: Arc<dyn ResourceDataProvider>,
    pub opportunities: Arc<dyn ResourceDataProvider>,
    pub activities: Arc<dyn ResourceDataProvider>,
    pub products: Arc<dyn ResourceDataProvider>,
}

pub struct CrmExtension {
    providers: CrmProviders,
}

impl CrmExtension {
    pub fn new(providers: CrmProviders) -> Self {
        Self { providers }
    }

    pub fn providers(&self) -> &CrmProviders {
        &self.providers
    }
}

/// Idempotent demo rows (run after host migrations).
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

pub fn permission_codes() -> Vec<String> {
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
            format!("{r}.scope.all"),
            format!("{r}.scope.dept"),
        ]
    })
    .collect()
}

pub fn menu_seeds() -> Vec<MenuSeed> {
    vec![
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
            owner_id: EXTENSION_ID.into(),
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
            owner_id: EXTENSION_ID.into(),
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
            owner_id: EXTENSION_ID.into(),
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
            owner_id: EXTENSION_ID.into(),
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
            owner_id: EXTENSION_ID.into(),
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
            owner_id: EXTENSION_ID.into(),
        },
    ]
}

pub fn routes() -> Router {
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
        ))
}

pub fn resource_definitions() -> Vec<AdminResourceSpec> {
    let mut customers = crm_base("customers")
        .field(AdminFieldSpec::text("name").required())
        .field(AdminFieldSpec::text("industry"))
        .field(AdminFieldSpec::text("owner_id"))
        .field(AdminFieldSpec::text("dept_id"))
        .field(AdminFieldSpec::text("status"))
        .relation(has_many_writable("contacts", "id", "contacts", "customer_id"))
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
        &["id", "name", "industry", "status", "owner_id", "dept_id", "version"],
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
        .field(AdminFieldSpec::text("stage"))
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
            "id", "sku", "name", "price", "unit", "owner_id", "dept_id", "version",
        ],
        &["sku", "name", "price", "unit", "owner_id", "dept_id"],
    );

    vec![customers, contacts, opportunities, activities, products]
}

fn crm_manifest() -> ExtensionManifest {
    let mut m = ExtensionManifest::compiled(EXTENSION_ID, env!("CARGO_PKG_VERSION"));
    m.capabilities = vec![
        "menu".into(),
        "permission".into(),
        "resource".into(),
        "route".into(),
    ];
    m.contributions = vec![
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Menu, "biz.crm"),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Menu, "biz.crm.customers"),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Menu, "biz.crm.contacts"),
        ContributionDescriptor::owned(
            EXTENSION_ID,
            ContributionKind::Menu,
            "biz.crm.opportunities",
        ),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Menu, "biz.crm.activities"),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Menu, "biz.crm.products"),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Resource, "customers"),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Resource, "contacts"),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Resource, "opportunities"),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Resource, "activities"),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Resource, "products"),
        ContributionDescriptor::owned(
            EXTENSION_ID,
            ContributionKind::Route,
            "GET /admin/customers",
        ),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Route, "GET /admin/contacts"),
        ContributionDescriptor::owned(
            EXTENSION_ID,
            ContributionKind::Route,
            "GET /admin/opportunities",
        ),
        ContributionDescriptor::owned(
            EXTENSION_ID,
            ContributionKind::Route,
            "GET /admin/activities",
        ),
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Route, "GET /admin/products"),
    ]
    .into_iter()
    .chain(permission_codes().into_iter().map(|code| {
        ContributionDescriptor::owned(EXTENSION_ID, ContributionKind::Permission, code)
    }))
    .collect();
    m
}

impl Extension for CrmExtension {
    fn manifest(&self) -> ExtensionManifest {
        crm_manifest()
    }
}

impl Module for CrmExtension {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(EXTENSION_ID)
    }

    fn register(&self, _registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::{
        secure_query, AdminPrincipal, PermissionPolicy, ResourceDefinition, UserQuery,
    };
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
        let spec = resource_definitions()
            .into_iter()
            .find(|r| r.id == "customers")
            .expect("customers spec");
        let mut query = UserQuery::new("customers");
        query.filters.insert("deleted".into(), "false".into());
        let resource = ResourceDefinition::from_admin_spec(&spec);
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
