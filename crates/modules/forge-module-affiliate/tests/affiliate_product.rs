//! Task 29C: affiliate product — CPS hook accrual + settlement CRUD/authz.

use std::sync::Arc;

use forge_admin_runtime::{
    AdminError, AdminPrincipal, AdminRuntime, AuditSink, MemoryAuditLog, MemoryKvProvider,
    PermissionPolicy, Record, RecordId, UserQuery,
};
use forge_data::{Executor, MemoryDatabase};
use forge_kernel::core::IdempotencyKey;
use forge_kernel::module::ModuleAppBuilder;
use forge_module_affiliate::{
    AffiliateModule, COMPONENT_KEY, MODULE_ID, RESOURCE_ID, TABLE_NAME,
};
use forge_module_distribution::api::DistributionService;
use forge_module_distribution::{test_user_ctx, DistributionModule};
use serde_json::json;

#[test]
fn cps_hook_raises_commission_via_distribution() {
    let dist = DistributionModule::memory();
    let svc = dist.service();
    let aff = AffiliateModule::new();
    let app = ModuleAppBuilder::new()
        .module(dist)
        .module(aff)
        .build()
        .expect("compose");
    DistributionModule::install_contribution_hooks(&svc, app.contributions()).expect("hooks");
    let ctx = test_user_ctx();
    let plan = svc.plan_for(&ctx, "buyer-1", 10_000).expect("plan");
    assert_eq!(plan.commission_bps, 1200);
    let key = IdempotencyKey::new("order:aff-1").unwrap();
    let id = svc.accrue(&ctx, &key, "aff-1", 10_000).expect("accrue");
    assert!(!id.as_str().is_empty());
}

#[test]
fn module_contributes_settlement_surface() {
    let dist = DistributionModule::memory();
    let db: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
    let aff = AffiliateModule::new().with_db(db);
    let app = ModuleAppBuilder::new()
        .module(dist)
        .module(aff)
        .build()
        .expect("compose");
    let providers = app
        .contributions()
        .get::<forge_admin_runtime::ResourceProviderContribution>()
        .expect("providers");
    assert!(providers.providers.contains_key(RESOURCE_ID));
    let menus = app
        .contributions()
        .get::<forge_admin_runtime::MenuContribution>()
        .expect("menus");
    assert!(menus
        .seeds
        .iter()
        .any(|m| m.component_key.as_deref() == Some(COMPONENT_KEY)));
    let perms = app
        .contributions()
        .get::<forge_admin_runtime::PermissionContribution>()
        .expect("perms");
    for code in [
        "affiliate.settlement.access",
        "affiliate.settlement.create",
        "affiliate.settlement.delete",
    ] {
        assert!(perms.codes.iter().any(|c| c == code), "missing {code}");
    }
    assert_eq!(MODULE_ID, "forge.module.affiliate");
    assert_eq!(TABLE_NAME, "affiliate_settlement");
}

#[tokio::test]
async fn settlement_list_detail_and_authz() {
    let db = MemoryDatabase::new();
    let provider = Arc::new(MemoryKvProvider::new(db.clone()));
    let audit = MemoryAuditLog::shared();
    let mut runtime = AdminRuntime::new(PermissionPolicy::new()).with_audit(audit.clone());
    runtime
        .register(AffiliateModule::resource_definition(), provider)
        .expect("register");

    let allowed = AdminPrincipal::new(
        "ops",
        [
            "affiliate.settlement.access",
            "affiliate.settlement.create",
            "affiliate.settlement.delete",
            "affiliate.settlement.scope.all",
        ],
    )
    .with_entry("admin");

    runtime
        .create(
            &allowed,
            RESOURCE_ID,
            Record {
                id: RecordId::new("s1"),
                data: json!({
                    "id": "s1",
                    "order_id": "aff-1",
                    "total_cents": 10_000,
                    "commission_bps": 1200,
                    "rule_code": "cps",
                }),
            },
        )
        .await
        .expect("create");

    let page = runtime
        .list(&allowed, UserQuery::new(RESOURCE_ID))
        .await
        .expect("list");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].data["commission_bps"], 1200);

    let detail = runtime
        .view(&allowed, RESOURCE_ID, &RecordId::new("s1"))
        .await
        .expect("view")
        .expect("found");
    assert_eq!(detail.data["rule_code"], "cps");

    let denied = AdminPrincipal::new("x", ["orders.access"]).with_entry("admin");
    let err = runtime
        .list(&denied, UserQuery::new(RESOURCE_ID))
        .await
        .expect_err("authz");
    assert!(matches!(err, AdminError::Forbidden(_)), "{err:?}");

    let entries = audit.list_recent(10).await;
    assert!(entries.iter().any(|e| e.action == "create"));
}
