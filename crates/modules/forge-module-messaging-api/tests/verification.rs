use forge_module_messaging_api::{
    select_verification_delivery, MessageLocale, VerificationChannel, VerificationDeliveryMode,
    VerificationRequest,
};

#[test]
fn test_mode_selects_test_delivery() {
    assert_eq!(
        select_verification_delivery(true, &[], "member@example.com"),
        VerificationDeliveryMode::Test
    );
}

#[test]
fn verification_request_debug_redacts_the_code() {
    let request = VerificationRequest {
        channel: VerificationChannel::Sms,
        tenant_id: "default".into(),
        challenge_key: "challenge".into(),
        destination: "+8613900000000".into(),
        code: "123456".into(),
        expires_in_secs: 300,
        locale: MessageLocale::Zh,
    };
    let debug = format!("{request:?}");
    assert!(!debug.contains("123456"));
    assert!(debug.contains("[REDACTED]"));
}

#[test]
fn allowlist_wins_when_test_mode_is_off() {
    let allow = vec!["member@example.com".to_string()];
    assert_eq!(
        select_verification_delivery(false, &allow, "member@example.com"),
        VerificationDeliveryMode::Test
    );
}

#[test]
fn non_allowlisted_destination_uses_live_when_test_mode_is_off() {
    let allow = vec!["tester@example.com".to_string()];
    assert_eq!(
        select_verification_delivery(false, &allow, "member@example.com"),
        VerificationDeliveryMode::Live
    );
}

#[test]
fn verification_channels_serialize_as_email_and_sms() {
    assert_eq!(
        serde_json::to_string(&VerificationChannel::Email).unwrap(),
        "\"email\""
    );
    assert_eq!(
        serde_json::to_string(&VerificationChannel::Sms).unwrap(),
        "\"sms\""
    );
}
