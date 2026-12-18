//! Storage provider registry apply behavior.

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

#[tokio::test]
async fn storage_apply_failure_keeps_previous_registry_active() {
    let root = tempfile::tempdir().expect("tempdir");
    let defaults = StorageRuntimeDefaults {
        local_root: root.path().to_path_buf(),
        upload_signing_key: b"storage-runtime-test-key-32-bytes".to_vec(),
    };
    let local = LocalObjectStore::new(defaults.local_root.clone()).expect("local");
    let backend = local.backend_ref().clone();
    let registry = Arc::new(ObjectStoreRegistry::single(
        backend.provider,
        backend.fingerprint,
        Arc::new(local),
    ));
    let store = Arc::new(MemoryConnectionStore::with_pepper(b"test-pepper").unwrap());
    store
        .upsert(
            &ConnectionScope::Deployment,
            "s3",
            "storage",
            true,
            json!({
                "bucket": "",
                "region": "auto",
                "addressing_style": "path",
                "credential_mode": "static"
            }),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    let runtime = IntegrationsRuntime::with_secrets(
        store,
        Arc::new(LogEmailTransport),
        Arc::new(DisabledSmsTransport::default()),
        defaults,
        registry.clone(),
        empty_platform_secrets(),
        Arc::new(forge_module_messaging::TemplateService::seeded_memory()),
    );

    let result = runtime.after_save("s3").await;
    assert!(result.is_err());
    assert_eq!(registry.active().unwrap().backend.provider, "local");
}

#[tokio::test]
async fn storage_probe_failure_keeps_previous_registry_active() {
    let root = tempfile::tempdir().expect("tempdir");
    let defaults = StorageRuntimeDefaults {
        local_root: root.path().to_path_buf(),
        upload_signing_key: b"storage-runtime-test-key-32-bytes".to_vec(),
    };
    let local = LocalObjectStore::new(defaults.local_root.clone()).expect("local");
    let backend = local.backend_ref().clone();
    let registry = Arc::new(ObjectStoreRegistry::single(
        backend.provider,
        backend.fingerprint,
        Arc::new(local),
    ));
    let store = Arc::new(MemoryConnectionStore::with_pepper(b"test-pepper").unwrap());
    store
        .upsert(
            &ConnectionScope::Deployment,
            "s3",
            "storage",
            true,
            json!({
                "bucket": "forge-test",
                "region": "auto",
                "endpoint": "http://127.0.0.1:1",
                "addressing_style": "path",
                "allow_http": true,
                "credential_mode": "static"
            }),
            BTreeMap::from([
                ("access_key_id".into(), Some("access".into())),
                ("secret_access_key".into(), Some("secret".into())),
            ]),
        )
        .await
        .unwrap();
    let runtime = IntegrationsRuntime::with_secrets(
        store,
        Arc::new(LogEmailTransport),
        Arc::new(DisabledSmsTransport::default()),
        defaults,
        registry.clone(),
        empty_platform_secrets(),
        Arc::new(forge_module_messaging::TemplateService::seeded_memory()),
    );

    let result = runtime.after_save("s3").await;
    assert!(result.is_err());
    assert_eq!(registry.active().unwrap().backend.provider, "local");
}

#[tokio::test]
async fn disabling_last_storage_provider_is_rejected_and_keeps_local_active() {
    let root = tempfile::tempdir().expect("tempdir");
    let defaults = StorageRuntimeDefaults {
        local_root: root.path().to_path_buf(),
        upload_signing_key: b"storage-runtime-test-key-32-bytes".to_vec(),
    };
    let local = LocalObjectStore::new(defaults.local_root.clone()).expect("local");
    let backend = local.backend_ref().clone();
    let registry = Arc::new(ObjectStoreRegistry::single(
        backend.provider,
        backend.fingerprint,
        Arc::new(local),
    ));
    let store = Arc::new(MemoryConnectionStore::with_pepper(b"test-pepper").unwrap());
    store
        .upsert(
            &ConnectionScope::Deployment,
            "local",
            "storage",
            false,
            json!({}),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    let runtime = IntegrationsRuntime::with_secrets(
        store,
        Arc::new(LogEmailTransport),
        Arc::new(DisabledSmsTransport::default()),
        defaults,
        registry.clone(),
        empty_platform_secrets(),
        Arc::new(forge_module_messaging::TemplateService::seeded_memory()),
    );

    let result = runtime.after_save("local").await;
    assert!(result.is_err());
    assert_eq!(registry.active().unwrap().backend.provider, "local");
}
