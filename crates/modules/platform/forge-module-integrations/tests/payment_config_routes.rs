use forge_module_integrations::{
    ConnectionStore, IntegrationAdminStore, MemoryConnectionStore, MemoryIntegrationAdminStore,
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

#[tokio::test]
async fn merchant_secret_is_write_only_and_readable_by_connection() {
    let connections = Arc::new(MemoryConnectionStore::with_pepper(b"test").unwrap());
    let config = MemoryIntegrationAdminStore::new(connections.clone());
    let merchant = config
        .upsert_merchant(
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
    let listed = config.list_merchants("acme").await.unwrap();
    assert_eq!(listed.len(), 1);
    assert!(!serde_json::to_string(&listed)
        .unwrap()
        .contains("secret-value"));
    assert_eq!(
        connections
            .secret_by_connection(&merchant.connection_id, "private_key")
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
        .upsert_application(application("app-a", "tenant-a", "wx-same"), BTreeMap::new())
        .await
        .unwrap();
    assert!(config
        .upsert_application(application("app-b", "tenant-b", "wx-same"), BTreeMap::new(),)
        .await
        .is_err());
}
