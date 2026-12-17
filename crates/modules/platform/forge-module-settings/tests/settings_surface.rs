//! Settings surface contract: typed keys, ACL scopes, overrides, revision,
//! audit and menu-carried permissions.

use std::collections::BTreeSet;
use std::sync::Arc;

use forge_admin_runtime::{AuditSink, MemoryAuditLog};
use forge_contracts::settings::{SettingsKey, SettingsScope, SettingsWriteAuthority};
use forge_kernel::core::TenantId;
use forge_module_settings::{
    contributed_menu_seeds, contributed_permission_codes, settings_keys, MemorySettingsStore,
    SettingsError, SettingsService, MODULE_ID, SETTINGS_PERMISSION_CODES,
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
        keys.is_empty(),
        "the settings module owns no typed key after the multi-app consumer was removed"
    );
    assert_eq!(deployment_switch().scope, SettingsScope::Deployment);
    assert_eq!(deployment_switch().default, json!(false));
}

#[tokio::test]
async fn resolves_default_then_deployment_then_tenant_override() {
    let (service, _audit) = service();
    let acme = tenant("acme");
    // Deployment-scoped key: default → deployment row only.
    assert!(!service.bool(KEY, None).await.unwrap());
    assert!(!service.bool(KEY, Some(&acme)).await.unwrap());
    let (_, revision) = service
        .update(
            KEY,
            SettingsWriteAuthority::Deployment,
            None,
            json!(true),
            None,
            Some("op"),
        )
        .await
        .expect("deployment write");
    assert_eq!(revision, 1);
    assert!(service.bool(KEY, None).await.unwrap());
    assert!(service.bool(KEY, Some(&acme)).await.unwrap());

    // Tenant-scoped key: default → deployment default → tenant override.
    service
        .set_keys(vec![forge_contracts::settings::SettingsKey::string(
            "ui.welcome.message",
            SettingsScope::Tenant,
            "hello",
        )
        .group("ui")])
        .expect("registry");
    const MESSAGE: &str = "ui.welcome.message";
    assert_eq!(service.value(MESSAGE, Some(&acme)).await.unwrap(), json!("hello"));
    service
        .update(
            MESSAGE,
            SettingsWriteAuthority::Deployment,
            None,
            json!("global"),
            None,
            Some("op"),
        )
        .await
        .expect("deployment default");
    assert_eq!(
        service.value(MESSAGE, Some(&acme)).await.unwrap(),
        json!("global")
    );
    service
        .update(
            MESSAGE,
            SettingsWriteAuthority::Tenant,
            Some(&acme),
            json!("acme"),
            None,
            Some("tenant-admin"),
        )
        .await
        .expect("tenant override");
    assert_eq!(service.value(MESSAGE, Some(&acme)).await.unwrap(), json!("acme"));
    assert_eq!(
        service.value(MESSAGE, Some(&tenant("globex"))).await.unwrap(),
        json!("global")
    );

    assert_eq!(service.revision().await.unwrap(), 3);
    let listed = service.list(Some(&acme)).await.unwrap();
    let entry = listed.iter().find(|entry| entry.key == MESSAGE).unwrap();
    assert!(entry.has_tenant_override);
    assert_eq!(entry.source.as_str(), "tenant");
    assert_eq!(entry.value, json!("acme"));
}

#[tokio::test]
async fn rejects_unknown_key_type_and_scope_mismatches() {
    let (service, _audit) = service();
    let acme = tenant("acme");

    let err = service.bool("ui.unknown.key", None).await.unwrap_err();
    assert!(matches!(err, SettingsError::UnknownKey(_)));

    let err = service
        .update(
            "ui.unknown.key",
            SettingsWriteAuthority::Deployment,
            None,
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
            None,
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
            Some(&acme),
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
            Some(&acme),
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
            None,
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
            Some(&acme),
            json!("hi"),
            None,
            None,
        )
        .await
        .expect("tenant write");
    assert_eq!(
        service
            .value("ui.welcome.message", Some(&acme))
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
            None,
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
