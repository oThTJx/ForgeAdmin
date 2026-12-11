//! Order status state machine: draft → paid / cancelled; paid → cancelled.

use forge_admin_runtime::{
    ActionContext, ActionFuture, ActionHandler, ActionOutcome, AdminError, AdminRuntime,
    PermissionPolicy,
};
use forge_data::{Executor, Statement, Value};
use serde_json::json;
use std::sync::Arc;

pub const STATUS_HISTORY_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS orders_status_history (
    id TEXT PRIMARY KEY,
    order_id TEXT NOT NULL,
    from_status TEXT,
    to_status TEXT NOT NULL,
    actor_user_id TEXT,
    reason TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_orders_status_history_order
    ON orders_status_history (order_id, created_at DESC);
"#;

/// Returns Ok(new_status) when the transition is legal.
pub fn transition(from: &str, to: &str) -> Result<(), AdminError> {
    let ok = matches!(
        (from, to),
        ("draft", "paid") | ("draft", "cancelled") | ("paid", "cancelled")
    );
    if ok {
        Ok(())
    } else {
        Err(AdminError::Conflict(format!(
            "illegal order status transition: {from} → {to}"
        )))
    }
}

fn status_of(record: &forge_admin_runtime::Record) -> String {
    record
        .data
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("draft")
        .to_string()
}

async fn apply_status(
    db: &dyn Executor,
    tenant_id: &str,
    order_id: &str,
    from: &str,
    to: &str,
    actor: Option<&str>,
    reason: &str,
) -> Result<u64, AdminError> {
    transition(from, to)?;
    let result = db
        .execute(Statement::new(
            "UPDATE orders
             SET status = $2, version = version + 1
             WHERE id = $1 AND status = $3 AND tenant_id = $4 AND deleted = false",
            vec![
                Value::String(order_id.to_string()),
                Value::String(to.to_string()),
                Value::String(from.to_string()),
                Value::String(tenant_id.to_string()),
            ],
        ))
        .await
        .map_err(|e| AdminError::Message(e.to_string()))?;
    if result.rows_affected == 0 {
        return Err(AdminError::Conflict(format!(
            "order `{order_id}` status changed concurrently (expected {from})"
        )));
    }
    let hist_id = uuid::Uuid::new_v4().to_string();
    db.execute(Statement::new(
        "INSERT INTO orders_status_history (id, order_id, from_status, to_status, actor_user_id, reason)
         VALUES ($1, $2, $3, $4, $5, $6)",
        vec![
            Value::String(hist_id),
            Value::String(order_id.to_string()),
            Value::String(from.to_string()),
            Value::String(to.to_string()),
            match actor {
                Some(a) => Value::String(a.to_string()),
                None => Value::Null,
            },
            Value::String(reason.to_string()),
        ],
    ))
    .await
    .map_err(|e| AdminError::Message(e.to_string()))?;
    Ok(result.rows_affected)
}

/// Used by payment.settled job (actor = payment system).
pub async fn mark_paid_from_payment(
    db: &dyn Executor,
    tenant_id: &str,
    order_id: &str,
) -> Result<u64, String> {
    // Read current status.
    let row = db
        .fetch_one(Statement::new(
            "SELECT status FROM orders WHERE id = $1 AND tenant_id = $2 AND deleted = false",
            vec![
                Value::String(order_id.to_string()),
                Value::String(tenant_id.to_string()),
            ],
        ))
        .await
        .map_err(|e| e.to_string())?;
    let Some(row) = row else {
        return Ok(0);
    };
    let from = row
        .get("status")
        .and_then(|v| match v {
            Value::String(s) => Some(s.as_str()),
            _ => None,
        })
        .unwrap_or("draft");
    if from == "paid" {
        return Ok(0);
    }
    match apply_status(
        db,
        tenant_id,
        order_id,
        from,
        "paid",
        None,
        "payment.settled",
    )
    .await
    {
        Ok(updated) => Ok(updated),
        // Concurrent status change: caller re-reads and decides Applied vs Conflict.
        Err(AdminError::Conflict(_)) => Ok(0),
        Err(error) => Err(error.to_string()),
    }
}

pub struct MarkPaidAction {
    db: Arc<dyn Executor>,
}

impl MarkPaidAction {
    pub fn new(db: Arc<dyn Executor>) -> Self {
        Self { db }
    }
}

impl ActionHandler for MarkPaidAction {
    fn invoke<'a>(&'a self, ctx: ActionContext<'a>) -> ActionFuture<'a, ActionOutcome> {
        Box::pin(async move {
            let record = ctx.record.ok_or(AdminError::RecordNotFound)?;
            let tenant_id = record
                .data
                .get("tenant_id")
                .and_then(|value| value.as_str())
                .ok_or_else(|| AdminError::Message("order tenant_id missing".into()))?;
            let from = status_of(record);
            apply_status(
                self.db.as_ref(),
                tenant_id,
                &record.id.0,
                &from,
                "paid",
                ctx.principal.user_id(),
                "admin.mark_paid",
            )
            .await?;
            let mut after = record.data.clone();
            after["status"] = json!("paid");
            Ok(ActionOutcome::new(json!({ "status": "paid" })).with_after(after))
        })
    }
}

pub struct CancelAction {
    db: Arc<dyn Executor>,
}

impl CancelAction {
    pub fn new(db: Arc<dyn Executor>) -> Self {
        Self { db }
    }
}

impl ActionHandler for CancelAction {
    fn invoke<'a>(&'a self, ctx: ActionContext<'a>) -> ActionFuture<'a, ActionOutcome> {
        Box::pin(async move {
            let record = ctx.record.ok_or(AdminError::RecordNotFound)?;
            let tenant_id = record
                .data
                .get("tenant_id")
                .and_then(|value| value.as_str())
                .ok_or_else(|| AdminError::Message("order tenant_id missing".into()))?;
            let from = status_of(record);
            apply_status(
                self.db.as_ref(),
                tenant_id,
                &record.id.0,
                &from,
                "cancelled",
                ctx.principal.user_id(),
                "admin.cancel",
            )
            .await?;
            let mut after = record.data.clone();
            after["status"] = json!("cancelled");
            Ok(ActionOutcome::new(json!({ "status": "cancelled" })).with_after(after))
        })
    }
}

/// Register mark_paid / cancel handlers on the host AdminRuntime.
pub fn register_lifecycle_actions(
    admin: &mut AdminRuntime<PermissionPolicy>,
    db: Arc<dyn Executor>,
) {
    admin.register_action(
        "orders",
        "mark_paid",
        Arc::new(MarkPaidAction::new(db.clone())),
    );
    admin.register_action("orders", "cancel", Arc::new(CancelAction::new(db)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_transitions() {
        assert!(transition("draft", "paid").is_ok());
        assert!(transition("draft", "cancelled").is_ok());
        assert!(transition("paid", "cancelled").is_ok());
    }

    #[test]
    fn illegal_transitions_conflict() {
        assert!(matches!(
            transition("paid", "draft"),
            Err(AdminError::Conflict(_))
        ));
        assert!(matches!(
            transition("cancelled", "paid"),
            Err(AdminError::Conflict(_))
        ));
        assert!(matches!(
            transition("draft", "draft"),
            Err(AdminError::Conflict(_))
        ));
    }
}
