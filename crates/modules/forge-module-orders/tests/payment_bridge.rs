use forge_data::{DataResult, ExecutionResult, Executor, Row, Statement, Value};
use forge_module_orders::payment_bridge::{OrdersPayableResolver, OrdersSettlementSink};
use forge_module_payment_api::{
    PayableResolver, PaymentAttemptId, PaymentPrincipal, PaymentSettlementSink, SettlementOutcome,
    VerifiedNotification, VerifiedSettlement,
};
use std::sync::Arc;
use std::sync::Mutex;
use std::{future::Future, pin::Pin};

async fn fixture_db(amount_minor: Option<i64>) -> Arc<dyn Executor> {
    Arc::new(OrderDb {
        amount_minor,
        status: Mutex::new("draft".into()),
    })
}

struct OrderDb {
    amount_minor: Option<i64>,
    status: Mutex<String>,
}

impl Executor for OrderDb {
    fn execute<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<ExecutionResult>> + Send + 'a>> {
        Box::pin(async move {
            if statement.sql.starts_with("UPDATE orders") {
                *self.status.lock().unwrap() = "paid".into();
                return Ok(ExecutionResult { rows_affected: 1 });
            }
            if statement
                .sql
                .starts_with("INSERT INTO orders_status_history")
            {
                return Ok(ExecutionResult { rows_affected: 1 });
            }
            Err(forge_data::DataError::Message(format!(
                "unsupported execute: {}",
                statement.sql
            )))
        })
    }

    fn fetch_one<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Option<Row>>> + Send + 'a>> {
        Box::pin(async move {
            if !statement.sql.contains("FROM orders") {
                return Ok(None);
            }
            let id = match statement.parameters.first() {
                Some(Value::String(value)) => value,
                _ => return Ok(None),
            };
            let tenant_matches = statement
                .parameters
                .get(1)
                .map(|value| matches!(value, Value::String(tenant) if tenant == "acme"))
                .unwrap_or(true);
            if id != "o1" || !tenant_matches {
                return Ok(None);
            }
            let mut row = Row::default();
            row.insert("id", Value::String("o1".into()));
            row.insert("owner_id", Value::String("member-a".into()));
            row.insert("tenant_id", Value::String("acme".into()));
            row.insert("status", Value::String(self.status.lock().unwrap().clone()));
            row.insert("deleted", Value::Bool(false));
            row.insert(
                "amount_minor",
                self.amount_minor.map(Value::I64).unwrap_or(Value::Null),
            );
            row.insert("currency", Value::String("CNY".into()));
            Ok(Some(row))
        })
    }

    fn fetch_all<'a>(
        &'a self,
        _statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn principal() -> PaymentPrincipal {
    PaymentPrincipal {
        tenant_id: "acme".into(),
        payer_id: "member-a".into(),
    }
}

fn settlement(amount_minor: i64) -> VerifiedSettlement {
    VerifiedSettlement {
        tenant_id: "acme".into(),
        notification: VerifiedNotification {
            provider_event_id: "evt-1".into(),
            provider_trade_no: "wx-1".into(),
            out_trade_no: "pay-1".into(),
            merchant_id: "mch-1".into(),
            app_id: "wx-app".into(),
            seller_id: None,
            amount_minor,
            currency: "CNY".into(),
            trade_state: "SUCCESS".into(),
            succeeded: true,
        },
        source: "orders".into(),
        payable_id: "o1".into(),
        attempt_id: PaymentAttemptId::new("attempt-1"),
    }
}

#[tokio::test]
async fn order_without_amount_cannot_be_paid() {
    let resolver = OrdersPayableResolver::new(fixture_db(None).await);
    let err = resolver.resolve(&principal(), "o1").await.unwrap_err();
    assert_eq!(err.code(), "PAYMENT_INVALID_REQUEST");
}

#[tokio::test]
async fn duplicate_settlement_is_acknowledged_once() {
    let sink = OrdersSettlementSink::new(fixture_db(Some(100)).await);
    let first = sink.payment_settled(settlement(100)).await.unwrap();
    let second = sink.payment_settled(settlement(100)).await.unwrap();
    assert_eq!(first, SettlementOutcome::Applied);
    assert_eq!(second, SettlementOutcome::AlreadyApplied);
}

struct ConflictDb {
    amount_minor: i64,
    fetch_count: Mutex<usize>,
}

impl Executor for ConflictDb {
    fn execute<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<ExecutionResult>> + Send + 'a>> {
        Box::pin(async move {
            if statement.sql.starts_with("UPDATE orders") {
                return Ok(ExecutionResult { rows_affected: 0 });
            }
            if statement
                .sql
                .starts_with("INSERT INTO orders_status_history")
            {
                return Ok(ExecutionResult { rows_affected: 1 });
            }
            Err(forge_data::DataError::Message(format!(
                "unsupported execute: {}",
                statement.sql
            )))
        })
    }

    fn fetch_one<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Option<Row>>> + Send + 'a>> {
        Box::pin(async move {
            if !statement.sql.contains("FROM orders") {
                return Ok(None);
            }
            let n = {
                let mut guard = self.fetch_count.lock().unwrap();
                *guard += 1;
                *guard
            };
            // 1: settlement pre-check, 2: mark_paid status read, 3+: post-update re-read.
            let status = if n >= 3 { "cancelled" } else { "draft" };
            let mut row = Row::default();
            row.insert("id", Value::String("o1".into()));
            row.insert("owner_id", Value::String("member-a".into()));
            row.insert("tenant_id", Value::String("acme".into()));
            row.insert("status", Value::String(status.into()));
            row.insert("deleted", Value::Bool(false));
            row.insert("amount_minor", Value::I64(self.amount_minor));
            row.insert("currency", Value::String("CNY".into()));
            Ok(Some(row))
        })
    }

    fn fetch_all<'a>(
        &'a self,
        _statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

#[tokio::test]
async fn zero_row_update_for_non_paid_order_is_conflict() {
    let sink = OrdersSettlementSink::new(Arc::new(ConflictDb {
        amount_minor: 100,
        fetch_count: Mutex::new(0),
    }));
    let err = sink.payment_settled(settlement(100)).await.unwrap_err();
    assert_eq!(err.code(), "PAYMENT_CONFLICT");
}
