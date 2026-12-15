//! Mall contract surface. Other modules may depend on this crate only.
//!
//! Business payloads deliberately carry **no** tenant field: the outbox
//! envelope / job context is the single tenant authority (ADR-031).

use serde::{Deserialize, Serialize};

pub const MODULE_ID: &str = "forge.module.mall";
pub const EVENT_ORDER_SETTLED_V1: &str = "commerce.order.settled";
pub const EVENT_ORDER_REFUNDED_V1: &str = "commerce.order.refunded";
pub const SOURCE_MALL: &str = "mall";

/// One paid order line as published to downstream consumers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderLineV1 {
    pub product_id: String,
    pub sku_id: String,
    pub quantity: i64,
    pub line_paid_cents: i64,
}

/// `commerce.order.settled` v1 payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderSettledV1 {
    pub order_id: String,
    pub buyer_id: String,
    pub paid_cents: i64,
    pub currency: String,
    pub source: String,
    #[serde(default)]
    pub lines: Vec<OrderLineV1>,
}

impl OrderSettledV1 {
    pub fn new(
        order_id: impl Into<String>,
        buyer_id: impl Into<String>,
        paid_cents: i64,
        currency: impl Into<String>,
        lines: Vec<OrderLineV1>,
    ) -> Self {
        Self {
            order_id: order_id.into(),
            buyer_id: buyer_id.into(),
            paid_cents,
            currency: currency.into(),
            source: SOURCE_MALL.into(),
            lines,
        }
    }
}

/// `commerce.order.refunded` v1 payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderRefundedV1 {
    pub order_id: String,
    pub buyer_id: String,
    pub refund_cents: i64,
    pub currency: String,
    pub source: String,
}

impl OrderRefundedV1 {
    pub fn new(
        order_id: impl Into<String>,
        buyer_id: impl Into<String>,
        refund_cents: i64,
        currency: impl Into<String>,
    ) -> Self {
        Self {
            order_id: order_id.into(),
            buyer_id: buyer_id.into(),
            refund_cents,
            currency: currency.into(),
            source: SOURCE_MALL.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settled_payload_has_no_tenant_field() {
        let event = OrderSettledV1::new("o1", "b1", 100, "CNY", vec![]);
        let json = serde_json::to_value(event).unwrap();
        assert!(json.get("tenant_id").is_none());
        assert!(json.get("tenant").is_none());
        assert_eq!(json["source"], SOURCE_MALL);
    }

    #[test]
    fn refunded_round_trips() {
        let event = OrderRefundedV1::new("o1", "b1", 50, "CNY");
        let json = serde_json::to_string(&event).unwrap();
        let back: OrderRefundedV1 = serde_json::from_str(&json).unwrap();
        assert_eq!(back, event);
    }
}
