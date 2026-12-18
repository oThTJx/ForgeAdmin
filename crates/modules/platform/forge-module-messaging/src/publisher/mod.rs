//! MessagePublisher implementation.

use crate::campaign::{
    new_campaign_id, new_delivery_id, CampaignRecord, CampaignStore, DeliveryRecord,
    MemoryRecipientSnapshotStore, RecipientSnapshotStore,
};
use crate::hub::RealtimeHub;
use crate::idempotency::{
    payload_hash_json, ClaimOutcome, IdempotencyStore, MemoryIdempotencyStore, SCOPE_CAMPAIGN,
    SCOPE_NOTIFY,
};
use crate::inbox::{InboxRecord, InboxStore};
use crate::link::validate_in_app_link;
use crate::suppress::SuppressionStore;
use crate::templates::{
    campaign_email_payload_async, rendered_email_json, rendered_sms_json, require_sms_mapping,
    sms_delivery_params, TemplateService, TemplateStore,
};
use crate::unsubscribe::{Decision, MessagingPolicy};
use forge_jobs::{JobEnvelope, JobQueue, TenantScope};
use forge_kernel::core::{IdempotencyKey, ModuleContext, TenantId};
use forge_module_messaging_api::TemplateCatalog;
use forge_module_messaging_api::{
    ApiError, Audience, AudienceResolver, CampaignPreview, CampaignRequest, Channel,
    ChannelCapabilities, ChannelCapability, EmailMessage, EmailTransport, ListUnsubscribe,
    MessageCategory, MessageIntent, MessageLocale, MessagePublisher, MsgFuture, NotifyRequest,
    Recipient, RecipientDirectory, RecipientKind, RecipientNotifyRequest, RetryOutcome, SendError,
    SendErrorClass, SenderInfo, SmsMessage, SmsTransport,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Keyset page size for async snapshot fan-out (`messaging.fanout`).
pub const FANOUT_PAGE_SIZE: u64 = 250;
/// Hard cap on frozen campaign recipients.
pub const MAX_SNAPSHOT_RECIPIENTS: usize = 50_000;
const PREVIEW_SAMPLE: usize = 10;

/// Scope key distinguishing operator vs member deliveries for the same id string.
pub fn delivery_scope_key(kind: RecipientKind, campaign_id: &str, recipient_id: &str) -> String {
    format!("{}\0{}\0{}", kind.as_str(), campaign_id, recipient_id)
}

/// Stable inbox id so fan-out chunk replays never duplicate rows.
pub fn deterministic_inbox_id(
    kind: RecipientKind,
    campaign_id: &str,
    recipient_id: &str,
) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(
        format!(
            "campaign\0{}\0{}\0{}",
            kind.as_str(),
            campaign_id,
            recipient_id
        )
        .as_bytes(),
    );
    format!(
        "n{}",
        digest
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

/// Stable delivery id for `(campaign, kind, user, channel)` scope inserts.
pub fn deterministic_delivery_id(
    kind: RecipientKind,
    campaign_id: &str,
    recipient_id: &str,
    channel: &str,
) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(
        format!(
            "delivery\0{}\0{}\0{}\0{}",
            kind.as_str(),
            campaign_id,
            recipient_id,
            channel
        )
        .as_bytes(),
    );
    format!(
        "d{}",
        digest
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Envelope tenant for a queued messaging job (ADR-031 §7). Always a concrete
/// tenant taken from the owning row; a messaging job is never platform-global.
fn job_tenant(tenant_id: &str) -> Result<TenantScope, ApiError> {
    forge_kernel::core::TenantId::new(tenant_id.to_string())
        .map(TenantScope::Tenant)
        .map_err(|error| ApiError::Internal(error.to_string()))
}

struct DeliveryOutcome {
    address: Option<String>,
    status: &'static str,
    error: Option<String>,
    attempts: u32,
    error_class: Option<&'static str>,
}

#[allow(clippy::too_many_arguments)]
fn delivery_record(
    id: String,
    tenant_id: String,
    campaign_id: Option<String>,
    notification_id: Option<String>,
    user_id: &str,
    kind: RecipientKind,
    ch: Channel,
    outcome: DeliveryOutcome,
    now: u64,
    title: &str,
    body: &str,
) -> DeliveryRecord {
    let DeliveryOutcome {
        address,
        status,
        error,
        attempts,
        error_class,
    } = outcome;
    DeliveryRecord {
        id,
        tenant_id,
        campaign_id,
        notification_id,
        user_id: user_id.into(),
        recipient_kind: kind.as_str().into(),
        channel: ch.as_str().into(),
        address,
        status: status.into(),
        error,
        attempts,
        updated_at_unix: now,
        title: Some(title.to_string()),
        body: Some(body.to_string()),
        payload_json: None,
        provider: None,
        provider_message_id: None,
        error_class: error_class.map(str::to_string),
        next_attempt_at: None,
        lease_until: None,
    }
}

mod campaign;
mod delivery;
mod fanout;
mod lifecycle;
mod message_publisher;

pub struct MessagingService {
    inbox: Arc<dyn InboxStore>,
    campaigns: Arc<dyn CampaignStore>,
    audience: Arc<dyn AudienceResolver>,
    recipients: Arc<dyn RecipientDirectory>,
    suppressions: Arc<dyn SuppressionStore>,
    hub: Arc<RealtimeHub>,
    queue: Option<Arc<dyn JobQueue>>,
    email: Arc<dyn EmailTransport>,
    sms: Arc<dyn SmsTransport>,
    idempotency: Arc<dyn IdempotencyStore>,
    snapshot: Arc<dyn RecipientSnapshotStore>,
    templates: Arc<dyn TemplateCatalog>,
    template_store: Arc<dyn TemplateStore>,
    policy: Option<Arc<MessagingPolicy>>,
}

pub struct MessagingServiceDeps {
    pub inbox: Arc<dyn InboxStore>,
    pub campaigns: Arc<dyn CampaignStore>,
    pub audience: Arc<dyn AudienceResolver>,
    pub recipients: Arc<dyn RecipientDirectory>,
    pub suppressions: Arc<dyn SuppressionStore>,
    pub hub: Arc<RealtimeHub>,
    pub queue: Option<Arc<dyn JobQueue>>,
    pub email: Arc<dyn EmailTransport>,
    pub sms: Arc<dyn SmsTransport>,
    pub idempotency: Arc<dyn IdempotencyStore>,
    pub snapshot: Arc<dyn RecipientSnapshotStore>,
    pub templates: Arc<dyn TemplateCatalog>,
    pub template_store: Arc<dyn TemplateStore>,
    pub policy: Option<Arc<MessagingPolicy>>,
}
