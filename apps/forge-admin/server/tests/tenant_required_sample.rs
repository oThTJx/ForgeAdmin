//! Track B Task 6 — two-tenant host sample under `FORGE_TENANT_MODE=multi`.
//! Soft-skips without `FORGE_DATABASE_URL` (same pattern as `seed_startup`).

mod support;

use forge_admin_runtime::{parse_list_query, AdminPrincipal, RecordId};
use forge_admin_server::config::{parse_tenant_unscoped_allow, TenantMode};
use forge_admin_server::database;
use forge_admin_server::host::{self, HostBuildInput};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::{with_tenant, AttrMap, TenantContext, TenantId};
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

/// Programmatic admin calls (without HTTP middleware) still execute under the
/// principal's tenant so RLS and application scope agree.
async fn as_tenant<T>(tenant: &str, future: impl Future<Output = T>) -> T {
    let context = TenantId::new(tenant)
        .map(TenantContext::Tenant)
        .expect("valid tenant id");
    with_tenant(context, future).await
}

fn principal(tenant: &str, perms: &[&str]) -> AdminPrincipal {
    AdminPrincipal::new(
        if tenant == "tenant-b" {
            "tenant_b_admin"
        } else {
            "admin"
        },
        perms.iter().copied(),
    )
    .with_entry("admin")
    .with_attrs(
        AttrMap::new()
            .set("data_scope", "all")
            .set("tenant", tenant),
    )
}

#[tokio::test]
async fn tenant_required_isolates_orders_across_two_tenants() {
    let Some(url) = support::database_url_from_env() else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return;
    };

    let db = PgDatabase::connect(&url).await.expect("connect");
    database::apply(&db, database::all_module_fragments())
        .await
        .expect("migrations");

    let mut cfg = support::test_config(&url);
    cfg.run_seeds = true;
    cfg.seed_samples = true;
    cfg.seed_force = true;
    cfg.tenant_mode = TenantMode::Multi;
    // Business samples (orders/CRM/mall/distribution/affiliate) declare tenant_id.
    // Keep only builtins from parse_tenant_unscoped_allow(None).
    cfg.tenant_unscoped_allow = parse_tenant_unscoped_allow(None);

    let built = host::build(HostBuildInput {
        config: cfg,
        database: db,
        profile: support::admin_profile(),
    })
    .await
    .expect("host::build with tenant required + samples");

    let admin = Arc::clone(&built.admin);

    let params = BTreeMap::new();
    let order_perms = ["orders.access"];
    let page_default = as_tenant(
        "default",
        admin.as_ref().list_request(
            &principal("default", &order_perms),
            parse_list_query("orders", &params).expect("parse"),
        ),
    )
    .await
    .expect("list default");
    assert!(
        page_default.items.iter().any(|r| r.id.0 == "o1"),
        "default tenant should see o1: {:?}",
        page_default
            .items
            .iter()
            .map(|r| r.id.0.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        !page_default.items.iter().any(|r| r.id.0 == "o-tenant-b"),
        "default tenant must not see tenant-b row"
    );

    let page_b = as_tenant(
        "tenant-b",
        admin.as_ref().list_request(
            &principal("tenant-b", &order_perms),
            parse_list_query("orders", &params).expect("parse"),
        ),
    )
    .await
    .expect("list tenant-b");
    assert!(
        page_b.items.iter().any(|r| r.id.0 == "o-tenant-b"),
        "tenant-b should see o-tenant-b: {:?}",
        page_b
            .items
            .iter()
            .map(|r| r.id.0.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        !page_b.items.iter().any(|r| r.id.0 == "o1"),
        "tenant-b must not see default row"
    );

    let cross = as_tenant(
        "default",
        admin.as_ref().view(
            &principal("default", &order_perms),
            "orders",
            &RecordId::new("o-tenant-b"),
        ),
    )
    .await
    .expect("view cross-tenant");
    assert!(
        cross.is_none(),
        "default tenant get of tenant-b order must be empty/404"
    );

    let missing_tenant = AdminPrincipal::new("no-tenant", ["orders.access"])
        .with_entry("admin")
        .with_attrs(AttrMap::new().set("data_scope", "all"));
    let closed = admin
        .as_ref()
        .list_request(
            &missing_tenant,
            parse_list_query("orders", &params).expect("parse"),
        )
        .await;
    assert!(
        closed.is_err()
            || closed
                .as_ref()
                .ok()
                .is_some_and(|page| page.items.is_empty()),
        "missing tenant attr must fail closed: {closed:?}"
    );

    #[cfg(feature = "crm")]
    {
        let crm_perms = ["customers.access"];
        let crm_default = as_tenant(
            "default",
            admin.as_ref().list_request(
                &principal("default", &crm_perms),
                parse_list_query("customers", &params).expect("parse"),
            ),
        )
        .await
        .expect("list customers default");
        assert!(
            crm_default.items.iter().any(|r| r.id.0 == "c1"),
            "default tenant should see c1: {:?}",
            crm_default
                .items
                .iter()
                .map(|r| r.id.0.as_str())
                .collect::<Vec<_>>()
        );
        assert!(
            !crm_default.items.iter().any(|r| r.id.0 == "c-tenant-b"),
            "default tenant must not see c-tenant-b"
        );

        let crm_b = as_tenant(
            "tenant-b",
            admin.as_ref().list_request(
                &principal("tenant-b", &crm_perms),
                parse_list_query("customers", &params).expect("parse"),
            ),
        )
        .await
        .expect("list customers tenant-b");
        assert!(
            crm_b.items.iter().any(|r| r.id.0 == "c-tenant-b"),
            "tenant-b should see c-tenant-b: {:?}",
            crm_b
                .items
                .iter()
                .map(|r| r.id.0.as_str())
                .collect::<Vec<_>>()
        );
        assert!(
            !crm_b.items.iter().any(|r| r.id.0 == "c1"),
            "tenant-b must not see c1"
        );

        let crm_cross = as_tenant(
            "default",
            admin.as_ref().view(
                &principal("default", &crm_perms),
                "customers",
                &RecordId::new("c-tenant-b"),
            ),
        )
        .await
        .expect("view cross-tenant customer");
        assert!(
            crm_cross.is_none(),
            "default tenant get of c-tenant-b must be empty/404"
        );
    }
}
