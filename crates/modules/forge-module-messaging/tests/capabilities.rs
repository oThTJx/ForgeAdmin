//! Truthful capability reporting and masked addresses.
//!
//! These characterize the cutover behavior: a driver that cannot deliver must
//! never be reported as configured, and logs must not carry full addresses.

mod support;

use forge_module_messaging::{
    mask_address, DisabledSmsTransport, EmptyRecipientDirectory, LogEmailTransport,
    LogSmsTransport, MemoryCampaignStore, MemoryInboxStore, MemorySuppressionStore,
    MessagingService, RealtimeHub, StaticAudienceResolver,
};
use forge_module_messaging_api::{Channel, MessagePublisher};

fn service(
    email: std::sync::Arc<dyn forge_module_messaging_api::EmailTransport>,
    sms: std::sync::Arc<dyn forge_module_messaging_api::SmsTransport>,
) -> MessagingService {
    MessagingService::from_parts(
        std::sync::Arc::new(MemoryInboxStore::new()),
        std::sync::Arc::new(MemoryCampaignStore::new()),
        std::sync::Arc::new(StaticAudienceResolver {
            all_user_ids: Vec::new(),
        }),
        std::sync::Arc::new(EmptyRecipientDirectory),
        std::sync::Arc::new(MemorySuppressionStore::new()),
        std::sync::Arc::new(RealtimeHub::new()),
        None,
        email,
        sms,
    )
}

#[tokio::test]
async fn log_drivers_are_reported_unconfigured() {
    let svc = service(
        std::sync::Arc::new(LogEmailTransport),
        std::sync::Arc::new(LogSmsTransport),
    );
    let caps = svc.channel_capabilities().await.unwrap();
    assert!(!caps.email.configured);
    assert_eq!(caps.email.driver, "log");
    assert!(caps
        .email
        .reason
        .as_deref()
        .unwrap_or_default()
        .contains("SMTP"));
    assert!(!caps.email.supports_transactional);
    assert!(!caps.email.supports_marketing);
    assert!(!caps.sms.configured);
    assert_eq!(caps.sms.driver, "log");
}

#[tokio::test]
async fn disabled_sms_keeps_its_reason() {
    let svc = service(
        std::sync::Arc::new(LogEmailTransport),
        std::sync::Arc::new(DisabledSmsTransport::new("no vendor bound")),
    );
    let caps = svc.channel_capabilities().await.unwrap();
    assert!(!caps.sms.configured);
    assert_eq!(caps.sms.driver, "disabled");
    assert!(caps
        .sms
        .reason
        .as_deref()
        .unwrap_or_default()
        .contains("no vendor bound"));
}

#[tokio::test]
async fn configured_driver_reflects_seeded_templates_and_signer() {
    let svc = service(
        std::sync::Arc::new(support::TestEmailTransport),
        std::sync::Arc::new(support::TestSmsTransport),
    );
    let caps = svc.channel_capabilities().await.unwrap();
    assert!(caps.email.configured);
    assert!(caps.email.supports_transactional);
    // Seeded marketing email exists, but marketing requires a signer/policy.
    assert!(!caps.email.supports_marketing);
    assert!(caps.sms.configured);
    // Seeded SMS templates have no provider mapping yet.
    assert!(!caps.sms.supports_transactional);
    assert!(!caps.sms.supports_marketing);
}

#[test]
fn addresses_are_masked_for_logs() {
    assert_eq!(
        mask_address(Channel::Email, "member@example.com"),
        "m***@example.com"
    );
    assert_eq!(
        mask_address(Channel::Sms, "+8613900000000"),
        "+8613****0000"
    );
    assert_eq!(mask_address(Channel::InApp, "u1"), "[in-app]");
}
