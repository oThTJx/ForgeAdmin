use serde::{Deserialize, Serialize};
use thiserror::Error;

macro_rules! string_id {
    ($name:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn parse(value: impl Into<String>) -> Result<Self, IntegrationError> {
                let value = value.into();
                if value.trim().is_empty() {
                    return Err(IntegrationError::Invalid(
                        concat!(stringify!($name), " must not be empty").into(),
                    ));
                }
                Ok(Self(value))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            pub fn into_string(self) -> String {
                self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

string_id!(ApplicationId);
string_id!(MerchantCredentialId);
string_id!(TrustedKeyVersionId);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProviderKey(String);

impl ProviderKey {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn parse(value: impl Into<String>) -> Result<Self, IntegrationError> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(IntegrationError::Invalid(
                "provider key must not be empty".into(),
            ));
        }
        Ok(Self(value))
    }

    pub fn wechat() -> Self {
        Self("wechat".into())
    }

    pub fn alipay() -> Self {
        Self("alipay".into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ProviderKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationApplicationType {
    WechatOfficialAccount,
    WechatMiniProgram,
    WechatMobileApp,
    AlipayApplication,
}

impl IntegrationApplicationType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WechatOfficialAccount => "wechat_oa",
            Self::WechatMiniProgram => "wechat_mnp",
            Self::WechatMobileApp => "wechat_app",
            Self::AlipayApplication => "alipay_app",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrationApplication {
    pub id: ApplicationId,
    pub tenant_id: String,
    /// Encrypted integration-vault connection holding application secrets.
    pub connection_id: String,
    pub provider: ProviderKey,
    pub app_type: IntegrationApplicationType,
    pub app_id: String,
    pub display_name: String,
    pub enabled: bool,
    pub config_version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MerchantCredential {
    pub id: MerchantCredentialId,
    pub tenant_id: String,
    /// Encrypted integration-vault connection holding merchant signing secrets.
    pub connection_id: String,
    pub provider: ProviderKey,
    pub merchant_id: String,
    pub display_name: String,
    pub enabled: bool,
    pub config_version: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustKeyScope {
    Provider,
    Application,
    Merchant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderTrustKey {
    pub id: TrustedKeyVersionId,
    pub provider: ProviderKey,
    pub scope: TrustKeyScope,
    pub scope_id: Option<String>,
    pub key_id: String,
    pub secret_ref: String,
    pub valid_from_unix: u64,
    pub valid_until_unix: Option<u64>,
    pub enabled: bool,
}

impl ProviderTrustKey {
    /// A trust key is usable only while it is enabled and the caller's clock is
    /// inside the configured validity window. Rotation relies on overlapping
    /// windows; an expired key must never verify a new notification.
    pub fn is_active_at(&self, now_unix: u64) -> bool {
        self.enabled
            && now_unix >= self.valid_from_unix
            && self
                .valid_until_unix
                .map(|valid_until| now_unix < valid_until)
                .unwrap_or(true)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrationSnapshot {
    pub generation: u64,
    pub applications: Vec<IntegrationApplication>,
    pub merchants: Vec<MerchantCredential>,
    pub trust_keys: Vec<ProviderTrustKey>,
}

impl IntegrationSnapshot {
    pub fn applications_for(
        &self,
        tenant_id: &str,
        provider: &ProviderKey,
    ) -> Vec<&IntegrationApplication> {
        self.applications
            .iter()
            .filter(|application| {
                application.enabled
                    && application.tenant_id == tenant_id
                    && &application.provider == provider
            })
            .collect()
    }

    pub fn application(&self, id: &ApplicationId) -> Option<&IntegrationApplication> {
        self.applications
            .iter()
            .find(|application| application.enabled && &application.id == id)
    }

    pub fn merchant(&self, id: &MerchantCredentialId) -> Option<&MerchantCredential> {
        self.merchants
            .iter()
            .find(|merchant| merchant.enabled && &merchant.id == id)
    }

    pub fn trusted_key(
        &self,
        provider: &ProviderKey,
        scope: TrustKeyScope,
        scope_id: Option<&str>,
        key_id: &str,
    ) -> Option<&ProviderTrustKey> {
        self.trust_keys.iter().find(|key| {
            key.enabled
                && &key.provider == provider
                && key.scope == scope
                && key.scope_id.as_deref() == scope_id
                && key.key_id == key_id
        })
    }

    pub fn validate(&self) -> Result<(), IntegrationError> {
        let mut application_ids = std::collections::BTreeSet::new();
        let mut application_identities = std::collections::BTreeSet::new();
        for application in &self.applications {
            if !application_ids.insert(application.id.as_str()) {
                return Err(IntegrationError::Conflict(format!(
                    "duplicate application id `{}`",
                    application.id
                )));
            }
            let identity = (
                application.provider.as_str(),
                application.app_type.as_str(),
                application.app_id.as_str(),
            );
            if !application_identities.insert(identity) {
                return Err(IntegrationError::Conflict(format!(
                    "duplicate provider application `{}`",
                    application.app_id
                )));
            }
        }

        let mut merchant_ids = std::collections::BTreeSet::new();
        let mut merchant_identities = std::collections::BTreeSet::new();
        for merchant in &self.merchants {
            if !merchant_ids.insert(merchant.id.as_str()) {
                return Err(IntegrationError::Conflict(format!(
                    "duplicate merchant credential id `{}`",
                    merchant.id
                )));
            }
            let identity = (merchant.provider.as_str(), merchant.merchant_id.as_str());
            if !merchant_identities.insert(identity) {
                return Err(IntegrationError::Conflict(format!(
                    "duplicate provider merchant `{}`",
                    merchant.merchant_id
                )));
            }
        }

        let mut trust_keys = std::collections::BTreeSet::new();
        for key in &self.trust_keys {
            let identity = (
                key.provider.as_str(),
                format!("{:?}", key.scope),
                key.scope_id.as_deref(),
                key.key_id.as_str(),
            );
            if !trust_keys.insert(identity) {
                return Err(IntegrationError::Conflict(format!(
                    "duplicate trusted key `{}`",
                    key.key_id
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum IntegrationError {
    #[error("not found")]
    NotFound,
    #[error("invalid integration data: {0}")]
    Invalid(String),
    #[error("integration conflict: {0}")]
    Conflict(String),
    #[error("integration unavailable: {0}")]
    Unavailable(String),
    #[error("integration internal error: {0}")]
    Internal(String),
}

impl IntegrationError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound => "INTEGRATION_NOT_FOUND",
            Self::Invalid(_) => "INTEGRATION_INVALID",
            Self::Conflict(_) => "INTEGRATION_CONFLICT",
            Self::Unavailable(_) => "INTEGRATION_UNAVAILABLE",
            Self::Internal(_) => "INTEGRATION_INTERNAL",
        }
    }
}
