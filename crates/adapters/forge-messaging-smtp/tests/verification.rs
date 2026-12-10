use forge_messaging_smtp::{SmtpConfig, SmtpEmailTransport, SmtpTls};
use std::time::Duration;

#[test]
fn smtp_config_has_bounded_timeouts_and_optional_reply_to() {
    let config = SmtpConfig {
        host: "smtp.example.com".into(),
        port: 587,
        username: None,
        password: None,
        from: "noreply@example.com".into(),
        tls: SmtpTls::StartTls,
        reply_to: Some("support@example.com".parse().unwrap()),
        connection_timeout: Duration::from_secs(10),
        timeout: Duration::from_secs(20),
    };
    assert!(SmtpEmailTransport::try_new(&config).is_ok());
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
        tls: SmtpTls::StartTls,
        reply_to: None,
        connection_timeout: Duration::from_secs(10),
        timeout: Duration::from_secs(20),
    };
    let debug = format!("{config:?}");
    assert!(!debug.contains("smtp-password"));
    assert!(debug.contains("redacted"));
}
