# SMS / Email Outbound Pipeline Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `subagent-driven-development` when it is in this session's skill catalog (advanced bundle); otherwise use `executing-plans`. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn email and SMS into one truthful outbound pipeline: templated content, consent policy, durable delivery records, classified outcomes, and asynchronous fan-out.

**Architecture:** Contracts move into `forge-module-messaging-api` (typed messages, errors, capability, template catalog). The messaging module owns templates, idempotency, opt-outs, the campaign fan-out job, the deliver job, and the redispatch sweeper. SMTP renders verification content through the catalog and emits multipart mail; Aliyun/Tencent implement `SmsTransport` via provider template mappings. The host injects the catalog, the unsubscribe signer, and the `FORGE_PUBLIC_URL` policy.

**Tech Stack:** Rust (Axum, sqlx/Postgres, lettre, reqwest), forge-jobs (queue + scheduler), React 19 + TanStack Query + Ant Design, Vite.

**Spec:** `docs/superpowers/specs/2026-12-10-sms-email-outbound-design.md`

## Global Constraints

- Vocabulary is Module / Bundle / Profile / Seam / Contribution; no `plugins/`, `extensions/`, or `forge-extension-*` trees.
- Contributions only: Menu / Permission / Router / AdminResource / ResourceProvider / Migration / JobHandler. No host-assembly free functions on modules.
- Migrations: fragments 1–4 of `forge.module.messaging` are text-immutable; add 5–8 only.
- No compatibility alias, dual read, fallback driver, or second table for the same fact.
- No second HTTP framework, ORM, or page-resource cache; TanStack Query only.
- Never log a verification code, full address, secret, or unsubscribe token.
- Every Admin write route audits; audit payloads carry identities and sanitized outcomes only.
- `FORGE_MESSAGING_UNSUBSCRIBE_KEY` is required off loopback once marketing email/SMS is configured; loopback uses an ephemeral key with a warning.
- Marketing SMS window is 08:00–21:00 Asia/Shanghai, enforced server-side.
- `sent` means the provider accepted the message; UI copy says 已受理 / Accepted.

## Review Focus

- Provider returns HTTP 200 with an error body (Aliyun `Code != OK`, Tencent `SendStatusSet[].Code != Ok`): delivery must be `failed`, never `sent`.
- A delivery job runs twice (queue duplicate + redispatch): the second run must not send again.
- A user opts out, then a `security` notification arrives: transactional must still deliver.
- A template or locale is missing at send time: the send must fail visibly, never produce an empty subject/body.
- An address with spaces, uppercase, or `+86 139-0000-0000` formatting: suppression must still match after migration.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| lettre multipart/header API differs from assumption | High | Task 3 asserts the rendered MIME body before any caller uses it |
| Status-label change ripples through e2e | Med | Wire values stay `sent/failed/skipped`; only UI copy and new `uncertain` change |
| Suppression normalization dedupes production rows | High | Fragment 7 runs in one transaction, tested against a fixture with duplicates |
| 50 000-recipient fan-out memory | Med | Hard cap + 250-recipient chunks + explicit error above the cap |
| Feature-matrix compile breaks (`member`, `postgres`, scheduler roles) | Med | Task 8 and 12 run the full gate matrix before the checkpoint |

## Open Questions

None. (Design check completed before planning; any late finding is recorded here before Task 1 starts.)

---

### Task 1: Message contracts in `forge-module-messaging-api`

**Files:**
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`
- Test: `crates/modules/forge-module-messaging-api/tests/outbound.rs`

**Interfaces:**
- Consumes: nothing.
- Produces: `MessageIntent`, `MessageLocale`, `normalize_address`, `AddressError`, `EmailMessage`, `ListUnsubscribe`, `SenderInfo`, `DeliveryReceipt`, `SendError`, `SendErrorClass`, `SendFuture`, `EmailTransport::sender/send`, `SmsMessage { to, template_code, params, text, sign_name }`, `SmsTransport::sender/send_message` (renamed from `send`), `MessageTemplate`, `SmsTemplateMapping { provider_key, template_code, param_keys, opt_out }`, `RenderedMessage`, `TemplateCatalog`, `ChannelCapability`, `ChannelCapabilities`, `CampaignRequest.locale` and `NotifyRequest.locale` (both `#[serde(default)] MessageLocale`).

- [ ] **Step 1: Write the failing test**

```rust
// tests/outbound.rs
use forge_module_messaging_api::*;
use std::collections::BTreeMap;

#[test]
fn normalizes_email_and_phone_the_same_way_everywhere() {
    assert_eq!(normalize_address(Channel::Email, "  Foo@Example.COM ").unwrap(), "foo@example.com");
    assert_eq!(normalize_address(Channel::Sms, "+86 139-0000-0000").unwrap(), "+8613900000000");
    assert_eq!(normalize_address(Channel::Sms, "(139) 0000.0000").unwrap(), "13900000000");
    assert!(normalize_address(Channel::Sms, "+86 139 0000").is_err());
    assert!(normalize_address(Channel::Email, "not-an-email").is_err());
    assert!(normalize_address(Channel::InApp, "x").is_err());
}

#[test]
fn locale_and_intent_have_stable_wire_values() {
    assert_eq!(MessageLocale::Zh.as_str(), "zh");
    assert_eq!(serde_json::to_string(&MessageIntent::Marketing).unwrap(), "\"marketing\"");
}

#[test]
fn rendered_message_carries_text_and_optional_html() {
    let rendered = RenderedMessage {
        subject: Some("Hi".into()),
        text: "Hi".into(),
        html: Some("<p>Hi</p>".into()),
        sms_mapping: None,
    };
    assert_eq!(rendered.html.as_deref(), Some("<p>Hi</p>"));
    let vars: BTreeMap<String, String> = BTreeMap::new();
    let _ = vars;
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p forge-module-messaging-api --test outbound`
Expected: FAIL — `normalize_address`/`MessageLocale` not found.

- [ ] **Step 3: Implement the contracts**

`normalize_address` reuses `email_address::EmailAddress`; phone path strips ` -().`, keeps one leading `+`, requires 6–15 digits. `normalize_verification_destination` becomes `normalize_address(channel.into(), raw).map_err(|e| e.to_string())`. `EmailTransport`/`SmsTransport` replace the old free-text methods (no default impls). Keep `ApiError`, `Channel`, `MessageCategory`, `VerificationChannel`, `VerificationDelivery` untouched.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p forge-module-messaging-api`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging-api
git commit -m "feat(messaging-api): typed outbound message contracts"
```

---

### Task 2: Truthful default transports and capabilities

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/channels.rs`, `src/publisher.rs`, `src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/integrations_runtime.rs`
- Test: `crates/modules/forge-module-messaging/tests/channel_delivery.rs`

**Interfaces:**
- Consumes: Task 1 contracts.
- Produces: `LogEmailTransport::sender() -> SenderInfo { driver: "log", configured: false, reason: Some("SMTP is not configured") }`, `LogSmsTransport` (`"log"`, false), `DisabledSmsTransport` (`"disabled"`, false, reason), `FailEmailTransport::new(class, message)`, `MessagingService::channel_capabilities()` returning the new shape.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn log_email_is_reported_unconfigured() {
    let svc = service_with(Arc::new(LogEmailTransport), Arc::new(DisabledSmsTransport::default()));
    let caps = svc.channel_capabilities();
    assert!(!caps.email.configured);
    assert_eq!(caps.email.driver, "log");
    assert_eq!(caps.email.reason.as_deref(), Some("SMTP is not configured"));
    assert!(!caps.sms.configured);
    assert!(caps.in_app.configured);
    assert!(!caps.email.supports_marketing);
}
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p forge-module-messaging --test channel_delivery log_email_is_reported_unconfigured`
Expected: FAIL — boolean field shape mismatch.

- [ ] **Step 3: Implement sender identity and capability**

Each default transport returns `SenderInfo`; `channel_capabilities` builds `ChannelCapability` from `sender()` and sets `supports_transactional = configured`, `supports_marketing = configured && policy.allows_marketing(channel)` (policy is `None` in this task → false). `HotSwapEmail`/`HotSwapSms` delegate `sender()` to the active driver and report `driver = "hot_swap"` only if the inner driver is unconfigured.

- [ ] **Step 4: Run the package tests**

Run: `cargo test -p forge-module-messaging`
Expected: PASS (call sites updated to the new transport signatures compile).

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging apps/forge-admin/server/src/wiring/integrations_runtime.rs
git commit -m "feat(messaging): report channel capability from the real driver"
```

---

### Task 3: SMTP multipart, compliance headers, timeouts

**Files:**
- Modify: `crates/adapters/forge-messaging-smtp/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/integration_drivers.rs`
- Modify: `crates/modules/forge-module-integrations/src/catalog.rs`
- Test: `crates/adapters/forge-messaging-smtp/tests/verification.rs`, `crates/modules/forge-module-integrations/tests/catalog_metadata.rs`

**Interfaces:**
- Consumes: `EmailMessage`, `ListUnsubscribe`, `SendError`, `DeliveryReceipt` (Task 1).
- Produces: `SmtpConfig { host, port, username, password, from, from_name: Option<String>, tls, reply_to, connection_timeout, timeout }`; `SmtpEmailTransport::build_message(&EmailMessage) -> Result<Message, SendError>` (viewable for tests); `sender() -> SenderInfo { driver: "smtp", configured: true }`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn renders_multipart_alternative_with_one_click_unsubscribe() {
    let msg = EmailMessage {
        to: "member@example.com".into(),
        subject: "Code".into(),
        text: "Code 123456".into(),
        html: Some("<p>Code 123456</p>".into()),
        reply_to: Some("support@example.com".into()),
        list_unsubscribe: Some(ListUnsubscribe { url: "https://app.test/u/t".into(), one_click: true }),
        auto_submitted: true,
        message_id: None,
    };
    let rendered = String::from_utf8(transport().build_message(&msg).unwrap().formatted()).unwrap();
    assert!(rendered.contains("Content-Type: multipart/alternative"));
    assert!(rendered.contains("Content-Type: text/plain"));
    assert!(rendered.contains("Content-Type: text/html"));
    assert!(rendered.contains("List-Unsubscribe: <https://app.test/u/t>"));
    assert!(rendered.contains("List-Unsubscribe-Post: List-Unsubscribe=One-Click"));
    assert!(rendered.contains("Auto-Submitted: auto-generated"));
    assert!(rendered.contains("From: Forge <noreply@example.com>"));
    assert!(rendered.contains("Message-ID: <"));
}

#[test]
fn rejects_header_injection() {
    let msg = EmailMessage { subject: "a\r\nBcc: x@y.z".into(), ..base() };
    assert_eq!(transport().build_message(&msg).unwrap_err().class, SendErrorClass::Permanent);
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p forge-messaging-smtp`
Expected: FAIL — `build_message` missing.

- [ ] **Step 3: Implement**

Use `lettre::message::MultiPart::alternative_plain_html`. `From` uses `Mailbox { name: from_name, email }`. Reject `\r`/`\n` in `to`, `subject`, header values. Builder: `.connection_timeout(Some(cfg.connection_timeout)).timeout(Some(cfg.timeout))`; keep the outer `tokio::time::timeout(cfg.timeout)` guard. Add `from_name` to env (`FORGE_SMTP_FROM_NAME`), row config (`from_name`), and the SMTP catalog `FieldSpec` (optional, help text: display name).

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-messaging-smtp && cargo test -p forge-module-integrations catalog_metadata`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/adapters/forge-messaging-smtp apps/forge-admin/server/src/wiring/integration_drivers.rs crates/modules/forge-module-integrations
git commit -m "feat(smtp): multipart mail with compliance headers and true timeouts"
```

---

### Task 4: Aliyun/Tencent implement `SmsTransport`

**Files:**
- Modify: `crates/adapters/forge-messaging-sms/src/aliyun.rs`, `src/tencent.rs`, `src/lib.rs`
- Test: `crates/adapters/forge-messaging-sms/tests/aliyun_contract.rs`, `tests/tencent_contract.rs`

**Interfaces:**
- Consumes: `SmsMessage`, `SendError`, `SendErrorClass`, `DeliveryReceipt`, `SenderInfo`.
- Produces: `impl SmsTransport for AliyunSmsClient/TencentSmsClient`; `classify_aliyun(code: &str, status: u16, wrote_request: bool) -> SendError`; `classify_tencent(code: &str, status: u16, wrote_request: bool) -> SendError`; request builders take `template_code` and ordered params.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn send_uses_message_template_and_ordered_params() {
    let client = aliyun_client();
    let body = client.request_body_for("SMS_900", &["654321".into()]).unwrap();
    let text = String::from_utf8(body).unwrap();
    assert!(text.contains("\"TemplateCode\":\"SMS_900\""));
    assert!(text.contains("\"TemplateParam\":\"{\\\"code\\\":\\\"654321\\\"}\""));
}

#[test]
fn throttling_is_rate_limited_not_permanent() {
    assert_eq!(classify_aliyun("isv.BUSINESS_LIMIT_CONTROL", 200, true).class, SendErrorClass::RateLimited);
    assert_eq!(classify_aliyun("isv.MOBILE_NUMBER_ILLEGAL", 200, true).class, SendErrorClass::Permanent);
    assert_eq!(classify_aliyun("", 503, true).class, SendErrorClass::Transient);
    assert_eq!(classify_tencent("LimitExceeded.PhoneNumberDailyLimit", 200, true).class, SendErrorClass::RateLimited);
    assert_eq!(classify_tencent("FailedOperation.TemplateIncorrectOrUnapproved", 200, true).class, SendErrorClass::Permanent);
    assert_eq!(classify_tencent("", 502, false).class, SendErrorClass::UnknownOutcome);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-messaging-sms`
Expected: FAIL — `SmsTransport` not implemented, `request_body_for` missing.

- [ ] **Step 3: Implement**

`send_message` maps `SmsMessage.template_code`/`params` into the provider body (Aliyun: `TemplateParam` object keyed by `template_param_key`; Tencent: `TemplateParamSet` array in order). `VerificationDelivery::send` builds an `SmsMessage` from provider config defaults and maps `SendError` back to `VerificationDeliveryError` (Permanent → `ProviderRejected`, RateLimited/Transient → `ProviderUnavailable`, UnknownOutcome → `OutcomeUnknown`). `sender()` returns the provider key with `configured: true`.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-messaging-sms`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/adapters/forge-messaging-sms
git commit -m "feat(sms): provider clients implement SmsTransport with classified errors"
```

### Checkpoint: after Tasks 1–4

- [ ] `cargo test -p forge-module-messaging-api -p forge-module-messaging -p forge-messaging-smtp -p forge-messaging-sms` passes
- [ ] `cargo check -p forge-admin-server --all-features` builds
- [ ] Capability JSON for the default host shows email unconfigured
- [ ] Human review before the pipeline phase

---

### Task 5: Durable pipeline schema and store methods

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/campaign.rs`, `src/suppress.rs`, `src/lib.rs`
- Test: `crates/modules/forge-module-messaging/tests/store_pipeline.rs`

**Interfaces:**
- Consumes: nothing new.
- Produces: fragments 6 (`messaging-delivery-pipeline`), 7 (`messaging-idempotency-optouts`), 8 (`messaging-idempotency-backfill`); `DeliveryRecord { payload_json, provider, provider_message_id, error_class, next_attempt_at, lease_until, .. }`; `CampaignRecord { locale, fanout_cursor: String, fanout_attempts, fanout_updated_at, .. }`; `SuppressionRecord.source`; `RecipientSnapshotStore::{insert_many, page_after, is_empty}`; `CampaignStore::claim_delivery(id, now, lease_secs) -> bool`, `insert_delivery_if_absent(row) -> bool`, `reset_expired_leases(now) -> u64`, `list_due_pending(now, limit) -> Vec<DeliveryRecord>` (rows with `next_attempt_at IS NULL` count as due), `list_stalled_campaigns(now, limit) -> Vec<CampaignRecord>`, `save_fanout_progress(id, cursor, attempts, now)`.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn only_one_claim_wins() {
    let store = MemoryCampaignStore::new();
    store.save_delivery(pending("d1")).await.unwrap();
    assert!(store.claim_delivery("d1", 100, 120).await.unwrap());
    assert!(!store.claim_delivery("d1", 100, 120).await.unwrap());
    assert!(store.reset_expired_leases(1_000).await.unwrap() >= 1);
    assert!(store.claim_delivery("d1", 1_000, 120).await.unwrap());
}

#[tokio::test]
async fn suppression_rows_compare_case_insensitively() {
    let store = MemorySuppressionStore::new();
    store.add(row("email", "Foo@Example.com")).await.unwrap();
    assert!(store.is_suppressed("email", "foo@example.com").await.unwrap());
}

#[tokio::test]
async fn duplicate_scoped_delivery_insert_is_ignored() {
    let store = MemoryCampaignStore::new();
    assert!(store.insert_delivery_if_absent(scoped("c1", "u1", "email")).await.unwrap());
    assert!(!store.insert_delivery_if_absent(scoped("c1", "u1", "email")).await.unwrap());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-messaging --test store_pipeline`
Expected: FAIL — methods missing.

- [ ] **Step 3: Implement schema and both stores**

Fragment 6 adds `locale`, `fanout_cursor TEXT`, the fanout columns, the
`messaging_campaign_recipients` table, and the partial unique index on
`(campaign_id, user_id, channel)`. Fragment 7 includes the
dedupe-then-normalize SQL from the spec §14 inside one fragment; recreate the
unique index on `(channel, lower(address))` after rewriting. Fragment 8
backfills legacy campaign keys with `payload_hash = ''`. PG `claim_delivery`
is one `UPDATE ... WHERE id = $1 AND (status='pending' OR (status='sending'
AND lease_until < $2))`. Memory impl uses the same predicate under one lock.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-messaging --test store_pipeline && cargo test -p forge-module-messaging --features postgres`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging
git commit -m "feat(messaging): delivery claim, fanout progress, and normalized suppression"
```

---

### Task 6: Durable idempotency

**Files:**
- Create: `crates/modules/forge-module-messaging/src/idempotency.rs`
- Modify: `src/publisher.rs`, `src/lib.rs`
- Test: `crates/modules/forge-module-messaging/tests/idempotency.rs`

**Interfaces:**
- Consumes: fragment 7 table (Task 5).
- Produces: `IdempotencyStore::claim(scope, key, payload_hash, subject_id) -> ClaimOutcome { New, Replay { subject_id }, Conflict }`, `purge_before(cutoff) -> u64`; `MemoryIdempotencyStore`, `PgIdempotencyStore`; `MessagingService::new(..., idempotency: Arc<dyn IdempotencyStore>)`; `JOB_IDEMPOTENCY_GC = "messaging.idempotency_gc"`.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn same_key_and_payload_replays_and_different_payload_conflicts() {
    let store = Arc::new(MemoryIdempotencyStore::new());
    let a = publish_with(store.clone(), "k1", "hash-a").await.unwrap();
    let b = publish_with(store.clone(), "k1", "hash-a").await.unwrap();
    assert_eq!(a, b);
    let err = publish_with(store.clone(), "k1", "hash-b").await.unwrap_err();
    assert!(matches!(err, ApiError::Conflict(_)));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-messaging --test idempotency`
Expected: FAIL — `IdempotencyStore` missing.

- [ ] **Step 3: Implement**

Hash payloads with `sha2::Sha256` over canonical JSON (`serde_json::to_vec` of the request). `notify_user` claims before creating the inbox row; on `Replay` return the stored subject id; delete `seen_keys`. Campaigns claim with `scope = "campaign"` before creating the campaign (Task 7 consumes this). A stored `payload_hash = ''` is a legacy backfilled key: return `Replay` without comparing payloads, so an old campaign cannot be duplicated. GC job deletes rows older than 30 days.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-messaging --test idempotency`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging
git commit -m "feat(messaging): durable shared idempotency"
```

---

### Task 7: Asynchronous campaign fan-out

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/jobs.rs`, `src/publisher.rs`, `src/inbox.rs`, `src/lib.rs`
- Modify: `apps/forge-admin/server/src/host.rs`, `src/openapi/admin_crud.rs`
- Test: `crates/modules/forge-module-messaging/tests/fanout.rs`

**Interfaces:**
- Consumes: Task 5 campaign columns, recipient snapshot store, and `save_fanout_progress`; Task 6 claim; `TemplateCatalog` (Task 9) optional — pass `None` here and render `title/body` into `payload_json` directly.
- Produces: `JOB_FANOUT = "messaging.fanout"`; `FanoutJob::new(campaigns, snapshot, inbox, hub, recipients, suppressions, transports, policy, catalog: Option<Arc<dyn TemplateCatalog>>)`; `deterministic_inbox_id(campaign_id, user_id) -> String`; `InboxStore::create_if_absent(record) -> bool`; `publish_campaign` persists `req.locale` onto the campaign and returns after enqueue (status `queued`).

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn fanout_processes_every_recipient_across_chunks() {
    let h = harness_with_recipients(501).await;
    let id = h.send_campaign(req(vec![Channel::InApp])).await.unwrap();
    h.run_fanout_until_idle(&id).await;
    let camp = h.campaign(&id).await;
    assert_eq!(camp.status, "sent");
    assert_eq!(h.inbox_count(&id).await, 501);
    assert!(camp.fanout_cursor >= 501);
}

#[tokio::test]
async fn cancelled_campaign_stops_fanout() {
    let h = harness_with_recipients(600).await;
    let id = h.send_campaign(req(vec![Channel::InApp])).await.unwrap();
    h.cancel(&id).await;
    h.run_fanout_until_idle(&id).await;
    assert!(h.inbox_count(&id).await < 600);
}

#[tokio::test]
async fn replayed_chunk_does_not_duplicate_rows() {
    let h = harness_with_recipients(300).await;
    let id = h.send_campaign(req(vec![Channel::InApp, Channel::Email])).await.unwrap();
    h.fanout_chunk_at(&id, "").await;   // process the first 250
    h.fanout_chunk_at(&id, "").await;   // replay the same range
    h.run_fanout_until_idle(&id).await;
    assert_eq!(h.inbox_count(&id).await, 300);
    assert_eq!(h.delivery_count(&id).await, 300);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-messaging --test fanout`
Expected: FAIL — `JOB_FANOUT` missing.

- [ ] **Step 3: Implement**

`publish_campaign`: validate → claim → create campaign (`queued`, cursor `""`) → enqueue. Handler: load campaign, stop on cancel; if the snapshot is empty, resolve the audience once, dedupe and sort ascending (error above 50 000), and `insert_many` with `ON CONFLICT DO NOTHING`; page with `page_after(campaign_id, cursor, 250)` (keyset, no offset); per recipient insert the inbox row with `deterministic_inbox_id` via `create_if_absent`, and a `pending` delivery row via `insert_delivery_if_absent` carrying `payload_json` (Task 7 renders `title`/`body`/`link` directly and leaves the catalog `None`; Task 9 replaces this with template rendering and the per-recipient opt-out link; SMS `payload_json.sms` added in Task 15); enqueue `messaging.deliver` only for rows actually inserted; save progress; re-enqueue while rows remain; set `sent` at the end.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-messaging --test fanout`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging
git commit -m "feat(messaging): job-based campaign fanout with cursor and cancellation"
```

---

### Task 8: Deliver job, classification, redispatch

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/jobs.rs`, `src/publisher.rs`, `src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/jobs.rs`
- Test: `crates/modules/forge-module-messaging/tests/delivery_pipeline.rs`

**Interfaces:**
- Consumes: Task 5 `claim_delivery`, `list_due_pending`, `list_stalled_campaigns`; Task 4 `SendError`; Task 1 capability.
- Produces: `JOB_DELIVER = "messaging.deliver"` payload `{delivery_id}`; `JOB_REDISPATCH = "messaging.redispatch"`; `deliver_once(...) -> Result<DeliverOutcome, JobError>`; `HostSchedules::messaging()` registering `* * * * *` redispatch and `0 4 * * *` idempotency GC on scheduler roles.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn permanent_error_is_attempted_once_and_marked_failed() {
    let h = harness(Arc::new(FailEmailTransport::new(SendErrorClass::Permanent, "bad address"))).await;
    let id = h.single_email_delivery().await;
    h.run_deliver(&id).await;
    let row = h.delivery(&id).await;
    assert_eq!(row.status, "failed");
    assert_eq!(row.error_class.as_deref(), Some("permanent"));
    assert_eq!(row.attempts, 1);
}

#[tokio::test]
async fn ambiguous_outcome_is_uncertain_and_not_retried() {
    let h = harness(Arc::new(FailEmailTransport::new(SendErrorClass::UnknownOutcome, "timeout"))).await;
    let id = h.single_email_delivery().await;
    h.run_deliver(&id).await;
    assert_eq!(h.delivery(&id).await.status, "uncertain");
    assert!(h.redispatch_candidates().await.is_empty());
}

#[tokio::test]
async fn duplicate_job_does_not_send_twice() {
    let h = harness(Arc::new(CountingEmailTransport::new())).await;
    let id = h.single_email_delivery().await;
    h.run_deliver(&id).await;
    h.run_deliver(&id).await;
    assert_eq!(h.sent_count(), 1);
}

#[tokio::test]
async fn crashed_lease_becomes_uncertain_not_pending() {
    let h = harness(Arc::new(FailEmailTransport::new(SendErrorClass::Permanent, "boom"))).await;
    let id = h.single_email_delivery().await;
    h.claim_as_crashed(&id, 1_000).await;  // status=sending, lease expired
    h.run_redispatch().await;
    let row = h.delivery(&id).await;
    assert_eq!(row.status, "uncertain");
    assert_eq!(row.error_class.as_deref(), Some("unknown"));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-messaging --test delivery_pipeline`
Expected: FAIL — `FailEmailTransport::new` signature, redispatch missing.

- [ ] **Step 3: Implement**

Deliver: claim → consent re-check → send with `payload_json` → record. Return `Ok` for terminal/ambiguous outcomes, `Err` only for DB/infrastructure failures. Transient/RateLimited: `pending`, `next_attempt_at`, attempts+1; at 5 attempts → `failed`. Redispatch: due pending → enqueue with `unique_key = delivery:{id}`; expired lease → `uncertain` with `error_class = unknown` (never auto-retry a possibly-sent message); stalled campaign → enqueue `unique_key = fanout:{id}`, increment attempts, fail at 20. Register both schedules in `wiring/jobs.rs` next to `payment.recover`. Publish-time validation also rejects marketing SMS outside 08:00–21:00 Asia/Shanghai.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-messaging --test delivery_pipeline && cargo check -p forge-admin-server --all-features`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging apps/forge-admin/server/src/wiring/jobs.rs
git commit -m "feat(messaging): classified delivery attempts and redispatch sweeper"
```

### Checkpoint: after Tasks 5–8

- [ ] `cargo test -p forge-module-messaging -p forge-module-messaging-api` passes
- [ ] A 50 000-recipient campaign is enqueued in < 1s and completes via jobs in the test harness
- [ ] No `pending` row is stranded when `enqueue` fails (covered by redispatch test)
- [ ] Human review before the template phase

---

### Task 9: Template store, renderer, seeds

**Files:**
- Create: `crates/modules/forge-module-messaging/src/templates.rs`, `src/render.rs`
- Modify: `src/campaign.rs` (fragment 5), `src/jobs.rs`, `src/publisher.rs`, `src/lib.rs`
- Modify: `apps/forge-admin/server/src/host.rs`, `src/openapi/admin_crud.rs`
- Test: `crates/modules/forge-module-messaging/tests/templates.rs`

**Interfaces:**
- Consumes: `MessageTemplate`, `RenderedMessage`, `TemplateCatalog` (Task 1); fan-out `catalog` slot (Task 7).
- Produces: `TemplateStore` (`get`, `list`, `upsert`, `delete`), `PgTemplateStore`, `MemoryTemplateStore`, `TemplateService::render(...)`, `render_template(template, vars) -> Result<RenderedMessage, String>`, `seed_templates() -> Vec<MessageTemplate>`, `campaign_email_payload(campaign, catalog) -> Result<EmailMessage, ApiError>` (transactional uses `notification.generic`; marketing is completed in Task 11), fragment 5.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn renderer_escapes_html_and_rejects_unknown_placeholders() {
    let t = template("email", "Hi {{name}} · {{code}}", "<p>{{name}}</p>");
    let out = render_template(&t, &vars([("name", "<b>x</b>"), ("code", "123")])).unwrap();
    assert_eq!(out.subject.as_deref(), Some("Hi <b>x</b> · 123"));
    assert_eq!(out.html.as_deref(), Some("<p>&lt;b&gt;x&lt;/b&gt;</p>"));
    assert_eq!(out.text, "Hi <b>x</b> · 123");
}

#[test]
fn missing_variable_and_locale_fall_back_predictably() {
    let t = template("email", "Hi {{name}}", "<p>{{name}}</p>");
    assert!(render_template(&t, &vars([])).is_err());
    let store = MemoryTemplateStore::with_templates(vec![zh_generic()]);
    assert!(store.render("notification.generic", Channel::Email, MessageLocale::En, &vars([("title", "x")])).is_err());
}

#[test]
fn seeds_cover_both_sms_intents_and_both_email_templates() {
    let seeds = seed_templates();
    assert!(seeds.iter().any(|t| t.template_key == "notification.transactional"
        && t.channel == Channel::Sms && t.intent == MessageIntent::Transactional));
    assert!(seeds.iter().any(|t| t.template_key == "notification.broadcast"
        && t.channel == Channel::Sms && t.intent == MessageIntent::Marketing));
    assert_eq!(seeds.iter().filter(|t| t.channel == Channel::Email).count(), 6);
}

#[test]
fn transactional_campaign_email_uses_the_generic_template() {
    let camp = campaign(MessageCategory::Ops, MessageLocale::Zh, "维护通知", "今晚 22:00 维护");
    let mail = campaign_email_payload(&camp, &MemoryTemplateStore::seeded()).unwrap();
    assert!(mail.text.contains("今晚 22:00 维护"));
    assert!(mail.html.is_some());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-messaging --test templates`
Expected: FAIL — module missing.

- [ ] **Step 3: Implement**

Renderer: single pass over `{{name}}`, HTML-escape in `html_body` only, plain text in subject/text (strip CR/LF and control characters from the subject), unknown/missing variable → error, 64KB cap. Locale fallback exact → `zh` → error. Seeds per spec §8.1 (branded shell with inline CSS, both text and HTML for email; SMS seeds text only, transactional and marketing). `memory` store returns clones; `PgTemplateStore` uses `version` for optimistic concurrency. Wire the catalog into `MessagingService` and `FanoutJob`; `campaign_email_payload` renders `notification.generic` with `{title, body, link}` for transactional campaigns and stores the result in `payload_json` (Task 11 adds the marketing template and the per-recipient link).

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-messaging --test templates`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging
git commit -m "feat(messaging): template registry, renderer, and seeds"
```

---

### Task 10: Verification mail through the catalog and locale

**Files:**
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs` (`VerificationRequest.locale`)
- Modify: `crates/adapters/forge-messaging-smtp/src/lib.rs`
- Modify: `crates/modules/forge-module-member/src/verification_service.rs:82-161`, `src/auth.rs:169-200`
- Modify: `apps/forge-admin/server/src/host.rs`
- Test: `crates/adapters/forge-messaging-smtp/tests/verification.rs`, `crates/modules/forge-module-member/tests/verification.rs`

**Interfaces:**
- Consumes: `TemplateCatalog` (Task 9), `MessageLocale` (Task 1).
- Produces: `VerificationRequest { channel, challenge_key, destination, code, expires_in_secs, locale: MessageLocale }`; `SmtpEmailTransport::new(cfg, catalog: Arc<dyn TemplateCatalog>)`; member `send(channel, destination, client_ip, locale)`; send body `{channel, destination, locale?}` defaulting to `zh`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn verification_mail_renders_locale_html_and_text() {
    let t = smtp_with(MemoryTemplateStore::seeded());
    let req = request(MessageLocale::En, "123456");
    let rendered = String::from_utf8(t.build_verification_message(&req).unwrap().formatted()).unwrap();
    assert!(rendered.contains("Your Forge verification code"));
    assert!(rendered.contains("Content-Type: text/html"));
    assert!(rendered.contains("123456"));
}

#[test]
fn member_send_forwards_locale() {
    let member = harness();
    member.send(VerificationChannel::Email, "a@b.c", "127.0.0.1", MessageLocale::En).await.unwrap();
    assert_eq!(member.captured_locale(), MessageLocale::En);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-messaging-smtp && cargo test -p forge-module-member --test verification`
Expected: FAIL — constructor/locale arity.

- [ ] **Step 3: Implement**

SMTP adapter renders `verification.code` with vars `{code, expires_minutes}` and builds `EmailMessage { auto_submitted: true, .. }`. Member parses optional `locale` into `MessageLocale` (400 on unknown), passes it through, and defaults to `zh`. Host wiring constructs the catalog before the SMTP transport and passes the same `Arc`.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-messaging-smtp -p forge-module-member`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging-api crates/adapters/forge-messaging-smtp crates/modules/forge-module-member apps/forge-admin/server/src
git commit -m "feat(messaging): localized templated verification mail"
```

---

### Task 11: Unsubscribe signer, consent policy, email compliance

**Files:**
- Create: `crates/modules/forge-module-messaging/src/unsubscribe.rs`
- Modify: `src/publisher.rs`, `src/jobs.rs`, `src/lib.rs`
- Test: `crates/modules/forge-module-messaging/tests/unsubscribe_policy.rs`

**Interfaces:**
- Consumes: `OptoutStore` (fragment 7 table; add store in this task), `FORGE_PUBLIC_URL`, `FORGE_MESSAGING_UNSUBSCRIBE_KEY`.
- Produces: `UnsubscribeSigner::new(key: [u8;32], public_url: String)`, `sign(user_id, channel) -> String`, `verify(token) -> Result<UnsubscribeTarget, TokenError>`; `MessagingPolicy { signer: Option<Arc<UnsubscribeSigner>>, quiet_hours: QuietHours }`; `OptoutStore::{add, revoke, is_opted_out, list}`; `policy_check(delivery, now) -> Decision { Deliver, Skip(reason) }`; marketing email payload via `notification.broadcast` with `{{unsubscribe_url}}` and `List-Unsubscribe`, rendered per recipient.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn token_roundtrips_and_rejects_tampering() {
    let signer = UnsubscribeSigner::new([7u8; 32], "https://app.test".into());
    let token = signer.sign("u1", Channel::Email);
    assert_eq!(signer.verify(&token).unwrap().user_id, "u1");
    let mut bad = token.clone();
    bad.pop();
    assert!(signer.verify(&bad).is_err());
}

#[tokio::test]
async fn optout_blocks_marketing_but_not_transactional() {
    let h = harness();
    h.store.add(optout("u1", Channel::Email)).await.unwrap();
    assert_eq!(h.decide("u1", Channel::Email, MessageIntent::Marketing).await, Decision::Skip("opted_out".into()));
    assert_eq!(h.decide("u1", Channel::Email, MessageIntent::Transactional).await, Decision::Deliver);
}

#[tokio::test]
async fn marketing_sms_is_rejected_at_night() {
    let h = harness_at(hour_in_shanghai(23));
    let err = h.validate_sms_marketing().await.unwrap_err();
    assert!(err.to_string().contains("08:00-21:00"));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-messaging --test unsubscribe_policy`
Expected: FAIL — module missing.

- [ ] **Step 3: Implement**

Token payload `v1.{user_id}.{channel}` base64url + HMAC-SHA256 over `v1\0user_id\0channel\0marketing`. Verification in constant time (`subtle`). Marketing email paths render `notification.broadcast` per recipient with `{{unsubscribe_url}}`, add `List-Unsubscribe`, `List-Unsubscribe-Post`, and append a footer only when the rendered HTML/text lacks the URL. Delivery-time `policy_check` order: suppression → opt-out (marketing only) → template availability. Quiet hours: pure function `within_marketing_window(unix_secs)` using `Asia/Shanghai` (fixed +08:00 offset, no DST).

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-messaging --test unsubscribe_policy`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging
git commit -m "feat(messaging): signed unsubscribe tokens and consent policy"
```

---

### Task 12: Public unsubscribe routes and host mount

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/routes.rs`, `src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`, `src/host.rs`
- Modify: `apps/forge-admin/server/src/openapi/messaging.rs`
- Test: `crates/modules/forge-module-messaging/tests/unsubscribe_http.rs`

**Interfaces:**
- Consumes: Task 11 signer + store.
- Produces: `pub fn public_routes(state: MessagingHttpState) -> PublicRouterContribution` with `GET/POST /messaging/unsubscribe`; `MessagingHttpState { signer: Option<Arc<UnsubscribeSigner>>, .. }`; host mounts the contribution into the public router and passes `FORGE_PUBLIC_URL`.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn one_click_post_is_idempotent_and_get_renders_html() {
    let app = public_app();
    let token = app.token("u1", "email");
    let post = app.request(Method::POST, &format!("/messaging/unsubscribe?token={token}")).await;
    assert_eq!(post.status(), 200);
    let again = app.request(Method::POST, &format!("/messaging/unsubscribe?token={token}")).await;
    assert_eq!(again.status(), 200);
    assert!(app.store.is_opted_out("u1", "email").await.unwrap());
    let get = app.request(Method::GET, &format!("/messaging/unsubscribe?token={token}")).await;
    let body = get.text().await.unwrap();
    assert!(body.contains("Unsubscribed"));
    assert!(!body.contains("<script"));
}

#[tokio::test]
async fn tampered_token_is_rejected() {
    let app = public_app();
    let resp = app.request(Method::POST, "/messaging/unsubscribe?token=v1.u1.email.deadbeef").await;
    assert_eq!(resp.status(), 400);
    assert!(!app.store.is_opted_out("u1", "email").await.unwrap());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-messaging --test unsubscribe_http`
Expected: FAIL — `public_routes` missing.

- [ ] **Step 3: Implement**

Routes take `Query<{token}>`, verify, upsert opt-out, audit with `user_id`, `channel`, `source: "unsubscribe"`, and return HTML (GET) or `text/plain "ok"` (POST). Missing signer → 503 with a generic message. Mount in `route_mount.rs` next to `member_public_routes`; document both routes in the messaging OpenAPI shard as public. Host config: off loopback, when an email/SMS provider is enabled and a marketing template exists, a missing `FORGE_MESSAGING_UNSUBSCRIBE_KEY` fails startup with an actionable error; on loopback, derive an ephemeral key and log a warning.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-messaging --test unsubscribe_http && cargo check -p forge-admin-server --all-features`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging apps/forge-admin/server/src
git commit -m "feat(messaging): public one-click unsubscribe"
```

### Checkpoint: after Tasks 9–12

- [ ] Verification mail in both locales renders HTML + text
- [ ] One-click POST opts out and is idempotent; GET is a static page
- [ ] `cargo test -p forge-module-messaging -p forge-messaging-smtp -p forge-module-member` passes
- [ ] Human review before the Admin/UI phase

---

### Task 13: Admin template and opt-out API

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/routes.rs`, `src/lib.rs`
- Modify: `apps/forge-admin/server/src/openapi/messaging.rs`
- Test: `crates/modules/forge-module-messaging/tests/routes_http.rs`

**Interfaces:**
- Consumes: Task 9 store, Task 11 opt-out store, Task 1 capability.
- Produces: permissions `messaging.template.read|manage|test_send`, `messaging.optout.manage`; routes from spec §13; `TemplateIn/Out` JSON; test-send limiter (5/operator/minute, in-process).

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn template_crud_requires_permissions_and_conflicts_on_version() {
    let app = admin_app_with(&["messaging.template.read"]);
    assert_eq!(app.post("/admin/messaging/templates", body()).await.status(), 403);
    let app = admin_app_with(&["messaging.template.read", "messaging.template.manage"]);
    let created = app.post("/admin/messaging/templates", body()).await;
    assert_eq!(created.status(), 200);
    let id = created.json::<Value>()["data"]["id"].as_str().unwrap();
    app.post(&format!("/admin/messaging/templates/{id}"), body_with_version(1)).await;
    assert_eq!(app.post(&format!("/admin/messaging/templates/{id}"), body_with_version(1)).await.status(), 409);
}

#[tokio::test]
async fn test_send_bypasses_optout_but_is_rate_limited() {
    let app = admin_app_all();
    app.optout("u1").await;
    for _ in 0..5 { assert_eq!(app.test_send("u1@example.com").await.status(), 200); }
    assert_eq!(app.test_send("u1@example.com").await.status(), 429);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-messaging --test routes_http`
Expected: FAIL — routes missing.

- [ ] **Step 3: Implement**

Validate on save: html without text → 400; variables referenced but undeclared → 400; marketing email template without an `unsubscribe_url` variable → 400; marketing SMS template without a mapping or opt-out mode → 400. Audit create/update/test-send. Preview returns `{subject, text, html, sms}`. Add routes to the catalog and the OpenAPI shard.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-messaging --test routes_http`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging apps/forge-admin/server/src/openapi
git commit -m "feat(messaging): admin template and opt-out API"
```

---

### Task 14: Admin UI — capabilities, templates, labels

**Files:**
- Create: `apps/forge-admin/web/src/admin/modules/messaging/templates.tsx`, `src/admin/modules/messaging/channel-options.ts`
- Modify: `src/admin/modules/messaging/campaigns.tsx`, `deliveries.tsx`, `index.ts`, `src/core/query/keys.ts`, `src/core/platform/i18n/zh-CN.ts`, `en-US.ts`
- Modify: `apps/forge-admin/web/src/spec/*` (regenerate)
- Test: `apps/forge-admin/web/src/admin/modules/messaging/channel-options.test.ts`

**Interfaces:**
- Consumes: `GET /admin/messaging/channels`, template routes (Task 13).
- Produces: `channelOptions(caps, intent) -> {value, label, disabled, reason}[]`; template list/editor drawer with sandboxed preview iframe; campaign form locale selector (default `zh`), intent-filtered SMS template `Select` (required when SMS is checked), delivery table shows `uncertain` + error class; date labels use 已受理.

- [ ] **Step 1: Write the failing test**

```ts
import { channelOptions } from "./channel-options";
test("email is disabled with a reason when unconfigured", () => {
  const opts = channelOptions({ in_app: cap(true), email: cap(false, "SMTP is not configured"), sms: cap(false) });
  const email = opts.find((o) => o.value === "email")!;
  expect(email.disabled).toBe(true);
  expect(email.reason).toBe("SMTP is not configured");
});
```

- [ ] **Step 2: Run to verify failure**

Run: `pnpm --filter forge-admin-web test channel-options`
Expected: FAIL — module missing.

- [ ] **Step 3: Implement UI**

Capability-driven options + tooltip reason, filtered by the intent derived from the selected category; locale `Select` (`zh`/`en`); SMS template `Select` inside the campaign dialog when SMS is checked, options filtered by intent; new Templates page (list, edit form with content/SMS mapping/variables tabs, preview iframe `sandbox=""` via `srcdoc`, test-send modal); delivery status tags for `uncertain`; add query keys `messaging.templates`, `messaging.template(id)`, `messaging.optouts`; zh/en strings. Run `pnpm generate:admin-spec`.

- [ ] **Step 4: Run gates**

Run: `pnpm --filter forge-admin-web lint typecheck test build && node scripts/check-admin-frontends.mjs`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web
git commit -m "feat(admin): truthful channel options and template workbench"
```

---

### Task 15: SMS broadcast — mapping, marketing rules, capability

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/templates.rs`, `src/publisher.rs`, `src/jobs.rs`, `src/routes.rs`
- Modify: `crates/modules/forge-module-integrations/src/catalog.rs` (SMS field help: verification default template)
- Create: `crates/modules/forge-module-integrations/src/schema_v7.rs` (fragment 10 drops `forge_sms_templates`)
- Modify: `crates/modules/forge-module-integrations/src/lib.rs` (`migration_fragments`, export)
- Modify: `apps/forge-admin/web/src/admin/modules/messaging/campaigns.tsx` (SMS template select + param inputs)
- Test: `crates/modules/forge-module-messaging/tests/sms_marketing.rs`

**Interfaces:**
- Consumes: Task 4 `SmsTransport`, Task 9 templates, Task 11 policy.
- Produces: `CampaignIn { sms_template_key: Option<String>, sms_params: BTreeMap<String,String> }`; `SmsOptOut { Link { param_key }, CarrierKeyword }` on `SmsTemplateMapping`; validation (campaign SMS requires an enabled template for the derived intent + a provider mapping; marketing adds a declared opt-out mode + window); `payload_json.sms = {template_code, params, text}`; `sms.supports_transactional`/`supports_marketing` computed from the same predicates; integrations fragment 10.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn marketing_sms_needs_mapping_and_unsubscribe_param() {
    let h = harness();
    let err = h.send_sms_campaign(no_mapping()).await.unwrap_err();
    assert!(err.to_string().contains("sms template mapping"));
    let err = h.send_sms_campaign(mapping_without_opt_out()).await.unwrap_err();
    assert!(err.to_string().contains("opt_out"));
    let err = h.send_sms_campaign(link_mode_without_param()).await.unwrap_err();
    assert!(err.to_string().contains("unsubscribe_url"));
    let id = h.send_sms_campaign(valid_marketing()).await.unwrap();
    h.run_all(&id).await;
    let payload: Value = h.delivery_payload(&id).await;
    assert_eq!(payload["sms"]["template_code"], "SMS_900");
    assert_eq!(payload["sms"]["params"][0], "Forge");
}

#[tokio::test]
async fn aliyun_driver_is_used_for_campaign_sms() {
    let h = harness_with_aliyun();
    assert!(h.caps().sms.supports_marketing);
    let id = h.send_sms_campaign(valid_marketing()).await.unwrap();
    h.run_all(&id).await;
    assert_eq!(h.stub_provider_calls(), 1);
    assert_eq!(h.delivery(&id).await.status, "sent");
}

#[tokio::test]
async fn carrier_keyword_mapping_needs_no_url_param() {
    let h = harness_with_keyword_mapping();
    let id = h.send_sms_campaign(valid_marketing_keyword()).await.unwrap();
    h.run_all(&id).await;
    assert_eq!(h.delivery(&id).await.status, "sent");
    assert!(h.last_params().iter().all(|p| !p.contains("http")));
}

#[tokio::test]
async fn marketing_email_requires_a_signer() {
    let h = harness_without_unsubscribe_key();
    assert!(!h.caps().email.supports_marketing);
    assert!(h.send_email_campaign(announce()).await.unwrap_err().to_string().contains("unsubscribe"));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-messaging --test sms_marketing`
Expected: FAIL — fields missing.

- [ ] **Step 3: Implement**

Campaign request gains `sms_template_key`/`sms_params` (serde default). Validation at publish: channel sms → template exists, enabled, intent matches, `sms_mapping.provider_key` matches the active provider; marketing adds a declared `opt_out` (`Link` requires `param_key == "unsubscribe_url"`, `CarrierKeyword` needs nothing) and the window check. Fan-out renders `SmsMessage` into `payload_json.sms`, appending the signed URL only for `Link` mappings. Capability computes both intent flags from the same predicates; email marketing additionally requires the signer. Add integrations fragment 10 `DROP TABLE IF EXISTS forge_sms_templates`.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-messaging --test sms_marketing`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging crates/modules/forge-module-integrations apps/forge-admin/web
git commit -m "feat(messaging): template-based SMS broadcast with consent"
```

### Checkpoint: final

- [ ] `cargo test -p forge-module-messaging-api -p forge-module-messaging -p forge-messaging-smtp -p forge-messaging-sms -p forge-module-member -p forge-module-integrations -p forge-admin-server`
- [ ] `pnpm --filter forge-admin-web lint typecheck test build`
- [ ] `node scripts/check-admin-frontends.mjs`, `powershell -File scripts/check-standards.ps1`, `powershell -File scripts/check-dep-edges.ps1`
- [ ] Docs updated per spec §19 and `CHANGELOG.md`
- [ ] Human review of the full branch

## Execution

Tasks depend on earlier interfaces; Tasks 1–4 are contracts, 5–8 are the pipeline, 9–14 are templates/email/Admin, 15 is SMS broadcast. Do not start a phase before its checkpoint.

**Recommended:** Inline (`executing-plans`) with one fresh reviewer on the whole branch at the end — the tasks share one small surface and the checkpoints already gate the risky seams. Offer subagent-driven only if per-task independent review is desired.
