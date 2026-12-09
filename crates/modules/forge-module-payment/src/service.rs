use crate::model::{PaymentAttemptRecord, PaymentMethodRecord};
use crate::store::{CreateAttemptResult, PaymentStore};
use forge_module_integrations_api::{ApplicationId, IntegrationCatalog, MerchantCredentialId};
use forge_module_payment_api::{
    ClientContext, CreatePaymentInput, CreateRefundInput, PayableRef, PayableResolverRegistry,
    PaymentAdapterRegistry, PaymentAttemptId, PaymentAttemptStatus, PaymentAttemptView,
    PaymentBindingId, PaymentError, PaymentFuture, PaymentMethodId, PaymentMethodView,
    PaymentOrderRequest, PaymentPrincipal, PaymentRefundId, PaymentRefundView, PaymentResult,
    PaymentService,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub trait PaymentClock: Send + Sync {
    fn now_unix(&self) -> u64;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemPaymentClock;

impl PaymentClock for SystemPaymentClock {
    fn now_unix(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0)
    }
}

pub trait PaymentIdGenerator: Send + Sync {
    fn next_id(&self, prefix: &str) -> String;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct UuidPaymentIdGenerator;

impl PaymentIdGenerator for UuidPaymentIdGenerator {
    fn next_id(&self, prefix: &str) -> String {
        format!("{prefix}_{}", uuid::Uuid::new_v4().simple())
    }
}

#[derive(Clone)]
pub struct DefaultPaymentService {
    store: Arc<dyn PaymentStore>,
    adapters: Arc<PaymentAdapterRegistry>,
    resolvers: Arc<PayableResolverRegistry>,
    catalog: Arc<dyn IntegrationCatalog>,
    clock: Arc<dyn PaymentClock>,
    ids: Arc<dyn PaymentIdGenerator>,
}

impl DefaultPaymentService {
    pub fn new(
        store: Arc<dyn PaymentStore>,
        adapters: Arc<PaymentAdapterRegistry>,
        resolvers: Arc<PayableResolverRegistry>,
        catalog: Arc<dyn IntegrationCatalog>,
        clock: Arc<dyn PaymentClock>,
        ids: Arc<dyn PaymentIdGenerator>,
    ) -> Self {
        Self {
            store,
            adapters,
            resolvers,
            catalog,
            clock,
            ids,
        }
    }

    fn method_view(method: &PaymentMethodRecord) -> PaymentMethodView {
        PaymentMethodView {
            id: method.id.clone(),
            tenant_id: method.tenant_id.clone(),
            provider: method.provider.clone(),
            scene: method.scene,
            display_name: method.display_name.clone(),
            allowed_return_urls: method.allowed_return_urls.clone(),
            enabled: method.enabled,
            config_version: method.config_version,
        }
    }

    fn attempt_view(attempt: PaymentAttemptRecord) -> PaymentAttemptView {
        let action = attempt.action();
        PaymentAttemptView {
            id: attempt.id,
            method_id: attempt.method_id,
            source: attempt.source,
            payable_id: attempt.payable_id,
            out_trade_no: attempt.out_trade_no,
            amount_minor: attempt.amount_minor,
            currency: attempt.currency,
            status: attempt.status,
            provider_trade_no: attempt.provider_trade_no,
            action,
        }
    }

    fn attempt_result(attempt: PaymentAttemptRecord) -> PaymentResult {
        let action = attempt.action();
        PaymentResult {
            attempt_id: attempt.id,
            method_id: attempt.method_id,
            status: attempt.status,
            amount_minor: attempt.amount_minor,
            currency: attempt.currency,
            action,
        }
    }

    fn request_hash(input: &CreatePaymentInput) -> Result<String, PaymentError> {
        let canonical = serde_json::json!({
            "source": input.payable.source,
            "payable_id": input.payable.payable_id,
            "method_id": input.method_id.as_str(),
            "client_type": input.client_context.client_type,
            "return_url": input.client_context.return_url,
        });
        let bytes = serde_json::to_vec(&canonical)
            .map_err(|error| PaymentError::Internal(error.to_string()))?;
        Ok(hex::encode(Sha256::digest(bytes)))
    }

    async fn method(
        &self,
        tenant_id: &str,
        method_id: &PaymentMethodId,
    ) -> Result<PaymentMethodRecord, PaymentError> {
        let method = self
            .store
            .get_method(tenant_id, method_id)
            .await
            .map_err(PaymentError::Internal)?
            .ok_or(PaymentError::NotFound)?;
        if !method.enabled {
            return Err(PaymentError::InvalidRequest(
                "payment method disabled".into(),
            ));
        }
        Ok(method)
    }

    async fn attempt_context(
        &self,
        method: &PaymentMethodRecord,
        binding_id: &PaymentBindingId,
        binding_public_id: &str,
    ) -> Result<forge_module_payment_api::PaymentContext, PaymentError> {
        let snapshot = self
            .catalog
            .load_snapshot(&method.tenant_id)
            .await
            .map_err(|error| PaymentError::Internal(error.to_string()))?;
        let binding = self
            .store
            .get_binding(&method.tenant_id, binding_id)
            .await
            .map_err(PaymentError::Internal)?
            .ok_or(PaymentError::NotFound)?;
        if !binding.enabled {
            return Err(PaymentError::InvalidRequest(
                "payment binding disabled".into(),
            ));
        }
        let application = snapshot
            .application(&ApplicationId::new(&binding.application_id))
            .cloned()
            .ok_or_else(|| PaymentError::InvalidRequest("application unavailable".into()))?;
        let merchant = snapshot
            .merchant(&MerchantCredentialId::new(&binding.merchant_credential_id))
            .cloned()
            .ok_or_else(|| PaymentError::InvalidRequest("merchant unavailable".into()))?;
        if application.tenant_id != method.tenant_id || merchant.tenant_id != method.tenant_id {
            return Err(PaymentError::Forbidden(
                "cross-tenant payment binding".into(),
            ));
        }
        Ok(forge_module_payment_api::PaymentContext {
            tenant_id: method.tenant_id.clone(),
            binding_id: binding.id.as_str().to_string(),
            binding_public_id: binding_public_id.to_string(),
            provider: method.provider.clone(),
            scene: method.scene,
            merchant_key_version_id: format!(
                "{}:{}",
                merchant.id.as_str(),
                merchant.config_version
            ),
            application,
            merchant,
            config_version: method.config_version,
            trust_keys: snapshot.trust_keys,
        })
    }
}

impl PaymentService for DefaultPaymentService {
    fn list_payment_methods<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        _client: &'a ClientContext,
    ) -> PaymentFuture<'a, Vec<PaymentMethodView>> {
        Box::pin(async move {
            let methods = self
                .store
                .list_methods(&principal.tenant_id)
                .await
                .map_err(PaymentError::Internal)?;
            Ok(methods.iter().map(Self::method_view).collect())
        })
    }

    fn create_payment<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        input: CreatePaymentInput,
    ) -> PaymentFuture<'a, PaymentResult> {
        Box::pin(async move {
            if input.idempotency_key.trim().is_empty() {
                return Err(PaymentError::InvalidRequest(
                    "idempotency_key required".into(),
                ));
            }
            let payable = self.resolvers.resolve(principal, &input.payable).await?;
            if !payable.payable {
                return Err(PaymentError::InvalidRequest(
                    "payable is not currently payable".into(),
                ));
            }
            let method = self.method(&principal.tenant_id, &input.method_id).await?;
            let binding = self
                .store
                .get_binding(&method.tenant_id, &method.binding_id)
                .await
                .map_err(PaymentError::Internal)?
                .ok_or(PaymentError::NotFound)?;
            let context = self
                .attempt_context(&method, &binding.id, &binding.public_id)
                .await?;
            let now = self.clock.now_unix();
            let attempt = PaymentAttemptRecord {
                id: PaymentAttemptId::new(self.ids.next_id("pay")),
                tenant_id: principal.tenant_id.clone(),
                method_id: method.id.clone(),
                provider: method.provider.clone(),
                scene: method.scene,
                binding_id: binding.id.clone(),
                application_id: context.application.id.as_str().to_string(),
                merchant_credential_id: context.merchant.id.as_str().to_string(),
                merchant_key_version_id: context.merchant_key_version_id.clone(),
                config_version: method.config_version,
                source: payable.source.clone(),
                payable_id: payable.payable_id.clone(),
                out_trade_no: self.ids.next_id("trade"),
                amount_minor: payable.amount_minor,
                currency: payable.currency.clone(),
                status: PaymentAttemptStatus::Submitting,
                idempotency_key: input.idempotency_key.clone(),
                request_sha256: Self::request_hash(&input)?,
                provider_trade_no: None,
                client_action_json: None,
                failure_code: None,
                failure_message: None,
                expires_at_unix: None,
                paid_at_unix: None,
                created_at_unix: now,
                updated_at_unix: now,
            };
            let created = self
                .store
                .create_attempt(attempt.clone())
                .await
                .map_err(|error| {
                    if error.contains("PAYMENT_IDEMPOTENCY_CONFLICT") {
                        PaymentError::Conflict(error)
                    } else {
                        PaymentError::Internal(error)
                    }
                })?;
            if let CreateAttemptResult::Existing(existing) = created {
                return Ok(Self::attempt_result(existing));
            }

            let adapter = self.adapters.require(method.scene)?;
            let request = PaymentOrderRequest {
                out_trade_no: attempt.out_trade_no.clone(),
                amount_minor: attempt.amount_minor,
                currency: attempt.currency.clone(),
                description: input.payable.payable_id.clone(),
                payer_id: Some(principal.payer_id.clone()),
                client_context: input.client_context.clone(),
                return_url: input.client_context.return_url.clone(),
            };
            match adapter.create_order(&context, &request).await {
                Ok(result) => {
                    if result.amount_minor != request.amount_minor
                        || result.currency != request.currency
                    {
                        let _ = self
                            .store
                            .finish_attempt_submission(
                                &principal.tenant_id,
                                &attempt.id,
                                PaymentAttemptStatus::Failed,
                                result.provider_trade_no.as_deref(),
                                None,
                                Some("PAYMENT_AMOUNT_MISMATCH"),
                                Some("provider result amount mismatch"),
                                self.clock.now_unix(),
                            )
                            .await;
                        return Err(PaymentError::AmountMismatch(
                            "provider result amount mismatch".into(),
                        ));
                    }
                    let updated = self
                        .store
                        .finish_attempt_submission(
                            &principal.tenant_id,
                            &attempt.id,
                            PaymentAttemptStatus::Pending,
                            result.provider_trade_no.as_deref(),
                            Some(&result.action),
                            None,
                            None,
                            self.clock.now_unix(),
                        )
                        .await
                        .map_err(PaymentError::Internal)?;
                    Ok(Self::attempt_result(updated))
                }
                Err(PaymentError::TimeoutUnknown(message)) => {
                    let updated = self
                        .store
                        .finish_attempt_submission(
                            &principal.tenant_id,
                            &attempt.id,
                            PaymentAttemptStatus::Unknown,
                            None,
                            None,
                            Some("PAYMENT_TIMEOUT_UNKNOWN"),
                            Some(&message),
                            self.clock.now_unix(),
                        )
                        .await
                        .map_err(PaymentError::Internal)?;
                    Ok(Self::attempt_result(updated))
                }
                Err(error) => {
                    let _ = self
                        .store
                        .finish_attempt_submission(
                            &principal.tenant_id,
                            &attempt.id,
                            PaymentAttemptStatus::Failed,
                            None,
                            None,
                            Some(error.code()),
                            Some(&error.to_string()),
                            self.clock.now_unix(),
                        )
                        .await;
                    Err(error)
                }
            }
        })
    }

    fn query_payment<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        attempt_id: &'a PaymentAttemptId,
    ) -> PaymentFuture<'a, PaymentAttemptView> {
        Box::pin(async move {
            let attempt = self
                .store
                .get_attempt(&principal.tenant_id, attempt_id)
                .await
                .map_err(PaymentError::Internal)?
                .ok_or(PaymentError::NotFound)?;
            let payable = self
                .resolvers
                .resolve(
                    principal,
                    &PayableRef {
                        source: attempt.source.clone(),
                        payable_id: attempt.payable_id.clone(),
                    },
                )
                .await?;
            if payable.amount_minor != attempt.amount_minor || payable.currency != attempt.currency
            {
                return Err(PaymentError::AmountMismatch(
                    "payment attempt amount no longer matches payable".into(),
                ));
            }
            Ok(Self::attempt_view(attempt))
        })
    }

    fn close_payment<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        _attempt_id: &'a PaymentAttemptId,
    ) -> PaymentFuture<'a, PaymentAttemptView> {
        Box::pin(async { Err(PaymentError::UnsupportedCapability("close_payment".into())) })
    }

    fn refund<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        _input: CreateRefundInput,
    ) -> PaymentFuture<'a, PaymentRefundView> {
        Box::pin(async { Err(PaymentError::UnsupportedCapability("refund".into())) })
    }

    fn query_refund<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        _refund_id: &'a PaymentRefundId,
    ) -> PaymentFuture<'a, PaymentRefundView> {
        Box::pin(async { Err(PaymentError::UnsupportedCapability("query_refund".into())) })
    }
}
