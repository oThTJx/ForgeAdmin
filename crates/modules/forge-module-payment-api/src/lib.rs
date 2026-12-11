//! Stable cross-module payment contracts. Provider SDK types never enter this
//! crate.

mod error;
mod types;

mod adapter;
mod service;

pub use adapter::{
    AdapterCapabilities, NotificationContext, PaymentAdapter, PaymentAdapterRegistry, PaymentClose,
    PaymentContext, PaymentNotificationVerifier, PaymentNotificationVerifierRegistry,
    PaymentOrderRequest, PaymentOrderResult, PaymentProviderFactory,
    PaymentProviderFactoryRegistry, PaymentProviderRuntime, PaymentQuery, PaymentQueryResult,
    PaymentRefundNotificationVerifier, RawNotification, RefundQuery, RefundRequest, RefundResult,
    VerifiedNotification, VerifiedRefundNotification, VerifiedSettlement,
};
pub use error::{PaymentError, PaymentFuture};
pub use service::{
    CreateRefundInput, OperatorRefundOutcome, PayableResolver, PayableResolverRegistry,
    PaymentOperatorService, PaymentRefundView, PaymentService, PaymentSettlementSink,
    SettlementOutcome, SettlementSinkRegistry,
};
pub use types::{
    AppParams, ClientContext, ClientType, CreatePaymentInput, JsapiParams, PayableRef,
    PayableSnapshot, PayerCredential, PaymentAction, PaymentAttemptDetail, PaymentAttemptId,
    PaymentAttemptStatus, PaymentAttemptView, PaymentBindingId, PaymentConfigVerificationState,
    PaymentMethodId, PaymentMethodView, PaymentNotificationId, PaymentNotificationStatus,
    PaymentPayerAuth, PaymentPrincipal, PaymentRefundDetail, PaymentRefundId, PaymentRefundStatus,
    PaymentResult, PaymentScene, PaymentStatus, PAYMENT_ATTEMPT_TTL_SECS,
    PAYMENT_ORDER_NOT_FOUND_GRACE_SECS,
};
