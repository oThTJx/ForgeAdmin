//! Payment Module persistence and orchestration.

mod model;
mod schema;
mod service;
mod store;

pub use model::{
    PaymentAttemptRecord, PaymentBindingRecord, PaymentMethodRecord, PaymentNotificationRecord,
    PaymentRefundRecord,
};
pub use schema::payment_migration_fragments;
pub use service::{
    DefaultPaymentService, PaymentClock, PaymentIdGenerator, SystemPaymentClock,
    UuidPaymentIdGenerator,
};
#[cfg(feature = "postgres")]
pub use store::PgPaymentStore;
pub use store::{CreateAttemptResult, CreateNotificationResult, MemoryPaymentStore, PaymentStore};
