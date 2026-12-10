use crate::model::{PaymentAttemptRecord, PaymentMethodRecord};
use crate::store::{CreateAttemptResult, PaymentStore};
use crate::PaymentRuntime;
use forge_jobs::{EnqueueOptions, JobEnvelope, JobQueue};
use forge_module_payment_api::{
    ClientContext, CreatePaymentInput, CreateRefundInput, PayableRef, PayableResolverRegistry,
    PaymentAttemptId, PaymentAttemptStatus, PaymentAttemptView, PaymentClose, PaymentError,
    PaymentFuture, PaymentMethodId, PaymentMethodView, PaymentOrderRequest, PaymentPayerAuth,
    PaymentPrincipal, PaymentRefundId, PaymentRefundStatus, PaymentRefundView, PaymentResult,
    PaymentScene, PaymentService, RefundQuery, RefundRequest,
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
        let raw = uuid::Uuid::new_v4().simple().to_string();
        // WeChat Pay limits `out_trade_no` to 32 characters (6-32, [0-9A-Za-z_-|*]).
        // Keep the generated merchant order number inside that ceiling so the
        // same generator is safe for every provider.
        let body = if prefix == "trade" {
            &raw[..26]
        } else {
            raw.as_str()
        };
        format!("{prefix}_{body}")
    }
}

#[derive(Clone)]
pub struct DefaultPaymentService {
    store: Arc<dyn PaymentStore>,
    runtime: Arc<PaymentRuntime>,
    payer_auth: Arc<dyn PaymentPayerAuth>,
    resolvers: Arc<PayableResolverRegistry>,
    clock: Arc<dyn PaymentClock>,
    ids: Arc<dyn PaymentIdGenerator>,
    jobs: Option<Arc<dyn JobQueue>>,
}

impl DefaultPaymentService {
    pub fn new(
        store: Arc<dyn PaymentStore>,
        runtime: Arc<PaymentRuntime>,
        payer_auth: Arc<dyn PaymentPayerAuth>,
        resolvers: Arc<PayableResolverRegistry>,
        clock: Arc<dyn PaymentClock>,
        ids: Arc<dyn PaymentIdGenerator>,
    ) -> Self {
        Self {
            store,
            runtime,
            payer_auth,
            resolvers,
            clock,
            ids,
            jobs: None,
        }
    }

    pub fn with_job_queue(mut self, jobs: Arc<dyn JobQueue>) -> Self {
        self.jobs = Some(jobs);
        self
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

    fn refund_view(refund: crate::PaymentRefundRecord) -> PaymentRefundView {
        PaymentRefundView {
            id: refund.id,
            attempt_id: refund.attempt_id,
            status: refund.status,
            amount_minor: refund.amount_minor,
            currency: refund.currency,
        }
    }

    fn refund_request_hash(input: &CreateRefundInput) -> Result<String, PaymentError> {
        let canonical = serde_json::json!({
            "attempt_id": input.attempt_id.as_str(),
            "amount_minor": input.amount_minor,
            "reason": input.reason,
        });
        let bytes = serde_json::to_vec(&canonical)
            .map_err(|error| PaymentError::Internal(error.to_string()))?;
        Ok(hex::encode(Sha256::digest(bytes)))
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

    async fn method_runtime(
        &self,
        tenant_id: &str,
        method_id: &PaymentMethodId,
    ) -> Result<crate::PaymentMethodRuntime, PaymentError> {
        let snapshot = self.runtime.current(tenant_id).await.ok_or_else(|| {
            PaymentError::PaymentConfigUnavailable(
                "payment configuration has not been applied".into(),
            )
        })?;
        let runtime = snapshot
            .method(method_id.as_str())
            .cloned()
            .ok_or(PaymentError::NotFound)?;
        if !runtime.method.enabled || !runtime.binding.enabled {
            return Err(PaymentError::InvalidRequest(
                "payment method disabled".into(),
            ));
        }
        Ok(runtime)
    }
}

impl PaymentService for DefaultPaymentService {
    fn list_payment_methods<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        _client: &'a ClientContext,
    ) -> PaymentFuture<'a, Vec<PaymentMethodView>> {
        Box::pin(async move {
            let snapshot = self
                .runtime
                .current(&principal.tenant_id)
                .await
                .ok_or_else(|| {
                    PaymentError::PaymentConfigUnavailable(
                        "payment configuration has not been applied".into(),
                    )
                })?;
            Ok(snapshot
                .methods
                .iter()
                .filter(|runtime| runtime.method.enabled && runtime.binding.enabled)
                .map(|runtime| Self::method_view(&runtime.method))
                .collect())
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
            if input.idempotency_key.len() > 128 {
                return Err(PaymentError::InvalidRequest(
                    "idempotency_key too long".into(),
                ));
            }
            let payable = self.resolvers.resolve(principal, &input.payable).await?;
            let request_sha256 = Self::request_hash(&input)?;
            if let Some(existing) = self
                .store
                .get_attempt_by_idempotency(
                    &principal.tenant_id,
                    &input.payable.source,
                    &input.payable.payable_id,
                    &input.idempotency_key,
                )
                .await
                .map_err(PaymentError::Internal)?
            {
                if existing.request_sha256 != request_sha256 {
                    return Err(PaymentError::Conflict(
                        "idempotency key reused with different request".into(),
                    ));
                }
                forge_web_axum::record_domain_event("payment", "idempotent_replay");
                return Ok(Self::attempt_result(existing));
            }
            if !payable.payable {
                return Err(PaymentError::InvalidRequest(
                    "payable is not currently payable".into(),
                ));
            }
            // One payable may have at most one live payment attempt. Reusing the
            // live attempt keeps retries idempotent; a completed payment blocks a
            // second charge instead of relying on the settlement sink noticing it
            // after money has already moved.
            if let Some(existing) = self
                .store
                .find_attempt_by_payable(&principal.tenant_id, &payable.source, &payable.payable_id)
                .await
                .map_err(PaymentError::Internal)?
            {
                match existing.status {
                    PaymentAttemptStatus::Created
                    | PaymentAttemptStatus::Submitting
                    | PaymentAttemptStatus::Pending
                    | PaymentAttemptStatus::Unknown => {
                        forge_web_axum::record_domain_event("payment", "active_attempt_reused");
                        return Ok(Self::attempt_result(existing));
                    }
                    PaymentAttemptStatus::Paid
                    | PaymentAttemptStatus::Refunding
                    | PaymentAttemptStatus::PartiallyRefunded
                    | PaymentAttemptStatus::Refunded => {
                        return Err(PaymentError::Conflict(
                            "payable already has a completed payment".into(),
                        ));
                    }
                    PaymentAttemptStatus::Failed
                    | PaymentAttemptStatus::Closed
                    | PaymentAttemptStatus::Expired => {}
                }
            }
            let method_runtime = self
                .method_runtime(&principal.tenant_id, &input.method_id)
                .await?;
            let method = &method_runtime.method;
            let binding = &method_runtime.binding;
            let context = &method_runtime.context;
            if let Some(return_url) = input.client_context.return_url.as_deref() {
                Self::method_view(method).allow_return_url(return_url)?;
            }
            let payer_subject = if matches!(
                method.scene,
                PaymentScene::WechatJsapi | PaymentScene::WechatMiniProgram
            ) {
                self.payer_auth
                    .provider_subject(principal, &method.provider, method.scene)
                    .await?
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| {
                        PaymentError::InvalidRequest(
                            "payer is not linked to the required payment provider identity".into(),
                        )
                    })?
                    .into()
            } else {
                None
            };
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
                request_sha256,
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
                forge_web_axum::record_domain_event("payment", "idempotent_replay");
                return Ok(Self::attempt_result(existing));
            }

            let adapter = method_runtime.adapter.clone();
            let request = PaymentOrderRequest {
                out_trade_no: attempt.out_trade_no.clone(),
                amount_minor: attempt.amount_minor,
                currency: attempt.currency.clone(),
                description: input.payable.payable_id.clone(),
                payer_id: payer_subject,
                client_context: input.client_context.clone(),
                return_url: input.client_context.return_url.clone(),
            };
            match adapter.create_order(context, &request).await {
                Ok(result) => {
                    if result.amount_minor != request.amount_minor
                        || result.currency != request.currency
                    {
                        forge_web_axum::record_domain_event("payment", "provider_error");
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
                    forge_web_axum::record_domain_event("payment", "created");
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
                    enqueue_reconcile(self.jobs.as_ref(), &updated).await;
                    forge_web_axum::record_domain_event("payment", "unknown");
                    Ok(Self::attempt_result(updated))
                }
                Err(PaymentError::ProviderUnavailable(message)) => {
                    let updated = self
                        .store
                        .finish_attempt_submission(
                            &principal.tenant_id,
                            &attempt.id,
                            PaymentAttemptStatus::Unknown,
                            None,
                            None,
                            Some("PAYMENT_PROVIDER_UNAVAILABLE"),
                            Some(&message),
                            self.clock.now_unix(),
                        )
                        .await
                        .map_err(PaymentError::Internal)?;
                    enqueue_reconcile(self.jobs.as_ref(), &updated).await;
                    forge_web_axum::record_domain_event("payment", "unknown");
                    Ok(Self::attempt_result(updated))
                }
                Err(error) => {
                    forge_web_axum::record_domain_event("payment", "provider_error");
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
            let _ = self
                .resolvers
                .resolve(
                    principal,
                    &PayableRef {
                        source: attempt.source.clone(),
                        payable_id: attempt.payable_id.clone(),
                    },
                )
                .await?;
            Ok(Self::attempt_view(attempt))
        })
    }

    fn close_payment<'a>(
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
            let _ = self
                .resolvers
                .resolve(
                    principal,
                    &PayableRef {
                        source: attempt.source.clone(),
                        payable_id: attempt.payable_id.clone(),
                    },
                )
                .await?;
            if is_terminal_attempt(attempt.status) {
                return Ok(Self::attempt_view(attempt));
            }
            if !matches!(
                attempt.status,
                PaymentAttemptStatus::Pending | PaymentAttemptStatus::Unknown
            ) {
                return Err(PaymentError::Conflict(format!(
                    "payment attempt cannot be closed from status {}",
                    attempt.status.as_str()
                )));
            }
            let snapshot = self
                .runtime
                .current(&principal.tenant_id)
                .await
                .ok_or_else(|| {
                    PaymentError::PaymentConfigUnavailable(
                        "payment configuration has not been applied".into(),
                    )
                })?;
            let method = snapshot
                .method(attempt.method_id.as_str())
                .cloned()
                .ok_or(PaymentError::NotFound)?;
            validate_attempt_runtime_identity(&attempt, &method)?;
            if let Err(error) = method
                .adapter
                .close_order(
                    &method.context,
                    &PaymentClose {
                        out_trade_no: attempt.out_trade_no.clone(),
                    },
                )
                .await
            {
                // A concurrent callback may already have settled the attempt.
                // Return the terminal state instead of surfacing a provider error.
                if let Some(latest) = self
                    .store
                    .get_attempt(&principal.tenant_id, &attempt.id)
                    .await
                    .map_err(PaymentError::Internal)?
                {
                    if is_terminal_attempt(latest.status) {
                        return Ok(Self::attempt_view(latest));
                    }
                }
                return Err(error);
            }
            match self
                .store
                .transition_attempt(
                    &principal.tenant_id,
                    &attempt.id,
                    attempt.status,
                    PaymentAttemptStatus::Closed,
                    self.clock.now_unix(),
                )
                .await
            {
                Ok(updated) => Ok(Self::attempt_view(updated)),
                Err(error) if error.contains("PAYMENT_STATE_CONFLICT") => {
                    let latest = self
                        .store
                        .get_attempt(&principal.tenant_id, &attempt.id)
                        .await
                        .map_err(PaymentError::Internal)?
                        .ok_or(PaymentError::NotFound)?;
                    if is_terminal_attempt(latest.status) {
                        Ok(Self::attempt_view(latest))
                    } else {
                        Err(PaymentError::Conflict(
                            "payment attempt changed while it was being closed".into(),
                        ))
                    }
                }
                Err(error) => Err(PaymentError::Internal(error)),
            }
        })
    }

    fn refund<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        input: CreateRefundInput,
    ) -> PaymentFuture<'a, PaymentRefundView> {
        Box::pin(async move {
            if input.idempotency_key.trim().is_empty() {
                return Err(PaymentError::InvalidRequest(
                    "refund idempotency_key required".into(),
                ));
            }
            if input.idempotency_key.len() > 128 {
                return Err(PaymentError::InvalidRequest(
                    "refund idempotency_key too long".into(),
                ));
            }
            let attempt = self
                .store
                .get_attempt(&principal.tenant_id, &input.attempt_id)
                .await
                .map_err(PaymentError::Internal)?
                .ok_or(PaymentError::NotFound)?;
            let _ = self
                .resolvers
                .resolve(
                    principal,
                    &PayableRef {
                        source: attempt.source.clone(),
                        payable_id: attempt.payable_id.clone(),
                    },
                )
                .await?;
            let request_sha256 = Self::refund_request_hash(&input)?;
            let existing = self
                .store
                .list_refunds_for_attempt(&principal.tenant_id, &input.attempt_id)
                .await
                .map_err(PaymentError::Internal)?
                .into_iter()
                .find(|refund| refund.idempotency_key == input.idempotency_key);
            if let Some(existing) = existing {
                if existing.request_sha256 != request_sha256 {
                    return Err(PaymentError::Conflict(
                        "refund idempotency key reused with different request".into(),
                    ));
                }
                return Ok(Self::refund_view(existing));
            }
            if !matches!(
                attempt.status,
                PaymentAttemptStatus::Paid
                    | PaymentAttemptStatus::Refunding
                    | PaymentAttemptStatus::PartiallyRefunded
            ) {
                return Err(PaymentError::Conflict(
                    "only paid or partially refunded payments can be refunded".into(),
                ));
            }
            let reserved: i64 = self
                .store
                .list_refunds_for_attempt(&principal.tenant_id, &input.attempt_id)
                .await
                .map_err(PaymentError::Internal)?
                .into_iter()
                .filter(|refund| {
                    !matches!(
                        refund.status,
                        PaymentRefundStatus::Failed | PaymentRefundStatus::Closed
                    )
                })
                .map(|refund| refund.amount_minor)
                .sum();
            if input.amount_minor <= 0
                || input.amount_minor > attempt.amount_minor.saturating_sub(reserved)
            {
                return Err(PaymentError::AmountMismatch(
                    "refund exceeds remaining refundable amount".into(),
                ));
            }
            let snapshot = self
                .runtime
                .current(&principal.tenant_id)
                .await
                .ok_or_else(|| {
                    PaymentError::PaymentConfigUnavailable(
                        "payment configuration has not been applied".into(),
                    )
                })?;
            let method_runtime = snapshot
                .method(attempt.method_id.as_str())
                .cloned()
                .ok_or(PaymentError::NotFound)?;
            validate_attempt_runtime_identity(&attempt, &method_runtime)?;
            let now = self.clock.now_unix();
            let refund = crate::PaymentRefundRecord {
                id: PaymentRefundId::new(self.ids.next_id("refund")),
                tenant_id: principal.tenant_id.clone(),
                attempt_id: attempt.id.clone(),
                out_refund_no: self.ids.next_id("refund_trade"),
                amount_minor: input.amount_minor,
                currency: attempt.currency.clone(),
                status: PaymentRefundStatus::Submitting,
                provider_refund_id: None,
                idempotency_key: input.idempotency_key.clone(),
                request_sha256,
                failure_code: None,
                failure_message: None,
                created_at_unix: now,
                updated_at_unix: now,
            };
            let created = self
                .store
                .create_refund(refund.clone())
                .await
                .map_err(|error| {
                    if error.contains("PAYMENT_IDEMPOTENCY_CONFLICT") {
                        PaymentError::Conflict(error)
                    } else {
                        PaymentError::Internal(error)
                    }
                })?;
            if created.id != refund.id {
                forge_web_axum::record_domain_event("payment_refund", "idempotent_replay");
                return Ok(Self::refund_view(created));
            }
            let result = method_runtime
                .adapter
                .create_refund(
                    &method_runtime.context,
                    &RefundRequest {
                        out_trade_no: attempt.out_trade_no.clone(),
                        out_refund_no: refund.out_refund_no.clone(),
                        amount_minor: refund.amount_minor,
                        original_amount_minor: attempt.amount_minor,
                        currency: refund.currency.clone(),
                        reason: input.reason,
                    },
                )
                .await;
            let mut updated = refund;
            updated.updated_at_unix = self.clock.now_unix();
            let mut result_error = None;
            match result {
                Ok(result) => {
                    if result.amount_minor != updated.amount_minor
                        || result.currency != updated.currency
                    {
                        updated.status = PaymentRefundStatus::Failed;
                        updated.failure_code = Some("PAYMENT_AMOUNT_MISMATCH".into());
                        updated.failure_message =
                            Some("provider refund amount or currency mismatch".into());
                        result_error = Some(PaymentError::AmountMismatch(
                            "provider refund amount or currency mismatch".into(),
                        ));
                    } else {
                        updated.status = result.status;
                        updated.provider_refund_id = result.provider_refund_id;
                    }
                }
                Err(PaymentError::TimeoutUnknown(message)) => {
                    updated.status = PaymentRefundStatus::Unknown;
                    updated.failure_code = Some("PAYMENT_TIMEOUT_UNKNOWN".into());
                    updated.failure_message = Some(message);
                }
                Err(PaymentError::ProviderUnavailable(message)) => {
                    updated.status = PaymentRefundStatus::Unknown;
                    updated.failure_code = Some("PAYMENT_PROVIDER_UNAVAILABLE".into());
                    updated.failure_message = Some(message);
                }
                Err(error) => {
                    updated.status = PaymentRefundStatus::Failed;
                    updated.failure_code = Some(error.code().into());
                    updated.failure_message = Some(error.to_string());
                }
            }
            let updated = self
                .store
                .apply_refund_result(updated, PaymentRefundStatus::Submitting)
                .await
                .map_err(PaymentError::Internal)?;
            let outcome = match updated.status {
                PaymentRefundStatus::Succeeded => "succeeded",
                PaymentRefundStatus::Pending => "pending",
                PaymentRefundStatus::Unknown => "unknown",
                PaymentRefundStatus::Failed => "failed",
                PaymentRefundStatus::Closed => "closed",
                PaymentRefundStatus::Created | PaymentRefundStatus::Submitting => "submitting",
            };
            forge_web_axum::record_domain_event("payment_refund", outcome);
            if matches!(
                updated.status,
                PaymentRefundStatus::Pending | PaymentRefundStatus::Unknown
            ) {
                enqueue_refund_reconcile(self.jobs.as_ref(), &updated).await;
            }
            if let Some(error) = result_error {
                return Err(error);
            }
            Ok(Self::refund_view(updated))
        })
    }

    fn query_refund<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        refund_id: &'a PaymentRefundId,
    ) -> PaymentFuture<'a, PaymentRefundView> {
        Box::pin(async move {
            let refund = self
                .store
                .get_refund(&principal.tenant_id, refund_id)
                .await
                .map_err(PaymentError::Internal)?
                .ok_or(PaymentError::NotFound)?;
            let attempt = self
                .store
                .get_attempt(&principal.tenant_id, &refund.attempt_id)
                .await
                .map_err(PaymentError::Internal)?
                .ok_or(PaymentError::NotFound)?;
            let _ = self
                .resolvers
                .resolve(
                    principal,
                    &PayableRef {
                        source: attempt.source.clone(),
                        payable_id: attempt.payable_id.clone(),
                    },
                )
                .await?;
            if matches!(
                refund.status,
                PaymentRefundStatus::Succeeded
                    | PaymentRefundStatus::Failed
                    | PaymentRefundStatus::Closed
            ) {
                return Ok(Self::refund_view(refund));
            }
            let snapshot = self
                .runtime
                .current(&principal.tenant_id)
                .await
                .ok_or_else(|| {
                    PaymentError::PaymentConfigUnavailable(
                        "payment configuration has not been applied".into(),
                    )
                })?;
            let method_runtime = snapshot
                .method(attempt.method_id.as_str())
                .cloned()
                .ok_or(PaymentError::NotFound)?;
            validate_attempt_runtime_identity(&attempt, &method_runtime)?;
            let result = method_runtime
                .adapter
                .query_refund(
                    &method_runtime.context,
                    &RefundQuery {
                        out_refund_no: refund.out_refund_no.clone(),
                        provider_refund_id: refund.provider_refund_id.clone(),
                    },
                )
                .await?;
            if result.amount_minor != refund.amount_minor || result.currency != refund.currency {
                return Err(PaymentError::AmountMismatch(
                    "provider refund amount or currency mismatch".into(),
                ));
            }
            let expected_status = refund.status;
            let mut updated = refund;
            updated.status = result.status;
            updated.provider_refund_id = result.provider_refund_id;
            updated.updated_at_unix = self.clock.now_unix();
            let updated = self
                .store
                .apply_refund_result(updated.clone(), expected_status)
                .await
                .map_err(PaymentError::Internal)?;
            Ok(Self::refund_view(updated))
        })
    }
}

async fn enqueue_reconcile(jobs: Option<&Arc<dyn JobQueue>>, attempt: &PaymentAttemptRecord) {
    let Some(jobs) = jobs else {
        return;
    };
    let envelope = JobEnvelope::new(
        crate::JOB_PAYMENT_RECONCILE,
        serde_json::json!({
            "tenant_id": &attempt.tenant_id,
            "attempt_id": attempt.id.as_str(),
        }),
    );
    let options = EnqueueOptions::new().unique_key(format!("payment:reconcile:{}", attempt.id));
    if let Err(error) = jobs.enqueue_with(envelope, options).await {
        tracing::error!(
            error = %error,
            attempt_id = attempt.id.as_str(),
            "failed to enqueue payment reconciliation"
        );
    }
}

async fn enqueue_refund_reconcile(
    jobs: Option<&Arc<dyn JobQueue>>,
    refund: &crate::PaymentRefundRecord,
) {
    let Some(jobs) = jobs else {
        return;
    };
    let envelope = JobEnvelope::new(
        crate::JOB_PAYMENT_REFUND,
        serde_json::json!({
            "tenant_id": &refund.tenant_id,
            "refund_id": refund.id.as_str(),
        }),
    );
    let options = EnqueueOptions::new().unique_key(format!("payment:refund:{}", refund.id));
    if let Err(error) = jobs.enqueue_with(envelope, options).await {
        tracing::error!(
            error = %error,
            refund_id = refund.id.as_str(),
            "failed to enqueue payment refund reconciliation"
        );
    }
}

fn validate_attempt_runtime_identity(
    attempt: &PaymentAttemptRecord,
    method: &crate::PaymentMethodRuntime,
) -> Result<(), PaymentError> {
    let matches = method.method.tenant_id == attempt.tenant_id
        && method.binding.id == attempt.binding_id
        && method.method.provider == attempt.provider
        && method.method.scene == attempt.scene
        && method.context.application.id.as_str() == attempt.application_id
        && method.context.merchant.id.as_str() == attempt.merchant_credential_id;
    if matches {
        Ok(())
    } else {
        Err(PaymentError::Conflict(
            "active payment method no longer matches the attempt configuration identity".into(),
        ))
    }
}

fn is_terminal_attempt(status: PaymentAttemptStatus) -> bool {
    matches!(
        status,
        PaymentAttemptStatus::Paid
            | PaymentAttemptStatus::Failed
            | PaymentAttemptStatus::Closed
            | PaymentAttemptStatus::Expired
            | PaymentAttemptStatus::Refunding
            | PaymentAttemptStatus::PartiallyRefunded
            | PaymentAttemptStatus::Refunded
    )
}
