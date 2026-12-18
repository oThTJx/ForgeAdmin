use forge_auth::{unix_now, ApiKeyAuthenticator, ApiKeyError};
use forge_contracts::capability::TenantScope;
use std::time::Duration;

fn auth() -> ApiKeyAuthenticator {
    ApiKeyAuthenticator::new(b"test-pepper-do-not-use-in-prod")
}

#[test]
fn issue_stores_only_keyed_hash_never_plaintext() {
    let keys = auth();
    let issued = keys
        .issue(
            "user-1",
            ["orders.read", "orders.write"],
            None,
            TenantScope::Global,
        )
        .unwrap();

    assert!(issued.plaintext.starts_with("forge_"));
    assert!(issued.plaintext.contains('_'));
    assert_ne!(issued.plaintext, issued.metadata.id);

    let stored = keys.inspect_record(&issued.metadata.id).unwrap();
    assert!(!stored.secret_hash.is_empty());
    assert!(!stored.secret_hash.contains(&issued.plaintext));
    assert!(!issued.plaintext.contains(&stored.secret_hash));
    // Public metadata must not leak the secret either.
    let meta = keys.metadata(&issued.metadata.id).unwrap();
    let debug = format!("{meta:?}");
    assert!(!debug.contains(&issued.plaintext));
}

#[test]
fn authenticate_accepts_valid_key_and_updates_last_used() {
    let keys = auth();
    let issued = keys
        .issue("actor-a", ["scope.a"], None, TenantScope::Global)
        .unwrap();
    assert!(issued.metadata.last_used_at.is_none());

    let meta = keys.authenticate(&issued.plaintext, &["scope.a"]).unwrap();
    assert_eq!(meta.actor, "actor-a");
    assert!(meta.last_used_at.is_some());
    assert_eq!(meta.scopes, vec!["scope.a".to_string()]);

    // Secret still absent from stored metadata after use.
    let again = keys.metadata(&issued.metadata.id).unwrap();
    let dump = format!("{again:?}");
    assert!(!dump.contains(&issued.plaintext));
    assert_eq!(again.last_used_at, meta.last_used_at);
}

#[test]
fn expired_key_is_rejected() {
    let keys = auth();
    let past = unix_now().saturating_sub(60);
    let issued = keys
        .issue("actor", ["s"], Some(past), TenantScope::Global)
        .unwrap();
    let err = keys.authenticate(&issued.plaintext, &["s"]).unwrap_err();
    assert!(matches!(err, ApiKeyError::Expired));
}

#[test]
fn revocation_is_immediate() {
    let keys = auth();
    let issued = keys
        .issue("actor", ["s"], None, TenantScope::Global)
        .unwrap();
    keys.authenticate(&issued.plaintext, &["s"]).unwrap();
    keys.revoke(&issued.metadata.id).unwrap();
    let err = keys.authenticate(&issued.plaintext, &["s"]).unwrap_err();
    assert!(matches!(err, ApiKeyError::Revoked));
}

#[test]
fn scope_is_enforced() {
    let keys = auth();
    let issued = keys
        .issue("actor", ["orders.read"], None, TenantScope::Global)
        .unwrap();
    assert!(keys
        .authenticate(&issued.plaintext, &["orders.read"])
        .is_ok());
    let err = keys
        .authenticate(&issued.plaintext, &["orders.write"])
        .unwrap_err();
    assert!(matches!(err, ApiKeyError::InsufficientScope { .. }));
}

#[test]
fn wrong_secret_and_unknown_prefix_fail() {
    let keys = auth();
    let issued = keys
        .issue("actor", ["s"], None, TenantScope::Global)
        .unwrap();
    let mut bad = issued.plaintext.clone();
    // Flip last character of the secret.
    let last = bad.pop().unwrap();
    bad.push(if last == 'a' { 'b' } else { 'a' });
    assert!(matches!(
        keys.authenticate(&bad, &["s"]).unwrap_err(),
        ApiKeyError::InvalidCredentials
    ));
    assert!(matches!(
        keys.authenticate("forge_deadbeef_notasecret", &["s"])
            .unwrap_err(),
        ApiKeyError::InvalidCredentials
    ));
}

#[test]
fn future_expiry_still_works() {
    let keys = auth();
    let future = unix_now() + Duration::from_secs(3600).as_secs();
    let issued = keys
        .issue("actor", ["s"], Some(future), TenantScope::Global)
        .unwrap();
    assert!(keys.authenticate(&issued.plaintext, &["s"]).is_ok());
}

#[test]
fn validate_enforces_tenant_product_and_feature_bindings() {
    use forge_auth::RequestContext;
    let keys = auth();
    let issued = keys
        .issue_scoped(
            "actor-a",
            ["orders.read"],
            None,
            TenantScope::Tenant(forge_kernel::core::TenantId::new("acme").unwrap()),
            Some("acme:mall".to_string()),
            Some("mall".to_string()),
        )
        .unwrap();
    let context = RequestContext {
        tenant: Some("acme".to_string()),
        tenant_product_id: Some("acme:mall".to_string()),
        feature: Some("mall".to_string()),
    };
    keys.validate(&issued.plaintext, &["orders.read"], &context)
        .unwrap();

    let other_tenant = RequestContext {
        tenant: Some("other".to_string()),
        ..context.clone()
    };
    assert_eq!(
        keys.validate(&issued.plaintext, &["orders.read"], &other_tenant)
            .unwrap_err(),
        ApiKeyError::TenantMismatch
    );
    let missing_tenant = RequestContext {
        tenant: None,
        ..context.clone()
    };
    assert_eq!(
        keys.validate(&issued.plaintext, &["orders.read"], &missing_tenant)
            .unwrap_err(),
        ApiKeyError::TenantMismatch
    );
    let other_product = RequestContext {
        tenant_product_id: Some("acme:cms".to_string()),
        ..context.clone()
    };
    assert_eq!(
        keys.validate(&issued.plaintext, &["orders.read"], &other_product)
            .unwrap_err(),
        ApiKeyError::ProductMismatch
    );
    let other_feature = RequestContext {
        feature: Some("cms".to_string()),
        ..context.clone()
    };
    assert_eq!(
        keys.validate(&issued.plaintext, &["orders.read"], &other_feature)
            .unwrap_err(),
        ApiKeyError::FeatureMismatch
    );
    assert_eq!(
        keys.validate(&issued.plaintext, &["orders.write"], &context)
            .unwrap_err(),
        ApiKeyError::InsufficientScope {
            missing: "orders.write".to_string()
        }
    );
}

#[test]
fn validate_rejects_expired_keys() {
    use forge_auth::RequestContext;
    let keys = auth();
    let issued = keys
        .issue_scoped(
            "actor-a",
            ["orders.read"],
            Some(unix_now().saturating_sub(1)),
            TenantScope::Global,
            None,
            None,
        )
        .unwrap();
    let context = RequestContext::default();
    let required: [&str; 0] = [];
    assert_eq!(
        keys.validate(&issued.plaintext, &required, &context)
            .unwrap_err(),
        ApiKeyError::Expired
    );
    let _ = Duration::from_secs(0);
}
