use forge_admin_server::wiring::integration_drivers::smtp_from_row;
use forge_module_integrations::{ConnectionStore, MemoryConnectionStore};
use serde_json::json;
use std::sync::Arc;

fn store() -> Arc<dyn ConnectionStore> {
    Arc::new(MemoryConnectionStore::with_pepper(b"smtp-validation-pepper").unwrap())
}

#[tokio::test]
async fn smtp_rejects_zero_connection_timeout() {
    let config = json!({
        "host": "smtp.example.com",
        "from": "noreply@example.com",
        "tls": "starttls",
        "connection_timeout_seconds": 0,
        "timeout_seconds": 20
    });
    let error = smtp_from_row(&config, &store(), "smtp").await.unwrap_err();
    assert!(error.contains("connection_timeout_seconds"));
}

#[tokio::test]
async fn smtp_rejects_zero_total_timeout() {
    let config = json!({
        "host": "smtp.example.com",
        "from": "noreply@example.com",
        "tls": "starttls",
        "connection_timeout_seconds": 10,
        "timeout_seconds": 0
    });
    let error = smtp_from_row(&config, &store(), "smtp").await.unwrap_err();
    assert!(error.contains("timeout_seconds"));
}
