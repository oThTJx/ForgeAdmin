//! Task 20: kind write ACL, explicit test target, apply failure visibility, secret rotation.

use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity};
use forge_module_integrations::{
    kind_access_perm, probe_kind_requires_target, require_kind_write, ConnectionStore,
    IntegrationApply, MemoryConnectionStore,
};
use forge_web_axum::WebError;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

fn user_with(perms: &[&str]) -> CurrentUser {
    CurrentUser {
        session_id: "s1".into(),
        user: UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: perms.iter().map(|s| (*s).to_string()).collect(),
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
        },
        identity: Identity {
            user_id: Some("u1".into()),
            entry: None,
            attrs: AttrMap::new(),
            perm_version: 1,
        },
    }
}

#[test]
fn umbrella_only_write_forbidden() {
    let user = user_with(&["integrations.access", "integrations.update"]);
    let err = require_kind_write(&user, "email").unwrap_err();
    assert!(matches!(err, WebError::Forbidden(_)));
    assert_eq!(kind_access_perm("email"), "integrations.mail.access");
}

#[test]
fn kind_write_allowed() {
    let user = user_with(&["integrations.update", "integrations.mail.access"]);
    assert!(require_kind_write(&user, "email").is_ok());

    let star = user_with(&["*"]);
    assert!(require_kind_write(&star, "sms").is_ok());
}

#[test]
fn test_target_required_for_mail_sms() {
    assert!(probe_kind_requires_target("email"));
    assert!(probe_kind_requires_target("sms"));
    assert!(!probe_kind_requires_target("storage"));
    assert!(!probe_kind_requires_target("payment"));
}

struct FailApply;

#[async_trait::async_trait]
impl IntegrationApply for FailApply {
    async fn after_save(&self, _provider_key: &str) -> Result<(), String> {
        Err("hotswap refused".into())
    }

    async fn probe(&self, _provider_key: &str, _target: Option<&str>) -> Result<(), String> {
        Ok(())
    }
}

#[tokio::test]
async fn apply_failure_marks_status() {
    let store = Arc::new(MemoryConnectionStore::with_pepper(b"test-pepper").unwrap());
    let apply = FailApply;
    let mut secrets = BTreeMap::new();
    secrets.insert("password".into(), Some("secret".into()));
    store
        .upsert(
            "smtp",
            "email",
            true,
            json!({ "host": "smtp.example", "from": "a@b.c" }),
            secrets,
        )
        .await
        .unwrap();

    let err = apply.after_save("smtp").await.unwrap_err();
    store
        .record_apply("smtp", false, Some(err.clone()))
        .await
        .unwrap();
    let row = store.get("smtp").await.unwrap().unwrap();
    assert_eq!(row.status, "apply_error");
    assert_eq!(row.last_probe_error.as_deref(), Some("hotswap refused"));
}

#[tokio::test]
async fn secret_rotation_records_timestamp() {
    let store = MemoryConnectionStore::with_pepper(b"rot-pepper").unwrap();
    let row = store
        .upsert(
            "smtp",
            "email",
            true,
            json!({}),
            BTreeMap::from([("password".into(), Some("p1".into()))]),
        )
        .await
        .unwrap();
    assert!(
        row.last_secret_rotated_at.is_some(),
        "setting a secret must stamp last_secret_rotated_at"
    );
    let first = row.last_secret_rotated_at.clone().unwrap();

    // Config-only upsert keeps prior stamp.
    let row2 = store
        .upsert(
            "smtp",
            "email",
            true,
            json!({ "host": "x" }),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    assert_eq!(row2.last_secret_rotated_at.as_deref(), Some(first.as_str()));

    // Another secret set refreshes the stamp (same second is ok; just ensure Some).
    let row3 = store
        .upsert(
            "smtp",
            "email",
            true,
            json!({ "host": "x" }),
            BTreeMap::from([("password".into(), Some("p2".into()))]),
        )
        .await
        .unwrap();
    assert!(row3.last_secret_rotated_at.is_some());
}
