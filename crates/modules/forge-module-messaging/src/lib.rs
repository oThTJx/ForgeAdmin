//! Messaging module: inbox, campaigns, channel delivery, realtime hub.

mod audience;
mod campaign;
mod channels;
mod hub;
mod inbox;
mod jobs;
mod link;
mod publisher;
mod routes;
mod suppress;

pub use audience::{FnAudienceResolver, SharedAudience, StaticAudienceResolver};
pub use campaign::{
    CampaignRecord, CampaignStore, DeliveryRecord, MemoryCampaignStore, SCHEMA_SQL, SCHEMA_SQL_V2,
};
pub use channels::{
    AttrRecipientDirectory, DisabledSmsTransport, EmptyRecipientDirectory, FailEmailTransport,
    LogEmailTransport, LogSmsTransport, MapRecipientDirectory, SharedRecipients,
};
pub use hub::{RealtimeHub, SharedRealtimeHub};
pub use inbox::{InboxRecord, InboxStore, MemoryInboxStore};
pub use publisher::{MessagingService, FANOUT_CHUNK_SIZE};
pub use routes::{
    require_audience_scope, SharedCampaigns, SharedInbox, SharedPublisher, SharedSuppressions,
};
pub use suppress::{
    new_suppression_id, MemorySuppressionStore, SuppressionRecord, SuppressionStore, SCHEMA_SQL_V3,
};

#[cfg(feature = "postgres")]
pub use campaign::PgCampaignStore;
#[cfg(feature = "postgres")]
pub use inbox::PgInboxStore;
#[cfg(feature = "postgres")]
pub use suppress::PgSuppressionStore;

use forge_admin_runtime::{
    i18n_map, AdminFieldSpec, AdminResourceContribution, AdminResourceSpec, MenuContribution,
    MenuSeed, MigrationContribution, MigrationFragment, PermissionContribution,
};
use forge_jobs::JobHandlerContribution;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleError, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_module_messaging_api::{
    AudienceResolver, EmailTransport, RecipientDirectory, SmsTransport,
};
use forge_web::RouterContribution;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = forge_module_messaging_api::MODULE_ID;

/// Newtype so ModuleBuildContext can require a typed audience resolver.
pub struct AudienceResolverSlot(pub Arc<dyn AudienceResolver>);

/// Host-built inbox / campaign / hub slots (single store instances).
pub struct InboxStoreSlot(pub Arc<dyn InboxStore>);
pub struct CampaignStoreSlot(pub Arc<dyn CampaignStore>);
pub struct RealtimeHubSlot(pub Arc<RealtimeHub>);

/// Host-selected email driver (`LogEmailTransport` or SMTP adapter).
pub struct EmailTransportSlot(pub Arc<dyn EmailTransport>);

/// Host-selected SMS driver (`LogSmsTransport` or vendor adapter).
pub struct SmsTransportSlot(pub Arc<dyn SmsTransport>);

/// Host-built email/phone lookup (profile attrs / contact source).
pub struct RecipientDirectorySlot(pub Arc<dyn RecipientDirectory>);

/// Host-built opt-out / suppression list.
pub struct SuppressionStoreSlot(pub Arc<dyn SuppressionStore>);

/// Optional job queue for channel fan-out (inserted by host when available).
pub struct JobQueueSlot(pub Option<Arc<dyn forge_jobs::JobQueue>>);

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "messaging-campaigns-deliveries", SCHEMA_SQL),
        MigrationFragment::new(2, "messaging-campaign-idempotency", SCHEMA_SQL_V2),
        MigrationFragment::new(3, "messaging-suppressions", SCHEMA_SQL_V3),
    ]
}

fn permission_codes() -> Vec<&'static str> {
    vec![
        "messaging.inbox.read",
        "messaging.campaign.create",
        "messaging.campaign.read",
        "messaging.campaign.send",
        "messaging.campaign.scope.dept",
        "messaging.campaign.scope.all",
        "messaging.delivery.read",
        "messaging.suppression.manage",
    ]
}

fn menu_seeds() -> Vec<MenuSeed> {
    vec![
        MenuSeed {
            id: "ops.messaging".into(),
            parent_id: Some("business".into()),
            title: "消息".into(),
            title_i18n: i18n_map("消息", "Messaging"),
            path: None,
            component_key: None,
            permission: Some("messaging.inbox.read".into()),
            menu_type: "dir".into(),
            sort: 40,
            owner_id: MODULE_ID.into(),
        },
        MenuSeed {
            id: "ops.messaging.inbox".into(),
            parent_id: Some("ops.messaging".into()),
            title: "收件箱".into(),
            title_i18n: i18n_map("收件箱", "Inbox"),
            path: Some("/ops/messaging/inbox".into()),
            component_key: Some("ops.messaging.inbox".into()),
            permission: Some("messaging.inbox.read".into()),
            menu_type: "menu".into(),
            sort: 1,
            owner_id: MODULE_ID.into(),
        },
        MenuSeed {
            id: "ops.messaging.campaigns".into(),
            parent_id: Some("ops.messaging".into()),
            title: "广播".into(),
            title_i18n: i18n_map("广播", "Campaigns"),
            path: Some("/ops/messaging/campaigns".into()),
            component_key: Some("ops.messaging.campaigns".into()),
            permission: Some("messaging.campaign.read".into()),
            menu_type: "menu".into(),
            sort: 2,
            owner_id: MODULE_ID.into(),
        },
        MenuSeed {
            id: "ops.messaging.deliveries".into(),
            parent_id: Some("ops.messaging".into()),
            title: "投递".into(),
            title_i18n: i18n_map("投递", "Deliveries"),
            path: Some("/ops/messaging/deliveries".into()),
            component_key: Some("ops.messaging.deliveries".into()),
            permission: Some("messaging.delivery.read".into()),
            menu_type: "menu".into(),
            sort: 3,
            owner_id: MODULE_ID.into(),
        },
    ]
}

pub fn resource_definitions() -> Vec<AdminResourceSpec> {
    let inbox = AdminResourceSpec::new("messaging.inbox", "messaging.inbox.read")
        .owner(MODULE_ID)
        .entries(["admin"])
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("title").required())
        .field(AdminFieldSpec::text("body"))
        .field(AdminFieldSpec::text("level"))
        .field(AdminFieldSpec::text("category"));
    let campaigns = AdminResourceSpec::new("messaging.campaigns", "messaging.campaign.read")
        .owner(MODULE_ID)
        .entries(["admin"])
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("title").required())
        .field(AdminFieldSpec::text("status").read_only());
    let deliveries = AdminResourceSpec::new("messaging.deliveries", "messaging.delivery.read")
        .owner(MODULE_ID)
        .entries(["admin"])
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("campaign_id").read_only())
        .field(AdminFieldSpec::text("user_id").read_only())
        .field(AdminFieldSpec::text("channel").read_only())
        .field(AdminFieldSpec::text("address").read_only())
        .field(AdminFieldSpec::text("status").read_only())
        .field(AdminFieldSpec::text("error").read_only())
        .field(AdminFieldSpec::int("attempts").read_only());
    vec![inbox, campaigns, deliveries]
}

pub struct MessagingModule {
    inbox: Arc<dyn InboxStore>,
    campaigns: Arc<dyn CampaignStore>,
    suppressions: Arc<dyn SuppressionStore>,
    publisher: Arc<MessagingService>,
    hub: Arc<RealtimeHub>,
    email: Arc<dyn EmailTransport>,
    sms: Arc<dyn SmsTransport>,
}

impl MessagingModule {
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version(env!("CARGO_PKG_VERSION"))
            .expect("CARGO_PKG_VERSION must be valid semver")
            .provides("messaging.publisher")
            .provides("jobs.messaging")
            .requires("jobs.queue")
    }

    pub fn from_parts(
        inbox: Arc<dyn InboxStore>,
        campaigns: Arc<dyn CampaignStore>,
        audience: Arc<dyn AudienceResolver>,
        recipients: Arc<dyn RecipientDirectory>,
        suppressions: Arc<dyn SuppressionStore>,
        hub: Arc<RealtimeHub>,
        queue: Option<Arc<dyn forge_jobs::JobQueue>>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
    ) -> Self {
        let publisher = Arc::new(MessagingService::new(
            inbox.clone(),
            campaigns.clone(),
            audience,
            recipients,
            suppressions.clone(),
            hub.clone(),
            queue,
            email.clone(),
            sms.clone(),
        ));
        Self {
            inbox,
            campaigns,
            suppressions,
            publisher,
            hub,
            email,
            sms,
        }
    }
}

forge_kernel::forge_module_registration!(MODULE_ID, MessagingModule::catalog_descriptor, |ctx| {
    let audience = ctx.require::<AudienceResolverSlot>()?;
    let inbox = ctx.require::<InboxStoreSlot>()?;
    let campaigns = ctx.require::<CampaignStoreSlot>()?;
    let recipients = ctx.require::<RecipientDirectorySlot>()?;
    let suppressions = ctx.require::<SuppressionStoreSlot>()?;
    let hub = ctx.require::<RealtimeHubSlot>()?;
    let email = ctx.require::<EmailTransportSlot>()?;
    let sms = ctx.require::<SmsTransportSlot>()?;
    let queue = ctx.require::<JobQueueSlot>()?.0.clone();
    Ok(Arc::new(MessagingModule::from_parts(
        inbox.0.clone(),
        campaigns.0.clone(),
        audience.0.clone(),
        recipients.0.clone(),
        suppressions.0.clone(),
        hub.0.clone(),
        queue,
        email.0.clone(),
        sms.0.clone(),
    )) as Arc<dyn Module>)
});

impl Module for MessagingModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        let inbox = self.inbox.clone();
        let campaigns = self.campaigns.clone();
        let publisher: Arc<dyn forge_module_messaging_api::MessagePublisher> =
            self.publisher.clone();
        let hub = self.hub.clone();

        registrar
            .services()
            .singleton::<SharedInbox>(move || Ok(inbox.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let campaigns_di = campaigns.clone();
        registrar
            .services()
            .singleton::<SharedCampaigns>(move || Ok(campaigns_di.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let publisher_di = publisher.clone();
        registrar
            .services()
            .singleton::<SharedPublisher>(move || Ok(publisher_di.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let suppressions = self.suppressions.clone();
        registrar
            .services()
            .singleton::<SharedSuppressions>(move || Ok(suppressions.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        // RealtimeHub is host-bound (same Arc as RealtimeHubSlot) for /realtime/ws.
        let _ = hub;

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
            AdminResourceContribution::from_resources(resource_definitions()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            RouterContribution::from_router(routes::protected_routes()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            JobHandlerContribution::single(
                jobs::deliver_definition(),
                Arc::new(jobs::DeliverJob::new(
                    campaigns.clone(),
                    self.email.clone(),
                    self.sms.clone(),
                )),
            ),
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
