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
    empty_ai_vault, AiVaultSlot, AiVaultSnapshot, AiVaultState, SharedAiVault,
};
pub use catalog::{catalog, catalog_json, find as find_provider, ProviderDef};
pub use payment_events::{
    MemoryPaymentEventStore, PaymentEvent, PaymentEventStatus, PaymentEventStore,
    PaymentEventStoreSlot, SharedPaymentEvents,
};
pub use payment_verify::{
    assert_amount_match, decrypt_wechat_resource, parse_alipay_settlement, parse_wechat_settlement,
    SettlementNotice,
};
#[cfg(feature = "postgres")]
pub use payment_events::PgPaymentEventStore;
pub use routes::SharedConnections;
pub use routes::{
    kind_access_perm, probe_kind_requires_target, require_kind_write,
};
pub use schema::{
    CONNECTIONS_V4_SQL, PAYMENT_EVENTS_SQL, PAYMENT_EVENTS_V3_SQL, SCHEMA_SQL,
};
pub use vault::{ConnectionRow, ConnectionStore, MemoryConnectionStore};
pub use webhooks::{
    PaymentJobQueueSlot, PaymentMemberAuth, PaymentMemberAuthSlot, SharedPaymentJobQueue,
    SharedPaymentMemberAuth,
};

/// Host-implemented hook: apply vault changes to live drivers / run probes.
#[async_trait::async_trait]
pub trait IntegrationApply: Send + Sync {
    async fn after_save(&self, provider_key: &str) -> Result<(), String>;
    async fn probe(&self, provider_key: &str, target: Option<&str>) -> Result<(), String>;
}

pub struct IntegrationApplySlot(pub Arc<dyn IntegrationApply>);

#[cfg(feature = "postgres")]
pub use vault::PgConnectionStore;

use forge_admin_runtime::{
    i18n_map, MenuContribution, MenuSeed, MigrationContribution, MigrationFragment,
    PermissionContribution,
};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleError, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_web::{PublicRouterContribution, RouterContribution};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.integrations";

/// Host-bound connection vault (postgres or memory).
pub struct ConnectionStoreSlot(pub Arc<dyn ConnectionStore>);

/// Optional host apply/probe hook (HotSwap rebuild).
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

fn menu_seeds() -> Vec<MenuSeed> {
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

pub struct IntegrationsModule {
    store: Arc<dyn ConnectionStore>,
    apply: Arc<dyn IntegrationApply>,
    payment_events: Arc<dyn PaymentEventStore>,
    payment_member_auth: SharedPaymentMemberAuth,
    payment_job_queue: SharedPaymentJobQueue,
    ai_vault: SharedAiVault,
}

impl IntegrationsModule {
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version(env!("CARGO_PKG_VERSION"))
            .expect("CARGO_PKG_VERSION must be valid semver")
            .provides("integrations.vault")
            .provides("integrations.payments")
    }

    pub fn new(
        store: Arc<dyn ConnectionStore>,
        apply: Arc<dyn IntegrationApply>,
        payment_events: Arc<dyn PaymentEventStore>,
        payment_member_auth: SharedPaymentMemberAuth,
        payment_job_queue: SharedPaymentJobQueue,
        ai_vault: SharedAiVault,
    ) -> Self {
        Self {
            store,
            apply,
            payment_events,
            payment_member_auth,
            payment_job_queue,
            ai_vault,
        }
    }
}

forge_kernel::forge_module_registration!(
    MODULE_ID,
    IntegrationsModule::catalog_descriptor,
    |ctx| {
        let slot = ctx.require::<ConnectionStoreSlot>()?;
        let apply = ctx
            .require::<OptionalApplySlot>()
            .ok()
            .and_then(|s| s.0.clone())
            .unwrap_or_else(|| Arc::new(NoopApply) as Arc<dyn IntegrationApply>);
        let payment_events = ctx
            .require::<PaymentEventStoreSlot>()
            .map(|s| s.0.clone())
            .unwrap_or_else(|_| {
                Arc::new(MemoryPaymentEventStore::new()) as Arc<dyn PaymentEventStore>
            });
        let payment_member_auth = ctx
            .require::<PaymentMemberAuthSlot>()
            .map(|s| s.0.clone())
            .unwrap_or(None);
        let payment_job_queue = ctx
            .require::<PaymentJobQueueSlot>()
            .map(|s| s.0.clone())
            .unwrap_or(None);
        let ai_vault = ctx
            .require::<AiVaultSlot>()
            .map(|s| s.0.clone())
            .unwrap_or_else(|_| empty_ai_vault());
        Ok(Arc::new(IntegrationsModule::new(
            slot.0.clone(),
            apply,
            payment_events,
            payment_member_auth,
            payment_job_queue,
            ai_vault,
        )) as Arc<dyn Module>)
    }
);

impl Module for IntegrationsModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        let store = self.store.clone();
        registrar
            .services()
            .singleton::<SharedConnections>(move || Ok(store.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let apply = self.apply.clone();
        registrar
            .services()
            .singleton::<SharedApply>(move || Ok(apply.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let payment_events = self.payment_events.clone();
        registrar
            .services()
            .singleton::<SharedPaymentEvents>(move || Ok(payment_events.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let payment_member_auth = self.payment_member_auth.clone();
        registrar
            .services()
            .singleton::<SharedPaymentMemberAuth>(move || Ok(payment_member_auth.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let payment_job_queue = self.payment_job_queue.clone();
        registrar
            .services()
            .singleton::<SharedPaymentJobQueue>(move || Ok(payment_job_queue.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let ai_vault = self.ai_vault.clone();
        registrar
            .services()
            .singleton::<SharedAiVault>(move || Ok(ai_vault.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;

        registrar.contribute_merge(
            MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(MenuContribution::from_seeds(menu_seeds()), |dst, src| {
            dst.merge(src)
        })?;
        registrar.contribute_merge(
            PermissionContribution::from_codes(permission_codes()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            RouterContribution::from_router(routes::protected_routes()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            PublicRouterContribution::from_router(webhooks::public_routes()),
            |dst, src| dst.merge(src),
        )?;
        Ok(())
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
