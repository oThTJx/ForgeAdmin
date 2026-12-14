//! Typed startup services for Module factories (ADR-025).
//!
//! Missing required slots fail closed at build time (no TypeId service locator).

use forge_data::SharedExecutor;
use forge_kernel::module::{ModuleError, ModuleResult};

#[cfg(feature = "module-distribution")]
use forge_module_distribution::api::SharedDistributionService;
#[cfg(feature = "module-distribution")]
use forge_module_distribution::MemoryDistributionService;

use crate::wiring::modules::{ExtraAssembleSlots, MessagingAssembleSlots};

/// Immutable bag of host-provided services used while constructing Modules.
#[derive(Clone, Default)]
pub struct HostServices {
    pub executor: Option<SharedExecutor>,
    pub messaging: Option<MessagingAssembleSlots>,
    pub extra: ExtraAssembleSlots,
    #[cfg(feature = "module-distribution")]
    pub distribution_memory: Option<std::sync::Arc<MemoryDistributionService>>,
    #[cfg(feature = "module-distribution")]
    pub distribution_shared: Option<SharedDistributionService>,
    #[cfg(feature = "module-distribution")]
    pub distribution_network: Option<crate::wiring::modules::DistributionNetworkSlots>,
    /// AI Module assemble slots (feature `module-ai`).
    #[cfg(feature = "module-ai")]
    pub ai: Option<crate::wiring::modules::AiAssembleSlots>,
    /// Assistant Module assemble slots (feature `module-assistant`).
    #[cfg(feature = "module-assistant")]
    pub assistant: Option<crate::wiring::modules::AssistantAssembleSlots>,
    /// Commerce Module assemble slots (feature `module-mall`).
    #[cfg(feature = "module-mall")]
    pub mall: Option<crate::wiring::modules::MallAssembleSlots>,
    #[cfg(feature = "module-cms")]
    pub cms: Option<crate::wiring::modules::CmsAssembleSlots>,
}

impl HostServices {
    pub fn require_executor(&self) -> ModuleResult<SharedExecutor> {
        self.executor
            .clone()
            .ok_or(ModuleError::MissingService("SharedExecutor"))
    }

    pub fn require_messaging(&self) -> ModuleResult<&MessagingAssembleSlots> {
        self.messaging
            .as_ref()
            .ok_or(ModuleError::MissingService("MessagingAssembleSlots"))
    }

    pub fn require_integrations(
        &self,
    ) -> ModuleResult<&crate::wiring::modules::IntegrationsAssembleSlots> {
        self.extra
            .integrations
            .as_ref()
            .ok_or(ModuleError::MissingService("IntegrationsAssembleSlots"))
    }

    pub fn require_integration_catalog(
        &self,
    ) -> ModuleResult<std::sync::Arc<dyn forge_module_integrations_api::IntegrationCatalog>> {
        self.extra
            .integration_catalog
            .clone()
            .ok_or(ModuleError::MissingService("IntegrationCatalog"))
    }

    #[cfg(feature = "module-payment")]
    pub fn require_payment(&self) -> ModuleResult<&forge_module_payment::PaymentAssembleSlots> {
        self.extra
            .payment
            .as_ref()
            .ok_or(ModuleError::MissingService("PaymentAssembleSlots"))
    }

    #[cfg(feature = "member")]
    pub fn require_member(&self) -> ModuleResult<&crate::wiring::modules::MemberAssembleSlots> {
        self.extra
            .member
            .as_ref()
            .ok_or(ModuleError::MissingService("MemberAssembleSlots"))
    }

    #[cfg(feature = "module-ai")]
    pub fn require_ai(&self) -> ModuleResult<&crate::wiring::modules::AiAssembleSlots> {
        self.ai
            .as_ref()
            .ok_or(ModuleError::MissingService("AiAssembleSlots"))
    }

    #[cfg(feature = "module-ai")]
    pub fn require_ai_gateway(&self) -> ModuleResult<forge_module_ai::SharedAiGateway> {
        Ok(self.require_ai()?.gateway.clone())
    }

    #[cfg(feature = "module-assistant")]
    pub fn require_assistant(
        &self,
    ) -> ModuleResult<&crate::wiring::modules::AssistantAssembleSlots> {
        self.assistant
            .as_ref()
            .ok_or(ModuleError::MissingService("AssistantAssembleSlots"))
    }

    #[cfg(feature = "module-distribution")]
    pub fn require_distribution_network(
        &self,
    ) -> ModuleResult<&crate::wiring::modules::DistributionNetworkSlots> {
        self.distribution_network
            .as_ref()
            .ok_or(ModuleError::MissingService("DistributionNetworkSlots"))
    }

    #[cfg(feature = "module-mall")]
    pub fn require_mall(&self) -> ModuleResult<&crate::wiring::modules::MallAssembleSlots> {
        self.mall
            .as_ref()
            .ok_or(ModuleError::MissingService("MallAssembleSlots"))
    }

    #[cfg(feature = "module-cms")]
    pub fn require_cms(&self) -> ModuleResult<&crate::wiring::modules::CmsAssembleSlots> {
        self.cms
            .as_ref()
            .ok_or(ModuleError::MissingService("CmsAssembleSlots"))
    }
}
