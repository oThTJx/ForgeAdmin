//! Profile resolve → ModuleRegistration → typed contributions.
//!
//! `[ai]` profile section is fail-closed in [`crate::profile::load_boot_profile`]
//! via `forge_model::load_ai_profile`.

use crate::catalog;
use crate::host_services::HostServices;
use crate::wiring::capability_preflight::{
    observations_from_contributions, run_capability_preflight,
};
use forge_admin_runtime::{
    AdminResourceSpec, AdminRouteScopeContribution, ApplicationSurfaceContribution, MenuSeed,
    MigrationFragment, ResourceDataProvider, ShellPackContribution,
};
use forge_analytics::{AnalyticsCapabilitySet, AnalyticsRegistry};
use forge_assembly::ModuleContributions;
use forge_compose::{
    dump_profile, preflight_module_kinds, preflight_seams, CapabilityCatalog,
    CapabilityObservation, HostKind, ResolvedProfile,
};
use forge_contracts::capability::CapabilityContribution;
use forge_data::{Executor, SharedExecutor};
use forge_data_postgres::PgDatabase;
use forge_jobs::JobHandlerContribution;
use forge_kernel::core::ModuleId;
use forge_kernel::module::{Module, ModuleAppBuilder, ModuleRegistration};
use forge_web_axum::RouteCatalog;
use std::collections::HashMap;
use std::sync::Arc;

pub struct ModuleAssembly {
    /// Open registration: host binds remaining seams then `finish()`.
    pub registration: ModuleRegistration,
    /// Enabled Module ids (for menu seed owner reconciliation).
    pub module_ids: Vec<ModuleId>,
    pub menus: Vec<MenuSeed>,
    pub permission_codes: Vec<String>,
    pub public_routes: axum::Router,
    pub public_catalog: RouteCatalog,
    pub protected_routes: axum::Router,
    pub protected_catalog: RouteCatalog,
    pub member_routes: axum::Router,
    pub member_catalog: RouteCatalog,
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
    pub application_surfaces: ApplicationSurfaceContribution,
    pub shell_packs: ShellPackContribution,
    pub admin_route_scopes: AdminRouteScopeContribution,
}

/// Build modules from the resolved profile using a factory context (no hard-coded sets).
///
/// Order: register Contributions → capability catalog preflight → return fragments
/// (host then migrates / starts / binds listeners).
pub fn build_modules(
    resolved: &ResolvedProfile,
    host: &HostServices,
) -> Result<ModuleAssembly, String> {
    tracing::info!("{}", dump_profile(resolved).trim_end());
    catalog::require_feature(resolved)?;
    preflight_seams(resolved, catalog::describe).map_err(|e| format!("profile preflight: {e}"))?;
    preflight_module_kinds(resolved, catalog::describe)
        .map_err(|e| format!("module kind preflight: {e}"))?;

    let mut module_ids = Vec::new();
    let mut contributed = ModuleContributions::default();
    let mut lifecycle_modules: Vec<Arc<dyn Module>> = Vec::new();
    for row in &resolved.modules {
        if !row.enable {
            continue;
        }
        let module = crate::module_registry::build(&row.module, host)
            .map_err(|e| format!("build module {}: {e}", row.module))?;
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
    let mut module_builder = ModuleAppBuilder::new();
    for module in lifecycle_modules {
        module_builder = module_builder.module_arc(module);
    }
    contributed
        .validate()
        .map_err(|e| format!("validate contributions: {e}"))?;

    // Settings keys are contribution-carried (ADR-031 §6): the shared service
    // resolves only keys the merged aggregate registered.
    let settings_keys = std::mem::take(&mut contributed.settings).keys;
    if let Some(slot) = host.extra.settings.as_ref() {
        slot.0
            .set_keys(settings_keys)
            .map_err(|e| format!("settings key registry: {e}"))?;
    }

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
    crate::wiring::menu_app_validate::validate_menu_seed_ids(&menus)
        .map_err(|e| format!("validate menu seed ids: {e}"))?;
    let permission_codes = std::mem::take(&mut contributed.permissions).codes;
    let public = std::mem::take(&mut contributed.public_routes);
    let providers = std::mem::take(&mut contributed.providers).providers;

    let admin_required = resolved.kind == HostKind::Admin;
    if admin_required {
        crate::wiring::menu_app_validate::validate_hosted_menu_mounts(&menus, catalog::describe)
            .map_err(|e| format!("validate hosted menu mounts: {e}"))?;
        crate::wiring::menu_app_validate::validate_menu_app_domains(&menus, catalog::describe)
            .map_err(|e| format!("validate menu app domains: {e}"))?;
    }
    if admin_required && contributed.migrations.owners.is_empty() {
        return Err("Admin profile requires at least one migration contribution".into());
    }
    let protected = std::mem::take(&mut contributed.protected_routes);
    let member = std::mem::take(&mut contributed.member_routes);
    let resources = std::mem::take(&mut contributed.resources).resources;
    let migrations = std::mem::take(&mut contributed.migrations);
    let job_handlers = std::mem::take(&mut contributed.jobs);
    #[cfg(feature = "agent-run")]
    let run_kinds = std::mem::take(&mut contributed.run_kinds).kinds;
    let application_surfaces = std::mem::take(&mut contributed.application_surfaces);
    let shell_packs = std::mem::take(&mut contributed.shell_packs);
    let mut admin_route_scopes = std::mem::take(&mut contributed.admin_route_scopes);
    // Host-owned Admin routes (platform scope — not GLOBAL).
    admin_route_scopes
        .scopes
        .push(forge_admin_runtime::AdminRouteScope {
            owner_id: "forge.host.admin".into(),
            prefixes: vec![
                "/admin/app-catalog".into(),
                "/admin/mcp".into(),
                "/admin/runs".into(),
                "/admin/audit".into(),
            ],
        });

    Ok(ModuleAssembly {
        registration,
        module_ids,
        menus,
        permission_codes,
        public_routes: public.router,
        public_catalog: public.catalog,
        protected_routes: protected.router,
        protected_catalog: protected.catalog,
        member_routes: member.router,
        member_catalog: member.catalog,
        resources,
        providers,
        migration_fragments: migrations.fragments,
        migration_owners: migrations.owners,
        job_handlers,
        #[cfg(feature = "agent-run")]
        run_kinds,
        capability_catalog,
        analytics,
        application_surfaces,
        shell_packs,
        admin_route_scopes,
    })
}

/// Optional messaging slots when the profile enables forge.module.messaging.
#[derive(Clone)]
pub struct MessagingAssembleSlots {
    /// The single publisher graph shared by jobs and HTTP routes.
    pub publisher: forge_module_messaging::MessagingPublisherSlot,
    pub idempotency: forge_module_messaging::IdempotencyStoreSlot,
}

/// Optional integrations vault when forge.module.integrations is enabled.
#[derive(Clone)]
pub struct IntegrationsAssembleSlots {
    pub connections: forge_module_integrations::ConnectionStoreSlot,
    pub apply: forge_module_integrations::OptionalApplySlot,
    pub config_change: forge_module_integrations::IntegrationConfigChangeSlot,
    pub secrets: forge_module_integrations::SecretStoreSlot,
}

/// Optional member store when forge.module.member is compiled + enabled.
#[cfg(feature = "member")]
#[derive(Clone)]
pub struct MemberAssembleSlots {
    pub members: forge_module_member::MemberStoreSlot,
    pub wechat: forge_module_member::WeChatLoginSlot,
    pub verification: forge_module_member::VerificationServiceSlot,
}

/// Extra host slots beyond messaging (integrations / member).
#[derive(Clone, Default)]
pub struct ExtraAssembleSlots {
    pub integration_catalog:
        Option<std::sync::Arc<dyn forge_module_integrations_api::IntegrationCatalog>>,
    pub integrations: Option<IntegrationsAssembleSlots>,
    #[cfg(feature = "module-payment")]
    pub payment: Option<forge_module_payment::PaymentAssembleSlots>,
    #[cfg(feature = "member")]
    pub member: Option<MemberAssembleSlots>,
    #[cfg(feature = "module-mall")]
    pub mall: Option<MallAssembleSlots>,
    #[cfg(feature = "module-cms")]
    pub cms: Option<CmsAssembleSlots>,
    /// Shared settings service (base bundle): host hydrates the merged typed
    /// key registry after contributions are collected.
    pub settings: Option<forge_module_settings::SettingsServiceSlot>,
    #[cfg(feature = "module-distribution")]
    pub distribution_network: Option<DistributionNetworkSlots>,
}

#[cfg(feature = "module-distribution")]
#[derive(Clone)]
pub struct DistributionNetworkSlots {
    pub service: forge_module_distribution::api::SharedMemberDistribution,
    pub audit: forge_admin_runtime::SharedAudit,
    pub tenant_scoped: bool,
    pub member_enabled: bool,
    pub feature_gate: Option<forge_admin_runtime::SharedFeatureGate>,
}

#[cfg(feature = "module-cms")]
#[derive(Clone)]
pub struct CmsAssembleSlots {
    pub store: std::sync::Arc<dyn forge_module_cms::ContentStore>,
    pub audit: forge_admin_runtime::SharedAudit,
    pub tenant_scoped: bool,
    pub member_enabled: bool,
}

/// Commerce store + policy assembled by the host after migrations.
#[cfg(feature = "module-mall")]
#[derive(Clone)]
pub struct MallAssembleSlots {
    pub store: std::sync::Arc<dyn forge_module_mall::CommerceStore>,
    pub mode: forge_module_mall::MallMode,
    pub default_merchant: String,
    pub audit: forge_admin_runtime::SharedAudit,
    pub tenant_scoped: bool,
    pub member_enabled: bool,
    pub refund_gateway: Option<std::sync::Arc<dyn forge_module_mall::RefundGateway>>,
    pub notifier: Option<std::sync::Arc<dyn forge_module_mall::MallNotifier>>,
}

/// Typed AI Module factory inputs (feature `module-ai`).
#[cfg(feature = "module-ai")]
#[derive(Clone)]
pub struct AiAssembleSlots {
    pub secret_store: std::sync::Arc<dyn forge_secret::SecretStore>,
    pub gateway: forge_module_ai::SharedAiGateway,
    pub audit: forge_admin_runtime::SharedAudit,
    pub snapshot: forge_model::SnapshotStore,
    /// Retained for host boot bookkeeping; Module build uses host-hydrated [`Self::plane`].
    pub bootstrap: Option<forge_module_ai::AiBootstrapSeed>,
    pub plane: forge_module_ai::SharedAdminPlane,
    pub store: Option<forge_module_ai::ControlPlaneStore>,
    pub credential_pool: std::sync::Arc<forge_model::CredentialPool>,
    /// Host always enforces tenant scope (`FORGE_TENANT_MODE=single|multi`).
    pub tenant_scoped: bool,
}

/// Typed assistant Module factory inputs (feature `module-assistant`).
#[cfg(feature = "module-assistant")]
#[derive(Clone)]
pub struct AssistantAssembleSlots {
    pub runtime: forge_module_assistant::AssistantRuntimeSlot,
}

/// Admin host path: typed [`HostServices`] then [`build_modules`].
pub async fn assemble(
    db: &PgDatabase,
    resolved: &ResolvedProfile,
    messaging: Option<MessagingAssembleSlots>,
    extra: ExtraAssembleSlots,
    #[cfg(feature = "module-ai")] ai: Option<AiAssembleSlots>,
    #[cfg(feature = "module-assistant")] assistant: Option<AssistantAssembleSlots>,
) -> Result<ModuleAssembly, String> {
    let executor: Arc<dyn Executor> = Arc::new(db.clone());
    #[cfg(feature = "module-distribution")]
    let distribution_network = extra.distribution_network.clone();
    #[cfg(feature = "module-mall")]
    let mall = extra.mall.clone();
    #[cfg(feature = "module-cms")]
    let cms = extra.cms.clone();
    #[allow(unused_mut, clippy::needless_update)]
    let mut host = HostServices {
        executor: Some(SharedExecutor(executor)),
        messaging,
        extra,
        #[cfg(feature = "module-ai")]
        ai,
        #[cfg(feature = "module-assistant")]
        assistant,
        #[cfg(feature = "module-mall")]
        mall,
        #[cfg(feature = "module-cms")]
        cms,
        ..HostServices::default()
    };
    #[cfg(feature = "module-distribution")]
    {
        host.distribution_network = distribution_network;
    }
    build_modules(resolved, &host)
}

/// Minimal host path: no Admin DB bindings unless the caller inserted them into `host`.
pub fn assemble_minimal(
    resolved: &ResolvedProfile,
    host: &HostServices,
) -> Result<ModuleAssembly, String> {
    build_modules(resolved, host)
}
