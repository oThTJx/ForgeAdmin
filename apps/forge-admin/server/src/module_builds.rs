//! Host-side Module factory adapters over [`HostServices`] (ADR-025).

use crate::host_services::HostServices;
use forge_assembly::ContributedModule;
use forge_kernel::module::ModuleResult;
use std::sync::Arc;

pub fn forge_module_system(_host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    forge_module_system::build()
}

pub fn forge_module_task(_host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    forge_module_task::build()
}

pub fn forge_module_settings(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let service = match host.extra.settings.clone() {
        Some(slot) => slot.0,
        None => {
            let store = match host.executor.clone() {
                Some(exec) => forge_module_settings::ExecutorSettingsStore::shared(exec.0),
                None => forge_module_settings::MemorySettingsStore::shared(),
            };
            let audit: forge_admin_runtime::SharedAudit =
                Arc::new(forge_admin_runtime::MemoryAuditLog::default());
            Arc::new(forge_module_settings::SettingsService::new(store, audit))
        }
    };
    forge_module_settings::build(service)
}
pub fn forge_module_storage(_host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    forge_module_storage::build()
}

pub fn forge_module_messaging(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let slots = host.require_messaging()?;
    let exec = host.require_executor()?;
    forge_module_messaging::build(slots.publisher.clone(), slots.idempotency.clone(), exec)
}

#[cfg(feature = "module-messaging-business")]
pub fn forge_module_messaging_business(
    host: &HostServices,
) -> ModuleResult<Arc<dyn ContributedModule>> {
    let store: Arc<dyn forge_module_messaging_business::BusinessConfigStore> = match host
        .executor
        .clone()
    {
        Some(exec) => forge_module_messaging_business::ExecutorBusinessConfigStore::shared(exec.0),
        None => forge_module_messaging_business::MemoryBusinessConfigStore::shared(),
    };
    forge_module_messaging_business::build_with_store(store)
}

pub fn forge_module_integrations(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let slots = host.require_integrations()?;
    forge_module_integrations::build(
        slots.connections.clone(),
        slots.apply.clone(),
        slots.config_change.clone(),
        slots.secrets.clone(),
    )
}

#[cfg(feature = "module-payment")]
pub fn forge_module_payment(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let slots = host.require_payment()?;
    forge_module_payment::build(slots.clone())
}

#[cfg(feature = "member")]
pub fn forge_module_member(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let slots = host.require_member()?;
    forge_module_member::build(
        slots.members.clone(),
        slots.wechat.clone(),
        slots.verification.clone(),
    )
}

#[cfg(feature = "crm")]
pub fn forge_module_crm(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let exec = host.require_executor()?;
    forge_module_crm::build(exec)
}

#[cfg(feature = "module-distribution")]
pub fn forge_module_distribution(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let slots = host.require_distribution_network()?;
    forge_module_distribution::build(
        slots.service.clone(),
        slots.audit.clone(),
        slots.tenant_scoped,
        slots.member_enabled,
        slots.feature_gate.clone(),
    )
}

#[cfg(feature = "module-mall")]
pub fn forge_module_mall(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let slots = host.require_mall()?;
    Ok(Arc::new(forge_module_mall::MallModule::new(
        slots.store.clone(),
        slots.mode,
        slots.default_merchant.clone(),
        slots.audit.clone(),
        slots.tenant_scoped,
        slots.member_enabled,
        slots.refund_gateway.clone(),
        slots.notifier.clone(),
    )))
}

#[cfg(feature = "module-cms")]
pub fn forge_module_cms(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let slots = host.require_cms()?;
    Ok(Arc::new(forge_module_cms::CmsModule::new(
        slots.store.clone(),
        slots.audit.clone(),
        slots.tenant_scoped,
        slots.member_enabled,
    )))
}

#[cfg(feature = "module-case-analysis")]
pub fn forge_module_case_analysis(
    _host: &HostServices,
) -> ModuleResult<Arc<dyn ContributedModule>> {
    forge_module_case_analysis::build()
}

#[cfg(feature = "module-ai")]
pub fn forge_module_ai(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let slots = host.require_ai()?;
    forge_module_ai::build(forge_module_ai::AiModuleBuildInput {
        secret_store: slots.secret_store.clone(),
        gateway: slots.gateway.clone(),
        audit: slots.audit.clone(),
        snapshot: slots.snapshot.clone(),
        // Host applies PG bootstrap after migrate; avoid dual memory seed.
        bootstrap: None,
        plane: Some(slots.plane.clone()),
        store: slots.store.clone(),
        credential_pool: Some(slots.credential_pool.clone()),
        tenant_scoped: slots.tenant_scoped,
    })
}

#[cfg(feature = "module-assistant")]
pub fn forge_module_assistant(host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let slots = host.require_assistant()?;
    forge_module_assistant::build(slots.runtime.clone())
}
