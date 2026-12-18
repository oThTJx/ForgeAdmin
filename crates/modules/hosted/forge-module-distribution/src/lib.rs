//! Member distribution network (ADR-030 plugin hosted by mall).
//!
//! Commission for mall orders is consumed asynchronously via
//! `distribution.accrue_order` / `distribution.reverse_order` jobs. There is no
//! parallel Capability / Admin CRUD accrual surface.

mod hooks;
mod jobs;
mod network;
#[cfg(feature = "postgres")]
mod network_pg;
mod network_routes;
mod policy;

pub use forge_module_distribution_api as api;
pub use hooks::DefaultCommissionHook;
pub use jobs::{JOB_ACCRUE_ORDER, JOB_REVERSE_ORDER};
pub use network::MemoryMemberDistribution;
#[cfg(feature = "postgres")]
pub use network_pg::PgMemberDistribution;
pub use network_routes::{member_routes, protected_routes, DistributionHttpState};

use forge_admin_runtime::{
    button_seed, i18n_map, MenuContribution, MenuSeed, MenuSurface, MigrationContribution,
    MigrationFragment, PermissionContribution, SharedAudit, SharedFeatureGate,
};
use forge_analytics::{DescriptorOnlyHandler, MetricContribution};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_contracts::analytics::{LocalizedText, MetricAgg, MetricDescriptor, MetricUnit};
use forge_contracts::capability::CapabilityPolicy;
use forge_jobs::JobHandlerContribution;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use forge_module_distribution_api::{
    DistributionHooks, MemberDistributionService, SharedMemberDistribution, METRIC_COMMISSION,
    MODULE_ID,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub use forge_module_distribution_api::MODULE_ID as DISTRIBUTION_MODULE_ID;

pub const COMPONENT_KEY: &str = "biz.distribution";

const SCHEMA_BASELINE: &str = include_str!("migrations/0001_baseline.sql");

/// Host / CI fixture: menu seeds for this module.
pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    DistributionModule::menu_seeds()
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    DISTRIBUTION_PERMISSION_CODES
        .iter()
        .map(|code| (*code).to_string())
        .collect()
}

/// Published permission catalogue for this Module.
pub const DISTRIBUTION_PERMISSION_CODES: &[&str] = &["distribution.access", "distribution.manage"];

pub struct DistributionModule {
    network: Arc<dyn MemberDistributionService>,
    audit: SharedAudit,
    tenant_scoped: bool,
    member_enabled: bool,
    feature_gate: Option<SharedFeatureGate>,
}

impl DistributionModule {
    pub fn new(
        network: SharedMemberDistribution,
        audit: SharedAudit,
        tenant_scoped: bool,
        member_enabled: bool,
        feature_gate: Option<SharedFeatureGate>,
    ) -> Self {
        let service = network.0;
        service
            .install_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)))
            .expect("default distribution commission hook");
        Self {
            network: service,
            audit,
            tenant_scoped,
            member_enabled,
            feature_gate,
        }
    }

    /// Side-effect-free in-memory module for tooling / capability inspect.
    pub fn memory() -> Self {
        Self::new(
            SharedMemberDistribution(Arc::new(MemoryMemberDistribution::new())),
            forge_admin_runtime::MemoryAuditLog::shared(),
            false,
            true,
            None,
        )
    }

    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .module_kind(forge_kernel::module::ModuleKind::Hosted)
            .try_version("0.2.0")
            .expect("0.2.0 semver")
            .hosted_by(["forge.module.mall"])
            .optionally_depends_on("forge.module.mall")
            .requires("commerce.order_settled")
            .requires("commerce.order_refunded")
            .provides("distribution")
    }

    fn menu_seeds() -> Vec<MenuSeed> {
        let owner = MODULE_ID;
        let mut menus = vec![MenuSeed {
            id: "biz.distribution".into(),
            parent_id: None,
            title: "分销".into(),
            title_i18n: i18n_map("分销", "Distribution"),
            path: Some("/biz/distribution".into()),
            component_key: Some(COMPONENT_KEY.into()),
            permission: Some("distribution.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 45,
            owner_id: owner.into(),
            icon: Some("ri:share-forward-line".into()),
            ..MenuSeed::default()
        }];
        menus.push(button_seed(
            "biz.distribution",
            "distribution.manage",
            "管理分销",
            "Manage distribution",
            1,
            owner,
            MenuSurface::Capability,
        ));
        menus
    }

    fn migration_contribution() -> MigrationContribution {
        MigrationContribution::from_fragments(
            MODULE_ID,
            vec![MigrationFragment::new(
                1,
                "schema-baseline",
                SCHEMA_BASELINE,
            )],
        )
    }

    pub fn migration_fragments() -> Vec<MigrationFragment> {
        vec![MigrationFragment::new(
            1,
            "schema-baseline",
            SCHEMA_BASELINE,
        )]
    }

    pub fn metric_descriptors() -> Vec<MetricDescriptor> {
        vec![MetricDescriptor {
            id: METRIC_COMMISSION.into(),
            title: LocalizedText::new("Distribution commission").with_zh_cn("分销佣金"),
            synonyms: vec!["commission".into()],
            unit: MetricUnit::Money,
            aggregation: MetricAgg::sum("amount_cents"),
            time_field: "created_at_unix_ms".into(),
            source: "distribution_commission".into(),
            dimensions: vec![],
            filters: vec![],
            policy: CapabilityPolicy {
                policy: "distribution.analytics".into(),
                permissions: vec!["distribution.access".into()],
                scopes: vec![],
                obligations: vec![],
            },
        }]
    }

    pub fn metric_contribution() -> MetricContribution {
        let metrics = Self::metric_descriptors();
        MetricContribution::new(
            metrics.clone(),
            Arc::new(DescriptorOnlyHandler::new(metrics)),
        )
    }
}

pub fn build(
    network: SharedMemberDistribution,
    audit: SharedAudit,
    tenant_scoped: bool,
    member_enabled: bool,
    feature_gate: Option<SharedFeatureGate>,
) -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(DistributionModule::new(
        network,
        audit,
        tenant_scoped,
        member_enabled,
        feature_gate,
    )))
}

impl Module for DistributionModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async move { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl ContributedModule for DistributionModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let mut jobs = JobHandlerContribution::single(
            jobs::AccrueOrderJob::definition(),
            Arc::new(jobs::AccrueOrderJob::new(
                self.network.clone(),
                self.feature_gate.clone(),
            )),
        );
        jobs.merge(JobHandlerContribution::single(
            jobs::ReverseOrderJob::definition(),
            Arc::new(jobs::ReverseOrderJob::new(
                self.network.clone(),
                self.feature_gate.clone(),
            )),
        ));
        let state = DistributionHttpState {
            service: self.network.clone(),
            audit: self.audit.clone(),
            tenant_scoped: self.tenant_scoped,
            feature_gate: self.feature_gate.clone(),
        };
        let mut contributions = ModuleContributions {
            migrations: Self::migration_contribution(),
            menus: MenuContribution::from_seeds(Self::menu_seeds()),
            permissions: PermissionContribution::from_codes(
                DISTRIBUTION_PERMISSION_CODES.iter().copied(),
            ),
            metrics: Self::metric_contribution(),
            jobs,
            protected_routes: protected_routes(state.clone()),
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec!["/admin/distribution".into()],
                }],
            },
            ..ModuleContributions::default()
        };
        if self.member_enabled {
            contributions.member_routes = member_routes(state);
        }
        Ok(contributions)
    }
}

/// Module-level migration fragments (uniform registry entry point).
pub fn migration_fragments() -> Vec<MigrationFragment> {
    DistributionModule::migration_fragments()
}
