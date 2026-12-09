//! Host event names and constructors.

/// Order domain topics published through the transactional outbox.
pub const ORDERS_CREATED: &str = "orders.created";
pub const ORDERS_UPDATED: &str = "orders.updated";
pub const ORDERS_DELETED: &str = "orders.deleted";
pub const PAYMENT_SETTLED: &str = "payment.settled";

/// Default host topics subscribed by bundled listeners.
pub fn order_topics() -> &'static [&'static str] {
    &[ORDERS_CREATED, ORDERS_UPDATED, ORDERS_DELETED]
}
