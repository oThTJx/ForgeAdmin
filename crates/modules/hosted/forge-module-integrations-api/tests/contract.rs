use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, IntegrationSnapshot,
    MerchantCredential, MerchantCredentialId, ProviderKey, ProviderTrustKey, TrustKeyScope,
    TrustedKeyVersionId,
};

fn fixture_snapshot() -> IntegrationSnapshot {
    let provider = ProviderKey::wechat();
    IntegrationSnapshot {
        generation: 1,
        applications: vec![
            IntegrationApplication {
                id: ApplicationId::new("app_oa"),
                tenant_id: "acme".into(),
                connection_id: "conn_oa".into(),
                provider: provider.clone(),
                app_type: IntegrationApplicationType::WechatOfficialAccount,
                app_id: "wx_oa".into(),
                display_name: "Official Account".into(),
                enabled: true,
                config_version: 1,
            },
            IntegrationApplication {
                id: ApplicationId::new("app_mnp"),
                tenant_id: "acme".into(),
                connection_id: "conn_mnp".into(),
                provider,
                app_type: IntegrationApplicationType::WechatMiniProgram,
                app_id: "wx_mnp".into(),
                display_name: "Mini Program".into(),
                enabled: true,
                config_version: 1,
            },
        ],
        merchants: vec![MerchantCredential {
            id: MerchantCredentialId::new("merchant_1"),
            tenant_id: "acme".into(),
            connection_id: "conn_merchant_1".into(),
            provider: ProviderKey::wechat(),
            merchant_id: "mch_1".into(),
            display_name: "Acme WeChat Pay".into(),
            enabled: true,
            config_version: 1,
        }],
        trust_keys: vec![ProviderTrustKey {
            id: TrustedKeyVersionId::new("trust_1"),
            provider: ProviderKey::wechat(),
            scope: TrustKeyScope::Provider,
            scope_id: None,
            key_id: "PUB_KEY_ID_1".into(),
            secret_ref: "wechat-platform-key-1".into(),
            valid_from_unix: 1,
            valid_until_unix: None,
            enabled: true,
        }],
    }
}

#[test]
fn snapshot_keeps_multiple_applications_for_one_provider() {
    let snapshot = fixture_snapshot();
    assert_eq!(
        snapshot
            .applications_for("acme", &ProviderKey::wechat())
            .len(),
        2
    );
    assert!(snapshot
        .application(&ApplicationId::new("app_mnp"))
        .is_some());
}

#[test]
fn application_ids_reject_empty_values() {
    assert!(ApplicationId::parse("").is_err());
    assert!(ApplicationId::parse("app_mnp").is_ok());
}

#[test]
fn trust_key_is_selected_by_provider_scope_and_key_id() {
    let snapshot = fixture_snapshot();
    let key = snapshot
        .trusted_key(
            &ProviderKey::wechat(),
            TrustKeyScope::Provider,
            None,
            "PUB_KEY_ID_1",
        )
        .expect("trust key");
    assert_eq!(key.secret_ref, "wechat-platform-key-1");
}

#[test]
fn trust_key_respects_rotation_validity_window() {
    let mut key = fixture_snapshot().trust_keys.remove(0);
    key.valid_from_unix = 100;
    key.valid_until_unix = Some(200);

    assert!(!key.is_active_at(99));
    assert!(key.is_active_at(100));
    assert!(key.is_active_at(199));
    assert!(!key.is_active_at(200));
    key.enabled = false;
    assert!(!key.is_active_at(150));
}
