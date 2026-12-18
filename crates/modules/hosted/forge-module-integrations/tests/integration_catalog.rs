use forge_module_integrations::{
    resolve_application_secret, ConnectionScope, ConnectionStore, MemoryConnectionStore,
    MemoryIntegrationCatalog,
};
use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, IntegrationCatalog,
    IntegrationSnapshot, MerchantCredential, MerchantCredentialId, ProviderKey,
};
use std::collections::BTreeMap;
use std::sync::Arc;

fn application(
    id: &str,
    tenant_id: &str,
    connection_id: &str,
    app_type: IntegrationApplicationType,
    app_id: &str,
) -> IntegrationApplication {
    IntegrationApplication {
        id: ApplicationId::new(id),
        tenant_id: tenant_id.into(),
        connection_id: connection_id.into(),
        provider: ProviderKey::wechat(),
        app_type,
        app_id: app_id.into(),
        display_name: id.into(),
        enabled: true,
        config_version: 1,
    }
}

#[tokio::test]
async fn catalog_keeps_multiple_app_ids_and_isolates_tenants() {
    let snapshot = IntegrationSnapshot {
        generation: 1,
        applications: vec![
            application(
                "app_oa",
                "acme",
                "conn_oa",
                IntegrationApplicationType::WechatOfficialAccount,
                "wx_oa",
            ),
            application(
                "app_mnp",
                "acme",
                "conn_mnp",
                IntegrationApplicationType::WechatMiniProgram,
                "wx_mnp",
            ),
        ],
        merchants: Vec::<MerchantCredential>::new(),
        trust_keys: Vec::new(),
    };
    let catalog = MemoryIntegrationCatalog::new(snapshot).unwrap();
    let acme = forge_module_integrations::IntegrationScope::Tenant {
        tenant_id: "acme".into(),
    };
    assert_eq!(
        catalog
            .load_snapshot(acme)
            .await
            .unwrap()
            .applications_for("acme", &ProviderKey::wechat())
            .len(),
        2
    );
    let other = forge_module_integrations::IntegrationScope::Tenant {
        tenant_id: "other".into(),
    };
    assert!(catalog
        .load_snapshot(other)
        .await
        .unwrap()
        .application(&ApplicationId::new("app_mnp"))
        .is_none());
}

#[tokio::test]
async fn duplicate_provider_identity_across_tenants_is_rejected() {
    let snapshot = IntegrationSnapshot {
        generation: 1,
        applications: vec![
            application(
                "app_a",
                "tenant-a",
                "conn_a",
                IntegrationApplicationType::WechatMiniProgram,
                "wx_same",
            ),
            application(
                "app_b",
                "tenant-b",
                "conn_b",
                IntegrationApplicationType::WechatMiniProgram,
                "wx_same",
            ),
        ],
        merchants: Vec::<MerchantCredential>::new(),
        trust_keys: Vec::new(),
    };
    let err = MemoryIntegrationCatalog::new(snapshot).unwrap_err();
    assert_eq!(err.code(), "INTEGRATION_CONFLICT");
}

#[tokio::test]
async fn application_secret_is_read_through_connection_id() {
    let store = Arc::new(MemoryConnectionStore::with_pepper(b"test-pepper").unwrap());
    let scope = ConnectionScope::tenant("acme").unwrap();
    let connection = store
        .upsert(
            &scope,
            "application:app_mnp",
            "integration_application",
            true,
            serde_json::json!({"app_id": "wx_mnp"}),
            BTreeMap::from([("app_secret".into(), Some("secret-value".into()))]),
        )
        .await
        .unwrap();
    let snapshot = IntegrationSnapshot {
        generation: 1,
        applications: vec![application(
            "app_mnp",
            "acme",
            &connection.id,
            IntegrationApplicationType::WechatMiniProgram,
            "wx_mnp",
        )],
        merchants: vec![MerchantCredential {
            id: MerchantCredentialId::new("merchant_1"),
            tenant_id: "acme".into(),
            connection_id: "merchant_conn".into(),
            provider: ProviderKey::wechat(),
            merchant_id: "mch_1".into(),
            display_name: "Merchant".into(),
            enabled: true,
            config_version: 1,
        }],
        trust_keys: Vec::new(),
    };
    let catalog = MemoryIntegrationCatalog::new(snapshot).unwrap();
    let resolved = resolve_application_secret(
        &catalog,
        store.as_ref(),
        &scope,
        &ApplicationId::new("app_mnp"),
        "app_secret",
    )
    .await
    .unwrap();
    assert_eq!(resolved.application.app_id, "wx_mnp");
    assert_eq!(resolved.secret, "secret-value");
}

#[tokio::test]
async fn product_scope_secret_never_reads_tenant_rows() {
    let store = Arc::new(MemoryConnectionStore::with_pepper(b"test-pepper").unwrap());
    let scope = ConnectionScope::tenant("acme").unwrap();
    let connection = store
        .upsert(
            &scope,
            "application:app_mnp",
            "integration_application",
            true,
            serde_json::json!({"app_id": "wx_mnp"}),
            BTreeMap::from([("app_secret".into(), Some("tenant-secret".into()))]),
        )
        .await
        .unwrap();
    let catalog = MemoryIntegrationCatalog::new(IntegrationSnapshot {
        generation: 1,
        applications: vec![application(
            "app_mnp",
            "acme",
            &connection.id,
            IntegrationApplicationType::WechatMiniProgram,
            "wx_mnp",
        )],
        merchants: Vec::<MerchantCredential>::new(),
        trust_keys: Vec::new(),
    })
    .unwrap();

    // Tenant-level caller: the tenant row is the correct explicit scope.
    let tenant_level = resolve_application_secret(
        &catalog,
        store.as_ref(),
        &scope,
        &ApplicationId::new("app_mnp"),
        "app_secret",
    )
    .await
    .unwrap();
    assert_eq!(tenant_level.secret, "tenant-secret");

    // Product-instance caller: the tenant row must never be substituted. The
    // product scope has no secret of its own, so resolution fails closed.
    let product_scope = ConnectionScope::tenant_product("acme", "acme:tp1").unwrap();
    let err = match resolve_application_secret(
        &catalog,
        store.as_ref(),
        &product_scope,
        &ApplicationId::new("app_mnp"),
        "app_secret",
    )
    .await
    {
        Ok(_) => panic!("product scope must never be served tenant rows"),
        Err(error) => error,
    };
    assert_eq!(err.code(), "INTEGRATION_INVALID");
}

#[tokio::test]
async fn secret_resolution_rejects_an_application_outside_the_scope_tenant() {
    let store = Arc::new(MemoryConnectionStore::with_pepper(b"test-pepper").unwrap());
    let acme = ConnectionScope::tenant("acme").unwrap();
    let connection = store
        .upsert(
            &acme,
            "application:app_mnp",
            "integration_application",
            true,
            serde_json::json!({"app_id": "wx_mnp"}),
            BTreeMap::from([("app_secret".into(), Some("acme-secret".into()))]),
        )
        .await
        .unwrap();
    let catalog = MemoryIntegrationCatalog::new(IntegrationSnapshot {
        generation: 1,
        applications: vec![application(
            "app_mnp",
            "acme",
            &connection.id,
            IntegrationApplicationType::WechatMiniProgram,
            "wx_mnp",
        )],
        merchants: Vec::<MerchantCredential>::new(),
        trust_keys: Vec::new(),
    })
    .unwrap();

    let other = ConnectionScope::tenant("other").unwrap();
    let err = match resolve_application_secret(
        &catalog,
        store.as_ref(),
        &other,
        &ApplicationId::new("app_mnp"),
        "app_secret",
    )
    .await
    {
        Ok(_) => panic!("application outside the scope tenant must be rejected"),
        Err(error) => error,
    };
    assert_eq!(err.code(), "INTEGRATION_INVALID");
}
