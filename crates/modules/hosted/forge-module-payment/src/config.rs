use crate::config_scope::PaymentConfigScope;
use crate::model::{PaymentBindingRecord, PaymentMethodRecord};
use crate::store::PaymentStore;
use forge_module_integrations_api::{
    ApplicationId, IntegrationCatalog, IntegrationScope, MerchantCredentialId,
};
use forge_module_payment_api::{
    NotificationContext, PaymentAdapter, PaymentConfigVerificationState, PaymentContext,
    PaymentError, PaymentNotificationVerifier, PaymentProviderFactoryRegistry,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::sync::RwLock;

/// Integration catalog scope for an explicit payment config scope.
///
/// The payment layer never guesses: whatever scope the caller resolved is the
/// scope whose integration applications/merchants are validated.
fn integration_scope(scope: &PaymentConfigScope) -> IntegrationScope {
    match scope.tenant_product_id() {
        Some(product_id) => IntegrationScope::TenantProduct {
            tenant_id: scope.record_tenant_id().to_string(),
            tenant_product_id: product_id.to_string(),
        },
        None => match scope.tenant_id() {
            Some(tenant_id) => IntegrationScope::Tenant {
                tenant_id: tenant_id.to_string(),
            },
            None => IntegrationScope::Deployment,
        },
    }
}

#[derive(Clone)]
pub struct PaymentMethodRuntime {
    pub method: PaymentMethodRecord,
    pub binding: PaymentBindingRecord,
    pub context: PaymentContext,
    pub adapter: Arc<dyn PaymentAdapter>,
}

#[derive(Clone)]
pub struct PaymentBindingRuntime {
    pub binding: PaymentBindingRecord,
    pub context: NotificationContext,
    pub verifier: Arc<dyn PaymentNotificationVerifier>,
    pub refund_verifier:
        Option<Arc<dyn forge_module_payment_api::PaymentRefundNotificationVerifier>>,
}

#[derive(Clone)]
pub struct PaymentRuntimeSnapshot {
    pub generation: u64,
    pub tenant_id: String,
    /// TenantProduct instance bound to this snapshot (`None` = tenant scope).
    pub tenant_product_id: Option<String>,
    pub methods: Vec<PaymentMethodRuntime>,
    pub bindings: Vec<PaymentBindingRuntime>,
    pub verification_state: PaymentConfigVerificationState,
}

impl PaymentRuntimeSnapshot {
    /// Creates a candidate. [`PaymentRuntime::replace`] is the validation and
    /// publication boundary, so a failed candidate can never become active.
    pub fn candidate(
        generation: u64,
        tenant_id: impl Into<String>,
        methods: Vec<PaymentMethodRuntime>,
        bindings: Vec<PaymentBindingRuntime>,
    ) -> Self {
        Self {
            generation,
            tenant_id: tenant_id.into(),
            tenant_product_id: None,
            methods,
            bindings,
            verification_state: PaymentConfigVerificationState::KeysLoaded,
        }
    }

    pub fn with_tenant_product_id(mut self, tenant_product_id: Option<String>) -> Self {
        self.tenant_product_id = tenant_product_id;
        self
    }

    pub fn method(&self, method_id: &str) -> Option<&PaymentMethodRuntime> {
        self.methods
            .iter()
            .find(|runtime| runtime.method.id.as_str() == method_id)
    }

    pub fn binding_by_public_id(&self, public_id: &str) -> Option<&PaymentBindingRuntime> {
        self.bindings
            .iter()
            .find(|runtime| runtime.binding.public_id == public_id)
    }

    fn validate(&self) -> Result<(), PaymentError> {
        if self.generation == 0 {
            return invalid("snapshot generation must be greater than zero");
        }
        if self.tenant_id.trim().is_empty() && !self.bindings.is_empty() {
            // Empty is the deployment scope key; deployment bindings still need
            // matching empty-tenant applications/merchants.
        }

        let mut bindings_by_id = BTreeMap::new();
        let mut public_ids = BTreeSet::new();
        for runtime in &self.bindings {
            let binding = &runtime.binding;
            if binding.tenant_id != self.tenant_id {
                return invalid("binding belongs to a different tenant");
            }
            if !public_ids.insert(binding.public_id.as_str()) {
                return invalid("duplicate binding public_id");
            }
            if bindings_by_id
                .insert(binding.id.as_str(), runtime)
                .is_some()
            {
                return invalid("duplicate binding id");
            }
            let context = &runtime.context;
            if context.tenant_id != binding.tenant_id
                || context.binding_id != binding.id.as_str()
                || context.binding_public_id != binding.public_id
            {
                return invalid("notification context does not match binding");
            }
            if context.application.id.as_str() != binding.application_id
                || context.merchant.id.as_str() != binding.merchant_credential_id
            {
                return invalid("notification context application or merchant mismatch");
            }
            if context.application.provider != context.provider
                || context.merchant.provider != context.provider
            {
                return invalid("notification context provider mismatch");
            }
            if runtime.verifier.provider() != context.provider {
                return invalid("notification verifier provider mismatch");
            }
        }

        let mut method_ids = BTreeSet::new();
        let mut scenes = BTreeSet::new();
        for runtime in &self.methods {
            let method = &runtime.method;
            if method.tenant_id != self.tenant_id {
                return invalid("method belongs to a different tenant");
            }
            if !method_ids.insert(method.id.as_str()) {
                return invalid("duplicate payment method id");
            }
            if !scenes.insert((method.binding_id.as_str(), method.scene)) {
                return invalid("duplicate payment scene for binding");
            }
            let Some(binding_runtime) = bindings_by_id.get(method.binding_id.as_str()) else {
                return invalid("method references a missing binding");
            };
            if runtime.binding.id != binding_runtime.binding.id
                || runtime.binding.public_id != binding_runtime.binding.public_id
            {
                return invalid("method binding snapshot mismatch");
            }
            if runtime.context.tenant_id != method.tenant_id
                || runtime.context.binding_id != method.binding_id.as_str()
                || runtime.context.binding_public_id != runtime.binding.public_id
            {
                return invalid("payment context does not match method binding");
            }
            if runtime.context.provider != method.provider || runtime.context.scene != method.scene
            {
                return invalid("payment context provider or scene mismatch");
            }
            if runtime.adapter.scene() != method.scene {
                return invalid("adapter scene does not match payment method scene");
            }
            if runtime.context.application.id.as_str() != runtime.binding.application_id
                || runtime.context.merchant.id.as_str() != runtime.binding.merchant_credential_id
            {
                return invalid("payment context application or merchant mismatch");
            }
        }
        Ok(())
    }
}

fn invalid<T>(message: impl Into<String>) -> Result<T, PaymentError> {
    Err(PaymentError::PaymentConfigInvalid(message.into()))
}

fn config_invalid(message: impl Into<String>) -> PaymentError {
    PaymentError::PaymentConfigInvalid(message.into())
}

#[derive(Clone, Default)]
pub struct PaymentRuntime {
    snapshots: Arc<RwLock<BTreeMap<String, Arc<PaymentRuntimeSnapshot>>>>,
}

impl PaymentRuntime {
    pub fn empty() -> Self {
        Self::default()
    }

    fn scope_key(tenant_id: &str, tenant_product_id: Option<&str>) -> String {
        match tenant_product_id.map(str::trim).filter(|id| !id.is_empty()) {
            Some(product_id) => format!("{tenant_id}:{product_id}"),
            None => tenant_id.to_string(),
        }
    }

    /// Product instance of the active task-local context when it belongs to
    /// `tenant_id` (product shell / product-scoped job or event context).
    ///
    /// This is the only ambient read left in the payment runtime: payment rows
    /// and `PaymentPrincipal` carry a tenant but no product id, so snapshot
    /// selection for an in-flight payment can only follow the request/job
    /// context. Callers that already hold a scope must use the explicit
    /// [`PaymentRuntime::snapshot_for`] / [`PaymentRuntimeLoader::reload_scope`].
    pub fn product_scope_for_context(tenant_id: &str) -> Option<String> {
        forge_kernel::core::current_tenant_product()
            .filter(|scope| scope.tenant_id.as_str() == tenant_id)
            .map(|scope| scope.tenant_product_id)
    }

    pub async fn current(&self, tenant_id: &str) -> Option<Arc<PaymentRuntimeSnapshot>> {
        let product_id = Self::product_scope_for_context(tenant_id);
        self.snapshot_for(tenant_id, product_id.as_deref()).await
    }

    pub async fn snapshot_for(
        &self,
        tenant_id: &str,
        tenant_product_id: Option<&str>,
    ) -> Option<Arc<PaymentRuntimeSnapshot>> {
        let key = Self::scope_key(tenant_id, tenant_product_id);
        self.snapshots.read().await.get(&key).cloned()
    }

    pub async fn tenants(&self) -> Vec<String> {
        let snapshots = self.snapshots.read().await;
        let mut tenants: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for snapshot in snapshots.values() {
            tenants.insert(snapshot.tenant_id.clone());
        }
        tenants.into_iter().collect()
    }

    pub async fn scope_targets(&self) -> Vec<(String, Option<String>)> {
        let snapshots = self.snapshots.read().await;
        let mut targets: std::collections::BTreeSet<(String, Option<String>)> =
            std::collections::BTreeSet::new();
        for snapshot in snapshots.values() {
            targets.insert((
                snapshot.tenant_id.clone(),
                snapshot.tenant_product_id.clone(),
            ));
        }
        targets.into_iter().collect()
    }

    pub async fn binding_by_public_id(
        &self,
        public_id: &str,
    ) -> Option<(Arc<PaymentRuntimeSnapshot>, PaymentBindingRuntime)> {
        let snapshots = self.snapshots.read().await;
        for snapshot in snapshots.values() {
            if let Some(binding) = snapshot.binding_by_public_id(public_id) {
                return Some((snapshot.clone(), binding.clone()));
            }
        }
        None
    }

    pub async fn replace(&self, candidate: PaymentRuntimeSnapshot) -> Result<(), PaymentError> {
        candidate.validate()?;
        let mut snapshots = self.snapshots.write().await;
        let key = Self::scope_key(&candidate.tenant_id, candidate.tenant_product_id.as_deref());
        let active_generation = snapshots
            .get(&key)
            .map(|snapshot| snapshot.generation)
            .unwrap_or(0);
        if candidate.generation <= active_generation {
            return invalid(format!(
                "snapshot generation {} must exceed active generation {active_generation}",
                candidate.generation
            ));
        }
        snapshots.insert(key, Arc::new(candidate));
        Ok(())
    }
}

#[derive(Clone)]
pub struct PaymentRuntimeLoader {
    store: Arc<dyn PaymentStore>,
    catalog: Arc<dyn IntegrationCatalog>,
    factories: Arc<PaymentProviderFactoryRegistry>,
}

impl PaymentRuntimeLoader {
    pub fn new(
        store: Arc<dyn PaymentStore>,
        catalog: Arc<dyn IntegrationCatalog>,
        factories: Arc<PaymentProviderFactoryRegistry>,
    ) -> Self {
        Self {
            store,
            catalog,
            factories,
        }
    }

    /// Reload the snapshot of the product instance of the active task-local
    /// context. Hosts that resolved a scope themselves must call
    /// [`Self::reload_scope`] with that explicit scope instead.
    pub async fn reload(
        &self,
        runtime: &PaymentRuntime,
        tenant_id: &str,
    ) -> Result<PaymentRuntimeSnapshot, PaymentError> {
        let product_id = PaymentRuntime::product_scope_for_context(tenant_id);
        self.reload_scope(runtime, tenant_id, product_id).await
    }

    pub async fn reload_scope(
        &self,
        runtime: &PaymentRuntime,
        tenant_id: &str,
        tenant_product_id: Option<String>,
    ) -> Result<PaymentRuntimeSnapshot, PaymentError> {
        let generation = runtime
            .snapshot_for(tenant_id, tenant_product_id.as_deref())
            .await
            .map(|snapshot| snapshot.generation + 1)
            .unwrap_or(1);
        let candidate = self
            .load_scope(tenant_id, tenant_product_id, generation)
            .await?;
        runtime.replace(candidate.clone()).await?;
        Ok(candidate)
    }

    /// Load the integration snapshot of exactly `scope` (no ambient inference).
    async fn load_integration_snapshot(
        &self,
        scope: &PaymentConfigScope,
    ) -> Result<forge_module_integrations_api::IntegrationSnapshot, PaymentError> {
        self.catalog
            .load_snapshot(integration_scope(scope))
            .await
            .map_err(|error| PaymentError::PaymentConfigInvalid(error.to_string()))
    }

    pub async fn validate_binding(
        &self,
        scope: &PaymentConfigScope,
        binding: &PaymentBindingRecord,
    ) -> Result<(), PaymentError> {
        if binding.tenant_id != scope.record_tenant_id() {
            return invalid("binding tenant does not match config scope");
        }
        let integration = self.load_integration_snapshot(scope).await?;
        let application = integration
            .application(&ApplicationId::new(&binding.application_id))
            .ok_or_else(|| {
                PaymentError::PaymentConfigInvalid(format!(
                    "application `{}` unavailable",
                    binding.application_id
                ))
            })?;
        let merchant = integration
            .merchant(&MerchantCredentialId::new(&binding.merchant_credential_id))
            .ok_or_else(|| {
                PaymentError::PaymentConfigInvalid(format!(
                    "merchant `{}` unavailable",
                    binding.merchant_credential_id
                ))
            })?;
        validate_binding_tenant(&binding.tenant_id, application, merchant)
    }

    pub async fn validate_method(
        &self,
        scope: &PaymentConfigScope,
        binding: &PaymentBindingRecord,
        method: &PaymentMethodRecord,
    ) -> Result<(), PaymentError> {
        if binding.tenant_id != scope.record_tenant_id()
            || method.tenant_id != scope.record_tenant_id()
        {
            return invalid("binding or method tenant does not match config scope");
        }
        if method.tenant_id != binding.tenant_id {
            return invalid("method and binding tenants differ");
        }
        if method.binding_id != binding.id {
            return invalid("method references a different binding");
        }
        if method.enabled && !binding.enabled {
            return invalid("enabled payment method requires an enabled binding");
        }
        if method.provider != method.scene.provider() {
            return invalid("method provider does not match payment scene");
        }
        let integration = self.load_integration_snapshot(scope).await?;
        let application = integration
            .application(&ApplicationId::new(&binding.application_id))
            .ok_or_else(|| {
                PaymentError::PaymentConfigInvalid(format!(
                    "application `{}` unavailable",
                    binding.application_id
                ))
            })?;
        let merchant = integration
            .merchant(&MerchantCredentialId::new(&binding.merchant_credential_id))
            .ok_or_else(|| {
                PaymentError::PaymentConfigInvalid(format!(
                    "merchant `{}` unavailable",
                    binding.merchant_credential_id
                ))
            })?;
        validate_binding_tenant(&binding.tenant_id, application, merchant)?;
        if application.provider != method.provider || merchant.provider != method.provider {
            return invalid("method provider does not match its application and merchant");
        }
        if method.enabled {
            let context = NotificationContext {
                tenant_id: binding.tenant_id.clone(),
                tenant_product_id: None,
                binding_id: binding.id.as_str().into(),
                binding_public_id: binding.public_id.clone(),
                provider: method.provider.clone(),
                application: application.clone(),
                merchant: merchant.clone(),
                config_version: application.config_version.max(merchant.config_version),
                trust_keys: integration.trust_keys.clone(),
            };
            let runtime = self
                .factories
                .require(&method.provider)?
                .build(&context, &[method.scene])
                .await?;
            let adapter = runtime
                .adapters
                .iter()
                .find(|adapter| adapter.scene() == method.scene)
                .ok_or_else(|| {
                    PaymentError::UnsupportedScene(format!(
                        "provider factory did not build {}",
                        method.scene.as_str()
                    ))
                })?;
            let caps = adapter.capabilities();
            if !caps.query_order || !caps.close_order {
                return invalid("enabled payment method requires query_order and close_order");
            }
        }
        Ok(())
    }

    async fn load_scope(
        &self,
        tenant_id: &str,
        tenant_product_id: Option<String>,
        generation: u64,
    ) -> Result<PaymentRuntimeSnapshot, PaymentError> {
        let scope = PaymentConfigScope::from_columns(tenant_id, tenant_product_id.as_deref())
            .map_err(config_invalid)?;
        let integration = self
            .catalog
            .load_snapshot(integration_scope(&scope))
            .await
            .map_err(|error| PaymentError::PaymentConfigInvalid(error.to_string()))?;
        integration
            .validate()
            .map_err(|error| PaymentError::PaymentConfigInvalid(error.to_string()))?;
        let bindings = self
            .store
            .list_bindings(&scope)
            .await
            .map_err(PaymentError::Internal)?;
        let methods = self
            .store
            .list_methods(&scope)
            .await
            .map_err(PaymentError::Internal)?;
        let mut scenes_by_binding: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        for method in &methods {
            scenes_by_binding
                .entry(method.binding_id.as_str())
                .or_default()
                .push(method.scene);
        }

        let mut binding_runtimes = Vec::with_capacity(bindings.len());
        let mut provider_runtimes = BTreeMap::new();
        for binding in &bindings {
            if !scenes_by_binding.contains_key(binding.id.as_str()) {
                continue;
            }
            let required = binding.enabled
                && methods
                    .iter()
                    .any(|method| method.binding_id == binding.id && method.enabled);
            let Some(application) = integration
                .application(&ApplicationId::new(&binding.application_id))
                .cloned()
            else {
                if required {
                    return invalid(format!(
                        "application `{}` unavailable",
                        binding.application_id
                    ));
                }
                continue;
            };
            let Some(merchant) = integration
                .merchant(&MerchantCredentialId::new(&binding.merchant_credential_id))
                .cloned()
            else {
                if required {
                    return invalid(format!(
                        "merchant `{}` unavailable",
                        binding.merchant_credential_id
                    ));
                }
                continue;
            };
            validate_binding_tenant(tenant_id, &application, &merchant)?;
            let context = NotificationContext {
                tenant_id: tenant_id.into(),
                tenant_product_id: None,
                binding_id: binding.id.as_str().into(),
                binding_public_id: binding.public_id.clone(),
                provider: application.provider.clone(),
                application: application.clone(),
                merchant: merchant.clone(),
                config_version: integration.generation,
                trust_keys: integration.trust_keys.clone(),
            };
            let scenes = scenes_by_binding
                .get(binding.id.as_str())
                .cloned()
                .unwrap_or_default();
            let factory = match self.factories.require(&context.provider) {
                Ok(factory) => factory,
                Err(_) if !required => continue,
                Err(error) => return Err(error),
            };
            let provider_runtime = match factory.build(&context, &scenes).await {
                Ok(runtime) => runtime,
                Err(_) if !required => continue,
                Err(error) => return Err(error),
            };
            if provider_runtime.verifier.provider() != context.provider {
                return invalid("provider factory returned a mismatched verifier");
            }
            if let Some(refund_verifier) = provider_runtime.refund_verifier.as_ref() {
                if refund_verifier.provider() != context.provider {
                    return invalid("provider factory returned a mismatched refund verifier");
                }
            }
            let verifier = provider_runtime.verifier.clone();
            let refund_verifier = provider_runtime.refund_verifier.clone();
            provider_runtimes.insert(binding.id.as_str().to_string(), provider_runtime);
            binding_runtimes.push(PaymentBindingRuntime {
                binding: binding.clone(),
                context,
                verifier,
                refund_verifier,
            });
        }

        let mut method_runtimes = Vec::with_capacity(methods.len());
        for method in methods {
            let Some(binding_runtime) = binding_runtimes
                .iter()
                .find(|runtime| runtime.binding.id == method.binding_id)
            else {
                if !method.enabled {
                    continue;
                }
                return invalid(format!(
                    "payment method `{}` references a missing binding",
                    method.id
                ));
            };
            if method.enabled && !binding_runtime.binding.enabled {
                return invalid(format!(
                    "payment method `{}` is enabled under a disabled binding",
                    method.id
                ));
            }
            if method.provider != binding_runtime.context.provider {
                return invalid(format!(
                    "payment method `{}` provider does not match its binding",
                    method.id
                ));
            }
            let adapter = provider_runtimes
                .get(method.binding_id.as_str())
                .and_then(|runtime| {
                    runtime
                        .adapters
                        .iter()
                        .find(|adapter| adapter.scene() == method.scene)
                        .cloned()
                });
            let Some(adapter) = adapter else {
                if method.enabled {
                    return Err(PaymentError::UnsupportedScene(format!(
                        "provider factory did not build {}",
                        method.scene.as_str()
                    )));
                }
                continue;
            };
            if method.enabled {
                let caps = adapter.capabilities();
                if !caps.query_order || !caps.close_order {
                    return invalid(format!(
                        "enabled payment method `{}` requires query_order and close_order",
                        method.id
                    ));
                }
            }
            let context = PaymentContext {
                tenant_id: tenant_id.into(),
                tenant_product_id: binding_runtime.context.tenant_product_id.clone(),
                binding_id: method.binding_id.as_str().into(),
                binding_public_id: binding_runtime.binding.public_id.clone(),
                provider: method.provider.clone(),
                scene: method.scene,
                application: binding_runtime.context.application.clone(),
                merchant: binding_runtime.context.merchant.clone(),
                merchant_key_version_id: format!(
                    "{}:{}",
                    binding_runtime.context.merchant.id,
                    binding_runtime.context.merchant.config_version
                ),
                config_version: method.config_version,
                trust_keys: binding_runtime.context.trust_keys.clone(),
            };
            method_runtimes.push(PaymentMethodRuntime {
                method,
                binding: binding_runtime.binding.clone(),
                context,
                adapter,
            });
        }

        Ok(PaymentRuntimeSnapshot::candidate(
            generation,
            tenant_id,
            method_runtimes,
            binding_runtimes,
        )
        .with_tenant_product_id(tenant_product_id))
    }
}

fn validate_binding_tenant(
    tenant_id: &str,
    application: &forge_module_integrations_api::IntegrationApplication,
    merchant: &forge_module_integrations_api::MerchantCredential,
) -> Result<(), PaymentError> {
    if application.tenant_id != tenant_id || merchant.tenant_id != tenant_id {
        return invalid("cross-tenant payment binding");
    }
    if application.provider != merchant.provider {
        return invalid("application and merchant providers differ");
    }
    Ok(())
}
