//! Isolated AppConfig for host harness tests (no env mutation).

mod support;

use forge_admin_server::config::AppConfig;
use forge_kernel::runtime::ProcessRole;

#[test]
fn for_test_uses_loopback_safe_defaults_without_real_secrets() {
    let cfg = AppConfig::for_test("postgres://forge:forge@127.0.0.1:5432/forge_test");

    assert_eq!(cfg.listen.host, "127.0.0.1");
    assert_eq!(cfg.listen.port, 0);
    assert_eq!(
        cfg.database_url.as_deref(),
        Some("postgres://forge:forge@127.0.0.1:5432/forge_test")
    );

    assert!(!cfg.expose_docs, "docs must be off in test config");
    assert!(!cfg.captcha_required, "captcha must be off in test config");
    assert!(
        cfg.redis_url.is_none(),
        "redis must stay unset (in-memory-safe)"
    );
    assert!(
        cfg.otlp_endpoint.is_none(),
        "otlp must stay unset (in-memory-safe)"
    );
    assert!(
        cfg.metrics_token.is_none(),
        "metrics token must not invent a secret"
    );
    assert!(!cfg.trust_forwarded);
    assert_eq!(cfg.process_role, ProcessRole::Api);

    // Sentinel password: explicit, non-production, and not a known weak default.
    assert!(
        cfg.admin_password.contains("TEST")
            || cfg.admin_password.contains("test")
            || cfg.admin_password.contains("Harness"),
        "admin_password must be an explicit test sentinel, got {:?}",
        cfg.admin_password
    );
    assert!(
        !matches!(
            cfg.admin_password.to_ascii_lowercase().as_str(),
            "admin123" | "password" | "password1" | "change-me-please" | "admin" | "12345678"
        ),
        "must not use a known weak/real default password"
    );
    assert!(
        cfg.storage.absolute_max_upload_bytes > 0,
        "storage must remain usable for harness uploads"
    );

    // support helpers must not require env mutation to build a config.
    let _maybe_url = support::database_url_from_env();
    let via_support = support::test_config("postgres://x");
    assert_eq!(via_support.listen.port, 0);
    assert!(!via_support.captcha_required);
    assert!(!via_support.expose_docs);
}
