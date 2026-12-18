//! Integrations module: encrypted provider vault + Admin config API.

mod admin_config;
mod catalog;
mod integration_catalog;
mod platform_secrets;
mod routes;
mod vault;
pub mod verification_policy;
#[cfg(feature = "postgres")]
mod verification_policy_pg;

#[cfg(feature = "postgres")]
pub use admin_config::PgIntegrationAdminStore;
pub use admin_config::{IntegrationAdminStore, MemoryIntegrationAdminStore};
pub use catalog::{
    catalog, catalog_json, field_json, find as find_provider, FieldSpec, ProviderDef,
};
pub use forge_secret::{SecretRef, SecretStore, SecretStoreSlot};
#[cfg(feature = "postgres")]
pub use integration_catalog::PgIntegrationCatalog;
pub use integration_catalog::{
    resolve_application_secret, ApplicationSecret, MemoryIntegrationCatalog,
};
pub use forge_module_integrations_api::IntegrationScope;
pub use platform_secrets::{empty_platform_secrets, platform_secrets_slot};
pub use routes::SharedConnections;
pub use routes::{
    kind_access_perm, kind_exclusive_default, probe_kind_requires_target,
    protected_routes as integrations_protected_routes, require_kind_write, IntegrationsHttpState,
};
pub const SCHEMA_BASELINE: &str = include_str!("migrations/0001_baseline.sql");
pub use vault::{ConnectionRow, ConnectionScope, ConnectionStore, MemoryConnectionStore};
pub mod platform_secret_store;
#[cfg(feature = "postgres")]
pub use platform_secret_store::{
    platform_secrets_with_db, PgPlatformSecretStore, PLATFORM_SECRETS_MIGRATION,
};
pub use verification_policy::{
    MemoryVerificationPolicyStore, MemoryVerificationTestInbox, VerificationPolicy,
    VerificationPolicyStore, VerificationTestInbox, VerificationTestMessage,
};
#[cfg(feature = "postgres")]
pub use verification_policy_pg::{PgVerificationPolicyStore, PgVerificationTestInbox};

#[derive(Clone)]
pub struct VerificationPolicySlot(pub Arc<dyn VerificationPolicyStore>);

#[derive(Clone)]
pub struct VerificationTestInboxSlot(pub Arc<dyn VerificationTestInbox>);

/// Host-implemented hook: apply vault changes to live drivers / run probes.
#[async_trait::async_trait]
pub trait IntegrationApply: Send + Sync {
    async fn after_save(&self, provider_key: &str) -> Result<(), String>;
    async fn probe(&self, provider_key: &str, target: Option<&str>) -> Result<(), String>;
}

#[derive(Clone)]
pub struct IntegrationApplySlot(pub Arc<dyn IntegrationApply>);

/// Host-owned hook for consumers that keep immutable snapshots of integration
/// applications, merchants, or trust keys.
#[async_trait::async_trait]
pub trait IntegrationConfigChange: Send + Sync {
    /// `None` applies a provider-global change to every active tenant snapshot.
    async fn apply(&self, tenant_id: Option<&str>) -> Result<(), String>;
}

#[derive(Clone)]
pub struct IntegrationConfigChangeSlot(pub Option<Arc<dyn IntegrationConfigChange>>);

#[cfg(feature = "postgres")]
pub use vault::PgConnectionStore;

use forge_admin_runtime::{
    MenuSurface,
    button_seed, i18n_map, MenuContribution, MenuSeed, MigrationContribution, MigrationFragment,
    PermissionContribution,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.integrations";

/// Host-bound connection vault (postgres or memory).
#[derive(Clone)]
pub struct ConnectionStoreSlot(pub Arc<dyn ConnectionStore>);

/// Optional host apply/probe hook (HotSwap rebuild).
#[derive(Clone)]
pub struct OptionalApplySlot(pub Option<Arc<dyn IntegrationApply>>);

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "schema-baseline", SCHEMA_BASELINE),
        MigrationFragment::new(
            2,
            "platform-secrets",
            platform_secret_store::PLATFORM_SECRETS_MIGRATION,
        ),
    ]
}

fn permission_codes() -> Vec<&'static str> {
    vec![
        "integrations.access",
        "integrations.update",
        "integrations.mail.access",
        "integrations.sms.access",
        "integrations.storage.access",
        "integrations.channel.access",
        "integrations.payment.access",
        "integrations.verification_test.reveal",
    ]
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    permission_codes().into_iter().map(str::to_string).collect()
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    let owner = MODULE_ID;
    vec![
        MenuSeed {
            id: "system.infra".into(),
            parent_id: Some("ops".into()),
            title: "基础设施".into(),
            title_i18n: i18n_map("基础设施", "Infrastructure"),
            path: None,
            component_key: None,
            // Directories structure navigation only; codes ride on leaves/buttons.
            permission: None,
            menu_type: "dir".into(),
            surface: Some(MenuSurface::Control),
            sort: 10,
            owner_id: owner.into(),
            icon: Some("ri:links-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.mail".into(),
            parent_id: Some("system.infra".into()),
            title: "邮件配置".into(),
            title_i18n: i18n_map("邮件配置", "Mail"),
            path: Some("/system/infra/mail".into()),
            component_key: Some("system.infra.mail".into()),
            permission: Some("integrations.mail.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 1,
            owner_id: owner.into(),
            icon: Some("ri:links-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.sms".into(),
            parent_id: Some("system.infra".into()),
            title: "短信配置".into(),
            title_i18n: i18n_map("短信配置", "SMS"),
            path: Some("/system/infra/sms".into()),
            component_key: Some("system.infra.sms".into()),
            permission: Some("integrations.sms.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 2,
            owner_id: owner.into(),
            icon: Some("ri:links-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.storage".into(),
            parent_id: Some("system.infra".into()),
            title: "文件配置".into(),
            title_i18n: i18n_map("文件配置", "File storage"),
            path: Some("/system/infra/storage".into()),
            component_key: Some("system.infra.storage".into()),
            permission: Some("integrations.storage.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 3,
            owner_id: owner.into(),
            icon: Some("ri:folder-3-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.channels".into(),
            parent_id: Some("system.infra".into()),
            title: "渠道设置".into(),
            title_i18n: i18n_map("渠道设置", "Channels"),
            path: Some("/system/infra/channels".into()),
            component_key: Some("system.infra.channels".into()),
            permission: Some("integrations.channel.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 4,
            owner_id: owner.into(),
            icon: Some("ri:links-line".into()),
            ..MenuSeed::default()
        },
        // Tenant business capability surface: same pages as the control
        // deployment configuration, mounted under the tenant business area with
        // an explicit `capability` surface and distinct navigation paths.
        MenuSeed {
            id: "ops.infra".into(),
            parent_id: None,
            title: "业务集成".into(),
            title_i18n: i18n_map("业务集成", "Business integrations"),
            path: None,
            component_key: None,
            permission: None,
            menu_type: "dir".into(),
            surface: Some(MenuSurface::Capability),
            sort: 45,
            owner_id: owner.into(),
            icon: Some("ri:links-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "ops.infra.mail".into(),
            parent_id: Some("ops.infra".into()),
            title: "业务邮件".into(),
            title_i18n: i18n_map("业务邮件", "Business mail"),
            path: Some("/ops/infra/mail".into()),
            component_key: Some("system.infra.mail".into()),
            permission: Some("integrations.mail.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 1,
            owner_id: owner.into(),
            icon: Some("ri:mail-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "ops.infra.sms".into(),
            parent_id: Some("ops.infra".into()),
            title: "业务短信".into(),
            title_i18n: i18n_map("业务短信", "Business SMS"),
            path: Some("/ops/infra/sms".into()),
            component_key: Some("system.infra.sms".into()),
            permission: Some("integrations.sms.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 2,
            owner_id: owner.into(),
            icon: Some("ri:message-3-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "ops.infra.storage".into(),
            parent_id: Some("ops.infra".into()),
            title: "业务存储".into(),
            title_i18n: i18n_map("业务存储", "Business storage"),
            path: Some("/ops/infra/storage".into()),
            component_key: Some("system.infra.storage".into()),
            permission: Some("integrations.storage.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 3,
            owner_id: owner.into(),
            icon: Some("ri:folder-3-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "ops.infra.channels".into(),
            parent_id: Some("ops.infra".into()),
            title: "业务渠道".into(),
            title_i18n: i18n_map("业务渠道", "Business channels"),
            path: Some("/ops/infra/channels".into()),
            component_key: Some("system.infra.channels".into()),
            permission: Some("integrations.channel.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 4,
            owner_id: owner.into(),
            icon: Some("ri:share-line".into()),
            ..MenuSeed::default()
        },
        // Capability buttons: the general infra read/write gates, the payment
        // console gate, and the verification test-reveal gate.
        button_seed(
            "system.infra",
            "integrations.access",
            "基础设施访问",
            "Infrastructure access",
            1,
            owner,
                MenuSurface::Control,
            ),
        button_seed(
            "system.infra",
            "integrations.update",
            "保存基础设施配置",
            "Update infrastructure",
            2,
            owner,
                MenuSurface::Control,
            ),
        button_seed(
            "system.infra",
            "integrations.payment.access",
            "支付配置访问",
            "Payment configuration access",
            3,
            owner,
                MenuSurface::Control,
            ),
        button_seed(
            "system.infra",
            "integrations.verification_test.reveal",
            "查看验证测试内容",
            "Reveal verification test",
            4,
            owner,
                MenuSurface::Control,
            ),
    ]
}

pub struct NoopApply;

#[async_trait::async_trait]
impl IntegrationApply for NoopApply {
    async fn after_save(&self, _provider_key: &str) -> Result<(), String> {
        Ok(())
    }

    async fn probe(&self, _provider_key: &str, _target: Option<&str>) -> Result<(), String> {
        Ok(())
    }
}

pub type SharedApply = Arc<dyn IntegrationApply>;

/// Lifecycle / Contribution owner. HTTP mounts use host `IntegrationsHttpState`.
pub struct IntegrationsModule;

impl IntegrationsModule {
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .module_kind(forge_kernel::module::ModuleKind::Hosted)
            .hosted_by(["forge.module.system", "forge.module.mall"])
            .try_version(env!("CARGO_PKG_VERSION"))
            .expect("CARGO_PKG_VERSION must be valid semver")
            .provides("integrations.vault")
            .provides("integrations.payments")
            .provides("platform.secrets")
    }
}

pub fn build(
    connections: ConnectionStoreSlot,
    apply: OptionalApplySlot,
    config_change: IntegrationConfigChangeSlot,
    secrets: SecretStoreSlot,
) -> ModuleResult<Arc<dyn ContributedModule>> {
    // Slots required so host fail-closed; request path uses host-mounted State.
    let _ = (connections, apply, config_change, secrets);
    Ok(Arc::new(IntegrationsModule))
}

impl Module for IntegrationsModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl ContributedModule for IntegrationsModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            menus: MenuContribution::from_seeds(contributed_menu_seeds()),
            permissions: PermissionContribution::from_codes(permission_codes()),
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec![
                        "/admin/integration-applications".into(),
                        "/admin/integration-merchant-credentials".into(),
                        "/admin/integration-trust-keys".into(),
                        "/admin/integrations".into(),
                    ],
                }],
            },
            ..ModuleContributions::default()
        })
    }
}
