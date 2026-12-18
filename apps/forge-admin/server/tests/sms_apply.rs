//! Applying Aliyun/Tencent SMS must bind the campaign SmsTransport slot.

use forge_admin_server::wiring::integrations_runtime::{
    IntegrationsRuntime, StorageRuntimeDefaults,
};
use forge_module_integrations::{
    empty_platform_secrets, ConnectionScope, ConnectionStore, IntegrationApply,
    MemoryConnectionStore,
};
use forge_module_messaging::{DisabledSmsTransport, LogEmailTransport};
use forge_storage::{LocalObjectStore, ObjectStoreRegistry};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

fn harness() -> (
    Arc<IntegrationsRuntime>,
    Arc<MemoryConnectionStore>,
    tempfile::TempDir,
) {
    let root = tempfile::tempdir().expect("tempdir");
    let defaults = StorageRuntimeDefaults {
        local_root: root.path().to_path_buf(),
        upload_signing_key: b"sms-apply-test-key-32-bytes!!!!!!".to_vec(),
    };
    let local = LocalObjectStore::new(defaults.local_root.clone()).expect("local");
    let backend = local.backend_ref().clone();
    let registry = Arc::new(ObjectStoreRegistry::single(
        backend.provider,
        backend.fingerprint,
        Arc::new(local),
    ));
    let store = Arc::new(MemoryConnectionStore::with_pepper(b"test-pepper").unwrap());
    let runtime = IntegrationsRuntime::with_secrets(
        store.clone(),
        Arc::new(LogEmailTransport),
        Arc::new(DisabledSmsTransport::default()),
        defaults,
        registry,
        empty_platform_secrets(),
        Arc::new(forge_module_messaging::TemplateService::seeded_memory()),
    );
    (runtime, store, root)
}

#[tokio::test]
async fn applying_aliyun_enables_campaign_sms() {
    let (runtime, store, _root) = harness();
    store
        .upsert(
            &ConnectionScope::Deployment,
            "aliyun_sms",
            "sms",
            true,
            json!({
                "access_key_id": "ak",
                "sign_name": "Forge",
                "template_code": "SMS_1",
                "template_param_key": "code",
                "region": "cn-hangzhou",
                "endpoint": "https://127.0.0.1"
            }),
            BTreeMap::from([("access_key_secret".into(), Some("secret".into()))]),
        )
        .await
        .unwrap();

    runtime.after_save("aliyun_sms").await.unwrap();

    let sender = runtime.sms_facade().sender();
    assert!(sender.configured);
    assert_eq!(sender.driver, "aliyun_sms");
}

#[tokio::test]
async fn applying_tencent_enables_campaign_sms() {
    let (runtime, store, _root) = harness();
    store
        .upsert(
            &ConnectionScope::Deployment,
            "tencent_sms",
            "sms",
            true,
            json!({
                "secret_id": "id",
                "sdk_app_id": "1400000000",
                "sign_name": "Forge",
                "template_id": "1234567",
                "template_param_index": 0,
                "region": "ap-guangzhou",
                "endpoint": "https://127.0.0.1"
            }),
            BTreeMap::from([("secret_key".into(), Some("secret".into()))]),
        )
        .await
        .unwrap();

    runtime.after_save("tencent_sms").await.unwrap();

    let sender = runtime.sms_facade().sender();
    assert!(sender.configured);
    assert_eq!(sender.driver, "tencent_sms");
}
