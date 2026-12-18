use crate::{
    ClientContext, PaymentAction, PaymentAttemptId, PaymentError, PaymentFuture,
    PaymentRefundStatus, PaymentScene, PaymentStatus,
};
use forge_module_integrations_api::{
    IntegrationApplication, MerchantCredential, ProviderKey, ProviderTrustKey,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct PaymentContext {
    pub tenant_id: String,
    /// Product instance the attempt belongs to. Payment bindings are
    /// tenant-scoped today, so this stays `None` until bindings carry a product.
    pub tenant_product_id: Option<String>,
    pub binding_id: String,
    pub binding_public_id: String,
    pub provider: ProviderKey,
    pub scene: PaymentScene,
    pub application: IntegrationApplication,
    pub merchant: MerchantCredential,
    pub merchant_key_version_id: String,
    pub config_version: u64,
    pub trust_keys: Vec<ProviderTrustKey>,
}

impl PaymentContext {
    pub fn notification_context(&self) -> NotificationContext {
        NotificationContext {
            tenant_id: self.tenant_id.clone(),
            tenant_product_id: self.tenant_product_id.clone(),
            binding_id: self.binding_id.clone(),
            binding_public_id: self.binding_public_id.clone(),
            provider: self.provider.clone(),
            application: self.application.clone(),
            merchant: self.merchant.clone(),
            config_version: self.config_version,
            trust_keys: self.trust_keys.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NotificationContext {
    pub tenant_id: String,
    /// Product instance the notification belongs to. `None` means the binding
    /// is tenant-scoped; the value is never inferred from ambient context.
    pub tenant_product_id: Option<String>,
    pub binding_id: String,
    pub binding_public_id: String,
    pub provider: ProviderKey,
    pub application: IntegrationApplication,
    pub merchant: MerchantCredential,
    pub config_version: u64,
    pub trust_keys: Vec<ProviderTrustKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterCapabilities {
    pub create_order: bool,
    pub query_order: bool,
    pub verify_notification: bool,
    pub close_order: bool,
    pub create_refund: bool,
    pub query_refund: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawNotification {
    pub headers: Vec<(String, String)>,
    pub query: BTreeMap<String, String>,
    pub body: Vec<u8>,
    pub received_at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedNotification {
    pub provider_event_id: String,
    pub provider_trade_no: String,
    pub out_trade_no: String,
    pub merchant_id: String,
    pub app_id: String,
    pub seller_id: Option<String>,
    pub amount_minor: i64,
    pub currency: String,
    pub trade_state: String,
    pub succeeded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedSettlement {
    pub tenant_id: String,
    pub notification: VerifiedNotification,
    pub source: String,
    pub payable_id: String,
    pub attempt_id: PaymentAttemptId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedRefundNotification {
    pub provider_event_id: String,
    pub provider_refund_id: String,
    pub out_refund_no: String,
    pub out_trade_no: String,
    pub merchant_id: String,
    /// Refund amount in minor units (`amount.refund`).
    pub amount_minor: i64,
    /// Original payment total in minor units (`amount.total`).
    pub total_amount_minor: i64,
    pub currency: String,
    /// SUCCESS | ABNORMAL | CLOSED
    pub refund_status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentOrderRequest {
    pub out_trade_no: String,
    pub amount_minor: i64,
    pub currency: String,
    pub description: String,
    pub payer_id: Option<String>,
    pub client_context: ClientContext,
    pub return_url: Option<String>,
    /// Provider order timeout in whole minutes (Alipay `timeout_express`).
    pub timeout_minutes: Option<u32>,
    /// Absolute attempt expiry as Unix seconds (WeChat `time_expire`).
    pub expires_at_unix: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentOrderResult {
    pub provider_trade_no: Option<String>,
    pub amount_minor: i64,
    pub currency: String,
    pub action: PaymentAction,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaymentQuery {
    pub out_trade_no: Option<String>,
    pub provider_trade_no: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentQueryResult {
    pub provider_trade_no: Option<String>,
    pub amount_minor: Option<i64>,
    pub currency: Option<String>,
    pub status: PaymentStatus,
    pub trade_state: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaymentClose {
    pub out_trade_no: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefundRequest {
    pub out_trade_no: String,
    pub out_refund_no: String,
    pub amount_minor: i64,
    pub original_amount_minor: i64,
    pub currency: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefundQuery {
    pub out_refund_no: String,
    pub provider_refund_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefundResult {
    pub provider_refund_id: Option<String>,
    pub status: PaymentRefundStatus,
    pub amount_minor: i64,
    pub currency: String,
}

pub trait PaymentAdapter: Send + Sync {
    fn scene(&self) -> PaymentScene;

    fn capabilities(&self) -> AdapterCapabilities;

    fn create_order<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _request: &'a PaymentOrderRequest,
    ) -> PaymentFuture<'a, PaymentOrderResult> {
        unsupported("create_order")
    }

    fn query_order<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _request: &'a PaymentQuery,
    ) -> PaymentFuture<'a, PaymentQueryResult> {
        unsupported("query_order")
    }

    fn verify_notification<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedNotification> {
        unsupported("verify_notification")
    }

    fn close_order<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _request: &'a PaymentClose,
    ) -> PaymentFuture<'a, ()> {
        unsupported("close_order")
    }

    fn create_refund<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _request: &'a RefundRequest,
    ) -> PaymentFuture<'a, RefundResult> {
        unsupported("create_refund")
    }

    fn query_refund<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _request: &'a RefundQuery,
    ) -> PaymentFuture<'a, RefundResult> {
        unsupported("query_refund")
    }
}

pub trait PaymentNotificationVerifier: Send + Sync {
    fn provider(&self) -> ProviderKey;

    fn verify_notification<'a>(
        &'a self,
        context: &'a NotificationContext,
        raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedNotification>;
}

pub trait PaymentRefundNotificationVerifier: Send + Sync {
    fn provider(&self) -> ProviderKey;

    fn verify_refund_notification<'a>(
        &'a self,
        context: &'a NotificationContext,
        raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedRefundNotification>;
}

#[derive(Clone)]
pub struct PaymentProviderRuntime {
    pub adapters: Vec<Arc<dyn PaymentAdapter>>,
    pub verifier: Arc<dyn PaymentNotificationVerifier>,
    pub refund_verifier: Option<Arc<dyn PaymentRefundNotificationVerifier>>,
}

pub trait PaymentProviderFactory: Send + Sync {
    fn provider(&self) -> ProviderKey;

    fn build<'a>(
        &'a self,
        context: &'a NotificationContext,
        scenes: &'a [PaymentScene],
    ) -> PaymentFuture<'a, PaymentProviderRuntime>;
}

fn unsupported<T: 'static>(capability: &'static str) -> PaymentFuture<'static, T> {
    Box::pin(async move { Err(PaymentError::UnsupportedCapability(capability.into())) })
}

#[derive(Clone)]
pub struct PaymentAdapterRegistry {
    adapters: BTreeMap<PaymentScene, Arc<dyn PaymentAdapter>>,
}

impl std::fmt::Debug for PaymentAdapterRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.adapters.keys()).finish()
    }
}

impl PaymentAdapterRegistry {
    pub fn new(adapters: Vec<Arc<dyn PaymentAdapter>>) -> Result<Self, PaymentError> {
        let mut by_scene = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for adapter in adapters {
            let scene = adapter.scene();
            if !seen.insert(scene) {
                return Err(PaymentError::DuplicateAdapter(scene.as_str().into()));
            }
            by_scene.insert(scene, adapter);
        }
        Ok(Self { adapters: by_scene })
    }

    pub fn get(&self, scene: PaymentScene) -> Option<Arc<dyn PaymentAdapter>> {
        self.adapters.get(&scene).cloned()
    }

    pub fn require(&self, scene: PaymentScene) -> Result<Arc<dyn PaymentAdapter>, PaymentError> {
        self.get(scene)
            .ok_or_else(|| PaymentError::UnsupportedScene(scene.as_str().into()))
    }

    pub fn adapters_for_provider(&self, provider: &ProviderKey) -> Vec<Arc<dyn PaymentAdapter>> {
        self.adapters
            .iter()
            .filter(|(scene, _)| &scene.provider() == provider)
            .map(|(_, adapter)| adapter.clone())
            .collect()
    }
}

#[derive(Clone)]
pub struct PaymentNotificationVerifierRegistry {
    verifiers: BTreeMap<ProviderKey, Arc<dyn PaymentNotificationVerifier>>,
}

impl std::fmt::Debug for PaymentNotificationVerifierRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.verifiers.keys()).finish()
    }
}

impl PaymentNotificationVerifierRegistry {
    pub fn new(verifiers: Vec<Arc<dyn PaymentNotificationVerifier>>) -> Result<Self, PaymentError> {
        let mut by_provider = BTreeMap::new();
        for verifier in verifiers {
            let provider = verifier.provider();
            if by_provider.insert(provider.clone(), verifier).is_some() {
                return Err(PaymentError::DuplicateNotificationVerifier(
                    provider.as_str().into(),
                ));
            }
        }
        Ok(Self {
            verifiers: by_provider,
        })
    }

    pub fn get(&self, provider: &ProviderKey) -> Option<Arc<dyn PaymentNotificationVerifier>> {
        self.verifiers.get(provider).cloned()
    }

    pub fn require(
        &self,
        provider: &ProviderKey,
    ) -> Result<Arc<dyn PaymentNotificationVerifier>, PaymentError> {
        self.get(provider).ok_or_else(|| {
            PaymentError::UnsupportedScene(format!(
                "notification verifier for {}",
                provider.as_str()
            ))
        })
    }
}

#[derive(Clone)]
pub struct PaymentProviderFactoryRegistry {
    factories: BTreeMap<ProviderKey, Arc<dyn PaymentProviderFactory>>,
}

impl std::fmt::Debug for PaymentProviderFactoryRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.factories.keys()).finish()
    }
}

impl PaymentProviderFactoryRegistry {
    pub fn new(factories: Vec<Arc<dyn PaymentProviderFactory>>) -> Result<Self, PaymentError> {
        let mut by_provider = BTreeMap::new();
        for factory in factories {
            let provider = factory.provider();
            if by_provider.insert(provider.clone(), factory).is_some() {
                return Err(PaymentError::DuplicateProviderFactory(
                    provider.as_str().into(),
                ));
            }
        }
        Ok(Self {
            factories: by_provider,
        })
    }

    pub fn require(
        &self,
        provider: &ProviderKey,
    ) -> Result<Arc<dyn PaymentProviderFactory>, PaymentError> {
        self.factories.get(provider).cloned().ok_or_else(|| {
            PaymentError::PaymentConfigInvalid(format!(
                "no payment provider factory for {}",
                provider.as_str()
            ))
        })
    }
}
