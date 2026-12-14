//! Task 29A: distribution product loop — provider, routes, authz, persistence markers.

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
use forge_kernel::core::{AttrMap, IdempotencyKey, Identity};
use forge_module_distribution::api::{DistributionService, MODULE_ID};
use forge_module_distribution::{
    test_user_ctx, DistributionModule, MemoryDistributionService, ADMIN_ROUTE_PREFIX,
    COMPONENT_KEY, RESOURCE_ID, TABLE_NAME,
};
use serde_json::json;

/// Captures SQL executes for PG accrue dual-write assertions.
struct RecordingExec {
    inserts: Mutex<Vec<Statement>>,
    rows: Mutex<HashMap<String, Row>>,
}

impl RecordingExec {
    fn new() -> Self {
        Self {
            inserts: Mutex::new(Vec::new()),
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
            if sql.contains("insert into distribution_accrual") {
                self.inserts.lock().expect("poison").push(statement.clone());
                if let Some(Value::String(id)) = statement.parameters.first() {
                    let mut row = Row::default();
                    row.insert("id", Value::String(id.clone()));
                    if let Some(Value::String(key)) = statement.parameters.get(1) {
                        row.insert("idempotency_key", Value::String(key.clone()));
                        self.rows
                            .lock()
                            .expect("poison")
                            .insert(format!("key:{key}"), row.clone());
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
            let sql = statement.sql.to_ascii_lowercase();
            if sql.contains("idempotency_key") {
                if let Some(Value::String(key)) = statement.parameters.first() {
                    return Ok(self
                        .rows
                        .lock()
                        .expect("poison")
                        .get(&format!("key:{key}"))
                        .cloned());
                }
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
fn resource_menu_and_route_markers() {
    let spec = DistributionModule::resource_definition();
    assert_eq!(spec.id, RESOURCE_ID);
    assert_eq!(spec.permissions.access, "distribution.plan.access");
    assert!(spec.actions.iter().any(|a| a.name == "create"));
    assert!(spec.actions.iter().any(|a| a.name == "delete"));
    assert!(spec.views.list.enabled);
    assert!(spec.views.create.enabled);
    assert_eq!(
        spec.views.list.component_key.as_deref(),
        Some(COMPONENT_KEY)
    );
    assert_eq!(ADMIN_ROUTE_PREFIX, "/admin/distribution");
    assert_eq!(TABLE_NAME, "distribution_accrual");
    assert!(
        forge_module_distribution::DISTRIBUTION_ACCRUAL_SCHEMA_SQL.contains("distribution_accrual")
    );
}

#[test]
fn module_contributes_provider_when_db_present() {
    let db: Arc<dyn Executor> = Arc::new(RecordingExec::new());
    let module = DistributionModule::memory().with_db(db);
    let contributions = module.contribute().expect("contributions");
    assert!(
        contributions.providers.providers.contains_key(RESOURCE_ID),
        "missing provider for {RESOURCE_ID}"
    );
    assert!(
        contributions
            .menus
            .seeds
            .iter()
            .any(|m| m.component_key.as_deref() == Some(COMPONENT_KEY)),
        "menu missing {COMPONENT_KEY}"
    );
    for code in [
        "distribution.plan.access",
        "distribution.plan.create",
        "distribution.plan.delete",
        "distribution.plan.accrue",
    ] {
        assert!(
            contributions.permissions.codes.iter().any(|c| c == code),
            "missing permission {code}"
        );
    }
    assert!(contributions
        .resources
        .resources
        .iter()
        .any(|resource| resource.id == RESOURCE_ID));
}

#[test]
fn memory_path_labelled_and_still_works_for_tests() {
    let svc = MemoryDistributionService::new();
    let ctx = test_user_ctx();
    let plan = svc.plan_for(&ctx, "buyer-1", 10_000).expect("plan");
    assert_eq!(plan.commission_bps, 1000);
    let key = IdempotencyKey::new("order:demo").unwrap();
    let id = svc.accrue(&ctx, &key, "ord-demo", 10_000).expect("accrue");
    assert!(!id.as_str().is_empty());
    assert_eq!(svc.accrual_count(), 1);
}

#[tokio::test]
async fn plan_crud_and_authz_denial() {
    let db = MemoryDatabase::new();
    let provider = Arc::new(MemoryKvProvider::new(db.clone()));
    let audit = MemoryAuditLog::shared();
    let mut runtime = AdminRuntime::new(PermissionPolicy::new()).with_audit(audit.clone());
    runtime
        .register(DistributionModule::resource_definition(), provider)
        .expect("register");

    let allowed = AdminPrincipal::new(
        "ops",
        [
            "distribution.plan.access",
            "distribution.plan.create",
            "distribution.plan.delete",
        ],
    )
    .with_entry("admin")
    .with_attrs(AttrMap::new().set("data_scope", "all"));
    runtime
        .create(
            &allowed,
            RESOURCE_ID,
            Record {
                id: RecordId::new("a1"),
                data: json!({
                    "id": "a1",
                    "idempotency_key": "manual:o1",
                    "order_id": "o1",
                    "total_cents": 5000,
                    "commission_bps": 1000,
                    "buyer_id": "buyer-1",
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
    assert_eq!(page.items[0].id.0, "a1");

    let denied = AdminPrincipal::new("stranger", ["orders.access"]);
    let err = runtime
        .list(&denied, UserQuery::new(RESOURCE_ID))
        .await
        .expect_err("authz");
    assert!(matches!(err, AdminError::Forbidden(_)), "{err:?}");

    let entries = audit.list_recent(10).await;
    assert!(
        entries
            .iter()
            .any(|e| e.action == "create" && e.resource_id == RESOURCE_ID),
        "expected create audit: {entries:?}"
    );
}

#[tokio::test]
async fn accrue_dual_writes_distribution_accrual() {
    let db = Arc::new(RecordingExec::new());
    let module = DistributionModule::memory().with_db(db.clone() as Arc<dyn Executor>);
    let svc = module.service();
    let contributions = module.contribute().expect("contributions");
    let accrue = contributions
        .capabilities
        .iter()
        .flat_map(|entry| entry.entries())
        .find(|e| e.binding.descriptor().id.as_str() == "distribution.accrue")
        .expect("accrue binding");

    let identity = Identity {
        user_id: Some("u1".into()),
        ..Default::default()
    };
    let ctx = CapabilityInvokeContext {
        identity,
        tenant: forge_contracts::capability::TenantScope::SingleTenant,
        trace_id: Some("t".into()),
        idempotency_key: Some("order:pg-1".into()),
        run_id: None,
        tool_call_key: None,
    };
    let out = accrue
        .binding
        .invoker()
        .invoke(
            ctx,
            json!({
                "order_id": "pg-1",
                "total_cents": 12_000,
                "buyer_id": "buyer-x"
            }),
        )
        .await
        .expect("invoke");
    assert!(out.get("accrual_id").and_then(|v| v.as_str()).is_some());
    let inserts = db.inserts.lock().expect("poison");
    assert_eq!(inserts.len(), 1, "expected one PG insert");
    assert!(inserts[0].sql.contains("distribution_accrual"));
    assert_eq!(svc.accrual_count(), 1);
}

#[test]
fn distribution_plan_declares_tenant_id() {
    let spec = DistributionModule::resource_definition();
    assert!(
        spec.fields.iter().any(|f| f.key == "tenant_id"),
        "{} must declare tenant_id for FORGE_TENANT_MODE=required",
        spec.id
    );
}

#[test]
fn accrue_outbox_carries_module_context_tenant() {
    use forge_kernel::core::{IdempotencyKey, TenantId};
    use forge_module_distribution::api::DistributionService;

    let svc = MemoryDistributionService::new();
    let mut ctx = test_user_ctx();
    ctx.tenant = Some(TenantId::new("acme").unwrap());
    let key = IdempotencyKey::new("order:tenant-outbox").unwrap();
    svc.accrue(&ctx, &key, "ord-t", 5_000).expect("accrue");
    let events = svc.outbox_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].tenant_id.as_deref(), Some("acme"));
    assert_eq!(events[0].order_id, "ord-t");
}

#[test]
fn catalog_module_id_stable() {
    assert_eq!(MODULE_ID, "forge.module.distribution");
    assert_eq!(
        DistributionModule::catalog_descriptor().id.as_str(),
        MODULE_ID
    );
}
