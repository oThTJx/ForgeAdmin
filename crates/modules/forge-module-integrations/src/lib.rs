//! Integrations module: encrypted provider vault + Admin config API.

mod admin_config;
mod catalog;
mod integration_catalog;
mod platform_secrets;
mod routes;
mod schema;
mod schema_v5;
mod schema_v6;
mod schema_v7;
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
pub use platform_secrets::{empty_platform_secrets, platform_secrets_slot};
pub use routes::SharedConnections;
pub use routes::{
    kind_access_perm, kind_exclusive_default, probe_kind_requires_target,
    protected_routes as integrations_protected_routes, require_kind_write, IntegrationsHttpState,
};
pub use schema::{CONNECTIONS_V4_SQL, PAYMENT_EVENTS_SQL, PAYMENT_EVENTS_V3_SQL, SCHEMA_SQL};
pub use schema_v5::payment_migration_fragments;
pub use schema_v6::verification_migration_fragments;
pub use schema_v7::sms_templates_drop_fragments;
pub use vault::{ConnectionRow, ConnectionStore, MemoryConnectionStore};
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

fn migration_fragments() -> Vec<MigrationFragment> {
    let mut fragments = vec![
        MigrationFragment::new(1, "integrations-vault", SCHEMA_SQL),
        MigrationFragment::new(2, "integrations-payment-events", PAYMENT_EVENTS_SQL),
        MigrationFragment::new(3, "integrations-payment-settlement", PAYMENT_EVENTS_V3_SQL),
        MigrationFragment::new(4, "integrations-secret-rotation", CONNECTIONS_V4_SQL),
    ];
    fragments.extend(payment_migration_fragments());
    fragments.extend(verification_migration_fragments());
    fragments.extend(sms_templates_drop_fragments());
    fragments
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
            sort: 4,
            owner_id: owner.into(),
            icon: Some("ri:links-line".into()),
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
        ),
        button_seed(
            "system.infra",
            "integrations.update",
            "保存基础设施配置",
            "Update infrastructure",
            2,
            owner,
        ),
        button_seed(
            "system.infra",
            "integrations.payment.access",
            "支付配置访问",
            "Payment configuration access",
            3,
            owner,
        ),
        button_seed(
            "system.infra",
            "integrations.verification_test.reveal",
            "查看验证测试内容",
            "Reveal verification test",
            4,
            owner,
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
            ..ModuleContributions::default()
        })
    }
}
