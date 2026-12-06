//! Phase 0 Task 5 — AI provider egress SSRF guards.

use forge_admin_server::http::egress::{guarded_client, validate_provider_base_url};

#[test]
fn rejects_private_and_metadata_hosts() {
    for bad in [
        "http://127.0.0.1/v1",
        "https://localhost/v1",
        "http://169.254.169.254/latest/meta-data",
        "http://10.0.0.1/v1",
        "http://172.31.0.1/v1",
        "file:///etc/passwd",
    ] {
        assert!(
            validate_provider_base_url(bad).is_err(),
            "should reject {bad}"
        );
    }
}

#[test]
fn accepts_public_https_host() {
    validate_provider_base_url("https://api.openai.com/v1").unwrap();
}

#[test]
fn guarded_client_builds() {
    guarded_client().expect("client");
}
