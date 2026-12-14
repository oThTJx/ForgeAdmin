//! Payment module bridge: mall orders as payables and settlement targets.

use async_trait::async_trait;
use forge_module_payment_api::{
    CreateRefundInput, PayableResolver, PayableSnapshot, PaymentAttemptId, PaymentError,
    PaymentFuture, PaymentOperatorService, PaymentPrincipal, PaymentSettlementSink,
    SettlementOutcome, VerifiedSettlement,
};
use std::sync::Arc;

use crate::commerce::{CommerceError, CommerceStore, PaidOrder, RefundGateway};

pub struct MallPayableResolver {
    store: Arc<dyn CommerceStore>,
}

impl MallPayableResolver {
    pub fn new(store: Arc<dyn CommerceStore>) -> Self {
        Self { store }
    }
}

impl PayableResolver for MallPayableResolver {
    fn source(&self) -> &str {
        "mall"
    }

    fn resolve<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        payable_id: &'a str,
    ) -> PaymentFuture<'a, PayableSnapshot> {
        Box::pin(async move {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_millis() as u64)
                .unwrap_or(0);
            let _ = self
                .store
                .expire_pending_orders(now.saturating_sub(crate::commerce::ORDER_PAYMENT_TTL_MS))
                .await;
            let view = self
                .store
                .get_order(payable_id)
                .await
                .map_err(|error| PaymentError::Internal(error.to_string()))?
                .ok_or(PaymentError::NotFound)?;
            if view.order.tenant_id.as_deref() != Some(principal.tenant_id.as_str())
                || view.order.buyer_id != principal.payer_id
            {
                return Err(PaymentError::NotFound);
            }
            let mut snapshot = PayableSnapshot::new(
                "mall",
                payable_id,
                view.order.payable_cents,
                &view.order.currency,
                view.order.status == "pending_payment" && view.order.payment_status == "unpaid",
            )?;
            snapshot.owner_id = Some(view.order.buyer_id);
            Ok(snapshot)
        })
    }
}

pub struct MallSettlementSink {
    store: Arc<dyn CommerceStore>,
    distribution: Option<Arc<dyn forge_module_distribution_api::MemberDistributionService>>,
}

impl MallSettlementSink {
    pub fn new(store: Arc<dyn CommerceStore>) -> Self {
        Self {
            store,
            distribution: None,
        }
    }

    pub fn with_distribution(
        mut self,
        distribution: Arc<dyn forge_module_distribution_api::MemberDistributionService>,
    ) -> Self {
        self.distribution = Some(distribution);
        self
    }
}

impl PaymentSettlementSink for MallSettlementSink {
    fn source(&self) -> &str {
        "mall"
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
            let view = self
                .store
                .get_order(&event.payable_id)
                .await
                .map_err(|error| PaymentError::Internal(error.to_string()))?
                .ok_or(PaymentError::NotFound)?;
            if view.order.tenant_id.as_deref() != Some(event.tenant_id.as_str()) {
                return Err(PaymentError::NotFound);
            }
            if view.order.status == "paid" || view.order.payment_status != "unpaid" {
                return Ok(SettlementOutcome::AlreadyApplied);
            }
            if view.order.status != "pending_payment" {
                return Err(PaymentError::Conflict(format!(
                    "mall order `{}` is not payable in status `{}`",
                    event.payable_id, view.order.status
                )));
            }
            if event.notification.amount_minor != view.order.payable_cents
                || event.notification.currency != view.order.currency
            {
                return Err(PaymentError::AmountMismatch(
                    "settlement amount does not match mall order".into(),
                ));
            }
            let result = self
                .store
                .mark_paid(PaidOrder {
                    order_id: event.payable_id.clone(),
                    provider: "payment_gateway".into(),
                    channel: None,
                    external_no: Some(event.notification.provider_trade_no.clone()),
                    gateway_attempt_id: Some(event.attempt_id.as_str().to_string()),
                    amount_cents: event.notification.amount_minor,
                    actor: None,
                })
                .await;
            match result {
                Ok(view) => {
                    if let (Some(distribution), Some(tenant)) =
                        (self.distribution.as_ref(), view.order.tenant_id.as_deref())
                    {
                        distribution
                            .on_paid(
                                tenant,
                                &view.order.buyer_id,
                                "mall",
                                &view.order.id,
                                view.order.paid_cents,
                            )
                            .await
                            .map_err(|error| {
                                PaymentError::Internal(format!(
                                    "distribution accrual failed: {error}"
                                ))
                            })?;
                    }
                    Ok(SettlementOutcome::Applied)
                }
                Err(CommerceError::Conflict(_)) => {
                    let latest = self
                        .store
                        .get_order(&event.payable_id)
                        .await
                        .map_err(|error| PaymentError::Internal(error.to_string()))?
                        .ok_or(PaymentError::NotFound)?;
                    if latest.order.status == "paid" {
                        if let (Some(distribution), Some(tenant)) = (
                            self.distribution.as_ref(),
                            latest.order.tenant_id.as_deref(),
                        ) {
                            distribution
                                .on_paid(
                                    tenant,
                                    &latest.order.buyer_id,
                                    "mall",
                                    &latest.order.id,
                                    latest.order.paid_cents,
                                )
                                .await
                                .map_err(|error| {
                                    PaymentError::Internal(format!(
                                        "distribution accrual failed: {error}"
                                    ))
                                })?;
                        }
                        Ok(SettlementOutcome::AlreadyApplied)
                    } else {
                        Err(PaymentError::Conflict(format!(
                            "mall order `{}` settlement conflict in status `{}`",
                            event.payable_id, latest.order.status
                        )))
                    }
                }
                Err(error) => Err(PaymentError::Internal(error.to_string())),
            }
        })
    }
}

pub struct MallPaymentRefundGateway {
    operator: Arc<dyn PaymentOperatorService>,
}

impl MallPaymentRefundGateway {
    pub fn new(operator: Arc<dyn PaymentOperatorService>) -> Self {
        Self { operator }
    }
}

#[async_trait]
impl RefundGateway for MallPaymentRefundGateway {
    async fn refund(
        &self,
        tenant_id: &str,
        attempt_id: &str,
        amount_cents: i64,
        idempotency_key: &str,
        reason: Option<&str>,
    ) -> Result<(), String> {
        let attempt_id = PaymentAttemptId::parse(attempt_id).map_err(|e| e.to_string())?;
        self.operator
            .refund_as_operator(
                tenant_id,
                CreateRefundInput {
                    attempt_id,
                    amount_minor: amount_cents,
                    idempotency_key: idempotency_key.to_string(),
                    reason: reason.map(str::to_string),
                },
            )
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::{
        CheckoutLine, CheckoutRequest, CommerceStore, MemoryCommerceStore, Product, Sku,
    };
    use forge_module_payment_api::{PaymentAttemptId, VerifiedNotification};
    use serde_json::json;

    async fn store_with_order() -> (Arc<dyn CommerceStore>, String) {
        let store = MemoryCommerceStore::shared();
        store.ensure_defaults().await.unwrap();
        let now = 1_700_000_000_000u64;
        store
            .upsert_product(
                Product {
                    id: "p1".into(),
                    merchant_id: "default".into(),
                    brand_id: None,
                    freight_template_id: None,
                    category_id: None,
                    title: "Demo".into(),
                    subtitle: None,
                    description: None,
                    images: Vec::new(),
                    status: "on_sale".into(),
                    sort: 0,
                    sales: 0,
                    tax_bps: 0,
                    tenant_id: None,
                    deleted: false,
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
                vec![Sku {
                    id: "s1".into(),
                    product_id: "p1".into(),
                    merchant_id: "default".into(),
                    code: "DEMO".into(),
                    spec: json!({}),
                    price_cents: 1000,
                    compare_at_cents: None,
                    cost_cents: None,
                    stock: 5,
                    reserved: 0,
                    status: "active".into(),
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                }],
                "test",
            )
            .await
            .unwrap();
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-pay".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: "s1".into(),
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap()
            .remove(0);
        (store, order.order.id)
    }

    fn settlement(order_id: &str) -> VerifiedSettlement {
        VerifiedSettlement {
            tenant_id: "t1".into(),
            source: "mall".into(),
            payable_id: order_id.into(),
            attempt_id: PaymentAttemptId::new("pay_attempt"),
            notification: VerifiedNotification {
                provider_event_id: "evt".into(),
                provider_trade_no: "trade".into(),
                out_trade_no: order_id.into(),
                merchant_id: "mch".into(),
                app_id: "app".into(),
                seller_id: None,
                amount_minor: 1000,
                currency: "CNY".into(),
                trade_state: "SUCCESS".into(),
                succeeded: true,
            },
        }
    }

    #[tokio::test]
    async fn order_is_payable_and_settles_once() {
        let (store, order_id) = store_with_order().await;
        let principal = PaymentPrincipal {
            tenant_id: "t1".into(),
            payer_id: "buyer".into(),
        };
        let resolver = MallPayableResolver::new(store.clone());
        let snapshot = resolver.resolve(&principal, &order_id).await.unwrap();
        assert!(snapshot.payable);
        assert_eq!(snapshot.amount_minor, 1000);

        let sink = MallSettlementSink::new(store.clone());
        assert_eq!(
            sink.payment_settled(settlement(&order_id)).await.unwrap(),
            SettlementOutcome::Applied
        );
        assert_eq!(
            sink.payment_settled(settlement(&order_id)).await.unwrap(),
            SettlementOutcome::AlreadyApplied
        );
        let view = store.get_order(&order_id).await.unwrap().unwrap();
        assert_eq!(view.order.status, "paid");
        assert_eq!(
            view.payments[0].gateway_attempt_id.as_deref(),
            Some("pay_attempt")
        );
    }

    #[tokio::test]
    async fn foreign_payer_or_amount_mismatch_is_rejected() {
        let (store, order_id) = store_with_order().await;
        let resolver = MallPayableResolver::new(store.clone());
        let foreign = PaymentPrincipal {
            tenant_id: "t2".into(),
            payer_id: "buyer".into(),
        };
        assert!(resolver.resolve(&foreign, &order_id).await.is_err());

        let sink = MallSettlementSink::new(store);
        let mut event = settlement(&order_id);
        event.notification.amount_minor = 999;
        assert!(matches!(
            sink.payment_settled(event).await,
            Err(PaymentError::AmountMismatch(_))
        ));
    }
}
