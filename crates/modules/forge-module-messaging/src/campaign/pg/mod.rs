    use super::{
        CampaignFuture, CampaignListFilter, CampaignRecord, CampaignStore, DeliveryListFilter,
        DeliveryRecord, DeliveryStats, RecipientSnapshotStore,
    };
    use crate::escape_like_pattern;
    use forge_data_postgres::PgDatabase;
    use forge_module_messaging_api::RecipientKind;
    use serde_json::Value;
    use std::collections::BTreeMap;

    pub struct PgCampaignStore {
        db: PgDatabase,
    }

    impl PgCampaignStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    pub struct PgRecipientSnapshotStore {
        db: PgDatabase,
    }

    impl PgRecipientSnapshotStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    const CAMP_SELECT: &str = "SELECT id, tenant_id, title, body, level, link, audience_kind, audience_json,
                            channels_json, status, created_by, created_at, sent_at,
                            recipient_kind, idempotency_key, category, locale, fanout_cursor,
                            snapshot_frozen, fanout_attempts, fanout_updated_at,
                            sms_template_key, sms_params_json
                     FROM messaging_campaigns";

    #[derive(sqlx::FromRow)]
    struct CampRow {
        id: String,
        tenant_id: String,
        title: String,
        body: String,
        level: String,
        link: Option<String>,
        audience_kind: String,
        audience_json: Value,
        channels_json: Value,
        status: String,
        created_by: Option<String>,
        created_at: i64,
        sent_at: Option<i64>,
        recipient_kind: String,
        idempotency_key: Option<String>,
        category: String,
        locale: String,
        fanout_cursor: Option<String>,
        snapshot_frozen: bool,
        fanout_attempts: i32,
        fanout_updated_at: Option<i64>,
        sms_template_key: Option<String>,
        sms_params_json: Value,
    }

    fn map_camp_row(r: CampRow) -> CampaignRecord {
        CampaignRecord {
            id: r.id,
            tenant_id: r.tenant_id,
            title: r.title,
            body: r.body,
            level: r.level,
            link: r.link,
            audience_kind: r.audience_kind,
            audience_json: r.audience_json,
            channels_json: r.channels_json,
            status: r.status,
            created_by: r.created_by,
            created_at_unix: r.created_at.max(0) as u64,
            sent_at_unix: r.sent_at.map(|v| v.max(0) as u64),
            recipient_kind: r.recipient_kind,
            idempotency_key: r.idempotency_key,
            category: r.category,
            locale: r.locale,
            fanout_cursor: r.fanout_cursor,
            snapshot_frozen: r.snapshot_frozen,
            fanout_attempts: r.fanout_attempts.max(0) as u32,
            fanout_updated_at: r.fanout_updated_at.map(|v| v.max(0) as u64),
            sms_template_key: r.sms_template_key,
            sms_params_json: r.sms_params_json,
        }
    }

    const DEL_SELECT: &str = "SELECT id, tenant_id, campaign_id, notification_id, user_id, recipient_kind,
                            channel, address, status, error, attempts, updated_at, title, body,
                            payload_json, provider, provider_message_id, error_class,
                            next_attempt_at, lease_until
                     FROM messaging_deliveries";

    #[derive(sqlx::FromRow)]
    struct DelRow {
        id: String,
        tenant_id: String,
        campaign_id: Option<String>,
        notification_id: Option<String>,
        user_id: String,
        recipient_kind: String,
        channel: String,
        address: Option<String>,
        status: String,
        error: Option<String>,
        attempts: i32,
        updated_at: i64,
        title: Option<String>,
        body: Option<String>,
        payload_json: Option<Value>,
        provider: Option<String>,
        provider_message_id: Option<String>,
        error_class: Option<String>,
        next_attempt_at: Option<i64>,
        lease_until: Option<i64>,
    }

    fn map_del_row(r: DelRow) -> DeliveryRecord {
        DeliveryRecord {
            id: r.id,
            tenant_id: r.tenant_id,
            campaign_id: r.campaign_id,
            notification_id: r.notification_id,
            user_id: r.user_id,
            recipient_kind: r.recipient_kind,
            channel: r.channel,
            address: r.address,
            status: r.status,
            error: r.error,
            attempts: r.attempts.max(0) as u32,
            updated_at_unix: r.updated_at.max(0) as u64,
            title: r.title,
            body: r.body,
            payload_json: r.payload_json,
            provider: r.provider,
            provider_message_id: r.provider_message_id,
            error_class: r.error_class,
            next_attempt_at: r.next_attempt_at.map(|v| v.max(0) as u64),
            lease_until: r.lease_until.map(|v| v.max(0) as u64),
        }
    }



use super::{CampaignCatalogStore, CampaignDeliveryQueue, CampaignDeliveryStats, CampaignProgressStore};

mod catalog;
mod queue;
mod stats;
mod progress;
mod snapshot;

impl CampaignStore for PgCampaignStore {}
