//! Outbound message contracts.
//!
//! This suite is the RED step for the typed email/SMS contract: keyed SMS
//! params, honest capability defaults, and normalized addresses.

use forge_module_messaging_api::{
    normalize_address, AddressError, Channel, ChannelCapabilities, MessageIntent, MessageLocale,
    SmsMessage,
};

#[test]
fn normalizes_email_and_phone_the_same_way_everywhere() {
    assert_eq!(
        normalize_address(Channel::Email, "  Foo@Example.COM ").unwrap(),
        "foo@example.com"
    );
    assert_eq!(
        normalize_address(Channel::Sms, "+86 139-0000-0000").unwrap(),
        "+8613900000000"
    );
    assert_eq!(
        normalize_address(Channel::Sms, "(139) 0000.0000").unwrap(),
        "13900000000"
    );
}

#[test]
fn rejects_bad_addresses() {
    assert_eq!(
        normalize_address(Channel::Sms, "+86 139 0000x"),
        Err(AddressError::InvalidPhone)
    );
    assert_eq!(
        normalize_address(Channel::Sms, "123"),
        Err(AddressError::InvalidPhone)
    );
    assert_eq!(
        normalize_address(Channel::Email, "not-an-email"),
        Err(AddressError::InvalidEmail)
    );
    assert_eq!(
        normalize_address(Channel::InApp, "x"),
        Err(AddressError::NoAddress)
    );
}

#[test]
fn sms_params_are_keyed_pairs() {
    let message = SmsMessage {
        to: "+8613900000000".into(),
        template_code: "SMS_1".into(),
        params: vec![("code".into(), "123456".into())],
        text: "123456".into(),
        sign_name: None,
    };
    assert_eq!(message.params[0].0, "code");
    assert_eq!(message.params[0].1, "123456");
}

#[test]
fn capability_default_reports_nothing_configured_but_in_app() {
    let caps = ChannelCapabilities::default();
    assert!(caps.in_app.configured);
    assert!(!caps.email.configured);
    assert!(!caps.email.supports_transactional);
    assert!(!caps.sms.configured);
}

#[test]
fn locale_and_intent_have_stable_wire_values() {
    assert_eq!(MessageLocale::default(), MessageLocale::Zh);
    assert_eq!(MessageLocale::Zh.as_str(), "zh");
    assert_eq!(MessageLocale::En.as_str(), "en");
    assert_eq!(
        serde_json::to_string(&MessageIntent::Marketing).unwrap(),
        "\"marketing\""
    );
    assert_eq!(
        serde_json::to_string(&MessageLocale::Zh).unwrap(),
        "\"zh\""
    );
}