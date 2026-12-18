use forge_module_integrations::{
    ConnectionScope, ConnectionStore, IntegrationAdminStore, MemoryConnectionStore,
    MemoryIntegrationAdminStore,
};
use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, MerchantCredential,
    MerchantCredentialId, ProviderKey,
};
use std::collections::BTreeMap;
use std::sync::Arc;

fn application(id: &str, tenant: &str, app_id: &str) -> IntegrationApplication {
    IntegrationApplication {
        id: ApplicationId::new(id),
        tenant_id: tenant.into(),
        connection_id: String::new(),
        provider: ProviderKey::wechat(),
        app_type: IntegrationApplicationType::WechatMiniProgram,
        app_id: app_id.into(),
        display_name: id.into(),
        enabled: true,
        config_version: 1,
    }
}

fn merchant(id: &str, tenant: &str, merchant_id: &str) -> MerchantCredential {
    MerchantCredential {
        id: MerchantCredentialId::new(id),
        tenant_id: tenant.into(),
        connection_id: String::new(),
        provider: ProviderKey::wechat(),
        merchant_id: merchant_id.into(),
        display_name: id.into(),
        enabled: true,
        config_version: 1,
    }
}

#[tokio::test]
async fn merchant_secret_is_write_only_and_readable_by_connection() {
    let connections = Arc::new(MemoryConnectionStore::with_pepper(b"test").unwrap());
    let config = MemoryIntegrationAdminStore::new(connections.clone());
    let scope = ConnectionScope::tenant("acme").unwrap();
    let merchant = config
        .upsert_merchant(
            &scope,
            MerchantCredential {
                id: MerchantCredentialId::new("merchant-1"),
                tenant_id: "acme".into(),
                connection_id: String::new(),
                provider: ProviderKey::wechat(),
                merchant_id: "mch-1".into(),
                display_name: "Merchant".into(),
                enabled: true,
                config_version: 1,
            },
            BTreeMap::from([("private_key".into(), Some("secret-value".into()))]),
        )
        .await
        .unwrap();
    let listed = config.list_merchants(&scope).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert!(!serde_json::to_string(&listed)
        .unwrap()
        .contains("secret-value"));
    assert_eq!(
        connections
            .secret_by_connection(&scope, &merchant.connection_id, "private_key")
            .await
            .unwrap()
            .as_deref(),
        Some("secret-value")
    );
}

#[tokio::test]
async fn tenant_cannot_create_duplicate_provider_application_identity() {
    let connections = Arc::new(MemoryConnectionStore::with_pepper(b"test").unwrap());
    let config = MemoryIntegrationAdminStore::new(connections);
    config
        .upsert_application(
            &ConnectionScope::tenant("tenant-a").unwrap(),
            application("app-a", "tenant-a", "wx-same"),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    assert!(config
        .upsert_application(
            &ConnectionScope::tenant("tenant-b").unwrap(),
            application("app-b", "tenant-b", "wx-same"),
            BTreeMap::new(),
        )
        .await
        .is_err());
}

#[tokio::test]
async fn tenant_product_applications_and_merchants_are_isolated_per_instance() {
    let connections = Arc::new(MemoryConnectionStore::with_pepper(b"test").unwrap());
    let config = MemoryIntegrationAdminStore::new(connections.clone());
    let tenant_scope = ConnectionScope::tenant("acme").unwrap();
    let product_a = ConnectionScope::tenant_product("acme", "tp-a").unwrap();
    let product_b = ConnectionScope::tenant_product("acme", "tp-b").unwrap();

    config
        .upsert_application(
            &tenant_scope,
            application("app-tenant", "acme", "wx-tenant"),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    let saved = config
        .upsert_application(
            &product_a,
            application("app-a", "acme", "wx-a"),
            BTreeMap::from([("app_secret".into(), Some("secret-a".into()))]),
        )
        .await
        .unwrap();
    config
        .upsert_application(
            &product_b,
            application("app-b", "acme", "wx-b"),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    config
        .upsert_merchant(
            &product_a,
            merchant("mch-a", "acme", "mch-a"),
            BTreeMap::from([("private_key".into(), Some("key-a".into()))]),
        )
        .await
        .unwrap();

    // Explicit scope match only: each scope lists only its own rows.
    let tenant_rows = config.list_applications(&tenant_scope).await.unwrap();
    assert_eq!(tenant_rows.len(), 1);
    assert_eq!(tenant_rows[0].id.as_str(), "app-tenant");
    let a_rows = config.list_applications(&product_a).await.unwrap();
    assert_eq!(a_rows.len(), 1);
    assert_eq!(a_rows[0].id.as_str(), "app-a");
    let b_rows = config.list_applications(&product_b).await.unwrap();
    assert_eq!(b_rows.len(), 1);
    assert_eq!(b_rows[0].id.as_str(), "app-b");

    assert_eq!(config.list_merchants(&product_a).await.unwrap().len(), 1);
    assert!(config.list_merchants(&product_b).await.unwrap().is_empty());
    assert!(config
        .list_merchants(&tenant_scope)
        .await
        .unwrap()
        .is_empty());

    // Secrets live in the matching tenant-product connection scope only.
    assert_eq!(
        connections
            .secret_by_connection(&product_a, &saved.connection_id, "app_secret")
            .await
            .unwrap()
            .as_deref(),
        Some("secret-a")
    );
    assert!(connections
        .secret_by_connection(&product_b, &saved.connection_id, "app_secret")
        .await
        .unwrap()
        .is_none());
    assert!(connections
        .secret_by_connection(&tenant_scope, &saved.connection_id, "app_secret")
        .await
        .unwrap()
        .is_none());

    // Cross-scope updates and tenant_id mismatches fail closed.
    assert!(config
        .upsert_application(
            &product_b,
            application("app-a", "acme", "wx-a"),
            BTreeMap::new(),
        )
        .await
        .is_err());
    assert!(config
        .upsert_application(
            &product_a,
            application("app-bad", "globex", "wx-bad"),
            BTreeMap::new(),
        )
        .await
        .is_err());
    assert!(config
        .upsert_application(
            &ConnectionScope::Deployment,
            application("app-dep", "acme", "wx-dep"),
            BTreeMap::new(),
        )
        .await
        .is_err());
}

#[tokio::test]
async fn runtime_snapshot_loads_only_the_active_product_scope() {
    use forge_kernel::core::{with_tenant_product, TenantId, TenantProductScope};
    use forge_module_integrations_api::IntegrationCatalog;

    let connections = Arc::new(MemoryConnectionStore::with_pepper(b"test").unwrap());
    let config = MemoryIntegrationAdminStore::new(connections);
    let tenant_scope = ConnectionScope::tenant("acme").unwrap();
    let product_a = ConnectionScope::tenant_product("acme", "acme:tp-a").unwrap();
    let product_b = ConnectionScope::tenant_product("acme", "acme:tp-b").unwrap();

    config
        .upsert_application(
            &tenant_scope,
            application("app-tenant", "acme", "wx-tenant"),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    config
        .upsert_application(
            &product_a,
            application("app-a", "acme", "wx-a"),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    config
        .upsert_application(
            &product_b,
            application("app-b", "acme", "wx-b"),
            BTreeMap::new(),
        )
        .await
        .unwrap();

    let tenant_snapshot = config
        .load_snapshot(forge_module_integrations::IntegrationScope::Tenant {
            tenant_id: "acme".into(),
        })
        .await
        .unwrap();
    assert_eq!(tenant_snapshot.applications.len(), 1);
    assert_eq!(tenant_snapshot.applications[0].id.as_str(), "app-tenant");

    let scope_a = TenantProductScope {
        tenant_id: TenantId::new("acme").unwrap(),
        tenant_product_id: "acme:tp-a".into(),
    };
    let snapshot_a = with_tenant_product(
        scope_a,
        config.load_snapshot(forge_module_integrations::IntegrationScope::TenantProduct {
            tenant_id: "acme".into(),
            tenant_product_id: "acme:tp-a".into(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(snapshot_a.applications.len(), 1);
    assert_eq!(snapshot_a.applications[0].id.as_str(), "app-a");

    let scope_b = TenantProductScope {
        tenant_id: TenantId::new("acme").unwrap(),
        tenant_product_id: "acme:tp-b".into(),
    };
    let snapshot_b = with_tenant_product(
        scope_b,
        config.load_snapshot(forge_module_integrations::IntegrationScope::TenantProduct {
            tenant_id: "acme".into(),
            tenant_product_id: "acme:tp-b".into(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(snapshot_b.applications.len(), 1);
    assert_eq!(snapshot_b.applications[0].id.as_str(), "app-b");
}
