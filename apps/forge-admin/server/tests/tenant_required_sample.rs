//! Track B Task 6 — two-tenant host sample under `FORGE_TENANT_MODE=required`.
//! Soft-skips without `FORGE_DATABASE_URL` (same pattern as `seed_startup`).

mod support;

use forge_admin_runtime::{parse_refine_query, AdminPrincipal, AdminRuntime, RecordId};
use forge_admin_server::config::{parse_tenant_unscoped_allow, TenantMode};
use forge_admin_server::database::migrations;
use forge_admin_server::host::{self, HostBuildInput};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::AttrMap;
use forge_admin_runtime::PermissionPolicy;
use std::collections::BTreeMap;
use std::sync::Arc;

fn principal(tenant: &str) -> AdminPrincipal {
    AdminPrincipal::new(
        if tenant == "tenant-b" {
            "tenant_b_admin"
        } else {
            "admin"
        },
        ["orders.access", "orders.scope.all"],
    )
    .with_entry("admin")
    .with_attrs(AttrMap::new().set("tenant", tenant))
}

#[tokio::test]
async fn tenant_required_isolates_orders_across_two_tenants() {
    let Some(url) = support::database_url_from_env() else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return;
    };

    let db = PgDatabase::connect(&url).await.expect("connect");
    migrations::run(&db).await.expect("migrations");

    let mut cfg = support::test_config(&url);
    cfg.run_seeds = true;
    cfg.seed_samples = true;
    cfg.seed_force = true;
    cfg.tenant_mode = TenantMode::Required;
    // CRM (and similar) stay single-tenant references; allowlist them in required mode.
    cfg.tenant_unscoped_allow = parse_tenant_unscoped_allow(Some(
        "customers,contacts,opportunities,activities,products,members",
    ));

    let built = host::build(HostBuildInput {
        config: cfg,
        database: db,
    })
    .await
    .expect("host::build with tenant required + samples");

    let admin = built
        .container
        .resolve::<Arc<AdminRuntime<PermissionPolicy>>>()
        .await
        .expect("AdminRuntime");

    let params = BTreeMap::new();
    let page_default = admin
        .as_ref()
        .list_request(
            &principal("default"),
            parse_refine_query("orders", &params).expect("parse"),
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
        !page_default
            .items
            .iter()
            .any(|r| r.id.0 == "o-tenant-b"),
        "default tenant must not see tenant-b row"
    );

    let page_b = admin
        .as_ref()
        .list_request(
            &principal("tenant-b"),
            parse_refine_query("orders", &params).expect("parse"),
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

    let cross = admin
        .as_ref()
        .view(
            &principal("default"),
            "orders",
            &RecordId::new("o-tenant-b"),
        )
        .await
        .expect("view cross-tenant");
    assert!(
        cross.is_none(),
        "default tenant get of tenant-b order must be empty/404"
    );

    let missing_tenant = AdminPrincipal::new("no-tenant", ["orders.access", "orders.scope.all"])
        .with_entry("admin");
    let closed = admin
        .as_ref()
        .list_request(
            &missing_tenant,
            parse_refine_query("orders", &params).expect("parse"),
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
}
