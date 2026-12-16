> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# SMS / Email Outbound Pipeline Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `subagent-driven-development` when it is in this session's skill catalog; otherwise use `executing-plans`. Steps use `- [ ]`.

**Goal:** One truthful outbound pipeline for email and SMS: templated content, consent policy, durable delivery records, classified outcomes, asynchronous fan-out.

**Architecture:** Contracts in `forge-module-messaging-api`; templates, idempotency, opt-outs, fan-out/deliver/redispatch jobs in `forge-module-messaging`; SMTP renders through the catalog and emits multipart mail; Aliyun/Tencent implement `SmsTransport` and are bound to the campaign slot by the integrations apply path; `wiring/messaging_runtime.rs` builds catalog/signer/policy and injects them.

**Tech Stack:** Rust (Axum, sqlx/Postgres, lettre, reqwest, forge-jobs), React 19 + TanStack Query + Ant Design, Vite.

**Spec:** `docs/superpowers/specs/2026-12-10-sms-email-outbound-design.md`

**Revised:** 2026-12-11 — progress vs HEAD, Task 7/9 boundary, Task 14 `src/modules` paths, Task 16 docs/observability, HMAC wording.

## Global Constraints

- Module / Bundle / Profile / Seam / Contribution only; no forbidden trees.
- Contributions only; CRUD surfaces are `AdminResourceSpec` + `ResourceProviderContribution`.
- Frontend pages live under `apps/forge-admin/web/src/modules/**` with `meta.ts`; never revive `src/admin/`, `src/pages/`, or extra `web-*` shells.
- Messaging fragments 1–4 immutable; add 5–8. Integrations 1–9 immutable; add 10.
- No compatibility alias, dual read, fallback driver, or duplicate source of truth.
- TanStack Query is the only page cache. No second HTTP framework or ORM.
- Never log a code, full address, secret, or unsubscribe token; mask addresses.
- `sent` means provider accepted; UI copy 已受理 / Accepted.
- Marketing SMS window 08:00–21:00 Asia/Shanghai; boundary deliveries defer.
- `payload_json` is internal only: `#[serde(skip_serializing)]` on `DeliveryRecord`; CSV export lists explicit columns and never includes payload or tokens.

## Review Focus

- Provider HTTP 200 with an error body → `failed`, never `sent`.
- A delivery job runs twice, or a chunk replays → no second send, no second row.
- Opted-out user receives no marketing; still receives `security`.
- Missing template/locale at send time → visible error, never empty mail.
- `+86 139-0000-0000` and legacy suppression rows still match.
- Publish HTTP returns after enqueue (before 50k fan-out completes).

## Risks

| Risk | Impact | Mitigation |
|---|---|---|
| lettre MIME/header API drift | High | Task 3 (done) asserts the rendered body |
| Contract cutover breaks workspace | High | Task 1 (done) gated `cargo check --workspace --all-features` |
| Suppression dedupe on real data | High | One transaction; fixture with duplicates (Task 5) |
| Delivery dedupe index on legacy rows | High | Delete-newest-wins SQL before `CREATE UNIQUE INDEX` (Task 5) |
| 50k fan-out memory | Med | Snapshot table + keyset + 250 chunks + cap (Task 7) |
| Menu/permission gate | Med | Task 13 seeds nodes; checkpoint runs the gate |
| Frontend path regression | High | Task 14 only under `src/modules/ops/messaging/` |
| Agent redoes Tasks 1–4 | Med | Progress table below; start at Task 5 residual / Task 5 |

## Progress vs HEAD (2026-12-11)

| Task | Status | Notes |
|---|---|---|
| 1 Contract cutover | **Done** (residual) | Types, traits, locales, async capabilities exist. Residual: add optional `MessagingServiceDeps` slots `idempotency` / `snapshot` / `templates` / `policy` when first needed (Tasks 5–9), not a re-cutover. |
| 2 Default transports / mask / test support | **Done** | `Log*` / `Disabled*` / `mask_address` / `tests/support` present. |
| 3 SMTP multipart + headers | **Done** | `build_message`, List-Unsubscribe, timeouts, `from_name`. |
| 4 SMS clients + apply binding | **Done** | `classify_*`, `request_body_for`, `sms_apply` tests green. |
| 5–16 | **Not started** | Pipeline, templates, policy, Admin UI, docs. |

**Start execution at Task 5.** Do not re-implement Tasks 1–4 unless a residual check fails.

## Open Questions

Resolved by this revision:

- Frontend paths → `apps/forge-admin/web/src/modules/ops/messaging/**` (+ `meta.ts`); forbidden trees stay forbidden.
- Tasks 1–4 → treat as done; only wire residual deps slots as later tasks need them.
- HMAC verify → use `hmac::Mac::verify_slice` (constant-time via the crate); do not hand-compare MAC bytes; no extra direct `subtle` dependency required.

---

### Task 1: Workspace contract cutover — DONE

**Status:** Complete on HEAD. Keep this section as historical context only.

**Evidence:** `forge-module-messaging-api` exports `MessageIntent` / `MessageLocale` / `normalize_address` / `EmailMessage` / `SmsMessage` / `SendError*` / `TemplateCatalog` / `ChannelCapabilities`; `tests/outbound.rs` exists; call sites updated.

**Residual (do in the first later task that needs it, not here):** extend `MessagingServiceDeps` with `Option`/`Arc` slots for `idempotency`, `snapshot`, `templates`, `policy` so constructors do not churn.

- [x] Contract tests and workspace compile
- [x] Commit (already on tree)

---

### Task 2: Default transports, capability truth, redaction, test support — DONE

**Status:** Complete on HEAD (`channels.rs`, `mask_address`, `tests/support/mod.rs`, capability tests).

- [x] Log/disabled transports report `configured: false`
- [x] Masked address logging
- [x] Test helpers

---

### Task 3: SMTP multipart + compliance headers — DONE

**Status:** Complete on HEAD (`forge-messaging-smtp` `build_message` + verification tests).

- [x] Multipart + List-Unsubscribe + Message-ID + CR/LF rejection + timeouts + `from_name`

---

### Task 4: SMS clients + host apply binding — DONE

**Status:** Complete on HEAD (`classify_*`, apply binds campaign SMS slot, `sms_apply` tests).

- [x] Aliyun/Tencent `SmsTransport` + host apply binding

### Checkpoint: after Tasks 1–4 — PASSED (assume on HEAD)

Re-run only if residuals touched contracts/adapters:

- [x] `cargo check --workspace --all-features` (as of cutover)
- [x] Adapter/messaging-api tests
- [ ] Re-confirm before Task 5 if the branch diverged: `cargo test -p forge-admin-server --test sms_apply`

---

### Task 5: Schema + store APIs (fragments 5–7)

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{campaign,suppress,idempotency(new),lib,routes}.rs`
- Modify: `crates/modules/forge-module-messaging/src/publisher.rs` (add deps slots if missing)
- Test: `crates/modules/forge-module-messaging/tests/store_pipeline.rs`
- Extend: existing CSV tests in `tests/inbox_ops.rs` (or `routes_http`) so export columns stay explicit and never include `payload_json`

**Interfaces:**
- Produces: `DeliveryRecord { payload_json (serde skip), provider, provider_message_id, error_class, next_attempt_at, lease_until, .. }`; `DeliveryStats.uncertain`; `CampaignRecord { locale, fanout_cursor: Option<String>, snapshot_frozen, fanout_attempts, fanout_updated_at }`; `RecipientSnapshotStore::{insert_many, page_after, is_empty}`; `CampaignStore::{claim_delivery, insert_delivery_if_absent, finish_delivery, defer_delivery, reset_expired_leases, list_due_pending, list_stalled_campaigns, save_fanout_progress, claim_retryable_delivery}`; `InboxStore::create_if_absent`; `SuppressionRecord.source`.

- [ ] **Step 1: Write the failing test**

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
#[test]
fn delivery_record_json_omits_payload() {
    let row = pending_with_payload("d1", json!({"token": "secret"}));
    let v = serde_json::to_value(&row).unwrap();
    assert!(v.get("payload_json").is_none());
}
#[test]
fn csv_export_lists_explicit_columns_only() {
    let csv = deliveries_to_csv(&[pending_with_payload("d1", json!({"token": "secret"}))]);
    assert!(csv.starts_with("id,campaign_id,user_id,channel,"));
    assert!(!csv.contains("payload"));
    assert!(!csv.contains("secret"));
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test store_pipeline`
- [ ] **Step 3: Implement** fragments 5 (dedupe deliveries → unique index → columns → campaign columns → snapshot table → stats), 6 (idempotency, optouts, suppression source, dedupe/normalize), 7 (legacy key backfill). PG `insert_delivery_if_absent` uses `ON CONFLICT DO NOTHING` (`rows_affected()`); `reset_expired_leases` sets `uncertain/unknown`; `list_due_pending` = `status='pending' AND attempts<5 AND (next_attempt_at IS NULL OR next_attempt_at<=now)`. Mark `payload_json` `#[serde(skip_serializing)]`; keep `deliveries_to_csv` on an explicit allow-list of columns.
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging --test store_pipeline --features postgres` (plus CSV/serde unit coverage)
- [ ] **Step 5: Commit** — `feat(messaging): delivery state machine and durable stores`

---

### Task 6: Idempotency claim/commit/release

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{idempotency,publisher,lib}.rs`, `Cargo.toml` (add `sha2 = "0.10"`)
- Modify: `crates/modules/forge-module-messaging/tests/{idempotency(new),support/mod.rs}`
- Test: `crates/modules/forge-module-messaging/tests/idempotency.rs`

**Interfaces:**
- Produces: `ClaimOutcome { New, Replay { subject_id }, InProgress, Conflict }`; `IdempotencyStore::{claim, commit, release, purge_before}`; `JOB_IDEMPOTENCY_GC = "messaging.idempotency_gc"`; scopes `"notify"` / `"campaign"`.
- Wire: `MessagingServiceDeps.idempotency` slot; delete process-local `seen_keys`.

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

### Task 7: Asynchronous fan-out (structure only — no catalog rendering)

**Boundary:** This task owns snapshot, keyset paging, idempotent row/event insert, and “HTTP returns after enqueue”. It does **not** claim templated email/SMS rendering is complete. Delivery rows may carry a minimal placeholder `payload_json` (address + channel + campaign fields). Catalog-backed render into `payload_json` lands in **Task 9**; per-recipient unsubscribe URL/param in **Task 11**.

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{jobs,publisher,inbox,lib}.rs`
- Modify: `apps/forge-admin/server/src/{host.rs,openapi/admin_crud.rs}`
- Modify: `crates/modules/forge-module-messaging/tests/{fanout(new),support/mod.rs}`
- Test: `crates/modules/forge-module-messaging/tests/fanout.rs`

**Interfaces:**
- Produces: `JOB_FANOUT = "messaging.fanout"`; `FanoutJob`; `deterministic_inbox_id`; `publish_campaign` returns after enqueue (before fan-out finishes).
- Wire: `MessagingServiceDeps.snapshot` if not already present.

- [ ] **Step 1: Test**

```rust
#[tokio::test]
async fn publish_returns_before_fanout_finishes() {
    let h = harness_with_recipients(501).await;
    let started = h.now();
    let id = h.send_campaign(channels([Channel::InApp, Channel::Email])).await.unwrap();
    // HTTP path must not drain the queue.
    assert!(h.campaign(&id).await.status == "queued" || h.campaign(&id).await.status == "sending");
    assert!(h.now() - started < 2); // wall-clock soft bound in test harness units
    h.run_fanout_until_idle(&id).await;
    assert_eq!(h.campaign(&id).await.status, "sent");
}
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
- [ ] **Step 3: Implement** publish: validate (capability + marketing window; template presence deferred to Task 9 where catalog exists) → claim → create → enqueue → **return id**. Handler: snapshot if `!snapshot_frozen` (dedupe/sort/cap 50 000) → keyset `page_after` → `create_if_absent` inbox + `insert_delivery_if_absent` (placeholder payload OK) + enqueue only inserted + hub only on insert → save cursor → re-enqueue → `sent`. Do not call `TemplateCatalog` here.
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
- [ ] **Step 3: Implement** deliver using claim/finish/defer; configured check; consent re-check (full policy in Task 11 — stub Deliver/Skip from suppressions only if needed); redispatch (due, expired lease → uncertain, stalled campaigns); retry paths incl. `uncertain` and `DeliveryStats.uncertain`; register schedules as `ScheduleSpec` rows (idempotent insert, `payment.recover` pattern).
- [ ] **Step 4: Pass** — `cargo test -p forge-module-messaging --test delivery_pipeline && cargo check -p forge-admin-server --all-features`
- [ ] **Step 5: Commit** — `feat(messaging): classified delivery, redispatch, retry`

### Checkpoint: after Tasks 5–8

- [ ] `cargo test -p forge-module-messaging -p forge-module-messaging-api`
- [ ] Replay/duplicate/lease tests green; no stranded pending; publish returns before fan-out idle
- [ ] CSV/serde omit `payload_json`
- [ ] Human review before templates

---

### Task 9: Templates, renderer, campaign email (fills fan-out payload)

**Boundary:** Replace Task 7 placeholder `payload_json` with catalog-rendered content for transactional email. Marketing unsubscribe injection remains Task 11. Fan-out must call the catalog when inserting deliveries after this task.

**Files:**
- Create: `crates/modules/forge-module-messaging/src/{templates,render}.rs`
- Modify: `src/{campaign,jobs,publisher,lib}.rs`, `Cargo.toml` (none expected)
- Modify: `apps/forge-admin/server/src/wiring/messaging_runtime.rs` (new: catalog only)
- Test: `crates/modules/forge-module-messaging/tests/templates.rs`

**Interfaces:**
- Produces: `TemplateStore::{get,list,upsert,delete}`, `PgTemplateStore`, `MemoryTemplateStore`, `render_template`, `seed_templates`, `TemplateService`, `campaign_email_payload(campaign, catalog) -> Result<RenderedMessage, ApiError>` (fan-out fills `to`), fragment 8.
- Wire: `MessagingServiceDeps.templates`.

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
#[tokio::test]
async fn fanout_stores_rendered_payload() {
    let h = harness_with_catalog().await;
    let id = h.send_campaign(channels([Channel::Email])).await.unwrap();
    h.run_fanout_until_idle(&id).await;
    let p = h.payloads(&id).await;
    assert!(p[0]["email"]["text"].as_str().unwrap().len() > 0);
    assert!(p[0].get("token").is_none()); // no per-recipient secret until Task 11
}
```

- [ ] **Step 2: Fail** — `cargo test -p forge-module-messaging --test templates`
- [ ] **Step 3: Implement** renderer (subject strip CR/LF, HTML escape only, unknown/missing var error, 64KB); seeds; fragment 8; wire catalog into `MessagingServiceDeps` and fan-out insert path; publish validation requires template for channel+intent; transactional campaigns render `notification.generic`; marketing footer/headers complete in Task 11.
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
- Wire: `MessagingServiceDeps.policy`; fan-out injects per-recipient unsubscribe URL/param into `payload_json` only.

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
- [ ] **Step 3: Implement** HMAC-SHA256 via `hmac::Mac::verify_slice` (constant-time; do **not** hand-compare MAC bytes; no direct `subtle` dep required), base64url, per-recipient link + footer + headers for marketing email, opt-out store, policy. Marketing SMS `Link`/`CarrierKeyword`. Config: off loopback, missing key **or** `FORGE_PUBLIC_URL` fails startup with one message; loopback ephemeral + warning.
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
- Produces: `public_routes(state) -> PublicRouterContribution` (follow `forge-module-payment` / `forge-module-system` public mount pattern); GET renders a POST form and writes nothing; POST writes; missing signer → 503.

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

### Task 14: Admin UI (`src/modules` only)

**Layout rule:** Follow existing ops messaging pages. Do **not** create `src/admin/`, `src/pages/`, or `src/shell/`. Registry activation is via `meta.ts` glob + `src/spec/active-keys.ts` as needed.

**Files:**
- Create: `apps/forge-admin/web/src/modules/ops/messaging/templates/{page.tsx,meta.ts}`
- Create: `apps/forge-admin/web/src/modules/ops/messaging/channel-options.ts`
- Create: `apps/forge-admin/web/tests/messaging/channel-options.test.ts`
- Modify: `apps/forge-admin/web/src/modules/ops/messaging/campaigns/page.tsx`, `deliveries/page.tsx`
- Modify: `apps/forge-admin/web/src/runtime/page-archetypes.ts`, `src/spec/active-keys.ts` (if required for the new key)
- Modify: `apps/forge-admin/web/src/core/query/keys.ts`, `src/core/http/admin-api.ts`, `src/core/platform/i18n/{zh-CN,en-US}.ts`
- Modify: `scripts/check-admin-frontends.mjs` only if a new page-prefix rule is required (prefer matching existing `ops.messaging.*`)
- Test: `apps/forge-admin/web/tests/messaging/channel-options.test.ts`

**Interfaces:**
- Produces: `channelOptions(caps, intent)`; templates page (`ops.messaging.templates`, archetype table/form as peers); locale select on campaigns; SMS template select filtered by intent (**capability stub OK** — Task 15 wires `sms_mapping` / opt_out end-to-end); `uncertain` badge on deliveries; updated messaging channel types.

- [ ] **Step 1: Test** (under `web/tests/` — vitest only includes `tests/**`)

```ts
import { channelOptions } from "../../src/modules/ops/messaging/channel-options";
test("unconfigured email is disabled with reason", () => {
  const o = channelOptions(
    { in_app: cap(true), email: cap(false, "SMTP is not configured"), sms: cap(false) },
    "transactional",
  );
  expect(o.find((x) => x.value === "email")).toMatchObject({
    disabled: true,
    reason: "SMTP is not configured",
  });
});
test("marketing-only sms hides transactional sms", () => { /* supports_marketing only */ });
```

- [ ] **Step 2: Fail** — `pnpm --filter forge-admin-web run test messaging`
- [ ] **Step 3: Implement** UI + `meta.ts` (`key: "ops.messaging.templates"`) + query keys + admin-api types + archetype entry + i18n. Run `pnpm --filter forge-admin-web run check:layers`. Do not add files under `src/admin` or `src/pages`.
- [ ] **Step 4: Gates** — `pnpm --filter forge-admin-web run lint && pnpm --filter forge-admin-web run typecheck && pnpm --filter forge-admin-web run test && pnpm --filter forge-admin-web run build && pnpm --filter forge-admin-web run check:layers` and `node scripts/check-admin-frontends.mjs`.
- [ ] **Step 5: Commit** — `feat(admin): truthful channels and template workbench`

---

### Task 15: SMS broadcast mapping + cleanup

**Files:**
- Modify: `crates/modules/forge-module-messaging/src/{templates,publisher,jobs,routes}.rs`
- Create: `crates/modules/forge-module-integrations/src/schema_v7.rs` (ledger fragment **version 10** — file name follows v5/v6 pattern); modify `src/lib.rs`, `src/catalog.rs`
- Modify: `apps/forge-admin/web/src/modules/ops/messaging/campaigns/page.tsx` (wire `sms_template_key` / params; complete Task 14 stub)
- Test: `crates/modules/forge-module-messaging/tests/sms_marketing.rs`

**Interfaces:**
- Produces: campaign `sms_template_key`/`sms_params`; `SmsOptOut` validation; per-recipient link param; `sms.supports_*`; integrations fragment 10 drops `forge_sms_templates`.

- [x] **Step 1: Test**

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

- [x] **Step 2: Fail** — `cargo test -p forge-module-messaging --test sms_marketing`
- [x] **Step 3: Implement** validation, payload, per-recipient link, capability; integrations drop fragment 10; update SMS catalog help text; finish campaign UI SMS mapping selectors from Task 14.
- [x] **Step 4: Pass** — `cargo test -p forge-module-messaging --test sms_marketing -p forge-module-integrations`
- [x] **Step 5: Commit** — `feat(messaging): template-driven SMS broadcast`

---

### Task 16: Docs, observability, STANDARDS path fix

**Files:**
- Modify: `docs/ops/INTEGRATIONS.md`, `docs/CONFIGURATION.md`, `.env.example`, `docs/USER-GUIDE.md`, `docs/TROUBLESHOOTING.md`, `docs/TESTING.md`, `CHANGELOG.md`
- Modify: `docs/STANDARDS.md` §4.4 — correct stale i18n path to `src/core/platform/i18n`
- Modify: messaging publisher/adapters/jobs as needed for log/metric fields: `channel`, `provider`, `intent`, `outcome`, `error_class`, `template_key`, `locale`, duration, provider id (never code/full address/token)

**Interfaces:**
- Produces: operator-facing docs for unsubscribe env (`FORGE_MESSAGING_UNSUBSCRIBE_KEY`, `FORGE_PUBLIC_URL`), capability truth, `uncertain` / Accepted copy; metric/log dimensions per spec §15.

- [x] **Step 1: Checklist against spec §19** — each doc path listed above has a concrete diff or an explicit “N/A” note in the commit message.
- [x] **Step 2: Grep gates** — `rg "src/core/platform/i18n" docs/STANDARDS.md`; `rg "FORGE_MESSAGING_UNSUBSCRIBE_KEY" docs/CONFIGURATION.md .env.example`; confirm no full-address log formats remain in messaging transports.
- [x] **Step 3: Commit** — `docs(messaging): outbound pipeline ops notes and standards i18n path`

### Checkpoint: final

- [ ] `cargo check --workspace --all-features`
- [ ] `cargo test -p forge-module-messaging-api -p forge-module-messaging -p forge-messaging-smtp -p forge-messaging-sms -p forge-module-member -p forge-module-integrations -p forge-admin-server`
- [ ] `pnpm --filter forge-admin-web run lint && … typecheck && … test && … build && … check:layers`
- [ ] `node scripts/check-admin-frontends.mjs`, `powershell -File scripts/check-standards.ps1`, `powershell -File scripts/check-dep-edges.ps1`
- [ ] Task 16 docs + CHANGELOG complete
- [ ] Human review

## Execution

**Start at Task 5.** Tasks 1–4 are done on HEAD (residuals only). Phases: 5–8 pipeline → 9–13 templates/policy/Admin API → 14–15 Admin UI + SMS broadcast → 16 docs. Do not cross a checkpoint.

**Recommended:** Inline (`executing-plans`) plus one fresh reviewer on the whole branch. Prefer `subagent-driven-development` when that skill is available in the session catalog.
