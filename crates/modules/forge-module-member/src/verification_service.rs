//! Verification challenge orchestration shared by all C-end identity flows.

use crate::store::{require_member_tenant, Member, MemberIdentity, MemberStore};
use crate::verification::{
    ChallengeVerification, OsVerificationCodeGenerator, VerificationChallengeStore,
    VerificationCodeGenerator, VerificationDestination, VerificationError,
    VerificationRateLimitStore, VerificationSecret,
};
use forge_module_messaging_api::{
    VerificationChannel, VerificationDelivery, VerificationDeliveryError, VerificationDeliveryMode,
    VerificationRequest,
};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum VerificationServiceError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    RateLimited(String),
    #[error("{0}")]
    DeliveryRejected(String),
    #[error("{0}")]
    DeliveryUnavailable(String),
    #[error("{0}")]
    Internal(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationSendResult {
    pub delivery_mode: VerificationDeliveryMode,
    pub expires_at: u64,
}

#[derive(Clone)]
pub struct VerificationService {
    secret: Arc<VerificationSecret>,
    challenges: Arc<dyn VerificationChallengeStore>,
    rate_limits: Arc<dyn VerificationRateLimitStore>,
    email_delivery: Arc<dyn VerificationDelivery>,
    sms_delivery: Arc<dyn VerificationDelivery>,
    generator: Arc<dyn VerificationCodeGenerator>,
    members: Arc<dyn MemberStore>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl VerificationService {
    pub fn new(
        secret: VerificationSecret,
        challenges: Arc<dyn VerificationChallengeStore>,
        rate_limits: Arc<dyn VerificationRateLimitStore>,
        email_delivery: Arc<dyn VerificationDelivery>,
        sms_delivery: Arc<dyn VerificationDelivery>,
        members: Arc<dyn MemberStore>,
    ) -> Self {
        Self {
            secret: Arc::new(secret),
            challenges,
            rate_limits,
            email_delivery,
            sms_delivery,
            generator: Arc::new(OsVerificationCodeGenerator),
            members,
            clock: Arc::new(unix_now),
        }
    }

    pub fn with_generator(mut self, generator: Arc<dyn VerificationCodeGenerator>) -> Self {
        self.generator = generator;
        self
    }

    pub fn with_clock(mut self, clock: Arc<dyn Fn() -> u64 + Send + Sync>) -> Self {
        self.clock = clock;
        self
    }

    pub async fn send(
        &self,
        channel: VerificationChannel,
        raw_destination: &str,
        client_ip: &str,
        locale: forge_module_messaging_api::MessageLocale,
        tenant_id: &str,
    ) -> Result<VerificationSendResult, VerificationServiceError> {
        let tenant_id =
            require_member_tenant(tenant_id).map_err(VerificationServiceError::Invalid)?;
        let destination =
            VerificationDestination::parse(channel, raw_destination).map_err(service_error)?;
        self.hit_limit(
            format!(
                "send:{tenant_id}:{}:destination:{}",
                channel.as_str(),
                destination.normalized()
            ),
            5,
        )
        .await?;
        self.hit_limit(
            format!("send:{tenant_id}:{}:ip:{client_ip}", channel.as_str()),
            20,
        )
        .await?;
        let mode = self
            .delivery(channel)
            .select_mode(destination.normalized())
            .await
            .map_err(delivery_error)?;
        if mode == VerificationDeliveryMode::Test {
            let identity = MemberIdentity::from_destination(&destination)
                .map_err(VerificationServiceError::Invalid)?;
            let member = self
                .members
                .find_by_identity(&identity, &tenant_id)
                .await
                .map_err(VerificationServiceError::Internal)?
                .ok_or_else(|| {
                    VerificationServiceError::Forbidden(
                        "test delivery requires a provisioned test member".into(),
                    )
                })?;
            if !member.test_only {
                return Err(VerificationServiceError::Forbidden(
                    "test delivery requires a test-only member".into(),
                ));
            }
        }
        let now = (self.clock)();
        let key = self.secret.destination_key(&tenant_id, &destination);
        let code = self.generator.generate().map_err(service_error)?;
        let code_hash = self.secret.code_hash(&tenant_id, &destination, &code);
        let issued = self
            .challenges
            .issue(channel, key.clone(), code_hash, mode, now)
            .await
            .map_err(service_error)?;
        let request = VerificationRequest {
            channel,
            tenant_id: tenant_id.clone(),
            challenge_key: key.clone(),
            destination: destination.normalized().to_string(),
            code,
            expires_in_secs: 300,
            locale,
        };
        let receipt = match self.delivery(channel).send(&request).await {
            Ok(receipt) => receipt,
            Err(VerificationDeliveryError::OutcomeUnknown(error)) => {
                return Err(VerificationServiceError::DeliveryUnavailable(error));
            }
            Err(error) => {
                let _ = self.challenges.delete(channel, &key).await;
                return Err(delivery_error(error));
            }
        };
        if let Some(request_id) = receipt.provider_request_id.as_deref() {
            self.challenges
                .record_provider_request_id(channel, &key, request_id)
                .await
                .map_err(service_error)?;
        }
        Ok(VerificationSendResult {
            delivery_mode: receipt.mode,
            expires_at: issued.expires_at,
        })
    }

    pub async fn verify_for_login(
        &self,
        channel: VerificationChannel,
        raw_destination: &str,
        code: &str,
        client_ip: &str,
        tenant_id: &str,
    ) -> Result<Member, VerificationServiceError> {
        let tenant_id =
            require_member_tenant(tenant_id).map_err(VerificationServiceError::Invalid)?;
        let (destination, mode) = self
            .verify(&tenant_id, channel, raw_destination, code, client_ip)
            .await?;
        let identity = MemberIdentity::from_destination(&destination)
            .map_err(VerificationServiceError::Invalid)?;
        let existing = self
            .members
            .find_by_identity(&identity, &tenant_id)
            .await
            .map_err(VerificationServiceError::Internal)?;
        if mode == VerificationDeliveryMode::Test {
            return existing.filter(|member| member.test_only).ok_or_else(|| {
                VerificationServiceError::Forbidden("test code requires a test-only member".into())
            });
        }
        match existing {
            Some(member) => Ok(member),
            None => self
                .members
                .create_with_identity(Some(identity), "会员", &tenant_id)
                .await
                .map_err(VerificationServiceError::Internal),
        }
    }

    pub async fn verify_for_bind(
        &self,
        member_id: &str,
        channel: VerificationChannel,
        raw_destination: &str,
        code: &str,
        client_ip: &str,
    ) -> Result<Member, VerificationServiceError> {
        let member = self
            .members
            .get(member_id)
            .await
            .map_err(VerificationServiceError::Internal)?
            .ok_or_else(|| VerificationServiceError::Forbidden("member not found".into()))?;
        let (destination, mode) = self
            .verify(&member.tenant_id, channel, raw_destination, code, client_ip)
            .await?;
        if mode == VerificationDeliveryMode::Test && !member.test_only {
            return Err(VerificationServiceError::Forbidden(
                "test code requires a test-only member".into(),
            ));
        }
        let identity = MemberIdentity::from_destination(&destination)
            .map_err(VerificationServiceError::Invalid)?;
        self.members
            .bind_identity(&member.id, &identity)
            .await
            .map_err(|error| {
                if error.contains("already") {
                    VerificationServiceError::Invalid(error)
                } else {
                    VerificationServiceError::Internal(error)
                }
            })
    }

    async fn verify(
        &self,
        tenant_id: &str,
        channel: VerificationChannel,
        raw_destination: &str,
        code: &str,
        client_ip: &str,
    ) -> Result<(VerificationDestination, VerificationDeliveryMode), VerificationServiceError> {
        let destination =
            VerificationDestination::parse(channel, raw_destination).map_err(service_error)?;
        self.hit_limit(
            format!(
                "verify:{tenant_id}:{}:destination:{}",
                channel.as_str(),
                destination.normalized()
            ),
            10,
        )
        .await?;
        self.hit_limit(
            format!("verify:{tenant_id}:{}:ip:{client_ip}", channel.as_str()),
            40,
        )
        .await?;
        let key = self.secret.destination_key(tenant_id, &destination);
        let candidate = self.secret.code_hash(tenant_id, &destination, code.trim());
        let result = self
            .challenges
            .verify_and_consume(channel, &key, &candidate, (self.clock)())
            .await
            .map_err(service_error)?;
        match result {
            ChallengeVerification::Verified { mode } => Ok((destination, mode)),
            ChallengeVerification::Invalid { .. } | ChallengeVerification::NotFound => Err(
                VerificationServiceError::Forbidden("invalid or expired verification code".into()),
            ),
        }
    }

    async fn hit_limit(&self, scope: String, max: usize) -> Result<(), VerificationServiceError> {
        self.rate_limits
            .hit(&self.secret.scope_key(&scope), max, 600, (self.clock)())
            .await
            .map_err(|error| match error {
                VerificationError::RateLimited(message) => {
                    VerificationServiceError::RateLimited(message)
                }
                other => service_error(other),
            })
    }

    fn delivery(&self, channel: VerificationChannel) -> &dyn VerificationDelivery {
        match channel {
            VerificationChannel::Email => self.email_delivery.as_ref(),
            VerificationChannel::Sms => self.sms_delivery.as_ref(),
        }
    }
}

impl MemberIdentity {
    fn from_destination(destination: &VerificationDestination) -> Result<Self, String> {
        match destination.channel() {
            VerificationChannel::Email => Self::email(destination.normalized()),
            VerificationChannel::Sms => Self::mobile(destination.normalized()),
        }
    }
}

fn service_error(error: VerificationError) -> VerificationServiceError {
    match error {
        VerificationError::InvalidDestination(message) => {
            VerificationServiceError::Invalid(message)
        }
        VerificationError::TooSoon => {
            VerificationServiceError::RateLimited("verification code requested too soon".into())
        }
        VerificationError::RateLimited(message) => VerificationServiceError::RateLimited(message),
        VerificationError::Store(message) => VerificationServiceError::Internal(message),
    }
}

fn delivery_error(error: VerificationDeliveryError) -> VerificationServiceError {
    match error {
        VerificationDeliveryError::ProviderRejected { code, request_id } => {
            let request = request_id
                .map(|request_id| format!(" request_id={request_id}"))
                .unwrap_or_default();
            VerificationServiceError::DeliveryRejected(format!("{code}{request}"))
        }
        other => VerificationServiceError::DeliveryUnavailable(other.to_string()),
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[derive(Clone)]
pub struct VerificationServiceSlot(pub Arc<VerificationService>);
