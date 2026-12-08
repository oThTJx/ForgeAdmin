//! Profile resolve → ModuleRegistration → typed contributions.
//!
//! `[ai]` model policy is fail-closed in [`crate::profile::load_boot_profile`]
//! via `forge_model::load_ai_config` (Plan 3A).

use crate::catalog;
use crate::wiring::capability_preflight::{
    observations_from_contributions, run_capability_preflight,
};
use forge_admin_runtime::{AdminResourceSpec, MenuSeed, MigrationFragment, ResourceDataProvider};
use forge_analytics::{AnalyticsCapabilitySet, AnalyticsRegistry};
use forge_assembly::ModuleContributions;
use forge_compose::{
    dump_profile, preflight_seams, CapabilityCatalog, CapabilityObservation, HostKind,
    ResolvedProfile,
};
use forge_contracts::capability::CapabilityContribution;
use forge_data::{Executor, SharedExecutor};
use forge_data_postgres::PgDatabase;
use forge_jobs::JobHandlerContribution;
use forge_kernel::core::ModuleId;
use forge_kernel::di::ContainerBuilder;
use forge_kernel::module::{
    Module, ModuleAppBuilder, ModuleBuildContext, ModuleRegistration, ServiceBag,
};
use forge_web::Router;
use std::collections::HashMap;
use std::sync::Arc;

pub struct ModuleAssembly {
    /// Open registration: host binds remaining seams then `finish()`.
    pub registration: ModuleRegistration,
    pub menus: Vec<MenuSeed>,
    pub permission_codes: Vec<String>,
    pub public_routes: Router,
    pub protected_routes: Router,
    pub resources: Vec<AdminResourceSpec>,
    pub providers: HashMap<String, Arc<dyn ResourceDataProvider>>,
    pub migration_fragments: Vec<MigrationFragment>,
    pub migration_owners: Vec<String>,
    pub job_handlers: JobHandlerContribution,
    /// Durable run kinds contributed by enabled Modules (empty without `agent-run`).
    #[cfg(feature = "agent-run")]
    pub run_kinds: Vec<String>,
    /// Capability catalog from Contribution observations (preflighted).
    pub capability_catalog: CapabilityCatalog,
    /// Governed metrics registry (analytics.query / analytics.snapshot).
    pub analytics: Arc<AnalyticsCapabilitySet>,
}

/// Build modules from the resolved profile using a factory context (no hard-coded sets).
///
/// Order: register Contributions → capability catalog preflight → return fragments
/// (host then migrates / starts / binds listeners).
pub fn build_modules(
    resolved: &ResolvedProfile,
    ctx: &ModuleBuildContext,
    services: ContainerBuilder,
) -> Result<ModuleAssembly, String> {
    tracing::info!("{}", dump_profile(resolved).trim_end());
    catalog::require_feature(resolved)?;
    preflight_seams(resolved, catalog::describe).map_err(|e| format!("profile preflight: {e}"))?;

    let mut services = services;
    let mut module_ids = Vec::new();
    let mut contributed = ModuleContributions::default();
    let mut lifecycle_modules: Vec<Arc<dyn Module>> = Vec::new();
    for row in &resolved.modules {
        if !row.enable {
            continue;
        }
        let entry = crate::module_registry::entry(&row.module)
            .ok_or_else(|| format!("module not compiled: {}", row.module))?;
        let module = (entry.build)(ctx).map_err(|e| format!("build module {}: {e}", row.module))?;
        module
            .bind_services(&mut services)
            .map_err(|e| format!("bind module {} services: {e}", row.module))?;
        module_ids.push(module.descriptor().id.clone());
        contributed
            .merge(
                module
                    .contribute()
                    .map_err(|e| format!("contribute module {}: {e}", row.module))?,
            )
            .map_err(|e| format!("merge contributions: {e}"))?;
        let lifecycle: Arc<dyn Module> = module;
        lifecycle_modules.push(lifecycle);
    }
    let mut module_builder = ModuleAppBuilder::new().with_services(services);
    for module in lifecycle_modules {
        module_builder = module_builder.module_arc(module);
    }
    contributed
        .validate()
        .map_err(|e| format!("validate contributions: {e}"))?;

    let registration = module_builder
        .register()
        .map_err(|e| format!("assemble modules: {e}"))?;

    // Install analytics Query capabilities from Module MetricContribution batches.
    let metric_contrib = std::mem::take(&mut contributed.metrics);
    let registry = AnalyticsRegistry::new();
    for batch in metric_contrib.into_batches() {
        registry.install(batch.metrics, batch.handler);
    }
    let analytics = Arc::new(AnalyticsCapabilitySet::new(registry));
    let analytics_caps = CapabilityContribution::try_new(
        ModuleId::new("forge.runtime.analytics"),
        analytics.bindings(),
    )
    .map_err(|e| format!("analytics capabilities: {e}"))?;
    module_ids.push(ModuleId::new("forge.runtime.analytics"));

    // Capability catalog preflight: after Contributions, before migrations/listeners.
    let mut observations = observations_from_contributions(&contributed.capabilities);
    observations.extend(
        analytics_caps
            .entries()
            .iter()
            .map(|entry| CapabilityObservation {
                module_id: entry.module_id.clone(),
                binding: entry.binding.clone(),
            }),
    );
    let capability_catalog = run_capability_preflight(&module_ids, observations, &[])?;

    // Menu / Permission / PublicRouter stay optional (Missing → empty).
    // Admin host: Router / AdminResource / Migration / JobHandler must be present
    // (Empty batch is OK; Missing contribution fails closed).
    let menus = std::mem::take(&mut contributed.menus).seeds;
    let permission_codes = std::mem::take(&mut contributed.permissions).codes;
    let public_routes = std::mem::take(&mut contributed.public_routes).router;
    let providers = std::mem::take(&mut contributed.providers).providers;

    let admin_required = resolved.kind == HostKind::Admin;
    if admin_required && contributed.migrations.owners.is_empty() {
        return Err("Admin profile requires at least one migration contribution".into());
    }
    let protected_routes = std::mem::take(&mut contributed.protected_routes).router;
    let resources = std::mem::take(&mut contributed.resources).resources;
    let migrations = std::mem::take(&mut contributed.migrations);
    let job_handlers = std::mem::take(&mut contributed.jobs);
    #[cfg(feature = "agent-run")]
    let run_kinds = std::mem::take(&mut contributed.run_kinds).kinds;

    Ok(ModuleAssembly {
        registration,
        menus,
        permission_codes,
        public_routes,
        protected_routes,
        resources,
        providers,
        migration_fragments: migrations.fragments,
        migration_owners: migrations.owners,
        job_handlers,
        #[cfg(feature = "agent-run")]
        run_kinds,
        capability_catalog,
        analytics,
    })
}

/// Optional messaging slots when the profile enables forge.module.messaging.
pub struct MessagingAssembleSlots {
    pub audience: forge_module_messaging::AudienceResolverSlot,
    pub inbox: forge_module_messaging::InboxStoreSlot,
    pub campaigns: forge_module_messaging::CampaignStoreSlot,
    pub recipients: forge_module_messaging::RecipientDirectorySlot,
    pub suppressions: forge_module_messaging::SuppressionStoreSlot,
    pub hub: forge_module_messaging::RealtimeHubSlot,
    pub email: forge_module_messaging::EmailTransportSlot,
    pub sms: forge_module_messaging::SmsTransportSlot,
    /// Shared job queue (same instance host workers use). Required by messaging seam.
    pub job_queue: forge_module_messaging::JobQueueSlot,
}

/// Optional integrations vault when forge.module.integrations is enabled.
pub struct IntegrationsAssembleSlots {
    pub connections: forge_module_integrations::ConnectionStoreSlot,
    pub apply: forge_module_integrations::OptionalApplySlot,
    pub payment_events: forge_module_integrations::PaymentEventStoreSlot,
    pub payment_member_auth: forge_module_integrations::PaymentMemberAuthSlot,
    pub payment_job_queue: forge_module_integrations::PaymentJobQueueSlot,
    pub ai_vault: forge_module_integrations::AiVaultSlot,
}

/// Optional member store when forge.module.member is compiled + enabled.
#[cfg(feature = "member")]
pub struct MemberAssembleSlots {
    pub members: forge_module_member::MemberStoreSlot,
    pub wechat: forge_module_member::WeChatLoginSlot,
    pub sms: forge_module_member::MemberSmsSlot,
    pub sms_codes: forge_module_member::SmsCodesSlot,
}

/// Extra host slots beyond messaging (integrations / member).
pub struct ExtraAssembleSlots {
    pub integrations: Option<IntegrationsAssembleSlots>,
    #[cfg(feature = "member")]
    pub member: Option<MemberAssembleSlots>,
}

/// Admin host path: bind Executor into DI + ServiceBag, then [`build_modules`].
pub async fn assemble(
    db: &PgDatabase,
    resolved: &ResolvedProfile,
    messaging: Option<MessagingAssembleSlots>,
    extra: ExtraAssembleSlots,
) -> Result<ModuleAssembly, String> {
    let executor: Arc<dyn Executor> = Arc::new(db.clone());
    let mut services = ContainerBuilder::new();
    let exec_bind = executor.clone();
    services
        .bind::<dyn Executor>(move || Ok(exec_bind.clone()))
        .map_err(|e| format!("bind Executor: {e}"))?;

    let mut bag = ServiceBag::new();
    bag.insert(Arc::new(SharedExecutor(executor)));
    // Seed one DistributionService instance for distribution + mall/affiliate factories.
    #[cfg(feature = "module-distribution")]
    {
        use forge_module_distribution::api::{
            DistributionHooks, DistributionService, SharedDistributionService,
        };
        use forge_module_distribution::{DefaultCommissionHook, MemoryDistributionService};
        let mem = Arc::new(MemoryDistributionService::new());
        mem.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
        bag.insert(Arc::clone(&mem));
        bag.insert(Arc::new(SharedDistributionService(
            Arc::clone(&mem) as Arc<dyn DistributionService>
        )));
    }
    if let Some(slots) = messaging {
        bag.insert(Arc::new(slots.audience));
        bag.insert(Arc::new(slots.inbox));
        bag.insert(Arc::new(slots.campaigns));
        bag.insert(Arc::new(slots.recipients));
        bag.insert(Arc::new(slots.suppressions));
        bag.insert(Arc::new(slots.hub));
        bag.insert(Arc::new(slots.email));
        bag.insert(Arc::new(slots.sms));
        bag.insert(Arc::new(slots.job_queue));
    }
    if let Some(slots) = extra.integrations {
        bag.insert(Arc::new(slots.connections));
        bag.insert(Arc::new(slots.apply));
        bag.insert(Arc::new(slots.payment_events));
        bag.insert(Arc::new(slots.payment_member_auth));
        bag.insert(Arc::new(slots.payment_job_queue));
        bag.insert(Arc::new(slots.ai_vault));
    }
    #[cfg(feature = "member")]
    if let Some(slots) = extra.member {
        bag.insert(Arc::new(slots.members));
        bag.insert(Arc::new(slots.wechat));
        bag.insert(Arc::new(slots.sms));
        bag.insert(Arc::new(slots.sms_codes));
    }
    let build_ctx = ModuleBuildContext::new(Arc::new(bag));
    build_modules(resolved, &build_ctx, services)
}

/// Minimal host path: no Admin DB bindings unless the caller inserted them into `ctx`.
pub fn assemble_minimal(
    resolved: &ResolvedProfile,
    ctx: &ModuleBuildContext,
) -> Result<ModuleAssembly, String> {
    build_modules(resolved, ctx, ContainerBuilder::new())
}
