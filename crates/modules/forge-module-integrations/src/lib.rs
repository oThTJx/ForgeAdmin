//! Integrations module: encrypted provider vault + Admin config API.

mod ai_vault;
mod catalog;
mod payment_events;
mod payment_verify;
mod routes;
mod schema;
mod vault;
mod webhooks;

pub use ai_vault::{
    empty_ai_vault, empty_platform_secrets, platform_secrets_slot, AiVaultSlot, AiVaultSnapshot,
    AiVaultState, SharedAiVault,
};
pub use forge_secret::{SecretRef, SecretStore, SecretStoreSlot};
pub use catalog::{catalog, catalog_json, find as find_provider, ProviderDef};
#[cfg(feature = "postgres")]
pub use payment_events::PgPaymentEventStore;
pub use payment_events::{
    MemoryPaymentEventStore, PaymentEvent, PaymentEventStatus, PaymentEventStore,
    PaymentEventStoreSlot, SettlementClaim, SharedPaymentEvents,
};
pub use payment_verify::{
    assert_amount_match, decrypt_wechat_resource, parse_alipay_settlement, parse_wechat_settlement,
    SettlementNotice,
};
pub use routes::SharedConnections;
pub use routes::{
    kind_access_perm, probe_kind_requires_target,
    protected_routes as integrations_protected_routes, require_kind_write, IntegrationsHttpState,
};
pub use schema::{CONNECTIONS_V4_SQL, PAYMENT_EVENTS_SQL, PAYMENT_EVENTS_V3_SQL, SCHEMA_SQL};
pub use vault::{ConnectionRow, ConnectionStore, MemoryConnectionStore};
pub use webhooks::{
    public_routes as integrations_public_routes, PaymentJobQueueSlot, PaymentMemberAuth,
    PaymentMemberAuthSlot, SharedPaymentJobQueue, SharedPaymentMemberAuth,
};

/// Host-implemented hook: apply vault changes to live drivers / run probes.
#[async_trait::async_trait]
pub trait IntegrationApply: Send + Sync {
    async fn after_save(&self, provider_key: &str) -> Result<(), String>;
    async fn probe(&self, provider_key: &str, target: Option<&str>) -> Result<(), String>;
}

#[derive(Clone)]
pub struct IntegrationApplySlot(pub Arc<dyn IntegrationApply>);

#[cfg(feature = "postgres")]
pub use vault::PgConnectionStore;

use forge_admin_runtime::{
    i18n_map, MenuContribution, MenuSeed, MigrationContribution, MigrationFragment,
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
    vec![
        MigrationFragment::new(1, "integrations-vault", SCHEMA_SQL),
        MigrationFragment::new(2, "integrations-payment-events", PAYMENT_EVENTS_SQL),
        MigrationFragment::new(3, "integrations-payment-settlement", PAYMENT_EVENTS_V3_SQL),
        MigrationFragment::new(4, "integrations-secret-rotation", CONNECTIONS_V4_SQL),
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
        "integrations.ai.access",
    ]
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    vec![
        MenuSeed {
            id: "system.infra".into(),
            parent_id: Some("ops".into()),
            title: "基础设施".into(),
            title_i18n: i18n_map("基础设施", "Infrastructure"),
            path: None,
            component_key: None,
            permission: Some("integrations.access".into()),
            menu_type: "dir".into(),
            sort: 10,
            owner_id: MODULE_ID.into(),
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
            owner_id: MODULE_ID.into(),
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
            owner_id: MODULE_ID.into(),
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
            owner_id: MODULE_ID.into(),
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
            owner_id: MODULE_ID.into(),
        icon: Some("ri:links-line".into()),
        ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.payment".into(),
            parent_id: Some("system.infra".into()),
            title: "支付配置".into(),
            title_i18n: i18n_map("支付配置", "Payments"),
            path: Some("/system/infra/payment".into()),
            component_key: Some("system.infra.payment".into()),
            permission: Some("integrations.payment.access".into()),
            menu_type: "menu".into(),
            sort: 5,
            owner_id: MODULE_ID.into(),
        icon: Some("ri:links-line".into()),
        ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai".into(),
            parent_id: Some("system.infra".into()),
            title: "大模型".into(),
            title_i18n: i18n_map("大模型", "AI models"),
            path: None,
            component_key: None,
            permission: Some("integrations.ai.access".into()),
            menu_type: "dir".into(),
            sort: 6,
            owner_id: MODULE_ID.into(),
        icon: Some("ri:links-line".into()),
        ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.providers".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "供应商管理".into(),
            title_i18n: i18n_map("供应商管理", "Providers"),
            path: Some("/system/infra/ai/providers".into()),
            component_key: Some("system.infra.ai.providers".into()),
            permission: Some("integrations.ai.access".into()),
            menu_type: "menu".into(),
            sort: 1,
            owner_id: MODULE_ID.into(),
        icon: Some("ri:links-line".into()),
        ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.models".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "模型管理".into(),
            title_i18n: i18n_map("模型管理", "Models"),
            path: Some("/system/infra/ai/models".into()),
            component_key: Some("system.infra.ai.models".into()),
            permission: Some("integrations.ai.access".into()),
            menu_type: "menu".into(),
            sort: 2,
            owner_id: MODULE_ID.into(),
        icon: Some("ri:links-line".into()),
        ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.routing".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "用途路由".into(),
            title_i18n: i18n_map("用途路由", "Purpose routing"),
            path: Some("/system/infra/ai/routing".into()),
            component_key: Some("system.infra.ai.routing".into()),
            permission: Some("integrations.ai.access".into()),
            menu_type: "menu".into(),
            sort: 3,
            owner_id: MODULE_ID.into(),
        icon: Some("ri:links-line".into()),
        ..MenuSeed::default()
        },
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
    payment_events: PaymentEventStoreSlot,
    payment_member_auth: PaymentMemberAuthSlot,
    payment_job_queue: PaymentJobQueueSlot,
    ai_vault: AiVaultSlot,
    secrets: SecretStoreSlot,
) -> ModuleResult<Arc<dyn ContributedModule>> {
    // Slots required so host fail-closed; request path uses host-mounted State.
    let _ = (
        connections,
        apply,
        payment_events,
        payment_member_auth,
        payment_job_queue,
        ai_vault,
        secrets,
    );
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
