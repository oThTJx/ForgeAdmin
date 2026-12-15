use forge_messaging_smtp::{SmtpConfig, SmtpEmailTransport, SmtpTls};
use forge_module_messaging_api::{
    EmailMessage, ListUnsubscribe, MessageLocale, SendErrorClass, VerificationChannel,
    VerificationRequest,
};
use std::sync::Arc;
use std::time::Duration;

fn transport() -> SmtpEmailTransport {
    let config = SmtpConfig {
        host: "smtp.example.com".into(),
        port: 587,
        username: None,
        password: None,
        from: "noreply@example.com".into(),
        from_name: Some("Forge".into()),
        tls: SmtpTls::StartTls,
        reply_to: None,
        connection_timeout: Duration::from_secs(10),
        timeout: Duration::from_secs(20),
    };
    let templates = Arc::new(forge_module_messaging::TemplateService::seeded_memory());
    SmtpEmailTransport::try_new(&config, templates).unwrap()
}

fn req(locale: MessageLocale, code: &str) -> VerificationRequest {
    VerificationRequest {
        channel: VerificationChannel::Email,
        tenant_id: "default".into(),
        challenge_key: "c1".into(),
        destination: "member@example.com".into(),
        code: code.into(),
        expires_in_secs: 300,
        locale,
    }
}

#[tokio::test]
async fn verification_mail_is_localized_html_text() {
    let t = transport();
    let s = String::from_utf8(
        t.build_verification_message(&req(MessageLocale::En, "123456"))
            .await
            .unwrap()
            .formatted(),
    )
    .unwrap();
    assert!(s.contains("Your Forge verification code"));
    assert!(s.contains("text/html"));
}

fn base() -> EmailMessage {
    EmailMessage {
        to: "member@example.com".into(),
        subject: "Code".into(),
        text: "Code 123456".into(),
        html: None,
        reply_to: None,
        list_unsubscribe: None,
        auto_submitted: false,
        message_id: None,
    }
}

#[test]
fn multipart_with_one_click_unsubscribe() {
    let m = EmailMessage {
        to: "member@example.com".into(),
        subject: "Code".into(),
        text: "Code 123456".into(),
        html: Some("<p>123456</p>".into()),
        reply_to: Some("support@example.com".into()),
        list_unsubscribe: Some(ListUnsubscribe {
            url: "https://app.test/u/t".into(),
            one_click: true,
        }),
        auto_submitted: true,
        message_id: None,
    };
    let s = String::from_utf8(transport().build_message(&m).unwrap().formatted()).unwrap();
    assert!(s.contains("multipart/alternative"));
    assert!(s.contains("List-Unsubscribe-Post: List-Unsubscribe=One-Click"));
    assert!(s.contains("From: Forge <noreply@example.com>"));
    assert!(s.contains("Message-ID: <"));
    assert!(s.contains("Auto-Submitted: auto-generated"));
    assert!(s.contains("Reply-To: support@example.com"));
    assert!(s.contains("List-Unsubscribe: <https://app.test/u/t>"));
}

#[test]
fn rejects_header_injection() {
    let m = EmailMessage {
        subject: "a\r\nBcc: x@y.z".into(),
        ..base()
    };
    assert_eq!(
        transport().build_message(&m).unwrap_err().class,
        SendErrorClass::Permanent
    );
}

#[test]
fn smtp_config_has_bounded_timeouts_and_optional_reply_to() {
    let config = SmtpConfig {
        host: "smtp.example.com".into(),
        port: 587,
        username: None,
        password: None,
        from: "noreply@example.com".into(),
        from_name: None,
        tls: SmtpTls::StartTls,
        reply_to: Some("support@example.com".parse().unwrap()),
        connection_timeout: Duration::from_secs(10),
        timeout: Duration::from_secs(20),
    };
    let templates = Arc::new(forge_module_messaging::TemplateService::seeded_memory());
    assert!(SmtpEmailTransport::try_new(&config, templates).is_ok());
}

#[test]
fn plaintext_tls_mode_is_not_available() {
    assert!(SmtpTls::parse("none").is_err());
}

#[test]
fn debug_redacts_smtp_password() {
    let config = SmtpConfig {
        host: "smtp.example.com".into(),
        port: 587,
        username: Some("user".into()),
        password: Some("smtp-password".into()),
        from: "noreply@example.com".into(),
        from_name: Some("Forge".into()),
        tls: SmtpTls::StartTls,
        reply_to: None,
        connection_timeout: Duration::from_secs(10),
        timeout: Duration::from_secs(20),
    };
    let debug = format!("{config:?}");
    assert!(!debug.contains("smtp-password"));
    assert!(debug.contains("redacted"));
}
