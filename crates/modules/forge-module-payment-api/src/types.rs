use crate::{PaymentError, PaymentFuture};
use forge_module_integrations_api::ProviderKey;
use serde::{Deserialize, Serialize};
use url::Url;

macro_rules! string_id {
    ($name:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn parse(value: impl Into<String>) -> Result<Self, PaymentError> {
                let value = value.into();
                if value.trim().is_empty() {
                    return Err(PaymentError::InvalidRequest(
                        concat!(stringify!($name), " must not be empty").into(),
                    ));
                }
                Ok(Self(value))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

string_id!(PaymentBindingId);
string_id!(PaymentMethodId);
string_id!(PaymentAttemptId);
string_id!(PaymentNotificationId);
string_id!(PaymentRefundId);

/// Bounded attempt lifetime in seconds (30 minutes).
pub const PAYMENT_ATTEMPT_TTL_SECS: u64 = 1_800;

/// Grace period before an `OrderNotFound` provider answer expires the attempt.
pub const PAYMENT_ORDER_NOT_FOUND_GRACE_SECS: u64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentScene {
    WechatNative,
    WechatJsapi,
    WechatMiniProgram,
    WechatApp,
    WechatH5,
    AlipayPage,
    AlipayWap,
    AlipayApp,
    AlipayMiniProgram,
}

impl PaymentScene {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WechatNative => "wechat_native",
            Self::WechatJsapi => "wechat_jsapi",
            Self::WechatMiniProgram => "wechat_mini_program",
            Self::WechatApp => "wechat_app",
            Self::WechatH5 => "wechat_h5",
            Self::AlipayPage => "alipay_page",
            Self::AlipayWap => "alipay_wap",
            Self::AlipayApp => "alipay_app",
            Self::AlipayMiniProgram => "alipay_mini_program",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, PaymentError> {
        match raw {
            "wechat_native" => Ok(Self::WechatNative),
            "wechat_jsapi" => Ok(Self::WechatJsapi),
            "wechat_mini_program" => Ok(Self::WechatMiniProgram),
            "wechat_app" => Ok(Self::WechatApp),
            "wechat_h5" => Ok(Self::WechatH5),
            "alipay_page" => Ok(Self::AlipayPage),
            "alipay_wap" => Ok(Self::AlipayWap),
            "alipay_app" => Ok(Self::AlipayApp),
            "alipay_mini_program" => Ok(Self::AlipayMiniProgram),
            other => Err(PaymentError::InvalidRequest(format!(
                "unknown payment scene `{other}`"
            ))),
        }
    }

    pub fn provider(self) -> ProviderKey {
        match self {
            Self::WechatNative
            | Self::WechatJsapi
            | Self::WechatMiniProgram
            | Self::WechatApp
            | Self::WechatH5 => ProviderKey::wechat(),
            Self::AlipayPage | Self::AlipayWap | Self::AlipayApp | Self::AlipayMiniProgram => {
                ProviderKey::alipay()
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentAttemptStatus {
    Created,
    Submitting,
    Pending,
    Unknown,
    Paid,
    Failed,
    Closed,
    Expired,
    Refunding,
    PartiallyRefunded,
    Refunded,
}

pub type PaymentStatus = PaymentAttemptStatus;

impl PaymentAttemptStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Submitting => "submitting",
            Self::Pending => "pending",
            Self::Unknown => "unknown",
            Self::Paid => "paid",
            Self::Failed => "failed",
            Self::Closed => "closed",
            Self::Expired => "expired",
            Self::Refunding => "refunding",
            Self::PartiallyRefunded => "partially_refunded",
            Self::Refunded => "refunded",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, PaymentError> {
        match raw {
            "created" => Ok(Self::Created),
            "submitting" => Ok(Self::Submitting),
            "pending" => Ok(Self::Pending),
            "unknown" => Ok(Self::Unknown),
            "paid" => Ok(Self::Paid),
            "failed" => Ok(Self::Failed),
            "closed" => Ok(Self::Closed),
            "expired" => Ok(Self::Expired),
            "refunding" => Ok(Self::Refunding),
            "partially_refunded" => Ok(Self::PartiallyRefunded),
            "refunded" => Ok(Self::Refunded),
            other => Err(PaymentError::InvalidRequest(format!(
                "unknown payment status `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentNotificationStatus {
    Verified,
    Rejected,
    Applied,
    Duplicate,
    Orphaned,
}

impl PaymentNotificationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Rejected => "rejected",
            Self::Applied => "applied",
            Self::Duplicate => "duplicate",
            Self::Orphaned => "orphaned",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, PaymentError> {
        match raw {
            "verified" => Ok(Self::Verified),
            "rejected" => Ok(Self::Rejected),
            "applied" => Ok(Self::Applied),
            "duplicate" => Ok(Self::Duplicate),
            "orphaned" => Ok(Self::Orphaned),
            other => Err(PaymentError::InvalidRequest(format!(
                "unknown notification status `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentRefundStatus {
    Created,
    Submitting,
    Pending,
    Unknown,
    Succeeded,
    Failed,
    Closed,
}

impl PaymentRefundStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Submitting => "submitting",
            Self::Pending => "pending",
            Self::Unknown => "unknown",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Closed => "closed",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, PaymentError> {
        match raw {
            "created" => Ok(Self::Created),
            "submitting" => Ok(Self::Submitting),
            "pending" => Ok(Self::Pending),
            "unknown" => Ok(Self::Unknown),
            "succeeded" => Ok(Self::Succeeded),
            "failed" => Ok(Self::Failed),
            "closed" => Ok(Self::Closed),
            other => Err(PaymentError::InvalidRequest(format!(
                "unknown refund status `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentConfigVerificationState {
    Invalid,
    KeysLoaded,
    ProviderReachable,
    TransactionVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientType {
    Web,
    WechatH5,
    WechatMiniProgram,
    Ios,
    Android,
    Server,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayableRef {
    pub source: String,
    pub payable_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayableSnapshot {
    pub source: String,
    pub payable_id: String,
    pub owner_id: Option<String>,
    pub amount_minor: i64,
    pub currency: String,
    pub payable: bool,
}

impl PayableSnapshot {
    pub fn new(
        source: impl Into<String>,
        payable_id: impl Into<String>,
        amount_minor: i64,
        currency: impl Into<String>,
        payable: bool,
    ) -> Result<Self, PaymentError> {
        if amount_minor <= 0 {
            return Err(PaymentError::InvalidRequest(
                "payable amount must be positive".into(),
            ));
        }
        let currency = currency.into();
        if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
            return Err(PaymentError::InvalidRequest(
                "payable currency must be three uppercase ASCII letters".into(),
            ));
        }
        Ok(Self {
            source: source.into(),
            payable_id: payable_id.into(),
            owner_id: None,
            amount_minor,
            currency,
            payable,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientContext {
    pub client_type: ClientType,
    pub client_ip: Option<String>,
    pub return_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatePaymentInput {
    pub payable: PayableRef,
    pub method_id: PaymentMethodId,
    pub idempotency_key: String,
    pub client_context: ClientContext,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentPrincipal {
    pub tenant_id: String,
    pub payer_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayerCredential<'a> {
    pub bearer_token: &'a str,
}

pub trait PaymentPayerAuth: Send + Sync {
    fn require_payer<'a>(
        &'a self,
        credential: PayerCredential<'a>,
    ) -> PaymentFuture<'a, PaymentPrincipal>;

    fn provider_subject<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        _provider: &'a ProviderKey,
        _scene: PaymentScene,
    ) -> PaymentFuture<'a, Option<String>> {
        Box::pin(async { Ok(None) })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsapiParams {
    pub app_id: String,
    pub time_stamp: String,
    pub nonce_str: String,
    pub package: String,
    pub sign_type: String,
    pub pay_sign: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppParams {
    pub app_id: String,
    pub partner_id: String,
    pub prepay_id: String,
    pub package: String,
    pub nonce_str: String,
    pub time_stamp: String,
    pub sign: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PaymentAction {
    Jsapi { params: JsapiParams },
    App { params: AppParams },
    AppOrder { order: String },
    RedirectUrl { url: String },
    QrCodeUrl { url: String },
    FormHtml { html: String },
    MiniProgramTradeNo { trade_no: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentResult {
    pub attempt_id: PaymentAttemptId,
    pub method_id: PaymentMethodId,
    pub status: PaymentAttemptStatus,
    pub amount_minor: i64,
    pub currency: String,
    pub action: Option<PaymentAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentAttemptView {
    pub id: PaymentAttemptId,
    pub method_id: PaymentMethodId,
    pub source: String,
    pub payable_id: String,
    pub out_trade_no: String,
    pub amount_minor: i64,
    pub currency: String,
    pub status: PaymentAttemptStatus,
    pub provider_trade_no: Option<String>,
    pub action: Option<PaymentAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentAttemptDetail {
    pub id: PaymentAttemptId,
    pub method_id: PaymentMethodId,
    pub binding_id: PaymentBindingId,
    pub scene: PaymentScene,
    pub application_id: String,
    pub merchant_credential_id: String,
    pub source: String,
    pub payable_id: String,
    pub out_trade_no: String,
    pub provider_trade_no: Option<String>,
    pub amount_minor: i64,
    pub currency: String,
    pub status: PaymentAttemptStatus,
    pub action: Option<PaymentAction>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub expires_at_unix: Option<u64>,
    pub paid_at_unix: Option<u64>,
    pub created_at_unix: u64,
    pub updated_at_unix: u64,
    pub config_version: u64,
    pub merchant_key_version_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentRefundDetail {
    pub id: PaymentRefundId,
    pub attempt_id: PaymentAttemptId,
    pub out_refund_no: String,
    pub provider_refund_id: Option<String>,
    pub status: PaymentRefundStatus,
    pub amount_minor: i64,
    pub currency: String,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub created_at_unix: u64,
    pub updated_at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentMethodView {
    pub id: PaymentMethodId,
    pub tenant_id: String,
    pub provider: ProviderKey,
    pub scene: PaymentScene,
    pub display_name: String,
    pub allowed_return_urls: Vec<String>,
    pub enabled: bool,
    pub config_version: u64,
}

impl PaymentMethodView {
    pub fn allow_return_url(&self, candidate: &str) -> Result<(), PaymentError> {
        let parsed = Url::parse(candidate)
            .map_err(|_| PaymentError::InvalidRequest("invalid return URL".into()))?;
        if parsed.scheme() != "https"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(PaymentError::InvalidRequest(
                "return URL must be an absolute HTTPS URL without user-info".into(),
            ));
        }
        if !self
            .allowed_return_urls
            .iter()
            .any(|allowed| allowed == parsed.as_str())
        {
            return Err(PaymentError::InvalidRequest(
                "return URL is not allowlisted".into(),
            ));
        }
        Ok(())
    }
}
