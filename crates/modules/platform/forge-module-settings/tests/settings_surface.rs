//! Settings surface contract: typed keys, ACL scopes, overrides, revision,
//! audit and menu-carried permissions.

use std::collections::BTreeSet;
use std::sync::Arc;

use forge_admin_runtime::{AuditSink, MemoryAuditLog};
use forge_contracts::settings::{SettingsKey, SettingsScope, SettingsWriteAuthority};
use forge_kernel::core::TenantId;
use forge_module_settings::{
    contributed_menu_seeds, contributed_permission_codes, settings_keys, MemorySettingsStore,
    SettingsContext, SettingsError, SettingsService, MODULE_ID, SETTINGS_PERMISSION_CODES,
};
use serde_json::json;

fn service() -> (Arc<SettingsService>, Arc<MemoryAuditLog>) {
    let audit = MemoryAuditLog::shared();
    let sink: Arc<dyn AuditSink> = audit.clone();
    let service = Arc::new(SettingsService::new(MemorySettingsStore::shared(), sink));
    service
        .set_keys(vec![deployment_switch()])
        .expect("registry");
    (service, audit)
}

fn tenant(id: &str) -> TenantId {
    TenantId::new(id).expect("tenant id")
}

fn deployment() -> SettingsContext {
    SettingsContext::deployment()
}

fn tenant_ctx(id: &str) -> SettingsContext {
    SettingsContext::tenant(id)
}

/// Test-only deployment-scoped key: the module itself owns no typed key.
fn deployment_switch() -> SettingsKey {
    SettingsKey::bool(KEY, SettingsScope::Deployment, false).group("ui")
}

const KEY: &str = "ui.test.deployment_switch";

#[test]
fn contribution_declares_platform_module_and_carried_permissions() {
    let descriptor = forge_module_settings::catalog_descriptor();
    assert_eq!(
        descriptor.module_kind,
        forge_kernel::module::ModuleKind::Platform
    );
    assert_eq!(descriptor.id.as_str(), MODULE_ID);
    assert!(descriptor.hosts.is_empty());

    let seeds = contributed_menu_seeds();
    assert!(!seeds.is_empty());
    for seed in &seeds {
        assert_eq!(seed.owner_id, MODULE_ID, "{}: owner", seed.id);
        assert!(!seed.title_i18n.is_empty(), "{}: title_i18n", seed.id);
    }
    let page = seeds
        .iter()
        .find(|seed| seed.menu_type == "menu")
        .expect("settings page menu");
    assert!(page.parent_id.is_none());
    assert_eq!(page.path.as_deref(), Some("/admin/settings"));
    assert_eq!(page.permission.as_deref(), Some("settings.access"));

    let carried: BTreeSet<&str> = seeds
        .iter()
        .filter_map(|seed| seed.permission.as_deref())
        .collect();
    let codes = contributed_permission_codes();
    assert_eq!(
        codes,
        SETTINGS_PERMISSION_CODES
            .iter()
            .map(|code| code.to_string())
            .collect::<Vec<_>>()
    );
    for code in SETTINGS_PERMISSION_CODES {
        assert!(
            carried.contains(code),
            "{code} is not carried by a menu node"
        );
    }

    let keys = settings_keys();
    assert!(
        keys.iter().any(|key| key.key == "system_channel.smtp.host"
            && key.scope == SettingsScope::Deployment),
        "system channel keys are deployment-scoped"
    );
    assert!(seeds.iter().any(|seed| seed.id == "settings.deployment"));
    assert_eq!(deployment_switch().scope, SettingsScope::Deployment);
    assert_eq!(deployment_switch().default, json!(false));
}

#[tokio::test]
async fn resolves_default_then_deployment_then_tenant_override() {
    let (service, _audit) = service();
    let acme = tenant("acme");
    // Deployment-scoped key: default → deployment row only; tenant contexts
    // are rejected (strict scope, no cross-scope read).
    assert!(!service.bool(KEY, &deployment()).await.unwrap());
    let err = service.bool(KEY, &tenant_ctx("acme")).await.unwrap_err();
    assert!(matches!(err, SettingsError::TenantNotAllowed { .. }));
    let (_, revision) = service
        .update(
            KEY,
            SettingsWriteAuthority::Deployment,
            &deployment(),
            json!(true),
            None,
            Some("op"),
        )
        .await
        .expect("deployment write");
    assert_eq!(revision, 1);
    assert!(service.bool(KEY, &deployment()).await.unwrap());
    let err = service.bool(KEY, &tenant_ctx("acme")).await.unwrap_err();
    assert!(matches!(err, SettingsError::TenantNotAllowed { .. }));

    // Tenant-scoped key: default → tenant override (strict scope, no cross-scope fallback).
    service
        .set_keys(vec![forge_contracts::settings::SettingsKey::string(
            "ui.welcome.message",
            SettingsScope::Tenant,
            "hello",
        )
        .group("ui")])
        .expect("registry");
    const MESSAGE: &str = "ui.welcome.message";
    assert_eq!(service.value(MESSAGE, &tenant_ctx("acme")).await.unwrap(), json!("hello"));
    let err = service
        .update(
            MESSAGE,
            SettingsWriteAuthority::Deployment,
            &deployment(),
            json!("global"),
            None,
            Some("op"),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, SettingsError::ScopeMismatch { .. }));
    service
        .update(
            MESSAGE,
            SettingsWriteAuthority::Tenant,
            &tenant_ctx("acme"),
            json!("acme"),
            None,
            Some("tenant-admin"),
        )
        .await
        .expect("tenant override");
    assert_eq!(service.value(MESSAGE, &tenant_ctx("acme")).await.unwrap(), json!("acme"));
    assert_eq!(
        service.value(MESSAGE, &tenant_ctx("globex")).await.unwrap(),
        json!("hello")
    );

    assert_eq!(service.revision().await.unwrap(), 2);
    let listed = service.list(&tenant_ctx("acme")).await.unwrap();
    let entry = listed.iter().find(|entry| entry.key == MESSAGE).unwrap();
    assert!(entry.has_tenant_override);
    assert_eq!(entry.source.as_str(), "tenant");
    assert_eq!(entry.value, json!("acme"));
}

#[tokio::test]
async fn rejects_unknown_key_type_and_scope_mismatches() {
    let (service, _audit) = service();
    let acme = tenant("acme");

    let err = service.bool("ui.unknown.key", &deployment()).await.unwrap_err();
    assert!(matches!(err, SettingsError::UnknownKey(_)));

    let err = service
        .update(
            "ui.unknown.key",
            SettingsWriteAuthority::Deployment,
            &deployment(),
            json!(true),
            None,
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, SettingsError::UnknownKey(_)));

    let err = service
        .update(
            KEY,
            SettingsWriteAuthority::Deployment,
            &deployment(),
            json!("yes"),
            None,
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, SettingsError::TypeMismatch { .. }));

    // Deployment keys cannot be written as tenant scope, nor with a tenant.
    let err = service
        .update(
            KEY,
            SettingsWriteAuthority::Tenant,
            &tenant_ctx("acme"),
            json!(true),
            None,
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, SettingsError::ScopeMismatch { .. }));

    let err = service
        .update(
            KEY,
            SettingsWriteAuthority::Deployment,
            &tenant_ctx("acme"),
            json!(true),
            None,
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, SettingsError::TenantNotAllowed { .. }));

    // Nothing was persisted by the rejected writes.
    assert_eq!(service.revision().await.unwrap(), 0);
}

#[tokio::test]
async fn tenant_scoped_keys_require_a_tenant() {
    let (service, _audit) = service();
    service
        .set_keys(vec![forge_contracts::settings::SettingsKey::string(
            "ui.welcome.message",
            SettingsScope::Tenant,
            "hello",
        )
        .group("ui")])
        .unwrap();
    let err = service
        .update(
            "ui.welcome.message",
            SettingsWriteAuthority::Tenant,
            &deployment(),
            json!("hi"),
            None,
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, SettingsError::TenantRequired { .. }));

    let acme = tenant("acme");
    service
        .update(
            "ui.welcome.message",
            SettingsWriteAuthority::Tenant,
            &tenant_ctx("acme"),
            json!("hi"),
            None,
            None,
        )
        .await
        .expect("tenant write");
    assert_eq!(
        service
            .value("ui.welcome.message", &tenant_ctx("acme"))
            .await
            .unwrap(),
        json!("hi")
    );
}

#[tokio::test]
async fn duplicate_key_registration_is_rejected() {
    let (service, _audit) = service();
    let duplicated = vec![deployment_switch(), deployment_switch()];
    let err = service.set_keys(duplicated).unwrap_err();
    assert!(matches!(err, SettingsError::DuplicateKey(_)));
}

#[tokio::test]
async fn deployments_writes_are_audited() {
    let (service, audit) = service();
    service
        .update(
            KEY,
            SettingsWriteAuthority::Deployment,
            &deployment(),
            json!(true),
            Some("rollout".into()),
            Some("op"),
        )
        .await
        .unwrap();
    let entries = audit.list_recent(10).await;
    let entry = entries
        .iter()
        .find(|entry| entry.resource_id == "settings")
        .expect("audited settings write");
    assert_eq!(entry.action, "settings.write");
    assert_eq!(entry.record_id.as_deref(), Some(KEY));
    assert_eq!(entry.after.as_ref(), Some(&json!(true)));
}

#[tokio::test]
async fn secret_writes_are_audited_masked_and_encrypted_at_rest() {
    std::env::set_var("FORGE_SETTINGS_ENCRYPTION_KEY", "test-settings-key");
    let store = MemorySettingsStore::shared();
    let audit = MemoryAuditLog::shared();
    let sink: Arc<dyn AuditSink> = audit.clone();
    let service = Arc::new(SettingsService::new(store.clone(), sink));
    const SECRET: &str = "system_channel.smtp.password";
    service
        .set_keys(vec![forge_contracts::settings::SettingsKey::string(
            SECRET,
            SettingsScope::Deployment,
            "",
        )
        .group("system_channel")])
        .unwrap();
    let (entry, _) = service
        .update(
            SECRET,
            SettingsWriteAuthority::Deployment,
            &deployment(),
            json!("super-secret-value"),
            None,
            Some("op"),
        )
        .await
        .unwrap();
    assert_eq!(entry.value, json!("super-secret-value"));
    let entries = audit.list_recent(10).await;
    let write = entries
        .iter()
        .find(|row| row.record_id.as_deref() == Some(SECRET))
        .expect("audited secret write");
    assert_eq!(write.after.as_ref(), Some(&json!("***")));
    assert_ne!(write.after.as_ref(), Some(&json!("super-secret-value")));
    let rows = store.list().await.unwrap();
    let stored = rows
        .iter()
        .find(|row| row.key == SECRET)
        .and_then(|row| row.value.as_str())
        .unwrap_or_default();
    assert!(
        stored.starts_with("enc:v1:") && !stored.contains("super-secret-value"),
        "secret must be encrypted at rest: {stored:?}"
    );
}

#[tokio::test]
async fn tenant_product_scope_is_strict_and_isolated_per_instance() {
    let (service, _audit) = service();
    service
        .set_keys(vec![forge_contracts::settings::SettingsKey::string(
            "mall.sms.sender",
            SettingsScope::TenantProduct,
            "default-sender",
        )
        .group("mall")])
        .expect("registry");
    const PRODUCT_KEY: &str = "mall.sms.sender";
    let p1 = SettingsContext::tenant_product("acme", "acme:mall");
    let p2 = SettingsContext::tenant_product("acme", "acme:crm");

    assert_eq!(
        service.value(PRODUCT_KEY, &p1).await.unwrap(),
        json!("default-sender")
    );
    let err = service
        .update(
            PRODUCT_KEY,
            SettingsWriteAuthority::Tenant,
            &tenant_ctx("acme"),
            json!("tenant-leak"),
            None,
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, SettingsError::ScopeMismatch { .. }));

    service
        .update(
            PRODUCT_KEY,
            SettingsWriteAuthority::TenantProduct,
            &p1,
            json!("mall-sender"),
            None,
            Some("op"),
        )
        .await
        .expect("product write");
    assert_eq!(service.value(PRODUCT_KEY, &p1).await.unwrap(), json!("mall-sender"));
    assert_eq!(
        service.value(PRODUCT_KEY, &p2).await.unwrap(),
        json!("default-sender"),
        "no cross-instance fallback"
    );

    // Tenant shell cannot evaluate a tenant_product key without a product pin.
    let err = service
        .value(PRODUCT_KEY, &tenant_ctx("acme"))
        .await
        .unwrap_err();
    assert!(matches!(err, SettingsError::TenantProductRequired { .. }));

    let err = service
        .update(
            PRODUCT_KEY,
            SettingsWriteAuthority::TenantProduct,
            &SettingsContext::deployment(),
            json!("x"),
            None,
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, SettingsError::TenantRequired { .. }));
}
