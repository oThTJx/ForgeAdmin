//! Messaging module: inbox, campaigns, channel delivery, realtime hub.

mod audience;
mod campaign;
mod channels;
mod hub;
mod idempotency;
mod inbox;
mod jobs;
mod link;
mod member_routes;
mod preferences;
mod publisher;
mod render;
mod routes;
mod suppress;
mod templates;
mod unsubscribe;

pub use audience::{FnAudienceResolver, SharedAudience, StaticAudienceResolver};
pub use campaign::{
    CampaignListFilter, CampaignRecord, CampaignStore, DeliveryListFilter, DeliveryRecord,
    DeliveryStats, MemoryCampaignStore, MemoryRecipientSnapshotStore, RecipientSnapshotStore,
    SCHEMA_SQL, SCHEMA_SQL_V11, SCHEMA_SQL_V2, SCHEMA_SQL_V4, SCHEMA_SQL_V5, SCHEMA_SQL_V9,
};
pub use idempotency::{
    payload_hash_json, ClaimOutcome, IdempotencyStore, MemoryIdempotencyStore, JOB_IDEMPOTENCY_GC,
    SCHEMA_SQL_V6, SCHEMA_SQL_V7, SCOPE_CAMPAIGN, SCOPE_NOTIFY,
};
// JOB_IDEMPOTENCY_GC is also re-exported for host schedule wiring.
pub use channels::{
    mask_address, mask_delivery_address, mask_error, AttrRecipientDirectory,
    DisabledSmsTransport, EmptyRecipientDirectory, FailEmailTransport, KindDispatchDirectory,
    LogEmailTransport, LogSmsTransport, MapRecipientDirectory, RateLimitedEmailTransport,
    SharedRecipients,
};
pub use member_routes::{
    member_routes as messaging_member_routes, MessagingMemberState, SharedPreferences,
};
pub use hub::{RealtimeHub, SharedRealtimeHub};
pub use inbox::{
    InboxCategoryCount, InboxFilter, InboxFuture, InboxRecord, InboxStore, MemoryInboxStore,
};
pub use publisher::{
    delivery_scope_key, deterministic_delivery_id, deterministic_inbox_id, MessagingService,
    MessagingServiceDeps, FANOUT_CHUNK_SIZE, FANOUT_PAGE_SIZE, MAX_SNAPSHOT_RECIPIENTS,
};
pub use jobs::{JOB_DELIVER, JOB_FANOUT, JOB_REDISPATCH};
pub use render::render_template;
pub use templates::{
    campaign_email_payload, campaign_email_payload_async, rendered_email_json, rendered_sms_json,
    require_sms_mapping, schema_sql_v10, seed_templates, sms_delivery_params, validate_template,
    MemoryTemplateStore, TemplateService, TemplateStore, SCHEMA_SQL_V8,
};
pub use routes::{
    protected_routes as messaging_protected_routes, public_route_catalog as messaging_public_route_catalog,
    public_routes as messaging_public_routes, require_audience_scope, MessagingHttpState,
    MessagingPublicState, SharedCampaigns, SharedInbox, SharedPublisher, SharedSuppressions,
    TestSendLimiter,
};
pub use suppress::{
    new_suppression_id, MemorySuppressionStore, SuppressionRecord, SuppressionStore, SCHEMA_SQL_V3,
};
pub use preferences::{
    validate_preference_set, MemoryPreferenceStore, PreferenceRecord, PreferenceStore,
    SCHEMA_SQL_V13,
};
pub use unsubscribe::{
    marketing_sms_window_open, next_marketing_sms_open, Decision, MemoryOptoutStore,
    MessagingPolicy, OptoutStore, UnsubscribeClaims, UnsubscribeSigner, SCHEMA_SQL_V12,
};

#[cfg(feature = "postgres")]
pub use campaign::{PgCampaignStore, PgRecipientSnapshotStore};
#[cfg(feature = "postgres")]
pub use idempotency::PgIdempotencyStore;
#[cfg(feature = "postgres")]
pub use inbox::PgInboxStore;
#[cfg(feature = "postgres")]
pub use suppress::PgSuppressionStore;
#[cfg(feature = "postgres")]
pub use templates::PgTemplateStore;
#[cfg(feature = "postgres")]
pub use preferences::PgPreferenceStore;
#[cfg(feature = "postgres")]
pub use unsubscribe::PgOptoutStore;

use forge_admin_runtime::{
    button_seed, i18n_map, AdminActionSpec, AdminFieldSpec, AdminResourceContribution,
    AdminResourceSpec, ColumnType, MenuContribution, MenuSeed, MigrationContribution,
    MigrationFragment, PermissionContribution, ResourceDataProvider, ResourceProviderContribution,
    TableResourceProvider,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_data::{Executor, SharedExecutor};
use forge_jobs::JobHandlerContribution;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use forge_module_messaging_api::{
    AudienceResolver, EmailTransport, RecipientDirectory, SmsTransport,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = forge_module_messaging_api::MODULE_ID;
pub const TEMPLATES_RESOURCE_ID: &str = "messaging.templates";

const TEMPLATES_COLUMNS: &[&str] = &[
    "id",
    "template_key",
    "channel",
    "locale",
    "category",
    "intent",
    "subject",
    "text_body",
    "html_body",
    "variables",
    "sms_mapping",
    "enabled",
    "version",
    "updated_by",
    "updated_at",
    "created_at",
];

/// Escape LIKE/ILIKE wildcards so operator search stays literal.
pub(crate) fn escape_like_pattern(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Newtype so host typed slots can hand an audience resolver to the Module factory.
#[derive(Clone)]
pub struct AudienceResolverSlot(pub Arc<dyn AudienceResolver>);

/// Host-built inbox / campaign / hub slots (single store instances).
#[derive(Clone)]
pub struct InboxStoreSlot(pub Arc<dyn InboxStore>);
#[derive(Clone)]
pub struct CampaignStoreSlot(pub Arc<dyn CampaignStore>);
#[derive(Clone)]
pub struct RealtimeHubSlot(pub Arc<RealtimeHub>);

/// Host-selected email driver (`LogEmailTransport` or SMTP adapter).
#[derive(Clone)]
pub struct EmailTransportSlot(pub Arc<dyn EmailTransport>);

/// Host-selected SMS driver (`LogSmsTransport` or vendor adapter).
#[derive(Clone)]
pub struct SmsTransportSlot(pub Arc<dyn SmsTransport>);

/// Host-built email/phone lookup (profile attrs / contact source).
#[derive(Clone)]
pub struct RecipientDirectorySlot(pub Arc<dyn RecipientDirectory>);

/// Host-built opt-out / suppression list.
#[derive(Clone)]
pub struct SuppressionStoreSlot(pub Arc<dyn SuppressionStore>);

/// Host-built durable notify/campaign idempotency ledger.
#[derive(Clone)]
pub struct IdempotencyStoreSlot(pub Arc<dyn IdempotencyStore>);

/// Host-built frozen recipient snapshot for async fan-out.
#[derive(Clone)]
pub struct RecipientSnapshotStoreSlot(pub Arc<dyn RecipientSnapshotStore>);

/// Host-built template catalog for outbound rendering.
#[derive(Clone)]
pub struct TemplateCatalogSlot(pub Arc<dyn forge_module_messaging_api::TemplateCatalog>);

#[derive(Clone)]
pub struct TemplateStoreSlot(pub Arc<dyn TemplateStore>);

/// Optional job queue for channel fan-out (inserted by host when available).
#[derive(Clone)]
pub struct JobQueueSlot(pub Option<Arc<dyn forge_jobs::JobQueue>>);

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "messaging-campaigns-deliveries", SCHEMA_SQL),
        MigrationFragment::new(2, "messaging-campaign-idempotency", SCHEMA_SQL_V2),
        MigrationFragment::new(3, "messaging-suppressions", SCHEMA_SQL_V3),
        MigrationFragment::new(4, "messaging-campaign-category-retry", SCHEMA_SQL_V4),
        MigrationFragment::new(5, "messaging-delivery-pipeline", SCHEMA_SQL_V5),
        MigrationFragment::new(6, "messaging-idempotency-optouts", SCHEMA_SQL_V6),
        MigrationFragment::new(7, "messaging-idempotency-backfill", SCHEMA_SQL_V7),
        MigrationFragment::new(8, "messaging-templates", SCHEMA_SQL_V8),
        MigrationFragment::new(9, "messaging-campaign-sms-mapping", SCHEMA_SQL_V9),
        MigrationFragment::new(10, "messaging-templates-bootstrap", schema_sql_v10()),
        MigrationFragment::new(11, "messaging-recipient-kind", SCHEMA_SQL_V11),
        MigrationFragment::new(12, "messaging-optouts-recipient-kind", SCHEMA_SQL_V12),
        MigrationFragment::new(13, "messaging-preferences", SCHEMA_SQL_V13),
    ]
}

fn permission_codes() -> Vec<&'static str> {
    vec![
        "messaging.inbox.read",
        "messaging.inbox.manage",
        "messaging.campaign.create",
        "messaging.campaign.read",
        "messaging.campaign.send",
        "messaging.campaign.audience_dept",
        "messaging.campaign.audience_all",
        "messaging.delivery.read",
        "messaging.delivery.pii",
        "messaging.suppression.manage",
        "messaging.preference.manage",
        "messaging.template.read",
        "messaging.template.manage",
        "messaging.template.test_send",
        "messaging.optout.manage",
    ]
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    permission_codes().into_iter().map(str::to_string).collect()
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    vec![
        MenuSeed {
            id: "ops.messaging".into(),
            parent_id: Some("business".into()),
            title: "消息".into(),
            title_i18n: i18n_map("消息", "Messaging"),
            path: None,
            component_key: None,
            permission: None,
            menu_type: "dir".into(),
            sort: 40,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:mail-line".into()),
            ..MenuSeed::default()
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
            icon: Some("ri:inbox-line".into()),
            ..MenuSeed::default()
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
            icon: Some("ri:megaphone-line".into()),
            ..MenuSeed::default()
        },
        // Grant targets for broad campaign audiences (business capability, not
        // a data scope): the reader gate lives in `routes::require_audience_scope`.
        button_seed(
            "ops.messaging.campaigns",
            "messaging.campaign.audience_all",
            "全量受众",
            "All audiences",
            1,
            MODULE_ID,
        ),
        button_seed(
            "ops.messaging.campaigns",
            "messaging.campaign.audience_dept",
            "部门受众",
            "Department audiences",
            2,
            MODULE_ID,
        ),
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
            icon: Some("ri:send-plane-line".into()),
            ..MenuSeed::default()
        },
        button_seed(
            "ops.messaging.inbox",
            "messaging.inbox.manage",
            "管理收件箱",
            "Manage inbox",
            1,
            MODULE_ID,
        ),
        button_seed(
            "ops.messaging.campaigns",
            "messaging.campaign.create",
            "新建广播",
            "Create campaign",
            3,
            MODULE_ID,
        ),
        button_seed(
            "ops.messaging.campaigns",
            "messaging.campaign.send",
            "发送广播",
            "Send campaign",
            4,
            MODULE_ID,
        ),
        button_seed(
            "ops.messaging.deliveries",
            "messaging.delivery.pii",
            "查看投递明文地址",
            "View delivery PII",
            1,
            MODULE_ID,
        ),
        MenuSeed {
            id: "ops.messaging.suppressions".into(),
            parent_id: Some("ops.messaging".into()),
            title: "抑制名单".into(),
            title_i18n: i18n_map("抑制名单", "Suppressions"),
            path: Some("/ops/messaging/suppressions".into()),
            component_key: Some("ops.messaging.suppressions".into()),
            permission: Some("messaging.suppression.manage".into()),
            menu_type: "menu".into(),
            sort: 4,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:forbid-line".into()),
            ..MenuSeed::default()
        },
        button_seed(
            "ops.messaging.suppressions",
            "messaging.suppression.manage",
            "管理退订名单",
            "Manage suppressions",
            1,
            MODULE_ID,
        ),
        button_seed(
            "ops.messaging.inbox",
            "messaging.preference.manage",
            "管理消息偏好",
            "Manage preferences",
            2,
            MODULE_ID,
        ),
        MenuSeed {
            id: "ops.messaging.templates".into(),
            parent_id: Some("ops.messaging".into()),
            title: "模板".into(),
            title_i18n: i18n_map("模板", "Templates"),
            path: Some("/ops/messaging/templates".into()),
            component_key: Some("ops.messaging.templates".into()),
            permission: Some("messaging.template.read".into()),
            menu_type: "menu".into(),
            sort: 5,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:file-text-line".into()),
            ..MenuSeed::default()
        },
        button_seed(
            "ops.messaging.templates",
            "messaging.template.manage",
            "管理模板",
            "Manage templates",
            1,
            MODULE_ID,
        ),
        button_seed(
            "ops.messaging.templates",
            "messaging.template.test_send",
            "测试发送",
            "Test send",
            2,
            MODULE_ID,
        ),
        button_seed(
            "ops.messaging.templates",
            "messaging.optout.manage",
            "管理退订",
            "Manage opt-outs",
            3,
            MODULE_ID,
        ),
    ]
}

pub fn templates_resource_definition() -> AdminResourceSpec {
    AdminResourceSpec::new(TEMPLATES_RESOURCE_ID, "messaging.template.read")
        .owner(MODULE_ID)
        .entries(["admin"])
        .optimistic_lock("version")
        .require_audit()
        .action(AdminActionSpec::record("create").permission("messaging.template.manage"))
        .action(AdminActionSpec::record("update").permission("messaging.template.manage"))
        .action(AdminActionSpec::record("delete").permission("messaging.template.manage"))
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("template_key").required())
        .field(AdminFieldSpec::text("channel").required())
        .field(AdminFieldSpec::text("locale").required())
        .field(AdminFieldSpec::text("category").required())
        .field(AdminFieldSpec::text("intent").required())
        .field(AdminFieldSpec::text("subject"))
        .field(AdminFieldSpec::text("text_body").required())
        .field(AdminFieldSpec::text("html_body"))
        .field(AdminFieldSpec::json("variables"))
        .field(AdminFieldSpec::json("sms_mapping"))
        .field(AdminFieldSpec::bool("enabled"))
        .field(AdminFieldSpec::text("updated_by").read_only())
        .field(AdminFieldSpec::int("updated_at").read_only())
        .field(AdminFieldSpec::int("created_at").read_only())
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
    vec![inbox, campaigns, deliveries, templates_resource_definition()]
}

pub fn build_templates_provider(db: Arc<dyn Executor>) -> Arc<dyn ResourceDataProvider> {
    Arc::new(
        TableResourceProvider::new(
            db,
            "messaging_templates",
            "id",
            TEMPLATES_COLUMNS.iter().copied(),
        )
        .with_column_types([
            ("variables", ColumnType::Json),
            ("sms_mapping", ColumnType::Json),
            ("enabled", ColumnType::Bool),
            ("version", ColumnType::Int),
            ("updated_at", ColumnType::Int),
            ("created_at", ColumnType::Int),
        ]),
    )
}

pub struct MessagingModule {
    /// Kept so the publisher graph stays rooted for job handlers.
    #[allow(dead_code)]
    inbox: Arc<dyn InboxStore>,
    #[allow(dead_code)]
    campaigns: Arc<dyn CampaignStore>,
    #[allow(dead_code)]
    suppressions: Arc<dyn SuppressionStore>,
    publisher: Arc<MessagingService>,
    idempotency: Arc<dyn IdempotencyStore>,
    #[allow(dead_code)]
    email: Arc<dyn EmailTransport>,
    #[allow(dead_code)]
    sms: Arc<dyn SmsTransport>,
    executor: Option<Arc<dyn Executor>>,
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
        let templates = Arc::new(TemplateService::seeded_memory());
        let template_store = templates.store().clone();
        Self::from_deps(
            inbox,
            campaigns,
            audience,
            recipients,
            suppressions,
            hub,
            queue,
            email,
            sms,
            Arc::new(MemoryIdempotencyStore::new()),
            Arc::new(MemoryRecipientSnapshotStore::new()),
            templates,
            template_store,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_deps(
        inbox: Arc<dyn InboxStore>,
        campaigns: Arc<dyn CampaignStore>,
        audience: Arc<dyn AudienceResolver>,
        recipients: Arc<dyn RecipientDirectory>,
        suppressions: Arc<dyn SuppressionStore>,
        hub: Arc<RealtimeHub>,
        queue: Option<Arc<dyn forge_jobs::JobQueue>>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
        idempotency: Arc<dyn IdempotencyStore>,
        snapshot: Arc<dyn RecipientSnapshotStore>,
        templates: Arc<dyn forge_module_messaging_api::TemplateCatalog>,
        template_store: Arc<dyn TemplateStore>,
        policy: Option<Arc<MessagingPolicy>>,
        executor: Option<Arc<dyn Executor>>,
    ) -> Self {
        let publisher = Arc::new(MessagingService::new(crate::publisher::MessagingServiceDeps {
            inbox: inbox.clone(),
            campaigns: campaigns.clone(),
            audience,
            recipients,
            suppressions: suppressions.clone(),
            hub: hub.clone(),
            queue,
            email: email.clone(),
            sms: sms.clone(),
            idempotency: idempotency.clone(),
            snapshot,
            templates,
            template_store,
            policy,
            member_audience: None,
        }));
        Self {
            inbox,
            campaigns,
            suppressions,
            publisher,
            idempotency,
            email,
            sms,
            executor,
        }
    }
}

pub fn build(
    audience: AudienceResolverSlot,
    inbox: InboxStoreSlot,
    campaigns: CampaignStoreSlot,
    recipients: RecipientDirectorySlot,
    suppressions: SuppressionStoreSlot,
    hub: RealtimeHubSlot,
    email: EmailTransportSlot,
    sms: SmsTransportSlot,
    job_queue: JobQueueSlot,
    idempotency: IdempotencyStoreSlot,
    snapshot: RecipientSnapshotStoreSlot,
    templates: TemplateCatalogSlot,
    template_store: TemplateStoreSlot,
    policy: Option<Arc<MessagingPolicy>>,
    executor: SharedExecutor,
) -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(MessagingModule::from_deps(
        inbox.0,
        campaigns.0,
        audience.0,
        recipients.0,
        suppressions.0,
        hub.0,
        job_queue.0,
        email.0,
        sms.0,
        idempotency.0,
        snapshot.0,
        templates.0,
        template_store.0,
        policy,
        Some(executor.0),
    )))
}

impl Module for MessagingModule {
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

impl ContributedModule for MessagingModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let providers = self
            .executor
            .as_ref()
            .map(|db| {
                ResourceProviderContribution::single(
                    TEMPLATES_RESOURCE_ID,
                    build_templates_provider(db.clone()),
                )
            })
            .unwrap_or_default();
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            menus: MenuContribution::from_seeds(contributed_menu_seeds()),
            permissions: PermissionContribution::from_codes(permission_codes()),
            resources: AdminResourceContribution::from_resources(resource_definitions()),
            providers,
            jobs: {
                let mut jobs = JobHandlerContribution::single(
                    jobs::deliver_definition(),
                    Arc::new(jobs::DeliverJob::new(self.publisher.clone())),
                );
                jobs.merge(JobHandlerContribution::single(
                    jobs::fanout_definition(),
                    Arc::new(jobs::FanoutJob::new(self.publisher.clone())),
                ));
                jobs.merge(JobHandlerContribution::single(
                    jobs::redispatch_definition(),
                    Arc::new(jobs::RedispatchJob::new(self.publisher.clone())),
                ));
                jobs.merge(JobHandlerContribution::single(
                    jobs::idempotency_gc_definition(),
                    Arc::new(jobs::IdempotencyGcJob::new(self.idempotency.clone())),
                ));
                jobs
            },
            ..ModuleContributions::default()
        })
    }
}
