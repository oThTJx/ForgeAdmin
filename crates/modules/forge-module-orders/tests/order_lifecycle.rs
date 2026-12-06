//! Task 23: order status transitions + action declarations.

use forge_admin_runtime::{
    ActionContext, ActionHandler, AdminError, AdminPrincipal, Record, RecordId,
};
use forge_data::{DataResult, ExecutionResult, Executor, Row, Statement};
use forge_module_orders::{order_status_transition, CancelAction, MarkPaidAction};
use serde_json::json;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

fn record(id: &str, status: &str) -> Record {
    Record {
        id: RecordId::new(id),
        data: json!({
            "id": id,
            "title": "t",
            "status": status,
            "deleted": false,
            "version": 1,
        }),
    }
}

struct NoopExec;

impl Executor for NoopExec {
    fn execute<'a>(
        &'a self,
        _statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<ExecutionResult>> + Send + 'a>> {
        Box::pin(async {
            Ok(ExecutionResult {
                rows_affected: 0,
            })
        })
    }
    fn fetch_one<'a>(
        &'a self,
        _statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Option<Row>>> + Send + 'a>> {
        Box::pin(async { Ok(None) })
    }
    fn fetch_all<'a>(
        &'a self,
        _statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>> {
        Box::pin(async { Ok(vec![]) })
    }
}

#[test]
fn legal_and_illegal_transitions() {
    assert!(order_status_transition("draft", "paid").is_ok());
    assert!(order_status_transition("draft", "cancelled").is_ok());
    assert!(order_status_transition("paid", "cancelled").is_ok());
    assert!(matches!(
        order_status_transition("paid", "draft"),
        Err(AdminError::Conflict(_))
    ));
    assert!(matches!(
        order_status_transition("cancelled", "paid"),
        Err(AdminError::Conflict(_))
    ));
}

#[test]
fn resource_declares_lifecycle_actions() {
    let spec = forge_module_orders::resource_definition();
    let mark = spec.actions.iter().find(|a| a.name == "mark_paid").unwrap();
    assert_eq!(mark.permission.as_deref(), Some("orders.mark_paid"));
    assert!(mark.require_audit);
    let cancel = spec.actions.iter().find(|a| a.name == "cancel").unwrap();
    assert_eq!(cancel.permission.as_deref(), Some("orders.cancel"));
    assert!(cancel.require_audit);
}

#[tokio::test]
async fn mark_paid_rejects_cancelled() {
    let action = MarkPaidAction::new(Arc::new(NoopExec));
    let principal = AdminPrincipal::new("admin", ["orders.mark_paid"]);
    let rec = record("o1", "cancelled");
    let err = action
        .invoke(ActionContext {
            principal: &principal,
            resource_id: "orders",
            action: "mark_paid",
            record: Some(&rec),
            records: vec![],
            input: json!({}),
            tx: None,
        })
        .await
        .unwrap_err();
    assert!(matches!(err, AdminError::Conflict(_)), "{err:?}");
}

#[tokio::test]
async fn cancel_rejects_already_cancelled() {
    let action = CancelAction::new(Arc::new(NoopExec));
    let principal = AdminPrincipal::new("admin", ["orders.cancel"]);
    let rec = record("o1", "cancelled");
    let err = action
        .invoke(ActionContext {
            principal: &principal,
            resource_id: "orders",
            action: "cancel",
            record: Some(&rec),
            records: vec![],
            input: json!({}),
            tx: None,
        })
        .await
        .unwrap_err();
    assert!(matches!(err, AdminError::Conflict(_)), "{err:?}");
}
