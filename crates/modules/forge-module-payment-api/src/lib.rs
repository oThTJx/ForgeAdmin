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
    RawNotification, RefundQuery, RefundRequest, RefundResult, VerifiedNotification,
    VerifiedSettlement,
};
pub use error::{PaymentError, PaymentFuture};
pub use service::{
    CreateRefundInput, PayableResolver, PayableResolverRegistry, PaymentRefundView, PaymentService,
    PaymentSettlementSink, SettlementOutcome, SettlementSinkRegistry,
};
pub use types::{
    AppParams, ClientContext, ClientType, CreatePaymentInput, JsapiParams, PayableRef,
    PayableSnapshot, PayerCredential, PaymentAction, PaymentAttemptId, PaymentAttemptStatus,
    PaymentAttemptView, PaymentBindingId, PaymentConfigVerificationState, PaymentMethodId,
    PaymentMethodView,
    PaymentNotificationId, PaymentNotificationStatus, PaymentPayerAuth, PaymentPrincipal,
    PaymentRefundId, PaymentRefundStatus, PaymentResult, PaymentScene, PaymentStatus,
};
