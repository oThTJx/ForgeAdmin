use std::future::Future;
use std::pin::Pin;
use thiserror::Error;

pub type PaymentFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PaymentError>> + Send + 'a>>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PaymentError {
    #[error("payment invalid request: {0}")]
    InvalidRequest(String),
    #[error("payment unsupported scene: {0}")]
    UnsupportedScene(String),
    #[error("payment unsupported capability: {0}")]
    UnsupportedCapability(String),
    #[error("payment duplicate adapter: {0}")]
    DuplicateAdapter(String),
    #[error("payment duplicate notification verifier: {0}")]
    DuplicateNotificationVerifier(String),
    #[error("payment duplicate provider factory: {0}")]
    DuplicateProviderFactory(String),
    #[error("payment unauthorized: {0}")]
    Unauthorized(String),
    #[error("payment forbidden: {0}")]
    Forbidden(String),
    #[error("payment not found")]
    NotFound,
    #[error("payment conflict: {0}")]
    Conflict(String),
    #[error("payment configuration invalid: {0}")]
    PaymentConfigInvalid(String),
    #[error("payment configuration unavailable: {0}")]
    PaymentConfigUnavailable(String),
    #[error("payment signature invalid: {0}")]
    SignatureInvalid(String),
    #[error("payment amount mismatch: {0}")]
    AmountMismatch(String),
    #[error("payment merchant mismatch: {0}")]
    MerchantMismatch(String),
    #[error("payment provider rejected: {0}")]
    ProviderRejected(String),
    #[error("payment provider unavailable: {0}")]
    ProviderUnavailable(String),
    #[error("payment outcome unknown: {0}")]
    TimeoutUnknown(String),
    #[error("payment order not found: {0}")]
    OrderNotFound(String),
    #[error("payment rate limited: {0}")]
    RateLimited(String),
    #[error("payment unavailable: {0}")]
    Unavailable(String),
    #[error("payment internal error: {0}")]
    Internal(String),
}

impl PaymentError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "PAYMENT_INVALID_REQUEST",
            Self::UnsupportedScene(_) => "PAYMENT_UNSUPPORTED_SCENE",
            Self::UnsupportedCapability(_) => "PAYMENT_UNSUPPORTED_CAPABILITY",
            Self::DuplicateAdapter(_) => "PAYMENT_DUPLICATE_ADAPTER",
            Self::DuplicateNotificationVerifier(_) => "PAYMENT_DUPLICATE_NOTIFICATION_VERIFIER",
            Self::DuplicateProviderFactory(_) => "PAYMENT_DUPLICATE_PROVIDER_FACTORY",
            Self::Unauthorized(_) => "PAYMENT_UNAUTHORIZED",
            Self::Forbidden(_) => "PAYMENT_FORBIDDEN",
            Self::NotFound => "PAYMENT_NOT_FOUND",
            Self::Conflict(_) => "PAYMENT_CONFLICT",
            Self::PaymentConfigInvalid(_) => "PAYMENT_CONFIG_INVALID",
            Self::PaymentConfigUnavailable(_) => "PAYMENT_CONFIG_UNAVAILABLE",
            Self::SignatureInvalid(_) => "PAYMENT_SIGNATURE_INVALID",
            Self::AmountMismatch(_) => "PAYMENT_AMOUNT_MISMATCH",
            Self::MerchantMismatch(_) => "PAYMENT_MERCHANT_MISMATCH",
            Self::ProviderRejected(_) => "PAYMENT_PROVIDER_REJECTED",
            Self::ProviderUnavailable(_) => "PAYMENT_PROVIDER_UNAVAILABLE",
            Self::TimeoutUnknown(_) => "PAYMENT_TIMEOUT_UNKNOWN",
            Self::OrderNotFound(_) => "PAYMENT_ORDER_NOT_FOUND",
            Self::RateLimited(_) => "PAYMENT_RATE_LIMITED",
            Self::Unavailable(_) => "PAYMENT_UNAVAILABLE",
            Self::Internal(_) => "PAYMENT_INTERNAL",
        }
    }
}
