//! Stable cross-module payment contracts. Provider SDK types never enter this
//! crate.

mod error;
mod types;

pub use error::{PaymentError, PaymentFuture};
pub use types::{
    AppParams, ClientContext, ClientType, CreatePaymentInput, JsapiParams, PayableRef,
    PayableSnapshot, PayerCredential, PaymentAction, PaymentAttemptId, PaymentAttemptStatus,
    PaymentAttemptView, PaymentBindingId, PaymentMethodId, PaymentMethodView,
    PaymentNotificationId, PaymentNotificationStatus, PaymentPayerAuth, PaymentPrincipal,
    PaymentRefundId, PaymentRefundStatus, PaymentResult, PaymentScene, PaymentStatus,
};
