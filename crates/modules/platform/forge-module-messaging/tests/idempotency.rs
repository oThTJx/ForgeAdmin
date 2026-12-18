//! Claim -> commit -> release protocol for notify idempotency.

mod support;

use std::sync::Arc;

use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext, TenantId};
use forge_module_messaging::{
    ClaimOutcome, EmptyRecipientDirectory, IdempotencyStore, InboxCategoryCount, InboxFilter,
    InboxFuture, InboxRecord, InboxStore, MemoryCampaignStore, MemoryIdempotencyStore,
    MemoryInboxStore, MemorySuppressionStore, MessagingService, MessagingServiceDeps, RealtimeHub,
    StaticAudienceResolver, SCOPE_NOTIFY,
};
use forge_module_messaging_api::{ApiError, MessagePublisher, NotifyRequest, Recipient};

fn ctx() -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some("u1".into()),
            entry: None,
            attrs: Default::default(),
            perm_version: 1,
        },
        tenant: Some(TenantId::new("default").expect("valid tenant")),
        trace_id: "test".into(),
        actor: ActorKind::User,
    }
}

fn tenant(id: &str) -> TenantId {
    TenantId::new(id).expect("valid test tenant")
}

/// Inbox that rejects every write so notify must release the claim.
struct BoomInbox;

impl InboxStore for BoomInbox {
    fn create<'a>(&'a self, _record: InboxRecord) -> InboxFuture<'a, ()> {
        Box::pin(async { Err("boom".into()) })
    }

    fn create_if_absent<'a>(&'a self, _record: InboxRecord) -> InboxFuture<'a, Option<i64>> {
        Box::pin(async { Err("boom".into()) })
    }

    fn get<'a>(
        &'a self,
        _recipient: &'a Recipient,
        _id: &'a str,
    ) -> InboxFuture<'a, Option<InboxRecord>> {
        Box::pin(async { Ok(None) })
    }

    fn page<'a>(
        &'a self,
        _recipient: &'a Recipient,
        _filter: InboxFilter,
    ) -> InboxFuture<'a, (Vec<InboxRecord>, u64, u64)> {
        Box::pin(async { Ok((Vec::new(), 0, 0)) })
    }

    fn list_since<'a>(
        &'a self,
        _recipient: &'a Recipient,
        _after_seq: Option<i64>,
        _limit: u32,
    ) -> InboxFuture<'a, Vec<InboxRecord>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn unread_counts<'a>(
        &'a self,
        _recipient: &'a Recipient,
    ) -> InboxFuture<'a, Vec<InboxCategoryCount>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn mark_read<'a>(
        &'a self,
        _recipient: &'a Recipient,
        _ids: &'a [String],
        _now: u64,
    ) -> InboxFuture<'a, u64> {
        Box::pin(async { Ok(0) })
    }

    fn mark_unread<'a>(
        &'a self,
        _recipient: &'a Recipient,
        _ids: &'a [String],
    ) -> InboxFuture<'a, u64> {
        Box::pin(async { Ok(0) })
    }

    fn mark_all_read<'a>(&'a self, _recipient: &'a Recipient, _now: u64) -> InboxFuture<'a, u64> {
        Box::pin(async { Ok(0) })
    }

    fn delete<'a>(&'a self, _recipient: &'a Recipient, _ids: &'a [String]) -> InboxFuture<'a, u64> {
        Box::pin(async { Ok(0) })
    }

    fn clear_read<'a>(&'a self, _recipient: &'a Recipient) -> InboxFuture<'a, u64> {
        Box::pin(async { Ok(0) })
    }

    fn assign<'a>(
        &'a self,
        _from: &'a Recipient,
        _ids: &'a [String],
        _to: &'a Recipient,
    ) -> InboxFuture<'a, u64> {
        Box::pin(async { Ok(0) })
    }
}

struct NotifyHarness {
    store: Arc<MemoryIdempotencyStore>,
    svc: MessagingService,
}

fn harness_ok() -> NotifyHarness {
    let store = Arc::new(MemoryIdempotencyStore::new());
    let svc = MessagingService::new(MessagingServiceDeps {
        inbox: Arc::new(MemoryInboxStore::new()),
        campaigns: Arc::new(MemoryCampaignStore::new()),
        audience: Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["u1".into()],
        }),
        recipients: Arc::new(EmptyRecipientDirectory),
        suppressions: Arc::new(MemorySuppressionStore::new()),
        hub: Arc::new(RealtimeHub::new()),
        queue: None,
        email: Arc::new(support::TestEmailTransport),
        sms: Arc::new(support::TestSmsTransport),
        idempotency: store.clone(),
        snapshot: Arc::new(forge_module_messaging::MemoryRecipientSnapshotStore::new()),
        templates: Arc::new(forge_module_messaging::TemplateService::seeded_memory()),
        template_store: Arc::new(forge_module_messaging::MemoryTemplateStore::seeded()),
        policy: None,
    });
    NotifyHarness { store, svc }
}

fn harness_failing_inbox() -> NotifyHarness {
    let store = Arc::new(MemoryIdempotencyStore::new());
    let svc = MessagingService::new(MessagingServiceDeps {
        inbox: Arc::new(BoomInbox),
        campaigns: Arc::new(MemoryCampaignStore::new()),
        audience: Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["u1".into()],
        }),
        recipients: Arc::new(EmptyRecipientDirectory),
        suppressions: Arc::new(MemorySuppressionStore::new()),
        hub: Arc::new(RealtimeHub::new()),
        queue: None,
        email: Arc::new(support::TestEmailTransport),
        sms: Arc::new(support::TestSmsTransport),
        idempotency: store.clone(),
        snapshot: Arc::new(forge_module_messaging::MemoryRecipientSnapshotStore::new()),
        templates: Arc::new(forge_module_messaging::TemplateService::seeded_memory()),
        template_store: Arc::new(forge_module_messaging::MemoryTemplateStore::seeded()),
        policy: None,
    });
    NotifyHarness { store, svc }
}

#[tokio::test]
async fn claim_commit_replay_conflict_and_release() {
    let st = Arc::new(MemoryIdempotencyStore::new());
    assert!(matches!(
        st.claim(&tenant("default"), "notify", "k", "h")
            .await
            .unwrap(),
        ClaimOutcome::New
    ));
    assert!(matches!(
        st.claim(&tenant("default"), "notify", "k", "h")
            .await
            .unwrap(),
        ClaimOutcome::InProgress
    ));
    st.commit(&tenant("default"), "notify", "k", "subj-1")
        .await
        .unwrap();
    assert!(matches!(
        st.claim(&tenant("default"), "notify", "k", "h").await.unwrap(),
        ClaimOutcome::Replay { subject_id } if subject_id == "subj-1"
    ));
    assert!(matches!(
        st.claim(&tenant("default"), "notify", "k", "other")
            .await
            .unwrap(),
        ClaimOutcome::Conflict
    ));
    st.release(&tenant("default"), "notify", "k").await.unwrap();
    assert!(matches!(
        st.claim(&tenant("default"), "notify", "k", "h")
            .await
            .unwrap(),
        ClaimOutcome::New
    ));
}

#[tokio::test]
async fn failed_work_releases_the_key() {
    let h = harness_failing_inbox();
    let key = IdempotencyKey::new("k").unwrap();
    let err = h
        .svc
        .notify_user(&ctx(), &key, NotifyRequest::in_app("u1", "t", "b"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("boom"), "unexpected err: {err}");
    assert!(matches!(err, ApiError::Internal(_)));
    assert!(matches!(
        h.store
            .claim(&tenant("default"), SCOPE_NOTIFY, "k", "h")
            .await
            .unwrap(),
        ClaimOutcome::New
    ));
}

#[tokio::test]
async fn notify_replay_returns_same_subject() {
    let h = harness_ok();
    let key = IdempotencyKey::new("notify-1").unwrap();
    let req = NotifyRequest::in_app("u1", "hello", "world");
    let first = h.svc.notify_user(&ctx(), &key, req.clone()).await.unwrap();
    let second = h.svc.notify_user(&ctx(), &key, req).await.unwrap();
    assert_eq!(first, second);
}
