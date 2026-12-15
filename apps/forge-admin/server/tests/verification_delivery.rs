use async_trait::async_trait;
use forge_admin_server::wiring::verification_delivery::PolicyVerificationDelivery;
use forge_module_integrations::verification_policy::{
    MemoryVerificationPolicyStore, MemoryVerificationTestInbox, VerificationPolicyStore,
    VerificationTestInbox,
};
use forge_module_messaging_api::{
    VerificationChannel, VerificationDelivery, VerificationDeliveryError, VerificationDeliveryMode,
    VerificationDeliveryReceipt, VerificationFuture, VerificationRequest,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct RecordingDelivery {
    calls: AtomicUsize,
    error: Option<VerificationDeliveryError>,
}

impl RecordingDelivery {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            error: None,
        }
    }

    fn failing(error: VerificationDeliveryError) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            error: Some(error),
        }
    }
}

#[async_trait]
impl VerificationDelivery for RecordingDelivery {
    fn channel(&self) -> VerificationChannel {
        VerificationChannel::Email
    }

    fn send<'a>(
        &'a self,
        _request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let error = self.error.clone();
        Box::pin(async move {
            if let Some(error) = error {
                return Err(error);
            }
            Ok(VerificationDeliveryReceipt {
                mode: VerificationDeliveryMode::Live,
                provider_request_id: Some("provider-1".into()),
            })
        })
    }
}

fn request(destination: &str) -> VerificationRequest {
    VerificationRequest {
        channel: VerificationChannel::Email,
        tenant_id: "default".into(),
        challenge_key: "challenge-1".into(),
        destination: destination.into(),
        code: "123456".into(),
        expires_in_secs: 300,
        locale: forge_module_messaging_api::MessageLocale::default(),
    }
}

fn facade(
    live: Arc<RecordingDelivery>,
    policies: Arc<MemoryVerificationPolicyStore>,
    inbox: Arc<MemoryVerificationTestInbox>,
) -> PolicyVerificationDelivery {
    PolicyVerificationDelivery::new(
        VerificationChannel::Email,
        live,
        policies as Arc<dyn VerificationPolicyStore>,
        inbox as Arc<dyn VerificationTestInbox>,
    )
}

#[tokio::test]
async fn test_mode_uses_inbox_without_provider_call() {
    let live = Arc::new(RecordingDelivery::new());
    let policies = Arc::new(MemoryVerificationPolicyStore::new());
    let inbox = Arc::new(MemoryVerificationTestInbox::with_pepper(b"pepper"));
    policies
        .put(
            forge_module_integrations::VerificationPolicy::try_new(
                VerificationChannel::Email,
                true,
                vec![],
            )
            .unwrap(),
        )
        .await
        .unwrap();

    let receipt = facade(live.clone(), policies, inbox.clone())
        .send(&request("member@example.com"))
        .await
        .unwrap();
    assert_eq!(receipt.mode, VerificationDeliveryMode::Test);
    assert_eq!(live.calls.load(Ordering::SeqCst), 0);
    assert_eq!(inbox.list(0).await.unwrap().len(), 1);
}

#[tokio::test]
async fn allowlist_uses_inbox_with_test_mode_off() {
    let live = Arc::new(RecordingDelivery::new());
    let policies = Arc::new(MemoryVerificationPolicyStore::new());
    let inbox = Arc::new(MemoryVerificationTestInbox::with_pepper(b"pepper"));
    policies
        .put(
            forge_module_integrations::VerificationPolicy::try_new(
                VerificationChannel::Email,
                false,
                vec!["member@example.com".into()],
            )
            .unwrap(),
        )
        .await
        .unwrap();

    let receipt = facade(live.clone(), policies, inbox)
        .send(&request("member@example.com"))
        .await
        .unwrap();
    assert_eq!(receipt.mode, VerificationDeliveryMode::Test);
    assert_eq!(live.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn non_allowlisted_uses_live_provider() {
    let live = Arc::new(RecordingDelivery::new());
    let policies = Arc::new(MemoryVerificationPolicyStore::new());
    let inbox = Arc::new(MemoryVerificationTestInbox::with_pepper(b"pepper"));
    policies
        .put(
            forge_module_integrations::VerificationPolicy::try_new(
                VerificationChannel::Email,
                false,
                vec!["tester@example.com".into()],
            )
            .unwrap(),
        )
        .await
        .unwrap();

    let receipt = facade(live.clone(), policies, inbox)
        .send(&request("member@example.com"))
        .await
        .unwrap();
    assert_eq!(receipt.mode, VerificationDeliveryMode::Live);
    assert_eq!(live.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn provider_error_is_not_retried() {
    let live = Arc::new(RecordingDelivery::failing(
        VerificationDeliveryError::OutcomeUnknown("timeout".into()),
    ));
    let policies = Arc::new(MemoryVerificationPolicyStore::new());
    let inbox = Arc::new(MemoryVerificationTestInbox::with_pepper(b"pepper"));
    let error = facade(live.clone(), policies, inbox)
        .send(&request("member@example.com"))
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        VerificationDeliveryError::OutcomeUnknown(_)
    ));
    assert_eq!(live.calls.load(Ordering::SeqCst), 1);
}
