use crate::model::{PaymentBindingRecord, PaymentMethodRecord};
use crate::store::PaymentStore;
use forge_module_integrations_api::{ApplicationId, IntegrationCatalog, MerchantCredentialId};
use forge_module_payment_api::{
    NotificationContext, PaymentAdapter, PaymentConfigVerificationState, PaymentContext,
    PaymentError, PaymentNotificationVerifier, PaymentProviderFactoryRegistry,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::sync::RwLock;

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
            methods,
            bindings,
            verification_state: PaymentConfigVerificationState::KeysLoaded,
        }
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
        if self.tenant_id.trim().is_empty() {
            return invalid("snapshot tenant_id must not be empty");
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

#[derive(Clone, Default)]
pub struct PaymentRuntime {
    snapshots: Arc<RwLock<BTreeMap<String, Arc<PaymentRuntimeSnapshot>>>>,
}

impl PaymentRuntime {
    pub fn empty() -> Self {
        Self::default()
    }

    pub async fn current(&self, tenant_id: &str) -> Option<Arc<PaymentRuntimeSnapshot>> {
        self.snapshots.read().await.get(tenant_id).cloned()
    }

    pub async fn tenants(&self) -> Vec<String> {
        self.snapshots.read().await.keys().cloned().collect()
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
        let active_generation = snapshots
            .get(&candidate.tenant_id)
            .map(|snapshot| snapshot.generation)
            .unwrap_or(0);
        if candidate.generation <= active_generation {
            return invalid(format!(
                "snapshot generation {} must exceed active generation {active_generation}",
                candidate.generation
            ));
        }
        snapshots.insert(candidate.tenant_id.clone(), Arc::new(candidate));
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

    pub async fn reload(
        &self,
        runtime: &PaymentRuntime,
        tenant_id: &str,
    ) -> Result<PaymentRuntimeSnapshot, PaymentError> {
        let generation = runtime
            .current(tenant_id)
            .await
            .map(|snapshot| snapshot.generation + 1)
            .unwrap_or(1);
        let candidate = self.load(tenant_id, generation).await?;
        runtime.replace(candidate.clone()).await?;
        Ok(candidate)
    }

    pub async fn validate_binding(
        &self,
        binding: &PaymentBindingRecord,
    ) -> Result<(), PaymentError> {
        let integration = self
            .catalog
            .load_snapshot(&binding.tenant_id)
            .await
            .map_err(|error| PaymentError::PaymentConfigInvalid(error.to_string()))?;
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
        binding: &PaymentBindingRecord,
        method: &PaymentMethodRecord,
    ) -> Result<(), PaymentError> {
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
        let integration = self
            .catalog
            .load_snapshot(&binding.tenant_id)
            .await
            .map_err(|error| PaymentError::PaymentConfigInvalid(error.to_string()))?;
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
                return invalid(
                    "enabled payment method requires query_order and close_order",
                );
            }
        }
        Ok(())
    }

    async fn load(
        &self,
        tenant_id: &str,
        generation: u64,
    ) -> Result<PaymentRuntimeSnapshot, PaymentError> {
        let integration = self
            .catalog
            .load_snapshot(tenant_id)
            .await
            .map_err(|error| PaymentError::PaymentConfigInvalid(error.to_string()))?;
        integration
            .validate()
            .map_err(|error| PaymentError::PaymentConfigInvalid(error.to_string()))?;
        let bindings = self
            .store
            .list_bindings(tenant_id)
            .await
            .map_err(PaymentError::Internal)?;
        let methods = self
            .store
            .list_methods(tenant_id)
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
        ))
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
