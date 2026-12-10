//! Task 29B: mall product loop — CRUD, capability→list, authz, soft-delete markers.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use forge_admin_runtime::{
    AdminError, AdminPrincipal, AdminRuntime, AuditSink, MemoryAuditLog, MemoryKvProvider,
    PermissionPolicy, Record, RecordId, UserQuery,
};
use forge_assembly::ContributedModule;
use forge_contracts::capability::CapabilityInvokeContext;
use forge_data::{DataResult, ExecutionResult, Executor, MemoryDatabase, Row, Statement, Value};
use forge_kernel::core::{AttrMap, Identity};
use forge_module_distribution::{
    DefaultCommissionHook, DistributionModule, MemoryDistributionService,
};
use forge_module_distribution_api::{DistributionHooks, DistributionService};
use forge_module_mall::{
    test_user_ctx, MallModule, COMPONENT_KEY, MODULE_ID, RESOURCE_ID, TABLE_NAME,
};
use serde_json::json;

struct RecordingExec {
    upserts: Mutex<Vec<Statement>>,
    rows: Mutex<HashMap<String, Row>>,
}

impl RecordingExec {
    fn new() -> Self {
        Self {
            upserts: Mutex::new(Vec::new()),
            rows: Mutex::new(HashMap::new()),
        }
    }
}

impl Executor for RecordingExec {
    fn execute<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<ExecutionResult>> + Send + 'a>> {
        Box::pin(async move {
            let sql = statement.sql.to_ascii_lowercase();
            if sql.contains("insert into mall_order") {
                self.upserts.lock().expect("poison").push(statement.clone());
                if let Some(Value::String(id)) = statement.parameters.first() {
                    let mut row = Row::default();
                    row.insert("id", Value::String(id.clone()));
                    if let Some(Value::String(buyer)) = statement.parameters.get(1) {
                        row.insert("buyer_id", Value::String(buyer.clone()));
                    }
                    if let Some(Value::I64(total)) = statement.parameters.get(2) {
                        row.insert("total_cents", Value::I64(*total));
                    }
                    self.rows.lock().expect("poison").insert(id.clone(), row);
                }
            }
            Ok(ExecutionResult { rows_affected: 1 })
        })
    }

    fn fetch_one<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Option<Row>>> + Send + 'a>> {
        Box::pin(async move {
            if let Some(Value::String(id)) = statement.parameters.first() {
                return Ok(self.rows.lock().expect("poison").get(id).cloned());
            }
            Ok(None)
        })
    }

    fn fetch_all<'a>(
        &'a self,
        _statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>> {
        Box::pin(async { Ok(vec![]) })
    }
}

#[test]
fn resource_declares_soft_delete_version_and_cancel() {
    let spec = MallModule::resource_definition();
    assert_eq!(spec.id, RESOURCE_ID);
    assert_eq!(spec.soft_delete_field.as_deref(), Some("deleted"));
    assert_eq!(spec.version_field.as_deref(), Some("version"));
    assert!(spec.actions.iter().any(|a| a.name == "cancel"));
    assert!(spec.actions.iter().any(|a| a.name == "create"));
    assert_eq!(
        spec.views.list.component_key.as_deref(),
        Some(COMPONENT_KEY)
    );
    assert_eq!(TABLE_NAME, "mall_order");
    assert!(forge_module_mall::MALL_ORDER_SCHEMA_SQL.contains("deleted"));
    assert!(forge_module_mall::MALL_ORDER_SCHEMA_SQL.contains("version"));
}

#[test]
fn module_contributes_provider_menu_permissions() {
    let dist_mod = DistributionModule::memory();
    let dist = dist_mod.service();
    let db: Arc<dyn Executor> = Arc::new(RecordingExec::new());
    let module = MallModule::new(Arc::clone(&dist) as Arc<dyn DistributionService>).with_db(db);
    let mut contributions = dist_mod.contribute().expect("distribution");
    contributions
        .merge(module.contribute().expect("mall"))
        .expect("compose");
    assert!(contributions.providers.providers.contains_key(RESOURCE_ID));
    assert!(contributions
        .menus
        .seeds
        .iter()
        .any(|m| m.component_key.as_deref() == Some(COMPONENT_KEY)));
    for code in [
        "mall.order.access",
        "mall.order.create",
        "mall.order.delete",
        "mall.order.cancel",
    ] {
        assert!(
            contributions.permissions.codes.iter().any(|c| c == code),
            "missing {code}"
        );
    }
    assert_eq!(MODULE_ID, "forge.module.mall");
}

#[tokio::test]
async fn crud_and_authz_denial() {
    let db = MemoryDatabase::new();
    let provider = Arc::new(MemoryKvProvider::new(db.clone()));
    let audit = MemoryAuditLog::shared();
    let mut runtime = AdminRuntime::new(PermissionPolicy::new()).with_audit(audit.clone());
    runtime
        .register(MallModule::resource_definition(), provider)
        .expect("register");

    let allowed = AdminPrincipal::new(
        "ops",
        [
            "mall.order.access",
            "mall.order.create",
            "mall.order.delete",
        ],
    )
    .with_entry("admin")
    .with_attrs(AttrMap::new().set("data_scope", "all"));

    runtime
        .create(
            &allowed,
            RESOURCE_ID,
            Record {
                id: RecordId::new("m1"),
                data: json!({
                    "id": "m1",
                    "buyer_id": "buyer-1",
                    "total_cents": 2500,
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

    let denied = AdminPrincipal::new("x", ["orders.access"]).with_entry("admin");
    let err = runtime
        .list(&denied, UserQuery::new(RESOURCE_ID))
        .await
        .expect_err("authz");
    assert!(matches!(err, AdminError::Forbidden(_)), "{err:?}");

    let entries = audit.list_recent(10).await;
    assert!(entries.iter().any(|e| e.action == "create"));
}

#[tokio::test]
async fn capability_create_persists_mall_order() {
    let dist_mod = DistributionModule::memory();
    let dist = dist_mod.service();
    let db = Arc::new(RecordingExec::new());
    let mall = MallModule::new(Arc::clone(&dist) as Arc<dyn DistributionService>)
        .with_db(db.clone() as Arc<dyn Executor>);
    let mut contributions = dist_mod.contribute().expect("distribution");
    contributions
        .merge(mall.contribute().expect("mall"))
        .expect("compose");
    let contrib = contributions
        .capabilities
        .iter()
        .find(|entries| {
            entries
                .entries()
                .iter()
                .any(|entry| entry.module_id.to_string() == MODULE_ID)
        })
        .expect("caps");
    let create = contrib
        .entries()
        .iter()
        .find(|e| e.binding.descriptor().id.as_str() == "mall.order.create")
        .expect("mall.order.create");

    let identity = Identity {
        user_id: Some("mall-user".into()),
        ..Default::default()
    };
    let out = create
        .binding
        .invoker()
        .invoke(
            CapabilityInvokeContext {
                identity,
                tenant: forge_contracts::capability::TenantScope::SingleTenant,
                trace_id: Some("t".into()),
                idempotency_key: Some("order:cap-1".into()),
                run_id: None,
                tool_call_key: None,
            },
            json!({
                "buyer_id": "buyer-cap",
                "total_cents": 9000,
                "order_id": "cap-1"
            }),
        )
        .await
        .expect("invoke");
    assert_eq!(out["order_id"], "cap-1");
    assert!(out.get("accrual_id").and_then(|v| v.as_str()).is_some());

    let upserts = db.upserts.lock().expect("poison");
    assert_eq!(upserts.len(), 1);
    assert!(upserts[0].sql.contains("mall_order"));
    assert!(db.rows.lock().expect("poison").contains_key("cap-1"));
}

#[test]
fn memory_create_still_works_without_db() {
    let dist = Arc::new(MemoryDistributionService::new());
    dist.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
    let mall = MallModule::new(dist as Arc<dyn DistributionService>);
    let ctx = test_user_ctx();
    let order = mall
        .orders()
        .create_order(&ctx, "buyer-1", 10_000, Some("ord-mem"))
        .expect("create");
    assert_eq!(order.id, "ord-mem");
    assert_eq!(order.status, "open");
    assert!(order.accrual_id.is_some());
}
