//! Mall order Admin actions (cancel).

use forge_admin_runtime::{
    ActionContext, ActionFuture, ActionHandler, ActionOutcome, AdminError, AdminRuntime,
    PermissionPolicy,
};
use forge_data::Executor;
use serde_json::json;
use std::sync::Arc;

pub struct CancelOrderAction {
    db: Arc<dyn Executor>,
}

impl CancelOrderAction {
    pub fn new(db: Arc<dyn Executor>) -> Self {
        Self { db }
    }
}

impl ActionHandler for CancelOrderAction {
    fn invoke<'a>(&'a self, ctx: ActionContext<'a>) -> ActionFuture<'a, ActionOutcome> {
        Box::pin(async move {
            let record = ctx.record.ok_or(AdminError::RecordNotFound)?;
            let status = record
                .data
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("open");
            if status != "open" {
                return Err(AdminError::Conflict(format!(
                    "cannot cancel order in status `{status}`"
                )));
            }
            crate::pg::cancel_order(&self.db, &record.id.0)
                .await
                .map_err(AdminError::Conflict)?;
            let mut after = record.data.clone();
            after["status"] = json!("cancelled");
            Ok(ActionOutcome::new(json!({ "status": "cancelled" })).with_after(after))
        })
    }
}

/// Register cancel handler on the host AdminRuntime.
pub fn register_actions(admin: &mut AdminRuntime<PermissionPolicy>, db: Arc<dyn Executor>) {
    admin.register_action(
        crate::RESOURCE_ID,
        "cancel",
        Arc::new(CancelOrderAction::new(db)),
    );
}
