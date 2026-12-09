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
            let destination =
                normalize_verification_destination(self.channel, &request.destination).map_err(
                    VerificationDeliveryError::InvalidDestination,
                )?;
            let policy = self
                .policies
                .get(self.channel)
                .await
                .map_err(VerificationDeliveryError::InvalidConfiguration)?;
            let mode = select_verification_delivery(
                policy.test_mode,
                &policy.test_recipients,
                &destination,
            );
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
