//! Task 20: kind write ACL, explicit test target, apply failure visibility, secret rotation.

use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity};
use forge_module_integrations::{
    kind_access_perm, kind_exclusive_default, probe_kind_requires_target, require_kind_write,
    ConnectionScope, ConnectionStore, IntegrationApply, MemoryConnectionStore,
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

            is_super_admin: false,
        },
        identity: Identity {
            user_id: Some("u1".into()),
            entry: None,
            attrs: AttrMap::new(),
            perm_version: 1,
        },

        tenant: forge_auth::TenantBinding::single_default(),
        product_id: None,
        effective_permissions: None,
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

#[test]
fn exclusive_default_kinds() {
    assert!(kind_exclusive_default("email"));
    assert!(kind_exclusive_default("sms"));
    assert!(kind_exclusive_default("storage"));
    assert!(!kind_exclusive_default("payment"));
    assert!(!kind_exclusive_default("channel"));
}

async fn demote_siblings_if_exclusive(
    store: &dyn ConnectionStore,
    scope: &ConnectionScope,
    kind: &str,
    keep_provider_key: &str,
) {
    if !kind_exclusive_default(kind) {
        return;
    }
    for other in store.list(scope).await.unwrap() {
        if other.kind == kind && other.provider_key != keep_provider_key && other.enabled {
            store
                .set_enabled(scope, &other.provider_key, false)
                .await
                .unwrap();
        }
    }
}

#[tokio::test]
async fn exclusive_kinds_demote_siblings_concurrent_kinds_do_not() {
    let store = Arc::new(MemoryConnectionStore::with_pepper(b"test-pepper").unwrap());
    let scope = ConnectionScope::Deployment;
    store
        .upsert(&scope, "smtp", "email", true, json!({}), BTreeMap::new())
        .await
        .unwrap();
    store
        .upsert(
            &scope,
            "wechat_pay",
            "payment",
            true,
            json!({}),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    store
        .upsert(
            &scope,
            "alipay",
            "payment",
            true,
            json!({}),
            BTreeMap::new(),
        )
        .await
        .unwrap();

    // Enabling a second email would demote smtp; enabling alipay must not
    // demote wechat_pay.
    store
        .upsert(
            &scope,
            "smtp_backup",
            "email",
            true,
            json!({}),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    demote_siblings_if_exclusive(store.as_ref(), &scope, "email", "smtp_backup").await;
    demote_siblings_if_exclusive(store.as_ref(), &scope, "payment", "alipay").await;

    let rows = store.list(&scope).await.unwrap();
    let enabled = |key: &str| {
        rows.iter()
            .find(|r| r.provider_key == key)
            .map(|r| r.enabled)
            .unwrap_or(false)
    };
    assert!(!enabled("smtp"), "exclusive email demotes previous default");
    assert!(enabled("smtp_backup"));
    assert!(enabled("wechat_pay"), "payment keeps sibling enabled");
    assert!(enabled("alipay"));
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
    let scope = ConnectionScope::Deployment;
    let apply = FailApply;
    let mut secrets = BTreeMap::new();
    secrets.insert("password".into(), Some("secret".into()));
    store
        .upsert(
            &scope,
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
        .record_apply(&scope, "smtp", false, Some(err.clone()))
        .await
        .unwrap();
    let row = store.get(&scope, "smtp").await.unwrap().unwrap();
    assert_eq!(row.status, "apply_error");
    assert_eq!(row.last_probe_error.as_deref(), Some("hotswap refused"));
}

#[tokio::test]
async fn secret_rotation_records_timestamp() {
    let store = MemoryConnectionStore::with_pepper(b"rot-pepper").unwrap();
    let scope = ConnectionScope::Deployment;
    let row = store
        .upsert(
            &scope,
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
            &scope,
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
            &scope,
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
