use forge_data::{Executor, Statement, Value};
use forge_module_payment_api::{
    PayableResolver, PayableSnapshot, PaymentError, PaymentFuture, PaymentPrincipal,
    PaymentSettlementSink, SettlementOutcome, VerifiedSettlement,
};
use std::sync::Arc;

pub struct OrdersPayableResolver {
    db: Arc<dyn Executor>,
}

impl OrdersPayableResolver {
    pub fn new(db: Arc<dyn Executor>) -> Self {
        Self { db }
    }
}

impl PayableResolver for OrdersPayableResolver {
    fn source(&self) -> &str {
        "orders"
    }

    fn resolve<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        payable_id: &'a str,
    ) -> PaymentFuture<'a, PayableSnapshot> {
        Box::pin(async move {
            let row = self
                .db
                .fetch_one(Statement::new(
                    "SELECT owner_id, tenant_id, status, deleted, amount_minor, currency
                       FROM orders WHERE id = $1 AND tenant_id = $2",
                    vec![
                        Value::String(payable_id.to_string()),
                        Value::String(principal.tenant_id.clone()),
                    ],
                ))
                .await
                .map_err(|error| PaymentError::Internal(error.to_string()))?
                .ok_or(PaymentError::NotFound)?;
            if matches!(row.get("deleted"), Some(Value::Bool(true))) {
                return Err(PaymentError::NotFound);
            }
            if let Some(Value::String(owner_id)) = row.get("owner_id") {
                if owner_id != &principal.payer_id {
                    return Err(PaymentError::NotFound);
                }
            }
            let Some(Value::I64(amount_minor)) = row.get("amount_minor") else {
                return Err(PaymentError::InvalidRequest(
                    "order amount is not configured".into(),
                ));
            };
            let currency = row
                .get("currency")
                .and_then(|value| match value {
                    Value::String(value) => Some(value.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| "CNY".into());
            let status = row
                .get("status")
                .and_then(|value| match value {
                    Value::String(value) => Some(value.as_str()),
                    _ => None,
                })
                .unwrap_or("draft");
            let mut snapshot = PayableSnapshot::new(
                "orders",
                payable_id,
                *amount_minor,
                currency,
                status == "draft",
            )?;
            if let Some(Value::String(owner_id)) = row.get("owner_id") {
                snapshot.owner_id = Some(owner_id.clone());
            }
            Ok(snapshot)
        })
    }
}

pub struct OrdersSettlementSink {
    db: Arc<dyn Executor>,
}

impl OrdersSettlementSink {
    pub fn new(db: Arc<dyn Executor>) -> Self {
        Self { db }
    }
}

impl PaymentSettlementSink for OrdersSettlementSink {
    fn source(&self) -> &str {
        "orders"
    }

    fn payment_settled<'a>(
        &'a self,
        event: VerifiedSettlement,
    ) -> PaymentFuture<'a, SettlementOutcome> {
        Box::pin(async move {
            if !event.notification.succeeded {
                return Err(PaymentError::ProviderRejected(
                    "settlement notification is not successful".into(),
                ));
            }
            let row = self
                .db
                .fetch_one(Statement::new(
                    "SELECT status, deleted, amount_minor, currency
                       FROM orders WHERE id = $1 AND tenant_id = $2",
                    vec![
                        Value::String(event.payable_id.clone()),
                        Value::String(event.tenant_id.clone()),
                    ],
                ))
                .await
                .map_err(|error| PaymentError::Internal(error.to_string()))?
                .ok_or(PaymentError::NotFound)?;
            if matches!(row.get("deleted"), Some(Value::Bool(true))) {
                return Err(PaymentError::NotFound);
            }
            let status = row
                .get("status")
                .and_then(|value| match value {
                    Value::String(value) => Some(value.as_str()),
                    _ => None,
                })
                .unwrap_or_default();
            let Some(Value::I64(amount_minor)) = row.get("amount_minor") else {
                return Err(PaymentError::InvalidRequest(
                    "order amount is not configured".into(),
                ));
            };
            let currency = row
                .get("currency")
                .and_then(|value| match value {
                    Value::String(value) => Some(value.as_str()),
                    _ => None,
                })
                .unwrap_or("CNY");
            if *amount_minor != event.notification.amount_minor
                || currency != event.notification.currency
            {
                return Err(PaymentError::AmountMismatch(
                    "settlement amount does not match order".into(),
                ));
            }
            if status == "paid" {
                return Ok(SettlementOutcome::AlreadyApplied);
            }
            if status != "draft" {
                return Err(PaymentError::Conflict(format!(
                    "order `{}` is not payable in status `{status}`",
                    event.payable_id
                )));
            }
            let updated = crate::lifecycle::mark_paid_from_payment(
                self.db.as_ref(),
                &event.tenant_id,
                &event.payable_id,
            )
            .await
            .map_err(PaymentError::Internal)?;
            if updated > 0 {
                return Ok(SettlementOutcome::Applied);
            }
            let latest = self
                .db
                .fetch_one(Statement::new(
                    "SELECT status FROM orders WHERE id = $1 AND tenant_id = $2",
                    vec![
                        Value::String(event.payable_id.clone()),
                        Value::String(event.tenant_id.clone()),
                    ],
                ))
                .await
                .map_err(|error| PaymentError::Internal(error.to_string()))?
                .ok_or(PaymentError::NotFound)?;
            let latest_status = latest
                .get("status")
                .and_then(|value| match value {
                    Value::String(value) => Some(value.as_str()),
                    _ => None,
                })
                .unwrap_or_default();
            if latest_status == "paid" {
                return Ok(SettlementOutcome::AlreadyApplied);
            }
            tracing::error!(
                order_id = %event.payable_id,
                tenant_id = %event.tenant_id,
                status = latest_status,
                "payment settlement update matched zero rows for a non-paid order"
            );
            Err(PaymentError::Conflict(format!(
                "order `{}` settlement conflict in status `{latest_status}`",
                event.payable_id
            )))
        })
    }
}
