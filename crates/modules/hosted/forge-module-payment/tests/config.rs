use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, IntegrationCatalog,
    IntegrationFuture, IntegrationScope, IntegrationSnapshot, MerchantCredential,
    MerchantCredentialId, ProviderKey, ProviderTrustKey,
};
use forge_module_payment::{
    MemoryPaymentStore, PaymentBindingRecord, PaymentBindingRuntime, PaymentConfigScope,
    PaymentMethodRecord, PaymentMethodRuntime, PaymentRuntime, PaymentRuntimeLoader,
    PaymentRuntimeSnapshot,
};
use forge_module_payment_api::{
    AdapterCapabilities, NotificationContext, PaymentAdapter, PaymentBindingId, PaymentContext,
    PaymentFuture, PaymentMethodId, PaymentNotificationVerifier, PaymentProviderFactory,
    PaymentProviderFactoryRegistry, PaymentProviderRuntime, PaymentScene, RawNotification,
    VerifiedNotification,
};
use std::sync::Arc;

struct NoopAdapter(PaymentScene);

impl PaymentAdapter for NoopAdapter {
    fn scene(&self) -> PaymentScene {
        self.0
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            create_order: false,
            query_order: true,
            verify_notification: false,
            close_order: true,
            create_refund: false,
            query_refund: false,
        }
    }
}

struct NoCloseAdapter(PaymentScene);

impl PaymentAdapter for NoCloseAdapter {
    fn scene(&self) -> PaymentScene {
        self.0
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            create_order: true,
            query_order: true,
            verify_notification: false,
            close_order: false,
            create_refund: false,
            query_refund: false,
        }
    }
}

struct NoopVerifier;

struct NoopFactory;

impl PaymentProviderFactory for NoopFactory {
    fn provider(&self) -> ProviderKey {
        ProviderKey::wechat()
    }

    fn build<'a>(
        &'a self,
        _context: &'a NotificationContext,
        _scenes: &'a [PaymentScene],
    ) -> PaymentFuture<'a, PaymentProviderRuntime> {
        Box::pin(async {
            Ok(PaymentProviderRuntime {
                adapters: _scenes
                    .iter()
                    .map(|scene| Arc::new(NoopAdapter(*scene)) as Arc<dyn PaymentAdapter>)
                    .collect(),
                verifier: Arc::new(NoopVerifier),
                refund_verifier: None,
            })
        })
    }
}

struct NoCloseFactory;

impl PaymentProviderFactory for NoCloseFactory {
    fn provider(&self) -> ProviderKey {
        ProviderKey::wechat()
    }

    fn build<'a>(
        &'a self,
        _context: &'a NotificationContext,
        _scenes: &'a [PaymentScene],
    ) -> PaymentFuture<'a, PaymentProviderRuntime> {
        Box::pin(async {
            Ok(PaymentProviderRuntime {
                adapters: _scenes
                    .iter()
                    .map(|scene| Arc::new(NoCloseAdapter(*scene)) as Arc<dyn PaymentAdapter>)
                    .collect(),
                verifier: Arc::new(NoopVerifier),
                refund_verifier: None,
            })
        })
    }
}

struct Catalog(IntegrationSnapshot);

impl IntegrationCatalog for Catalog {
    fn load_snapshot<'a>(
        &'a self,
        _scope: forge_module_integrations_api::IntegrationScope,
    ) -> IntegrationFuture<'a, IntegrationSnapshot> {
        Box::pin(async { Ok(self.0.clone()) })
    }

    fn load_application<'a>(
        &'a self,
        id: &'a ApplicationId,
    ) -> IntegrationFuture<'a, Option<IntegrationApplication>> {
        Box::pin(async move { Ok(self.0.application(id).cloned()) })
    }
}

impl PaymentNotificationVerifier for NoopVerifier {
    fn provider(&self) -> ProviderKey {
        ProviderKey::wechat()
    }

    fn verify_notification<'a>(
        &'a self,
        _context: &'a NotificationContext,
        _raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedNotification> {
        Box::pin(async {
            Err(forge_module_payment_api::PaymentError::SignatureInvalid(
                "noop".into(),
            ))
        })
    }
}

fn application() -> IntegrationApplication {
    IntegrationApplication {
        id: ApplicationId::new("app-1"),
        tenant_id: "acme".into(),
        connection_id: "conn-app".into(),
        provider: ProviderKey::wechat(),
        app_type: IntegrationApplicationType::WechatMiniProgram,
        app_id: "wx-app".into(),
        display_name: "Application".into(),
        enabled: true,
        config_version: 1,
    }
}

fn merchant() -> MerchantCredential {
    MerchantCredential {
        id: MerchantCredentialId::new("merchant-1"),
        tenant_id: "acme".into(),
        connection_id: "conn-merchant".into(),
        provider: ProviderKey::wechat(),
        merchant_id: "mch-1".into(),
        display_name: "Merchant".into(),
        enabled: true,
        config_version: 1,
    }
}

fn binding() -> PaymentBindingRecord {
    PaymentBindingRecord {
        id: PaymentBindingId::new("binding-1"),
        public_id: "public-1".into(),
        tenant_id: "acme".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    }
}

fn acme() -> PaymentConfigScope {
    PaymentConfigScope::tenant("acme").unwrap()
}

fn method() -> PaymentMethodRecord {
    PaymentMethodRecord {
        id: PaymentMethodId::new("pm-1"),
        tenant_id: "acme".into(),
        binding_id: PaymentBindingId::new("binding-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: "Native".into(),
        allowed_return_urls: Vec::new(),
        enabled: true,
        config_version: 1,
    }
}

fn payment_context() -> PaymentContext {
    PaymentContext {
        tenant_product_id: None,
        tenant_id: "acme".into(),
        binding_id: "binding-1".into(),
        binding_public_id: "public-1".into(),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        application: application(),
        merchant: merchant(),
        merchant_key_version_id: "merchant-1:1".into(),
        config_version: 1,
        trust_keys: Vec::<ProviderTrustKey>::new(),
    }
}

fn notification_context() -> NotificationContext {
    NotificationContext {
        tenant_product_id: None,
        tenant_id: "acme".into(),
        binding_id: "binding-1".into(),
        binding_public_id: "public-1".into(),
        provider: ProviderKey::wechat(),
        application: application(),
        merchant: merchant(),
        config_version: 1,
        trust_keys: Vec::new(),
    }
}

fn integration_snapshot() -> IntegrationSnapshot {
    IntegrationSnapshot {
        generation: 3,
        applications: vec![application()],
        merchants: vec![merchant()],
        trust_keys: Vec::new(),
    }
}

fn valid_snapshot(generation: u64) -> PaymentRuntimeSnapshot {
    let binding = binding();
    PaymentRuntimeSnapshot::candidate(
        generation,
        "acme",
        vec![PaymentMethodRuntime {
            method: method(),
            binding: binding.clone(),
            context: payment_context(),
            adapter: Arc::new(NoopAdapter(PaymentScene::WechatNative)),
        }],
        vec![PaymentBindingRuntime {
            binding,
            context: notification_context(),
            verifier: Arc::new(NoopVerifier),
            refund_verifier: None,
        }],
    )
}

#[tokio::test]
async fn duplicate_method_scene_is_rejected_per_binding() {
    let store = MemoryPaymentStore::new();
    store
        .upsert_binding(
            &acme(),
            PaymentBindingRecord {
                id: PaymentBindingId::new("binding-1"),
                public_id: "public-1".into(),
                tenant_id: "acme".into(),
                application_id: "app-1".into(),
                merchant_credential_id: "merchant-1".into(),
                enabled: true,
            },
        )
        .await
        .unwrap();
    let method = |id: &str| PaymentMethodRecord {
        id: PaymentMethodId::new(id),
        tenant_id: "acme".into(),
        binding_id: PaymentBindingId::new("binding-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: id.into(),
        allowed_return_urls: Vec::new(),
        enabled: true,
        config_version: 1,
    };
    store.upsert_method(&acme(), method("pm-1")).await.unwrap();
    let err = store
        .upsert_method(&acme(), method("pm-2"))
        .await
        .unwrap_err();
    assert_eq!(err, "PAYMENT_METHOD_SCENE_DUPLICATE");
}

#[tokio::test]
async fn invalid_snapshot_keeps_previous_generation() {
    let runtime = PaymentRuntime::empty();
    runtime.replace(valid_snapshot(7)).await.unwrap();

    let invalid = PaymentRuntimeSnapshot::candidate(
        8,
        "acme",
        vec![PaymentMethodRuntime {
            method: method(),
            binding: binding(),
            context: payment_context(),
            adapter: Arc::new(NoopAdapter(PaymentScene::WechatNative)),
        }],
        Vec::new(),
    );
    let err = runtime.replace(invalid).await.unwrap_err();

    assert_eq!(err.code(), "PAYMENT_CONFIG_INVALID");
    let current = runtime.current("acme").await.expect("previous snapshot");
    assert_eq!(current.generation, 7);
}

#[tokio::test]
async fn stale_generation_cannot_replace_active_snapshot() {
    let runtime = PaymentRuntime::empty();
    runtime.replace(valid_snapshot(7)).await.unwrap();

    let err = runtime.replace(valid_snapshot(7)).await.unwrap_err();

    assert_eq!(err.code(), "PAYMENT_CONFIG_INVALID");
    assert_eq!(runtime.current("acme").await.unwrap().generation, 7);
}

#[tokio::test]
async fn published_snapshot_stays_authoritative_after_store_changes() {
    let store = Arc::new(MemoryPaymentStore::new());
    store.upsert_binding(&acme(), binding()).await.unwrap();
    store.upsert_method(&acme(), method()).await.unwrap();
    let loader = PaymentRuntimeLoader::new(
        store.clone(),
        Arc::new(Catalog(integration_snapshot())),
        Arc::new(PaymentProviderFactoryRegistry::new(vec![Arc::new(NoopFactory)]).unwrap()),
    );
    let runtime = PaymentRuntime::empty();
    loader.reload(&runtime, "acme").await.unwrap();

    let mut changed = method();
    changed.enabled = false;
    changed.config_version = 2;
    store.upsert_method(&acme(), changed).await.unwrap();

    let current = runtime.current("acme").await.unwrap();
    assert_eq!(current.generation, 1);
    assert_eq!(
        current.verification_state,
        forge_module_payment_api::PaymentConfigVerificationState::KeysLoaded
    );
    assert!(current.method("pm-1").unwrap().method.enabled);
    assert_eq!(current.method("pm-1").unwrap().method.config_version, 1);
}

#[tokio::test]
async fn disabled_methods_remain_visible_for_admin_and_inflight_operations() {
    let store = Arc::new(MemoryPaymentStore::new());
    store.upsert_binding(&acme(), binding()).await.unwrap();
    store.upsert_method(&acme(), method()).await.unwrap();
    let mut disabled = method();
    disabled.id = PaymentMethodId::new("pm-disabled");
    disabled.scene = PaymentScene::WechatJsapi;
    disabled.enabled = false;
    store.upsert_method(&acme(), disabled).await.unwrap();

    let rows = store.list_methods(&acme()).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row.id.as_str() == "pm-disabled"));

    let loader = PaymentRuntimeLoader::new(
        store,
        Arc::new(Catalog(integration_snapshot())),
        Arc::new(PaymentProviderFactoryRegistry::new(vec![Arc::new(NoopFactory)]).unwrap()),
    );
    let runtime = PaymentRuntime::empty();
    let snapshot = loader.reload(&runtime, "acme").await.unwrap();
    assert!(snapshot.method("pm-1").is_some());
    assert!(!snapshot.method("pm-disabled").unwrap().method.enabled);
}

#[tokio::test]
async fn disabled_binding_with_incomplete_identity_does_not_poison_runtime() {
    let store = Arc::new(MemoryPaymentStore::new());
    store.upsert_binding(&acme(), binding()).await.unwrap();
    store.upsert_method(&acme(), method()).await.unwrap();
    store
        .upsert_binding(
            &acme(),
            PaymentBindingRecord {
                id: PaymentBindingId::new("binding-disabled"),
                public_id: "public-disabled".into(),
                tenant_id: "acme".into(),
                application_id: "missing-application".into(),
                merchant_credential_id: "missing-merchant".into(),
                enabled: false,
            },
        )
        .await
        .unwrap();
    store
        .upsert_method(
            &acme(),
            PaymentMethodRecord {
                id: PaymentMethodId::new("pm-disabled-incomplete"),
                tenant_id: "acme".into(),
                binding_id: PaymentBindingId::new("binding-disabled"),
                provider: ProviderKey::wechat(),
                scene: PaymentScene::WechatNative,
                display_name: "Incomplete disabled method".into(),
                allowed_return_urls: Vec::new(),
                enabled: false,
                config_version: 1,
            },
        )
        .await
        .unwrap();

    let loader = PaymentRuntimeLoader::new(
        store,
        Arc::new(Catalog(integration_snapshot())),
        Arc::new(PaymentProviderFactoryRegistry::new(vec![Arc::new(NoopFactory)]).unwrap()),
    );
    let snapshot = loader
        .reload(&PaymentRuntime::empty(), "acme")
        .await
        .unwrap();
    assert_eq!(snapshot.bindings.len(), 1);
    assert_eq!(snapshot.bindings[0].binding.id.as_str(), "binding-1");
}

#[tokio::test]
async fn method_provider_must_match_bound_application_and_merchant() {
    let loader = PaymentRuntimeLoader::new(
        Arc::new(MemoryPaymentStore::new()),
        Arc::new(Catalog(integration_snapshot())),
        Arc::new(PaymentProviderFactoryRegistry::new(vec![Arc::new(NoopFactory)]).unwrap()),
    );
    let mut wrong = method();
    wrong.provider = ProviderKey::alipay();
    wrong.scene = PaymentScene::AlipayPage;

    let err = loader
        .validate_method(&acme(), &binding(), &wrong)
        .await
        .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_CONFIG_INVALID");
}

#[tokio::test]
async fn enabled_method_requires_an_enabled_binding() {
    let loader = PaymentRuntimeLoader::new(
        Arc::new(MemoryPaymentStore::new()),
        Arc::new(Catalog(integration_snapshot())),
        Arc::new(PaymentProviderFactoryRegistry::new(vec![Arc::new(NoopFactory)]).unwrap()),
    );
    let mut disabled_binding = binding();
    disabled_binding.enabled = false;

    let err = loader
        .validate_method(&acme(), &disabled_binding, &method())
        .await
        .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_CONFIG_INVALID");
}

#[tokio::test]
async fn enabled_method_requires_query_and_close() {
    let loader = PaymentRuntimeLoader::new(
        Arc::new(MemoryPaymentStore::new()),
        Arc::new(Catalog(integration_snapshot())),
        Arc::new(PaymentProviderFactoryRegistry::new(vec![Arc::new(NoCloseFactory)]).unwrap()),
    );

    let err = loader
        .validate_method(&acme(), &binding(), &method())
        .await
        .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_CONFIG_INVALID");
}

use forge_module_payment::*;

#[tokio::test]
async fn product_context_loads_and_selects_the_tenant_product_snapshot() {
    use forge_kernel::core::{with_tenant_product, TenantId, TenantProductScope};

    let store = Arc::new(MemoryPaymentStore::new());
    store.upsert_binding(&acme(), binding()).await.unwrap();
    store.upsert_method(&acme(), method()).await.unwrap();
    let product_scope = PaymentConfigScope::tenant_product("acme", "acme:tp1").unwrap();
    let product_binding = PaymentBindingRecord {
        id: PaymentBindingId::new("binding-product"),
        public_id: "public-product".into(),
        tenant_id: "acme".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    };
    let product_method = PaymentMethodRecord {
        id: PaymentMethodId::new("pm-product"),
        tenant_id: "acme".into(),
        binding_id: PaymentBindingId::new("binding-product"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: "Product native".into(),
        allowed_return_urls: Vec::new(),
        enabled: true,
        config_version: 1,
    };
    store
        .upsert_binding(&product_scope, product_binding)
        .await
        .unwrap();
    store
        .upsert_method(&product_scope, product_method)
        .await
        .unwrap();
    let loader = PaymentRuntimeLoader::new(
        store,
        Arc::new(Catalog(integration_snapshot())),
        Arc::new(PaymentProviderFactoryRegistry::new(vec![Arc::new(NoopFactory)]).unwrap()),
    );
    let runtime = PaymentRuntime::empty();
    loader.reload(&runtime, "acme").await.unwrap();

    let scope = TenantProductScope::new(TenantId::new("acme").unwrap(), "acme:tp1").unwrap();
    let snapshot = with_tenant_product(scope.clone(), async {
        loader.reload(&runtime, "acme").await.unwrap();
        runtime.current("acme").await.unwrap()
    })
    .await;
    assert_eq!(snapshot.tenant_product_id.as_deref(), Some("acme:tp1"));
    assert!(snapshot.method("pm-product").is_some());
    assert!(snapshot.method("pm-1").is_none());

    let tenant_snapshot = runtime.current("acme").await.unwrap();
    assert_eq!(tenant_snapshot.tenant_product_id, None);
    assert!(tenant_snapshot.method("pm-1").is_some());
    assert!(tenant_snapshot.method("pm-product").is_none());
}

fn product_scope() -> PaymentConfigScope {
    PaymentConfigScope::tenant_product("acme", "acme:tp1").unwrap()
}

/// Catalog that records the explicit scope each load was asked for.
struct RecordingCatalog {
    snapshot: IntegrationSnapshot,
    scopes: std::sync::Mutex<Vec<IntegrationScope>>,
}

impl RecordingCatalog {
    fn new(snapshot: IntegrationSnapshot) -> Self {
        Self {
            snapshot,
            scopes: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn scopes(&self) -> Vec<IntegrationScope> {
        self.scopes.lock().unwrap().clone()
    }
}

impl IntegrationCatalog for RecordingCatalog {
    fn load_snapshot<'a>(
        &'a self,
        scope: IntegrationScope,
    ) -> IntegrationFuture<'a, IntegrationSnapshot> {
        self.scopes.lock().unwrap().push(scope);
        Box::pin(async { Ok(self.snapshot.clone()) })
    }

    fn load_application<'a>(
        &'a self,
        id: &'a ApplicationId,
    ) -> IntegrationFuture<'a, Option<IntegrationApplication>> {
        Box::pin(async move { Ok(self.snapshot.application(id).cloned()) })
    }
}

#[test]
fn config_scope_columns_map_to_exactly_one_layer() {
    assert_eq!(
        PaymentConfigScope::from_columns("", None).unwrap(),
        PaymentConfigScope::Deployment
    );
    assert_eq!(
        PaymentConfigScope::from_columns("   ", None).unwrap(),
        PaymentConfigScope::Deployment
    );
    assert_eq!(
        PaymentConfigScope::from_columns(" acme ", None).unwrap(),
        PaymentConfigScope::tenant("acme").unwrap()
    );
    assert_eq!(
        PaymentConfigScope::from_columns("acme", Some("acme:tp1")).unwrap(),
        product_scope()
    );
    assert_eq!(
        PaymentConfigScope::from_columns("acme", Some("   ")).unwrap(),
        PaymentConfigScope::tenant("acme").unwrap()
    );
}

#[test]
fn config_scope_rejects_a_product_instance_without_a_tenant() {
    assert!(PaymentConfigScope::from_columns("", Some("acme:tp1")).is_err());
    assert!(PaymentConfigScope::from_columns("   ", Some("acme:tp1")).is_err());
}

#[tokio::test]
async fn product_scope_reads_no_tenant_configuration() {
    let store = Arc::new(MemoryPaymentStore::new());
    store.upsert_binding(&acme(), binding()).await.unwrap();
    store.upsert_method(&acme(), method()).await.unwrap();

    assert_eq!(store.list_bindings(&acme()).await.unwrap().len(), 1);
    assert!(store
        .list_bindings(&product_scope())
        .await
        .unwrap()
        .is_empty());
    assert_eq!(store.list_methods(&acme()).await.unwrap().len(), 1);
    assert!(store
        .list_methods(&product_scope())
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn validation_loads_the_integration_snapshot_of_its_explicit_scope() {
    let catalog = Arc::new(RecordingCatalog::new(integration_snapshot()));
    let loader = PaymentRuntimeLoader::new(
        Arc::new(MemoryPaymentStore::new()),
        catalog.clone(),
        Arc::new(PaymentProviderFactoryRegistry::new(vec![Arc::new(NoopFactory)]).unwrap()),
    );

    loader
        .validate_binding(&product_scope(), &binding())
        .await
        .unwrap();
    loader
        .validate_method(&product_scope(), &binding(), &method())
        .await
        .unwrap();
    loader.validate_binding(&acme(), &binding()).await.unwrap();

    assert_eq!(
        catalog.scopes(),
        vec![
            IntegrationScope::TenantProduct {
                tenant_id: "acme".into(),
                tenant_product_id: "acme:tp1".into(),
            },
            IntegrationScope::TenantProduct {
                tenant_id: "acme".into(),
                tenant_product_id: "acme:tp1".into(),
            },
            IntegrationScope::Tenant {
                tenant_id: "acme".into(),
            },
        ]
    );
}

#[tokio::test]
async fn validation_rejects_records_from_another_scope() {
    let loader = PaymentRuntimeLoader::new(
        Arc::new(MemoryPaymentStore::new()),
        Arc::new(Catalog(integration_snapshot())),
        Arc::new(PaymentProviderFactoryRegistry::new(vec![Arc::new(NoopFactory)]).unwrap()),
    );
    let other = PaymentConfigScope::tenant("other").unwrap();

    let err = loader
        .validate_binding(&other, &binding())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_CONFIG_INVALID");
    let err = loader
        .validate_method(&other, &binding(), &method())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_CONFIG_INVALID");
}
