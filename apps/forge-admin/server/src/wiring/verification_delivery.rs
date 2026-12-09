//! Verification-only delivery facade over channel test policy.

use forge_module_integrations::verification_policy::{
    VerificationPolicyStore, VerificationTestInbox,
};
use forge_module_messaging_api::{
    normalize_verification_destination, select_verification_delivery, VerificationChannel,
    VerificationDelivery, VerificationDeliveryError, VerificationDeliveryMode,
    VerificationDeliveryReceipt, VerificationFuture, VerificationRequest,
};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct PolicyVerificationDelivery {
    channel: VerificationChannel,
    live: Arc<dyn VerificationDelivery>,
    policies: Arc<dyn VerificationPolicyStore>,
    inbox: Arc<dyn VerificationTestInbox>,
}

pub struct DisabledVerificationDelivery {
    channel: VerificationChannel,
    reason: String,
}

impl DisabledVerificationDelivery {
    pub fn new(channel: VerificationChannel, reason: impl Into<String>) -> Self {
        Self {
            channel,
            reason: reason.into(),
        }
    }
}

impl VerificationDelivery for DisabledVerificationDelivery {
    fn channel(&self) -> VerificationChannel {
        self.channel
    }

    fn send<'a>(
        &'a self,
        _request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt> {
        Box::pin(async move {
            Err(VerificationDeliveryError::Disabled(self.reason.clone()))
        })
    }
}

impl PolicyVerificationDelivery {
    pub fn new(
        channel: VerificationChannel,
        live: Arc<dyn VerificationDelivery>,
        policies: Arc<dyn VerificationPolicyStore>,
        inbox: Arc<dyn VerificationTestInbox>,
    ) -> Self {
        Self {
            channel,
            live,
            policies,
            inbox,
        }
    }
}

impl VerificationDelivery for PolicyVerificationDelivery {
    fn channel(&self) -> VerificationChannel {
        self.channel
    }

    fn select_mode<'a>(
        &'a self,
        destination: &'a str,
    ) -> VerificationFuture<'a, VerificationDeliveryMode> {
        Box::pin(async move {
            let destination = normalize_verification_destination(
                self.channel,
                destination,
            )
            .map_err(VerificationDeliveryError::InvalidDestination)?;
            let policy = self
                .policies
                .get(self.channel)
                .await
                .map_err(VerificationDeliveryError::InvalidConfiguration)?;
            Ok(select_verification_delivery(
                policy.test_mode,
                &policy.test_recipients,
                &destination,
            ))
        })
    }

    fn send<'a>(
        &'a self,
        request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt> {
        Box::pin(async move {
            if request.channel != self.channel {
                return Err(VerificationDeliveryError::InvalidConfiguration(
                    "verification channel mismatch".into(),
                ));
            }
            let destination = normalize_verification_destination(
                self.channel,
                &request.destination,
            )
            .map_err(VerificationDeliveryError::InvalidDestination)?;
            let mode = self.select_mode(&destination).await?;
            if mode == VerificationDeliveryMode::Test {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0);
                self.inbox
                    .create(
                        &request.challenge_key,
                        self.channel,
                        &destination,
                        &request.code,
                        now,
                    )
                    .await
                    .map_err(VerificationDeliveryError::InvalidConfiguration)?;
                return Ok(VerificationDeliveryReceipt {
                    mode: VerificationDeliveryMode::Test,
                    provider_request_id: None,
                });
            }
            self.live.send(request).await
        })
    }
}
