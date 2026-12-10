# SMS / Email Outbound Pipeline Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `subagent-driven-development` when it is in this session's skill catalog; otherwise use `executing-plans`. Steps use `- [ ]`.

**Goal:** One truthful outbound pipeline for email and SMS: templated content, consent policy, durable delivery records, classified outcomes, asynchronous fan-out.

**Architecture:** Contracts in `forge-module-messaging-api`; templates, idempotency, opt-outs, fan-out/deliver/redispatch jobs in `forge-module-messaging`; SMTP renders through the catalog and emits multipart mail; Aliyun/Tencent implement `SmsTransport` and are bound to the campaign slot by the integrations apply path; `wiring/messaging_runtime.rs` builds catalog/signer/policy and injects them.

**Tech Stack:** Rust (Axum, sqlx/Postgres, lettre, reqwest, forge-jobs), React 19 + TanStack Query + Ant Design, Vite.

**Spec:** `docs/superpowers/specs/2026-12-10-sms-email-outbound-design.md`

## Global Constraints

- Module / Bundle / Profile / Seam / Contribution only; no forbidden trees.
- Contributions only; CRUD surfaces are `AdminResourceSpec` + `ResourceProviderContribution`.
- Messaging fragments 1–4 immutable; add 5–8. Integrations 1–9 immutable; add 10.
- No compatibility alias, dual read, fallback driver, or duplicate source of truth.
- TanStack Query is the only page cache. No second HTTP framework or ORM.
- Never log a code, full address, secret, or unsubscribe token; mask addresses.
- `sent` means provider accepted; UI copy 已受理 / Accepted.
- Marketing SMS window 08:00–21:00 Asia/Shanghai; boundary deliveries defer.

## Review Focus

- Provider HTTP 200 with an error body → `failed`, never `sent`.
- A delivery job runs twice, or a chunk replays → no second send, no second row.
- Opted-out user receives no marketing; still receives `security`.
- Missing template/locale at send time → visible error, never empty mail.
- `+86 139-0000-0000` and legacy suppression rows still match.

## Risks

| Risk | Impact | Mitigation |
|---|---|---|
| lettre MIME/header API drift | High | Task 3 asserts the rendered body before callers exist |
| Contract cutover breaks workspace | High | Task 1 gates `cargo check --workspace --all-features` |
| Suppression dedupe on real data | High | One transaction; fixture with duplicates |
| Delivery dedupe index on legacy rows | High | Delete-newest-wins SQL before `CREATE UNIQUE INDEX` |
| 50k fan-out memory | Med | Snapshot table + keyset + 250 chunks + cap |
| Menu/permission gate | Med | Task 13 seeds nodes; checkpoint runs the gate |

## Open Questions

None. Review findings are folded into the tasks below.

---

### Task 1: Workspace contract cutover

**Files:**
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`, `tests/verification.rs`
- Modify: `crates/modules/forge-module-messaging/src/{publisher,jobs,channels,lib,routes}.rs`
- Modify: `crates/adapters/forge-messaging-smtp/src/lib.rs`, `crates/adapters/forge-messaging-sms/src/{aliyun,tencent}.rs`
- Modify: `crates/modules/forge-module-member/src/store.rs` (`LogMemberSms`), `src/verification_service.rs`
- Modify: `apps/forge-admin/server/src/{host.rs,minimal.rs,module_builds.rs,openapi/admin_crud.rs,wiring/integrations_runtime.rs}`
- Modify: `apps/forge-admin/server/tests/verification_delivery.rs`
- Test: `crates/modules/forge-module-messaging-api/tests/outbound.rs`

**Interfaces:**
- Produces: `MessageIntent`, `MessageLocale(Default=Zh)`, `normalize_address`, `SenderInfo`, `EmailMessage`, `SmsMessage { to, template_code, params: Vec<(String,String)>, text, sign_name }`, `SendError/SendErrorClass/DeliveryReceipt/SendFuture`, `EmailTransport::{sender,send}`, `SmsTransport::{sender,send_message}`, `ChannelCapability/ChannelCapabilities` (default all unconfigured), `MessagePublisher::channel_capabilities() -> MsgFuture`, `MessagingServiceDeps` (all slots optional except existing ones).
- Produces: `CampaignRequest.locale`, `NotifyRequest.locale`, `VerificationRequest.locale`.

- [ ] **Step 1: Write the failing contract test**

```rust
// tests/outbound.rs
#[test]
fn normalizes_email_and_phone() {
    assert_eq!(normalize_address(Channel::Email, " Foo@Example.COM ").unwrap(), "foo@example.com");
    assert_eq!(normalize_address(Channel::Sms, "+86 139-0000-0000").unwrap(), "+8613900000000");
    assert!(normalize_address(Channel::Sms, "+86 139 0000").is_err());
}
#[test]
fn sms_params_are_keyed() {
    let m = SmsMessage { to: "+8613900000000".into(), template_code: "SMS_1".into(),
        params: vec![("code".into(), "123456".into())], text: String::new(), sign_name: None };
    assert_eq!(m.params[0].0, "code");
}
#[test]
fn capability_default_is_honest() {
    let caps = ChannelCapabilities::default();
    assert!(caps.in_app.configured);
    assert!(!caps.email.configured);
    assert!(!caps.sms.configured);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-messaging-api --test outbound`
Expected: FAIL — types missing.

- [ ] **Step 3: Implement contracts and update every call site**

Add the types; delete the free-text trait methods and the old default `send_message`; implement `send_message` on both SMS clients and SMTP using the config default (hardening lands in Tasks 3–4). `MessagingService::new` is replaced by `MessagingServiceDeps`; add slots `idempotency`, `snapshot`, `templates`, `policy` as `Option`/`Arc` so later tasks do not churn constructors. Update `LogMemberSms`, `minimal.rs`, `admin_crud.rs`, `module_builds.rs`, `hot_swap` facades, and all test constructors. `channel_capabilities` becomes async; `NoopMessagePublisher` returns `ChannelCapabilities::default()`.

- [ ] **Step 4: Verify the whole workspace compiles and contracts pass**

Run: `cargo check --workspace --all-features && cargo test -p forge-module-messaging-api`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add -A crates apps && git commit -m "refactor(messaging): typed outbound contracts across the workspace"
```

---

### Task 2: Default transports, capability truth, redaction, test support

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{channels,publisher,routes}.rs`
- Modify: `crates/modules/forge-module-messaging/tests/{support/mod.rs (new),channel_delivery,consent,campaign_flow,routes_http}.rs`
- Test: `crates/modules/forge-module-messaging/tests/channel_delivery.rs`

**Interfaces:**
- Consumes: Task 1.
- Produces: `LogEmailTransport`/`LogSmsTransport` (`driver: "log"`, `configured: false`), `DisabledSmsTransport` (`"disabled"`), `FailEmailTransport::new(class, message)`, `mask_address(channel, address)`, `make_service(deps) -> MessagingService` test helper, `tests/support/mod.rs`.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn log_email_is_unconfigured_and_masked() {
    let svc = make_service(deps_with(Arc::new(LogEmailTransport), Arc::new(DisabledSmsTransport::default())));
    let caps = svc.channel_capabilities().await.unwrap();
    assert!(!caps.email.configured);
    assert_eq!(caps.email.driver, "log");
    assert!(!caps.email.supports_marketing);
    assert_eq!(mask_address(Channel::Email, "member@example.com"), "m***@example.com");
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test channel_delivery log_email_is_unconfigured_and_masked`
- [ ] **Step 3: Implement** `sender()` on defaults; capability from sender + (Task 11 policy → `None` now); replace `%to`/`%subject` logs with `mask_address`; create `tests/support/mod.rs` with `deps_with`, `make_service`, memory stores, and `run_deliver`/`run_fanout` shims (extended later). Update the four existing test files to the new constructor and capability shape.
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging`
- [ ] **Step 5: Commit** — `feat(messaging): truthful default transports and masked logs`

---

### Task 3: SMTP multipart + compliance headers

**Files:**
- Modify: `crates/adapters/forge-messaging-smtp/src/lib.rs`, `apps/forge-admin/server/src/wiring/integration_drivers.rs`, `crates/modules/forge-module-integrations/src/catalog.rs`
- Test: `crates/adapters/forge-messaging-smtp/tests/verification.rs`, `crates/modules/forge-module-integrations/tests/catalog_metadata.rs`

**Interfaces:**
- Produces: `SmtpConfig { from_name: Option<String>, .. }`; `SmtpEmailTransport::build_message(&EmailMessage) -> Result<Message, SendError>`; `sender()` → `"smtp"`, `configured: true`.

- [ ] **Step 1: Test**

```rust
#[test]
fn multipart_with_one_click_unsubscribe() {
    let m = EmailMessage { to: "member@example.com".into(), subject: "Code".into(),
        text: "Code 123456".into(), html: Some("<p>123456</p>".into()),
        reply_to: Some("support@example.com".into()),
        list_unsubscribe: Some(ListUnsubscribe { url: "https://app.test/u/t".into(), one_click: true }),
        auto_submitted: true, message_id: None };
    let s = String::from_utf8(transport().build_message(&m).unwrap().formatted()).unwrap();
    assert!(s.contains("multipart/alternative"));
    assert!(s.contains("List-Unsubscribe-Post: List-Unsubscribe=One-Click"));
    assert!(s.contains("From: Forge <noreply@example.com>"));
    assert!(s.contains("Message-ID: <"));
}
#[test]
fn rejects_header_injection() {
    let m = EmailMessage { subject: "a\r\nBcc: x@y.z".into(), ..base() };
    assert_eq!(transport().build_message(&m).unwrap_err().class, SendErrorClass::Permanent);
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-messaging-smtp`
- [ ] **Step 3: Implement** `MultiPart::alternative_plain_html`; `From` display name; CR/LF rejection; `.connection_timeout(..)` + `.timeout(..)` on the correct slots; `from_name` in env (`FORGE_SMTP_FROM_NAME`), row config, and catalog field.
- [ ] **Step 4: Pass** — `cargo test -p forge-messaging-smtp -p forge-module-integrations`
- [ ] **Step 5: Commit** — `feat(smtp): multipart mail, compliance headers, true timeouts`

---

### Task 4: SMS clients + host apply binding

**Files:**
- Modify: `crates/adapters/forge-messaging-sms/src/{aliyun,tencent,lib}.rs`
- Modify: `apps/forge-admin/server/src/wiring/integrations_runtime.rs`
- Test: `crates/adapters/forge-messaging-sms/tests/{aliyun_contract,tencent_contract}.rs`
- Test: `apps/forge-admin/server/tests/sms_apply.rs` (new)

**Interfaces:**
- Produces: `impl SmsTransport` for both clients (`sender()` provider key); `request_body_for(template_code, &[(String,String)])`; `classify_*(code, status: Option<u16>, wrote_request: bool) -> SendError`; integrations apply sets `self.sms.replace(driver.clone())` for both providers (deleting `DisabledSmsTransport` on apply).

- [ ] **Step 1: Test**

```rust
#[test]
fn keyed_params_reach_aliyun() {
    let body = aliyun_client().request_body_for("SMS_900", &[("code".into(), "654321".into())]).unwrap();
    let s = String::from_utf8(body).unwrap();
    assert!(s.contains("\"TemplateCode\":\"SMS_900\""));
    assert!(s.contains("\"code\":\"654321\""));
}
#[test]
fn classification_precedence() {
    assert_eq!(classify_aliyun("isv.BUSINESS_LIMIT_CONTROL", Some(200), true).class, SendErrorClass::RateLimited);
    assert_eq!(classify_tencent("", Some(502), true).class, SendErrorClass::Transient);
    assert_eq!(classify_tencent("", None, false).class, SendErrorClass::Transient);
    assert_eq!(classify_tencent("", None, true).class, SendErrorClass::UnknownOutcome);
}
#[tokio::test] // apps/forge-admin/server/tests/sms_apply.rs
async fn applying_aliyun_enables_campaign_sms() {
    let h = harness(); h.apply_aliyun_row().await.unwrap();
    let caps = h.capabilities().await.unwrap();
    assert!(caps.sms.configured);
    assert_eq!(caps.sms.driver, "aliyun_sms");
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-messaging-sms && cargo test -p forge-admin-server --test sms_apply`
- [ ] **Step 3: Implement** clients; map `SendError` ↔ `VerificationDeliveryError`; update `integrations_runtime.rs` apply branch for both providers; keep `host.rs` default `DisabledSmsTransport`.
- [ ] **Step 4: Pass** — same commands
- [ ] **Step 5: Commit** — `feat(sms): provider transports and host apply binding`

### Checkpoint: after Tasks 1–4

- [ ] `cargo check --workspace --all-features`
- [ ] `cargo test -p forge-module-messaging-api -p forge-module-messaging -p forge-messaging-smtp -p forge-messaging-sms -p forge-module-integrations`
- [ ] `cargo test -p forge-admin-server --test sms_apply`
- [ ] Human review before the pipeline phase

---

### Task 5: Schema + store APIs (fragments 5–7)

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{campaign,suppress,idempotency(new),lib}.rs`
- Test: `crates/modules/forge-module-messaging/tests/store_pipeline.rs`

**Interfaces:**
- Produces: `DeliveryRecord { payload_json (serde skip), provider, provider_message_id, error_class, next_attempt_at, lease_until, .. }`; `DeliveryStats.uncertain`; `CampaignRecord { locale, fanout_cursor: Option<String>, snapshot_frozen, fanout_attempts, fanout_updated_at }`; `RecipientSnapshotStore::{insert_many, page_after, is_empty}`; `CampaignStore::{claim_delivery, insert_delivery_if_absent, finish_delivery, defer_delivery, reset_expired_leases, list_due_pending, list_stalled_campaigns, save_fanout_progress, claim_retryable_delivery}`; `InboxStore::create_if_absent`; `SuppressionRecord.source`.

- [ ] **Step 1: Test**

```rust
#[tokio::test]
async fn claim_then_crash_becomes_uncertain() {
    let st = MemoryCampaignStore::new();
    st.insert_delivery_if_absent(pending("d1")).await.unwrap();
    assert!(!st.insert_delivery_if_absent(pending("d1")).await.unwrap());
    assert!(st.claim_delivery("d1", 100, 120).await.unwrap());
    assert!(!st.claim_delivery("d1", 101, 120).await.unwrap());
    assert_eq!(st.reset_expired_leases(1_000).await.unwrap(), 1);
    let row = st.get_delivery("d1").await.unwrap().unwrap();
    assert_eq!(row.status, "uncertain");
    assert_eq!(row.error_class.as_deref(), Some("unknown"));
}
#[tokio::test]
async fn due_rows_ignore_terminal_statuses() {
    let st = MemoryCampaignStore::new();
    st.insert_delivery_if_absent(sent("d1")).await.unwrap();
    assert!(st.list_due_pending(10_000, 10).await.unwrap().is_empty());
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test store_pipeline`
- [ ] **Step 3: Implement** fragments 5 (dedupe deliveries → unique index → columns → campaign columns → snapshot table → stats), 6 (idempotency, optouts, suppression source, dedupe/normalize), 7 (legacy key backfill). PG `insert_delivery_if_absent` uses `ON CONFLICT DO NOTHING` (`rows_affected()`); `reset_expired_leases` sets `uncertain/unknown`; `list_due_pending` = `status='pending' AND attempts<5 AND (next_attempt_at IS NULL OR next_attempt_at<=now)`.
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging --test store_pipeline --features postgres`
- [ ] **Step 5: Commit** — `feat(messaging): delivery state machine and durable stores`

---

### Task 6: Idempotency claim/commit/release

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{idempotency,publisher,lib}.rs`, `Cargo.toml` (add `sha2 = "0.10"`)
- Modify: `crates/modules/forge-module-messaging/tests/{idempotency(new),support/mod.rs}`
- Test: `crates/modules/forge-module-messaging/tests/idempotency.rs`

**Interfaces:**
- Produces: `ClaimOutcome { New, Replay { subject_id }, InProgress, Conflict }`; `IdempotencyStore::{claim, commit, release, purge_before}`; `JOB_IDEMPOTENCY_GC = "messaging.idempotency_gc"`; scopes `"notify"` / `"campaign"`.

- [ ] **Step 1: Test**

```rust
#[tokio::test]
async fn claim_commit_replay_conflict_and_release() {
    let st = Arc::new(MemoryIdempotencyStore::new());
    assert!(matches!(st.claim("notify", "k", "h").await.unwrap(), ClaimOutcome::New));
    assert!(matches!(st.claim("notify", "k", "h").await.unwrap(), ClaimOutcome::InProgress));
    st.commit("notify", "k", "subj-1").await.unwrap();
    assert!(matches!(st.claim("notify", "k", "h").await.unwrap(), ClaimOutcome::Replay { subject_id } if subject_id == "subj-1"));
    assert!(matches!(st.claim("notify", "k", "other").await.unwrap(), ClaimOutcome::Conflict));
    st.release("notify", "k").await.unwrap();
    assert!(matches!(st.claim("notify", "k", "h").await.unwrap(), ClaimOutcome::New));
}
#[tokio::test]
async fn failed_work_releases_the_key() {
    let h = harness_failing_inbox();
    let err = h.notify("k", "u1").await.unwrap_err();
    assert!(err.to_string().contains("boom"));
    assert!(matches!(h.store.claim("notify", "k", "h").await.unwrap(), ClaimOutcome::New));
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test idempotency`
- [ ] **Step 3: Implement** protocol; `notify_user` generates the inbox id first, claims, inserts, commits, and `release`s on any error; delete `seen_keys` and the `idempotent:{key}` string. Backfilled rows (`payload_hash=''`) replay without comparison.
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging --test idempotency`
- [ ] **Step 5: Commit** — `feat(messaging): claim-commit idempotency`

---

### Task 7: Asynchronous fan-out

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{jobs,publisher,inbox,lib}.rs`
- Modify: `apps/forge-admin/server/src/{host.rs,openapi/admin_crud.rs}`
- Modify: `crates/modules/forge-module-messaging/tests/{fanout(new),support/mod.rs}`
- Test: `crates/modules/forge-module-messaging/tests/fanout.rs`

**Interfaces:**
- Produces: `JOB_FANOUT = "messaging.fanout"`; `FanoutJob`; `deterministic_inbox_id`; `publish_campaign` returns after enqueue.

- [ ] **Step 1: Test**

```rust
#[tokio::test]
async fn fanout_is_keyset_paged_and_idempotent() {
    let h = harness_with_recipients(501).await;
    let id = h.send_campaign(channels([Channel::InApp, Channel::Email])).await.unwrap();
    h.run_fanout_until_idle(&id).await;
    assert_eq!(h.campaign(&id).await.status, "sent");
    assert_eq!(h.campaign(&id).await.fanout_cursor.as_deref(), Some("u501"));
    assert_eq!(h.inbox_count(&id).await, 501);
    assert_eq!(h.delivery_count(&id).await, 501);
    h.fanout_chunk_at(&id, "").await;          // replay first chunk
    assert_eq!(h.delivery_count(&id).await, 501);
    assert_eq!(h.hub_events(&id).await, 501);
}
#[tokio::test]
async fn cancelled_campaign_stops() {
    let h = harness_with_recipients(600).await;
    let id = h.send_campaign(channels([Channel::InApp])).await.unwrap();
    h.cancel(&id).await; h.run_fanout_until_idle(&id).await;
    assert!(h.inbox_count(&id).await < 600);
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test fanout`
- [ ] **Step 3: Implement** publish: validate (incl. capability + marketing window) → claim → create → enqueue. Handler: snapshot if `!snapshot_frozen` (dedupe/sort/cap 50 000) → keyset `page_after` → `create_if_absent` inbox + `insert_delivery_if_absent` + enqueue only inserted + hub only on insert → save cursor → re-enqueue → `sent`.
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging --test fanout`
- [ ] **Step 5: Commit** — `feat(messaging): snapshot-based async fanout`

---

### Task 8: Deliver, redispatch, retry

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{jobs,publisher,lib}.rs`
- Modify: `apps/forge-admin/server/src/wiring/jobs.rs`
- Modify: `crates/modules/forge-module-messaging/tests/{delivery_pipeline(new),support/mod.rs}`
- Test: `crates/modules/forge-module-messaging/tests/delivery_pipeline.rs`

**Interfaces:**
- Produces: `JOB_DELIVER = "messaging.deliver"` (definition `retryable(false).max_attempts(1)`), `JOB_REDISPATCH = "messaging.redispatch"`, `ScheduleSpec` ids `messaging.redispatch.every-minute`, `messaging.idempotency_gc.daily`; `deliver_once`; `retry_deliveries` handles `failed` + `uncertain` and resets attempts.

- [ ] **Step 1: Test**

```rust
#[tokio::test]
async fn permanent_once_transient_defers_rate_limit_defers() {
    let h = harness(FailEmailTransport::new(SendErrorClass::Permanent, "bad"));
    let id = h.delivery().await; h.run_deliver(&id).await;
    assert_eq!(h.row(&id).await.status, "failed");
    assert_eq!(h.row(&id).await.attempts, 1);

    let h = harness(FailEmailTransport::new(SendErrorClass::Transient, "5xx"));
    let id = h.delivery().await; h.run_deliver(&id).await;
    let r = h.row(&id).await;
    assert_eq!(r.status, "pending");
    assert!(r.next_attempt_at.unwrap() >= h.now() + 1);

    let h = harness(FailEmailTransport::rate_limited(30));
    let id = h.delivery().await; h.run_deliver(&id).await;
    assert!(h.row(&id).await.next_attempt_at.unwrap() >= h.now() + 30);
}
#[tokio::test]
async fn unconfigured_email_fails_disabled() {
    let h = harness(LogEmailTransport);
    let id = h.delivery().await; h.run_deliver(&id).await;
    let r = h.row(&id).await;
    assert_eq!(r.status, "failed");
    assert_eq!(r.error_class.as_deref(), Some("disabled"));
}
#[tokio::test]
async fn duplicate_job_and_crashed_lease() {
    let h = harness(CountingEmailTransport::new());
    let id = h.delivery().await; h.run_deliver(&id).await; h.run_deliver(&id).await;
    assert_eq!(h.sent_count(), 1);
    let id2 = h.claimed_then_crashed().await; h.run_redispatch().await;
    assert_eq!(h.row(&id2).await.status, "uncertain");
}
#[tokio::test]
async fn manual_retry_resets_uncertain() {
    let h = harness(FailEmailTransport::new(SendErrorClass::UnknownOutcome, "timeout"));
    let id = h.delivery().await; h.run_deliver(&id).await;
    h.retry(&id).await.unwrap();
    assert_eq!(h.row(&id).await.status, "pending");
    assert_eq!(h.row(&id).await.attempts, 0);
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test delivery_pipeline`
- [ ] **Step 3: Implement** deliver using claim/finish/defer; configured check; consent re-check; redispatch (due, expired lease → uncertain, stalled campaigns); retry paths incl. `uncertain` and `DeliveryStats.uncertain`; register schedules as `ScheduleSpec` rows (idempotent insert, `payment.recover` pattern).
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging --test delivery_pipeline && cargo check -p forge-admin-server --all-features`
- [ ] **Step 5: Commit** — `feat(messaging): classified delivery, redispatch, retry`

### Checkpoint: after Tasks 5–8

- [ ] `cargo test -p forge-module-messaging -p forge-module-messaging-api`
- [ ] Replay/duplicate/lease tests green; no stranded pending
- [ ] Human review before templates

---

### Task 9: Templates, renderer, campaign email

**Files:**
- Create: `crates/modules/forge-module-messaging/src/{templates,render}.rs`
- Modify: `src/{campaign,jobs,publisher,lib}.rs`, `Cargo.toml` (none expected)
- Modify: `apps/forge-admin/server/src/wiring/messaging_runtime.rs` (new: catalog only)
- Test: `crates/modules/forge-module-messaging/tests/templates.rs`

**Interfaces:**
- Produces: `TemplateStore::{get,list,upsert,delete}`, `PgTemplateStore`, `MemoryTemplateStore`, `render_template`, `seed_templates`, `TemplateService`, `campaign_email_payload(campaign, catalog) -> Result<RenderedMessage, ApiError>` (fan-out fills `to`), fragment 8.

- [ ] **Step 1: Test**

```rust
#[test]
fn subject_is_plain_html_is_escaped() {
    let t = template("email", "Hi {{name}}", "<p>{{name}}</p>");
    let out = render_template(&t, &vars([("name", "<b>x</b>")])).unwrap();
    assert_eq!(out.subject.as_deref(), Some("Hi <b>x</b>"));
    assert_eq!(out.html.as_deref(), Some("<p>&lt;b&gt;x&lt;/b&gt;</p>"));
}
#[test]
fn missing_and_oversize_fail() {
    let t = template("email", "Hi {{name}}", "<p>{{name}}</p>");
    assert!(render_template(&t, &vars([])).is_err());
    assert!(render_template(&t, &vars([("name", &"x".repeat(70_000))])).is_err());
}
#[test]
fn seeds_cover_intents() {
    let s = seed_templates();
    assert_eq!(s.iter().filter(|t| t.channel == Channel::Email).count(), 6);
    assert!(s.iter().any(|t| t.channel == Channel::Sms && t.intent == MessageIntent::Marketing));
}
#[test]
fn transactional_campaign_email_renders() {
    let c = campaign(MessageCategory::Ops, "维护通知", "今晚 22:00 维护");
    let r = campaign_email_payload(&c, &MemoryTemplateStore::seeded()).unwrap();
    assert!(r.text.contains("今晚 22:00 维护"));
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test templates`
- [ ] **Step 3: Implement** renderer (subject strip CR/LF, HTML escape only, unknown/missing var error, 64KB); seeds; fragment 8; wire catalog into `MessagingServiceDeps` and fan-out; transactional campaigns render `notification.generic`; marketing completes in Task 11.
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging --test templates`
- [ ] **Step 5: Commit** — `feat(messaging): template registry and campaign email`

---

### Task 10: Verification mail locale

**Files:**
- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`, `crates/adapters/forge-messaging-smtp/src/lib.rs`
- Modify: `crates/modules/forge-module-member/src/{verification_service,auth}.rs`
- Modify: `apps/forge-admin/server/src/wiring/{integrations_runtime,verification_delivery}.rs`
- Test: `crates/adapters/forge-messaging-smtp/tests/verification.rs`, `crates/modules/forge-module-member/tests/verification.rs`

**Interfaces:**
- Produces: `VerificationRequest.locale`; `SmtpEmailTransport::new(cfg, Arc<dyn TemplateCatalog>)`; member `send(..., locale)`; body `{channel, destination, locale?}`.

- [ ] **Step 1: Test**

```rust
#[test]
fn verification_mail_is_localized_html_text() {
    let t = smtp_with(MemoryTemplateStore::seeded());
    let s = String::from_utf8(t.build_verification_message(&req(MessageLocale::En, "123456")).unwrap().formatted()).unwrap();
    assert!(s.contains("Your Forge verification code"));
    assert!(s.contains("text/html"));
}
#[test]
fn member_forwards_locale() { /* captured_locale == En */ }
```

- [ ] **Step 2: Fail** — `cargo test -p forge-messaging-smtp && cargo test -p forge-module-member --test verification`
- [ ] **Step 3: Implement** catalog rendering of `verification.code`; locale parse (400 unknown); default `zh`; wire catalog through `messaging_runtime.rs`.
- [ ] **Step 4: Pass** — same commands
- [ ] **Step 5: Commit** — `feat(messaging): localized templated verification mail`

---

### Task 11: Signer, consent policy, quiet-hour defer

**Files:**
- Create: `crates/modules/forge-module-messaging/src/unsubscribe.rs`
- Modify: `src/{publisher,jobs,lib}.rs`, `Cargo.toml` (`hmac = "0.12"`, `base64 = "0.22"`)
- Modify: `apps/forge-admin/server/src/wiring/messaging_runtime.rs` (signer + policy), `src/config.rs`
- Test: `crates/modules/forge-module-messaging/tests/unsubscribe_policy.rs`

**Interfaces:**
- Produces: `UnsubscribeSigner::new(key, public_url)`, `sign`, `verify`; `MessagingPolicy { signer: Option<Arc<UnsubscribeSigner>>, .. }`; `OptoutStore`; `policy_check(channel, user_id, address, intent, now) -> Decision { Deliver, Defer(next), Skip(reason) }`.

- [ ] **Step 1: Test**

```rust
#[test]
fn token_roundtrip_and_forgery() {
    let s = UnsubscribeSigner::new([7u8;32], "https://app.test".into());
    let t = s.sign("u1", Channel::Email);
    assert_eq!(s.verify(&t).unwrap().user_id, "u1");
    let mut forged = t.clone(); forged.pop(); assert!(s.verify(&forged).is_err());
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b"v1.u1.email.deadbeef");
    assert!(s.verify(&decoded).is_err());
}
#[tokio::test]
async fn optout_blocks_marketing_only_and_window_defers() {
    let h = harness();
    h.optout("u1", Channel::Email).await;
    assert!(matches!(h.decide("u1", Channel::Email, MessageIntent::Marketing).await, Decision::Skip(_)));
    assert!(matches!(h.decide("u1", Channel::Email, MessageIntent::Transactional).await, Decision::Deliver));
    let h = harness_at(23);
    assert!(matches!(h.decide("u1", Channel::Sms, MessageIntent::Marketing).await, Decision::Defer(_)));
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test unsubscribe_policy`
- [ ] **Step 3: Implement** HMAC (`Hmac::verify_slice`, no `subtle`), base64url, per-recipient link + footer + headers for marketing email, opt-out store, policy. Marketing SMS `Link`/`CarrierKeyword`. Config: off loopback, missing key **or** `FORGE_PUBLIC_URL` fails startup with one message; loopback ephemeral + warning.
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging --test unsubscribe_policy && cargo test -p forge-admin-server --lib`
- [ ] **Step 5: Commit** — `feat(messaging): signed opt-out and consent policy`

---

### Task 12: Public unsubscribe routes

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{routes,lib}.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`, `src/host.rs`
- Modify: `apps/forge-admin/server/src/openapi/ops/messaging.rs`
- Test: `crates/modules/forge-module-messaging/tests/unsubscribe_http.rs`

**Interfaces:**
- Produces: `public_routes(state) -> PublicRouterContribution`; GET renders a POST form and writes nothing; POST writes; missing signer → 503.

- [ ] **Step 1: Test**

```rust
#[tokio::test]
async fn get_never_writes_post_is_idempotent() {
    let app = public_app(); let t = app.token("u1", "email");
    let g = app.get(&format!("/messaging/unsubscribe?token={t}")).await;
    assert!(g.text().await.unwrap().contains("<form"));
    assert!(!app.opted_out("u1").await);
    assert_eq!(app.post(&format!("/messaging/unsubscribe?token={t}")).await.status(), 200);
    assert_eq!(app.post(&format!("/messaging/unsubscribe?token={t}")).await.status(), 200);
    assert!(app.opted_out("u1").await);
}
#[tokio::test]
async fn forged_mac_is_rejected() { /* 400, no write */ }
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test unsubscribe_http`
- [ ] **Step 3: Implement** GET page (inline CSS, no JS) + POST; audit without token; mount publicly; document in `openapi/ops/messaging.rs`.
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging --test unsubscribe_http && cargo check -p forge-admin-server --all-features`
- [ ] **Step 5: Commit** — `feat(messaging): public unsubscribe without prefetch writes`

---

### Task 13: Template Admin resource + preview/test-send

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{lib,routes}.rs`
- Modify: `apps/forge-admin/server/src/{host.rs,wiring/modules.rs}`, `src/openapi/ops/messaging.rs`
- Test: `crates/modules/forge-module-messaging/tests/routes_http.rs`; run (do not edit) `apps/forge-admin/server/tests/rbac_menu_coverage.rs`

**Interfaces:**
- Produces: `AdminResourceSpec` `messaging.templates` with `version_field("version")`, `capability_audit`, JSON fields; `ResourceProviderContribution` via `TableResourceProvider`; permissions `messaging.template.read/manage/test_send`, `messaging.optout.manage`; menu seed `ops.messaging.templates` with buttons; preview/test-send routes.

- [ ] **Step 1: Test**

```rust
#[tokio::test]
async fn template_crud_is_audited_and_versioned() {
    let app = admin_app();
    let created = app.resource_create("messaging.templates", json!({...})).await;
    let id = created.id();
    assert_eq!(app.resource_update("messaging.templates", &id, 1).await.status(), 200);
    assert_eq!(app.resource_update("messaging.templates", &id, 1).await.status(), 409);
    assert!(app.audit_contains("messaging.templates").await);
}
#[tokio::test]
async fn preview_and_test_send_are_gated() { /* 403 without perms; 429 after 5/min */ }
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test routes_http && cargo test -p forge-admin-server --test rbac_menu_coverage`
- [ ] **Step 3: Implement** resource spec/provider; menu + button seeds for every new permission; preview/test-send; validation (html without text, undeclared variable, marketing email without `unsubscribe_url`, marketing SMS without mapping/opt_out).
- [ ] **Step 4: Pass** — same commands
- [ ] **Step 5: Commit** — `feat(messaging): template admin resource and test send`

---

### Task 14: Admin UI

**Files:**
- Create: `apps/forge-admin/web/src/admin/modules/messaging/{templates.tsx,channel-options.ts}`, `apps/forge-admin/web/tests/messaging/channel-options.test.ts`
- Modify: `campaigns.tsx`, `deliveries.tsx`, `index.ts`, `src/pages/messaging.tsx`, `src/registry.tsx` (generated), `src/shell/page-archetypes.ts`, `src/core/query/keys.ts`, `src/core/http/admin-api.ts`, `src/core/platform/i18n/{zh-CN,en-US}.ts`, `scripts/check-admin-frontends.mjs` (page prefix)
- Test: `apps/forge-admin/web/tests/messaging/channel-options.test.ts`

**Interfaces:**
- Produces: `channelOptions(caps, intent)`; templates page; locale select; SMS template select filtered by intent; `uncertain` badge; updated `messagingChannels()` type.

- [ ] **Step 1: Test** (under `web/tests/` — vitest only includes `tests/**`)

```ts
import { channelOptions } from "../../src/admin/modules/messaging/channel-options";
test("unconfigured email is disabled with reason", () => {
  const o = channelOptions({ in_app: cap(true), email: cap(false, "SMTP is not configured"), sms: cap(false) }, "transactional");
  expect(o.find((x) => x.value === "email")).toMatchObject({ disabled: true, reason: "SMTP is not configured" });
});
test("marketing-only sms template hides transactional sms", () => { /* supports_marketing only */ });
```

- [ ] **Step 2: Fail** — `pnpm --filter forge-admin-web run test messaging`
- [ ] **Step 3: Implement** UI + query keys + admin-api type + archetype/prefix entries + i18n; run `pnpm generate:admin-spec`.
- [ ] **Step 4: Gates** — chained scripts: `pnpm --filter forge-admin-web run lint && pnpm --filter forge-admin-web run typecheck && pnpm --filter forge-admin-web run test && pnpm --filter forge-admin-web run build` and `node scripts/check-admin-frontends.mjs`.
- [ ] **Step 5: Commit** — `feat(admin): truthful channels and template workbench`

---

### Task 15: SMS broadcast mapping + cleanup

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{templates,publisher,jobs,routes}.rs`
- Create: `crates/modules/forge-module-integrations/src/schema_v7.rs`; modify `src/lib.rs`, `src/catalog.rs`
- Modify: `apps/forge-admin/web/src/admin/modules/messaging/campaigns.tsx`
- Test: `crates/modules/forge-module-messaging/tests/sms_marketing.rs`

**Interfaces:**
- Produces: campaign `sms_template_key`/`sms_params`; `SmsOptOut` validation; per-recipient link param; `sms.supports_*`; integrations fragment 10 drops `forge_sms_templates`.

- [ ] **Step 1: Test**

```rust
#[tokio::test]
async fn marketing_sms_requires_mapping_and_optout_mode() {
    let h = harness();
    assert!(h.send_sms(no_mapping()).await.unwrap_err().to_string().contains("mapping"));
    assert!(h.send_sms(no_opt_out()).await.unwrap_err().to_string().contains("opt_out"));
    let id = h.send_sms(valid_keyword()).await.unwrap(); h.run_all(&id).await;
    assert_eq!(h.row_by_campaign(&id).await.status, "sent");
    assert!(h.last_params().iter().all(|(_, v)| !v.contains("http")));
}
#[tokio::test]
async fn link_mode_injects_per_recipient_url() {
    let h = harness(); let id = h.send_sms(valid_link()).await.unwrap();
    h.run_all(&id).await;
    let tokens: Vec<String> = h.payloads(&id).await.into_iter().map(|p| p["sms"]["params"][0].clone()).collect();
    assert_eq!(tokens.len(), tokens.iter().collect::<std::collections::HashSet<_>>().len());
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test sms_marketing`
- [ ] **Step 3: Implement** validation, payload, per-recipient link, capability; integrations drop fragment 10; update SMS catalog help text.
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging --test sms_marketing -p forge-module-integrations`
- [ ] **Step 5: Commit** — `feat(messaging): template-driven SMS broadcast`

### Checkpoint: final

- [ ] `cargo check --workspace --all-features`
- [ ] `cargo test -p forge-module-messaging-api -p forge-module-messaging -p forge-messaging-smtp -p forge-messaging-sms -p forge-module-member -p forge-module-integrations -p forge-admin-server`
- [ ] `pnpm --filter forge-admin-web run lint && … typecheck && … test && … build`
- [ ] `node scripts/check-admin-frontends.mjs`, `powershell -File scripts/check-standards.ps1`, `powershell -File scripts/check-dep-edges.ps1`
- [ ] Docs per spec §19, `CHANGELOG.md`
- [ ] Human review

## Execution

Tasks 1–4 are the contract/adapters phase, 5–8 the pipeline, 9–14 templates/email/Admin, 15 SMS broadcast. Do not cross a checkpoint.

**Recommended:** Inline (`executing-plans`) plus one fresh reviewer on the whole branch. `subagent-driven-development` is not in this session's catalog, so per-task subagent review is not offered.
