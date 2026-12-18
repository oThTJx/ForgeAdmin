use super::*;

impl MessagingService {
    /// Trusted tenant of a `ModuleContext`; tenant-less invocation fails closed.
    pub(super) fn context_tenant(ctx: &ModuleContext) -> Result<String, ApiError> {
        match &ctx.tenant {
            Some(tenant) => Ok(tenant.as_str().to_string()),
            None => Err(ApiError::Invalid("tenant_required".into())),
        }
    }

    /// Trusted tenant of a `ModuleContext` as a typed id (never a default).
    pub(super) fn context_tenant_id(ctx: &ModuleContext) -> Result<TenantId, ApiError> {
        ctx.tenant
            .clone()
            .ok_or_else(|| ApiError::Invalid("tenant_required".into()))
    }

    /// Typed tenant of a persisted messaging row (owner of the row).
    pub(super) fn row_tenant(tenant_id: &str) -> Result<TenantId, ApiError> {
        TenantId::new(tenant_id.to_string())
            .map_err(|error| ApiError::Internal(format!("invalid row tenant: {error}")))
    }

    /// Typed tenant of an explicit [`Recipient`] scope. A tenant-less
    /// (deployment-scope) recipient fails closed: these tables are tenant-owned.
    pub(super) fn recipient_tenant(recipient: &Recipient) -> Result<TenantId, ApiError> {
        TenantId::new(recipient.tenant_id.clone())
            .map_err(|error| ApiError::Invalid(format!("tenant_required: {error}")))
    }

    pub fn new(deps: MessagingServiceDeps) -> Self {
        Self {
            inbox: deps.inbox,
            campaigns: deps.campaigns,
            audience: deps.audience,
            recipients: deps.recipients,
            suppressions: deps.suppressions,
            hub: deps.hub,
            queue: deps.queue,
            email: deps.email,
            sms: deps.sms,
            idempotency: deps.idempotency,
            snapshot: deps.snapshot,
            templates: deps.templates,
            template_store: deps.template_store,
            policy: deps.policy,
        }
    }

    /// Positional assembly helper for tests and fixtures. Production hosts
    /// assemble [`MessagingServiceDeps`] explicitly so shared stores are visible.
    #[allow(clippy::too_many_arguments)]
    pub fn from_parts(
        inbox: Arc<dyn InboxStore>,
        campaigns: Arc<dyn CampaignStore>,
        audience: Arc<dyn AudienceResolver>,
        recipients: Arc<dyn RecipientDirectory>,
        suppressions: Arc<dyn SuppressionStore>,
        hub: Arc<RealtimeHub>,
        queue: Option<Arc<dyn JobQueue>>,
        email: Arc<dyn EmailTransport>,
        sms: Arc<dyn SmsTransport>,
    ) -> Self {
        let templates = Arc::new(TemplateService::seeded_memory());
        let template_store = templates.store().clone();
        Self::new(MessagingServiceDeps {
            inbox,
            campaigns,
            audience,
            recipients,
            suppressions,
            hub,
            queue,
            email,
            sms,
            idempotency: Arc::new(MemoryIdempotencyStore::new()),
            snapshot: Arc::new(MemoryRecipientSnapshotStore::new()),
            templates,
            template_store,
            policy: None,
        })
    }

    pub fn inbox(&self) -> &Arc<dyn InboxStore> {
        &self.inbox
    }
}
