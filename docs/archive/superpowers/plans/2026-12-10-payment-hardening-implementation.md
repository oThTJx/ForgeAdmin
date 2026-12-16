> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Payment Hardening v2 Implementation Plan

> **For agentic workers:** Execute **inline in this session** (no subagents).
> Follow TDD per task; use checkbox (`- [ ]`) syntax for tracking.
> Do **not** create git commits unless the user explicitly asks.

**Review (2026-12-11):** Plan accepted with the amendments in
[Plan Amendments](#plan-amendments). Spec remains authoritative for behaviour.

**Goal:** Close the remaining payment lifecycle, refund-completion, abuse-control,
and operator gaps identified by the 2026-12-10 review, without changing the
payment module's architecture or adding a second payment authority.

**Architecture:** Keep the existing `payable resolver -> attempt -> adapter ->
callback -> outbox -> sink` pipeline. Add bounded attempt lifetime with
close-then-expire reconciliation, provider "not found" classification, a WeChat
refund-notification verifier and route, a tenant-scoped operator contract, a
Postgres-backed rate limiter, and read-only health/report endpoints. All new
mutations still use CAS transitions and idempotency.

**Tech Stack:** Rust 1.88+, Tokio, Axum, SQLx/Forge Executor, PostgreSQL,
Forge Jobs/Outbox, `wxpay-rs` 2.1.1, React 19 Admin, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-10-payment-hardening-design.md`

## Global Constraints

- Module id is `forge.module.payment`; Cargo package is `forge-module-payment`.
- Contracts live in `forge-module-payment-api` and
  `forge-module-integrations-api`; provider protocol code stays in
  `crates/adapters/forge-payment-*`.
- Business modules depend on `payment-api`; the payment module never depends on
  orders/mall or another concrete business module.
- Clients still choose `method_id`; they never submit amount, currency, merchant
  order number, AppID, merchant ID, or signed parameters.
- The payable resolver remains the C-end amount authority; operator refunds use
  the attempt snapshot and never the request body for amount authority beyond
  the refund amount.
- Provider callbacks are verified over original bytes before parsing.
- Payment attempts, notifications, outbox events, refunds, and settlement sinks
  remain idempotent under concurrency. State changes use compare-and-set.
- Secrets are write-only and never appear in responses, logs, traces, audit
  payloads, error messages, health, or reports.
- Do not edit generated `module_registry.generated.rs`; regenerate from
  `modules.toml` only if the registry changes (it should not here).
- Feature only trims the binary; Profile enable without the compiled module or
  adapter fails closed.
- Run the focused tests named in each task plus `scripts/check-standards.ps1`
  and `scripts/check-dep-edges.ps1` at each checkpoint.
- Postgres tests are gated by `FORGE_TEST_DATABASE_URL` and skip when it is
  unset; do not mark them passed unless the env var was set.
- Format only touched files with `rustfmt --edition 2021`; the workspace has
  pre-existing formatting drift in unrelated files.
- Do not create git commits unless the user explicitly asks. Skip every
  "Commit" step; leave checkboxes unchecked.
- `apps/forge-admin/server/src/host.rs` and several ops docs may already carry
  unrelated jobs-operability edits. Touch only payment wiring; do not revert
  or rewrite those concurrent changes.
- Operator surfaces in this delivery are **Admin HTTP APIs only** (no new Admin
  React pages). G5 is satisfied by permissioned routes + audit.

## Plan Amendments

1. **Task 2 expiry scan must transition `Submitting` first.** Reconcile only
   accepts `Pending | Unknown`. In the `list_expirable_attempts` loop, if
   status is `Submitting`, CAS to `Unknown` (ignore `PAYMENT_STATE_CONFLICT`),
   then enqueue reconcile. Do not enqueue a still-`Submitting` attempt alone.
2. **Alipay `timeout_express`** comes from `request.timeout_minutes` when set
   (`Some(n)` → `"{n}m"`); fall back to `"30m"` only when the field is `None`
   but expiry is still desired. Tests that set `timeout_minutes: Some(30)`
   keep asserting `"30m"`.
3. **WeChat constructor** becomes
   `from_client_for_scene(client, notify_url, refund_notify_url, scene)` (and
   `from_client` gains the refund URL argument). Payment notify URL and refund
   notify URL stay distinct.
4. **RFC3339 formatting:** prefer adding `chrono` as a direct adapter/module
   dependency as planned; do not invent a second time stack.
5. **Execution mode:** inline only; subagent-driven handoff is removed.

## Review Focus

- **Expiry must never strand money:** if the provider reports `paid` at expiry,
  settle and do not close. If close races a successful payment, the close fails
  and the next reconcile settles. Owning test:
  `paid_provider_result_wins_over_expiry` (Task 2).
- **A refund notification must not apply to the wrong refund:** binding, tenant,
  merchant, trade number, amount, and currency all match before state change.
  Owning tests: `refund_notification_for_other_binding_is_rejected`,
  `refund_notification_amount_mismatch_is_rejected` (Task 5).
- **Operator refunds must not cross tenants or skip permission:** tenant comes
  from the admin session attribute; wrong tenant is 404 with an explicit
  attribute; missing `payment.refund` is 403; the write is audited. Owning
  tests: `operator_refund_is_tenant_scoped`,
  `operator_refund_requires_payment_refund_permission` (Task 6).
- **A limiter outage must not fail open:** store errors return 503 before any
  provider call. Owning test: `limiter_store_failure_fails_closed` (Task 7).
- **A late callback after expiry must not settle:** return conflict, record
  `Rejected`, emit `payment_callback/late_paid` for manual review, emit no
  outbox event. Owning test:
  `late_callback_for_expired_attempt_is_rejected` (Task 2).

## Risks

| Risk | Mitigation |
| --- | --- |
| Local 30-minute close races a user who is paying | Close failure keeps the attempt pending; next reconcile settles a paid order |
| WeChat refund notification payload differs from payment notify | Reuse SDK `handle_verified_refund_notify`; contract test uses an encrypted fixture |
| Rate-limit write per request adds DB load | Single-row upsert per key (one row per payer/binding, updated in place); limits are coarse |
| Operator refund abuse | Permission + tenant scope + audit + idempotency key + amount reservation |
| In-flight attempts created before deploy | They have `expires_at = NULL` and are never auto-expired |
| Postgres tests skipped in CI | Release gate sets `FORGE_TEST_DATABASE_URL` and `FORGE_REQUIRE_PG_TESTS=1`; the suite prints executed/skipped counts |

## Open Questions

None. Values (TTL 30m, grace 10m, limits, thresholds) are fixed by the spec.

---

### Task 1: Attempt TTL and provider timeout

**Files**
- Modify: `crates/modules/forge-module-payment-api/src/types.rs`
- Modify: `crates/modules/forge-module-payment-api/src/adapter.rs`
- Modify: `crates/modules/forge-module-payment/src/service.rs`
- Modify: `crates/modules/forge-module-payment/src/store/postgres.rs`
- Modify: `crates/adapters/forge-payment-alipay/src/lib.rs`
- Modify: `crates/adapters/forge-payment-wechat/src/lib.rs`
- Modify: `crates/adapters/forge-payment-wechat/Cargo.toml` (add `chrono`)
- Test: `crates/modules/forge-module-payment/tests/service.rs`
- Test: `crates/adapters/forge-payment-alipay/tests/contract.rs`
- Test: `crates/adapters/forge-payment-wechat/tests/contract.rs` (constructor updates)
- Test: `crates/adapters/forge-payment-wechat/tests/live_provider.rs` (constructor updates)

**Interfaces**
- Consumes: existing `PaymentOrderRequest`, `PaymentAttemptRecord`.
- Produces: `pub const PAYMENT_ATTEMPT_TTL_SECS: u64 = 1_800;`
  `PaymentOrderRequest.timeout_minutes: Option<u32>` and
  `PaymentOrderRequest.expires_at_unix: Option<u64>`;
  persisted `payment_attempts.expires_at`.

- [x] **Step 1: Write the failing expiry test**

In `tests/service.rs`, using the existing `fixture_service(AdapterMode::Success, 100)`:

```rust
#[tokio::test]
async fn created_attempt_has_expiry() {
    let (service, store) = fixture_service_parts(AdapterMode::Success, 100).await;
    let result = service
        .create_payment(&fixture_principal(), fixture_input("pm_wechat_native"))
        .await
        .unwrap();
    let attempt = store
        .get_attempt("acme", &result.attempt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.expires_at_unix, Some(100 + 1_800));
}
```

- [x] **Step 2: Run it and confirm failure**

Run: `cargo test -p forge-module-payment --test service created_attempt_has_expiry`
Expected: fail with `left: None, right: Some(1900)`.

- [x] **Step 3: Implement TTL and request timeout**

- Add `PAYMENT_ATTEMPT_TTL_SECS` in `payment-api/src/types.rs`.
- Add `timeout_minutes: Option<u32>` and `expires_at_unix: Option<u64>` to
  `PaymentOrderRequest`.
- In `DefaultPaymentService::create_payment`, set
  `expires_at_unix: Some(now + PAYMENT_ATTEMPT_TTL_SECS)` and
  `timeout_minutes: Some(30)`, and pass the same instant into the adapter
  request.
- In `PgPaymentStore::create_attempt`, add `expires_at` to the INSERT columns
  and bind `attempt.expires_at_unix.map(|v| v as i64)`. `ATTEMPT_SELECT`
  already reads `expires_at_unix`; add a round-trip assertion in the Postgres
  test (Task 10).
- In `WechatNativeAdapter::create_order`, convert `expires_at_unix` to RFC3339
  and call `create_order_with_options` with
  `PaymentOptions { time_expire: Some(rfc3339), ..Default::default() }` for
  Native/H5/App/JSAPI. Add
  `chrono = { version = "0.4", default-features = false, features = ["std"] }`
  to the adapter crate.
- Update every `PaymentOrderRequest { .. }` constructor: exactly
  `src/service.rs`, `forge-payment-alipay/tests/contract.rs`,
  `forge-payment-wechat/tests/contract.rs`, and
  `forge-payment-wechat/tests/live_provider.rs`. Set both fields (or `None` in
  helpers that do not exercise expiry).

- [x] **Step 4: Add the provider timeout assertions**

In `forge-payment-alipay/tests/contract.rs`, extend the page/wap redirect test:

```rust
let params: BTreeMap<_, _> = parsed.query_pairs().into_owned().collect();
let biz: serde_json::Value =
    serde_json::from_str(&params["biz_content"]).unwrap();
assert_eq!(biz["timeout_express"], "30m");
```

Implement in `AlipayAdapter::create_order`: for Page, Wap, App, and MiniProgram,
when `request.timeout_minutes` is `Some(n)`, add
`("timeout_express", format!("{n}m"))` to the business fields (tests use 30).

In `forge-payment-wechat/tests/contract.rs`, capture the outgoing JSON body in
the mock transport for a Native create and assert it contains
`"time_expire":"<RFC3339 instant>"` matching the request's
`expires_at_unix`. This is the AC1 provider-side check.

- [x] **Step 5: Run task tests**

Run:
```text
cargo test -p forge-module-payment --test service created_attempt_has_expiry
cargo test -p forge-payment-alipay --test contract
cargo test -p forge-payment-wechat --test contract
```
Expected: all pass; WeChat tests assert the RFC3339 `time_expire`.

- [ ] **Step 6: Commit** (skipped unless user asks)

```bash
git add crates/modules/forge-module-payment-api crates/modules/forge-module-payment \
        crates/adapters/forge-payment-alipay crates/adapters/forge-payment-wechat
git commit -m "feat(payment): persist attempt expiry and provider timeouts"
```

---

### Task 2: Expiry scan, close, and terminal state

**Files**
- Modify: `crates/modules/forge-module-payment/src/store/mod.rs`
- Modify: `crates/modules/forge-module-payment/src/store/memory.rs`
- Modify: `crates/modules/forge-module-payment/src/store/postgres.rs`
- Modify: `crates/modules/forge-module-payment/src/recovery.rs`
- Modify: `crates/modules/forge-module-payment/src/reconcile.rs`
- Modify: `crates/modules/forge-module-payment/src/jobs.rs`
- Modify: `crates/modules/forge-module-payment/src/config.rs`
- Modify: `crates/modules/forge-module-payment/src/webhooks.rs`
- Test: `crates/modules/forge-module-payment/tests/reconcile.rs`
- Test: `crates/modules/forge-module-payment/tests/recovery.rs`
- Test: `crates/modules/forge-module-payment/tests/config.rs`
- Test: `crates/modules/forge-module-payment/tests/webhooks.rs`

**Interfaces**
- Consumes: `expires_at_unix` from Task 1.
- Produces:
  `PaymentStore::list_expirable_attempts(cutoff_unix, limit)`;
  expiry branch in `PaymentReconciler::reconcile`;
  enabled-method capability gate (`query_order && close_order`).

- [x] **Step 1: Extend the reconcile fixture**

In `tests/reconcile.rs`, add `close_calls: Arc<AtomicUsize>` and
`close_error: Option<PaymentError>` to `QueryAdapter`; implement
`close_order` (currently missing) to return `Err(close_error)` or `Ok(())` and
increment the counter; set `capabilities.close_order = true`. Add a helper
`attempt_with_expiry(status, expires_at_unix)` that sets
`expires_at_unix` on the fixture record. Note that flipping `close_order` to
true changes no existing test because no test implements it today.

- [x] **Step 2: Write the failing expiry tests**

```rust
#[tokio::test]
async fn expired_pending_attempt_is_closed_and_marked_expired() {
    // attempt: Pending, expires_at 100; clock 200; provider status Pending
    // expect: result.attempt.status == Expired; close_calls == 1;
    //         outbox empty
}

#[tokio::test]
async fn paid_provider_result_wins_over_expiry() {
    // provider Paid; expired; expect Paid, close_calls == 0, outbox len 1
}

#[tokio::test]
async fn close_failure_keeps_attempt_pending() {
    // adapter close returns ProviderUnavailable; expect Err and status Pending
}

#[tokio::test]
async fn paid_query_with_amount_mismatch_is_not_closed() {
    // provider Paid with amount 99 vs attempt 100; expect AmountMismatch,
    // close_calls == 0, status unchanged
}

#[tokio::test]
async fn submitting_attempt_past_expiry_is_scanned() {
    // attempt: Submitting, expires_at 100; recovery at 200 transitions it to
    // Unknown and enqueues reconcile
}
```

Place the `submitting` case in `tests/recovery.rs`, not `tests/reconcile.rs`.

- [x] **Step 3: Run them and confirm failure**

Run: `cargo test -p forge-module-payment --test reconcile expired_pending -- --nocapture`
Expected: fail; expiry is not implemented.

- [x] **Step 4: Implement the store scan**

```rust
async fn list_expirable_attempts(
    &self,
    cutoff_unix: u64,
    limit: u64,
) -> Result<Vec<PaymentAttemptRecord>, String>;
```

Memory: filter `status in (Submitting, Pending, Unknown)` and
`expires_at_unix.is_some_and(|e| e <= cutoff)`.
Postgres:
```sql
WHERE status IN ('submitting','pending','unknown')
  AND expires_at IS NOT NULL
  AND expires_at <= to_timestamp($1)
ORDER BY expires_at, id LIMIT $2
```

For a `Submitting` row, recovery first applies the existing
`Submitting -> Unknown` transition (with `PAYMENT_RECOVERY_UNKNOWN`) and then
enqueues reconcile; reconcile sees `Unknown` and can close/expire it. If the
earlier stale-submitting loop already won the CAS, ignore
`PAYMENT_STATE_CONFLICT` and continue to the unique-key enqueue.

- [x] **Step 5: Implement the reconciler expiry branch**

Bind `let now = self.clock.now_unix();` above `validate_provider_result` (it is
currently declared after the query) and insert this branch after
`validate_provider_result`, before the `next == status` check:

```rust
if matches!(provider.status, PaymentStatus::Pending | PaymentStatus::Unknown)
    && attempt.expires_at_unix.is_some_and(|expires| now >= expires)
{
    if !method.adapter.capabilities().close_order {
        return Err(PaymentError::UnsupportedCapability(
            "provider cannot close an expired order".into(),
        ));
    }
    method
        .adapter
        .close_order(&method.context, &PaymentClose {
            out_trade_no: attempt.out_trade_no.clone(),
        })
        .await?;
    let expired = match self
        .store
        .transition_attempt(
            tenant_id, attempt_id, attempt.status, PaymentAttemptStatus::Expired, now,
        )
        .await
    {
        Ok(attempt) => attempt,
        Err(error) if error.starts_with("PAYMENT_STATE_CONFLICT") => {
            self.converged_attempt(tenant_id, attempt_id).await?
        }
        Err(error) => return Err(PaymentError::Internal(error)),
    };
    return Ok(ReconcileResult {
        attempt: expired,
        provider_status: provider.status,
        trade_state: provider.trade_state,
        provider_trade_no: provider.provider_trade_no,
    });
}
```

The conflict arm returns a terminal attempt if a concurrent callback settled it;
otherwise `converged_attempt` returns `Conflict` and the job records `retry`.
Name that outcome in the test assertion.

- [x] **Step 6: Scan expired attempts in recovery**

In `PaymentRecovery::recover`, after the submitting/unknown loop:

```rust
for attempt in self
    .store
    .list_expirable_attempts(now, limit)
    .await
    .map_err(PaymentError::Internal)?
{
    // Reconcile accepts only Pending|Unknown. Promote Submitting first.
    if attempt.status == PaymentAttemptStatus::Submitting {
        match self
            .store
            .transition_attempt(
                &attempt.tenant_id,
                &attempt.id,
                PaymentAttemptStatus::Submitting,
                PaymentAttemptStatus::Unknown,
                now,
            )
            .await
        {
            Ok(_) => {}
            Err(error) if error.starts_with("PAYMENT_STATE_CONFLICT") => {}
            Err(error) => return Err(PaymentError::Internal(error)),
        }
    }
    let job = JobEnvelope::new(
        crate::JOB_PAYMENT_RECONCILE,
        serde_json::json!({
            "tenant_id": &attempt.tenant_id,
            "attempt_id": attempt.id.as_str(),
        }),
    );
    let options = forge_jobs::EnqueueOptions::new()
        .unique_key(format!("payment:reconcile:{}", attempt.id));
    self.jobs.enqueue_with(job, options).await
        .map_err(|error| PaymentError::Internal(error.to_string()))?;
}
```

Add `expired_attempts_are_requeued` to `tests/recovery.rs` asserting one queued
job for a pending expired attempt and no premature status change to `Expired`.
`submitting_attempt_past_expiry_is_scanned` asserts `Unknown` + one queued job.

**Checkpoint A1 (Steps 1-6):** run `reconcile`, `recovery`, and `store` tests.
This slice (scan + close + recovery) is shippable before the capability gate and
late-callback changes in Steps 7-8.

- [x] **Step 7: Fail closed on close-incapable adapters**

Enforce this in `PaymentRuntimeLoader::validate_method` for `method.enabled`:
after the existing catalog checks, build the same `NotificationContext` as
`load`, call
`self.factories.require(&method.provider)?.build(&context, &[method.scene])`,
find the adapter for `method.scene`, and require:

```rust
let caps = adapter.capabilities();
if !caps.query_order || !caps.close_order {
    return invalid("enabled payment method requires query_order and close_order");
}
```

Update `tests/config.rs` `NoopAdapter` capabilities to `query_order: true,
close_order: true`; add `enabled_method_requires_query_and_close` by pointing
the existing fake factory at a second adapter whose `close_order` is `false`
and asserting `loader.validate_method(&binding, &method)` returns
`PaymentConfigInvalid`. Keep the same check in `load` as defence in depth so an
already-persisted invalid row cannot publish.

- [x] **Step 8: Reject late callbacks for expired attempts**

In `PaymentWebhookService::handle`, add an `Expired` arm before the generic
conflict:

```rust
PaymentAttemptStatus::Expired => {
    self.record_notification(
        &binding, Some(&attempt), &verified,
        PaymentNotificationStatus::Rejected, &payload_sha256,
        Some("PAYMENT_PROVIDER_REJECTED"),
        Some("attempt already expired"),
        None,
    ).await?;
    forge_web_axum::record_domain_event("payment_callback", "late_paid");
    forge_web_axum::record_domain_event("payment_callback", "rejected");
    // The health endpoint counts rejected notifications; the runbook routes a
    // paid-after-expiry case to manual refund review.
    return Err(PaymentError::Conflict("attempt is not payable".into()));
}
```

Add `late_callback_for_expired_attempt_is_rejected` to `tests/webhooks.rs`
(no outbox event, notification `Rejected`, and a `late_paid` domain event is
emitted; assert the notification status and outbox, and use a metrics sink if
the test harness installs one, otherwise document the manual `/metrics` check).

- [x] **Step 9: Run task tests**

```text
cargo test -p forge-module-payment --test reconcile
cargo test -p forge-module-payment --test recovery
cargo test -p forge-module-payment --test config
cargo test -p forge-module-payment --test webhooks
```

- [ ] **Step 10: Commit** (skipped unless user asks)

```bash
git add crates/modules/forge-module-payment
git commit -m "feat(payment): auto-close expired attempts and reject late callbacks"
```

---

### Task 3: Classify provider "order not found"

**Files**
- Modify: `crates/modules/forge-module-payment-api/src/error.rs`
- Modify: `crates/modules/forge-module-payment/src/routes_member.rs`
- Modify: `crates/modules/forge-module-payment/src/admin_routes.rs`
- Modify: `crates/modules/forge-module-payment/src/reconcile.rs`
- Modify: `crates/adapters/forge-payment-wechat/src/lib.rs`
- Modify: `crates/adapters/forge-payment-alipay/src/lib.rs`
- Test: adapter `tests/contract.rs` (both)
- Test: `crates/modules/forge-module-payment/tests/reconcile.rs`

**Interfaces**
- Consumes: reconciliation flow from Task 2.
- Produces: `PaymentError::OrderNotFound(String)` with code
  `PAYMENT_ORDER_NOT_FOUND`; `PAYMENT_ORDER_NOT_FOUND_GRACE_SECS = 600`.

- [x] **Step 1: Write the adapter mapping tests**

WeChat (`tests/contract.rs`): mock `query_order` error with
`WxPayError::ApiError { code: "ORDER_NOT_EXIST" }`; assert
`err.code() == "PAYMENT_ORDER_NOT_FOUND"`.

Alipay (`tests/contract.rs`): mock response body
`{"code":"40004","sub_code":"ACQ.TRADE_NOT_EXIST","msg":"Business Failed"}`
for `query_order`; assert the same code.

- [x] **Step 2: Run and confirm failure**

```text
cargo test -p forge-payment-wechat --test contract order_not_exist
cargo test -p forge-payment-alipay --test contract trade_not_exist
```
Expected: fail with `PAYMENT_PROVIDER_REJECTED`.

- [x] **Step 3: Add the error variant and mappings**

- `PaymentError::OrderNotFound(String)` and code
  `PAYMENT_ORDER_NOT_FOUND`.
- WeChat `map_sdk_error`: match `WxPayError::ApiError { code, .. }` for
  `ORDER_NOT_EXIST | NOT_FOUND | RESOURCE_NOT_FOUND` → `OrderNotFound(code)`.
- Alipay `require_alipay_success`: read `sub_code`; if
  `ACQ.TRADE_NOT_EXIST` → `OrderNotFound`.
- Map `OrderNotFound` to `WebError::NotFound` in `routes_member::payment_error`
  and in the admin reconcile error mapper.

- [x] **Step 4: Add the reconciler grace behavior**

In `reconcile`, catch the query error:

```rust
let provider = match method.adapter.query_order(...).await {
    Ok(value) => value,
    Err(PaymentError::OrderNotFound(message)) => {
        if now.saturating_sub(attempt.created_at_unix)
            >= PAYMENT_ORDER_NOT_FOUND_GRACE_SECS
        {
            let expired = match self.store
                .terminate_attempt(
                    tenant_id,
                    attempt_id,
                    attempt.status,
                    PaymentAttemptStatus::Expired,
                    Some("PAYMENT_ORDER_NOT_FOUND"),
                    Some(&message),
                    now,
                )
                .await
            {
                Ok(attempt) => attempt,
                Err(error) if error.starts_with("PAYMENT_STATE_CONFLICT") => {
                    self.converged_attempt(tenant_id, attempt_id).await?
                }
                Err(error) => return Err(PaymentError::Internal(error)),
            };
            return Ok(ReconcileResult {
                attempt: expired,
                provider_status: PaymentStatus::Unknown,
                trade_state: "ORDER_NOT_FOUND".into(),
                provider_trade_no: None,
            });
        }
        return Err(PaymentError::OrderNotFound(message));
    }
    Err(error) => return Err(error),
};
```

- [x] **Step 5: Add `terminate_attempt` to the store**

```rust
async fn terminate_attempt(
    &self,
    tenant_id: &str,
    attempt_id: &PaymentAttemptId,
    expected: PaymentAttemptStatus,
    next: PaymentAttemptStatus,
    failure_code: Option<&str>,
    failure_message: Option<&str>,
    updated_at_unix: u64,
) -> Result<PaymentAttemptRecord, String>;
```

Memory and Postgres update `status, failure_code, failure_message, updated_at`
with `WHERE tenant_id=? AND id=? AND status=?`; 0 rows → `PAYMENT_STATE_CONFLICT`.

- [x] **Step 6: Write the grace tests**

```rust
#[tokio::test]
async fn order_not_found_before_grace_keeps_unknown() { /* created_at 900, now 1000 -> Err, Unknown */ }

#[tokio::test]
async fn order_not_found_after_grace_expires() {
    // created_at 100, now 1000 -> Expired, failure_code PAYMENT_ORDER_NOT_FOUND,
    // outbox empty
}
```

- [x] **Step 7: Run task tests**

```text
cargo test -p forge-payment-wechat --test contract
cargo test -p forge-payment-alipay --test contract
cargo test -p forge-module-payment --test reconcile
```

- [ ] **Step 8: Commit** (skipped unless user asks)

```bash
git add crates/modules/forge-module-payment-api crates/modules/forge-module-payment \
        crates/adapters/forge-payment-wechat crates/adapters/forge-payment-alipay
git commit -m "feat(payment): resolve provider order-not-found after grace"
```

**Checkpoint A (Tasks 1-3):** focused suites passed (reconcile/recovery/config/webhooks +
adapter contract order-not-found). Full `--tests` may need a quieter machine (prior
run hit OOM while compiling in parallel); re-run before release.


---

### Task 4: Refund notification contract and WeChat verifier

**Files**
- Modify: `crates/modules/forge-module-payment-api/src/adapter.rs`
- Modify: `crates/modules/forge-module-payment-api/src/lib.rs` (re-exports)
- Modify: `crates/modules/forge-module-payment/src/config.rs`
- Modify: `crates/modules/forge-module-payment/src/lib.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Modify: `crates/adapters/forge-payment-wechat/src/lib.rs`
- Test: `crates/adapters/forge-payment-wechat/tests/contract.rs`
- Test: `crates/adapters/forge-payment-wechat/tests/live_provider.rs` (constructor only)
- Test: `crates/modules/forge-module-payment/tests/config.rs`

**Interfaces**
- Consumes: `NotificationContext`, `RawNotification`.
- Produces: `VerifiedRefundNotification`,
  `PaymentRefundNotificationVerifier`,
  `PaymentProviderRuntime.refund_verifier`,
  `PaymentBindingRuntime.refund_verifier`,
  `WechatCredentials.refund_notify_url`.

- [x] **Step 1: Add the WeChat refund-notification contract test**

Extend the existing AES-GCM helper to build a body whose envelope
`event_type`/`notify_type` is exactly `REFUND.SUCCESS` (the SDK rejects a
mismatch) and whose resource contains `mchid`, `out_trade_no`,
`transaction_id`, `out_refund_no`, `refund_id`, `refund_status`, and a complete
`amount` (`total`, `refund`, `payer_total`, `payer_refund`). Assert:

```rust
let verified = adapter
    .verify_refund_notification(&context, refund_notification(...))
    .await
    .unwrap();
assert_eq!(verified.out_refund_no, "refund_1");
assert_eq!(verified.refund_status, "SUCCESS");
assert_eq!(verified.amount_minor, 100);
```

Add a second fixture with `amount.refund = 101 > amount.total = 100`; the SDK's
internal consistency check rejects it and the adapter maps it to
`PAYMENT_PROVIDER_REJECTED`. The local `99 vs 100` mismatch is a *handler* test
(Task 5), not an adapter test.

- [x] **Step 2: Run and confirm failure**

Run: `cargo test -p forge-payment-wechat --test contract refund_notification`
Expected: compile error; the trait does not exist.

- [x] **Step 3: Add the contract and runtime field**

Implement the types and trait exactly as in spec §7.1. Add
`refund_verifier: Option<Arc<dyn PaymentRefundNotificationVerifier>>` to
`PaymentProviderRuntime`; add the matching field to `PaymentBindingRuntime` and
copy it in `PaymentRuntimeLoader::load`. Validate
`refund_verifier.provider() == context.provider`; otherwise fail the snapshot.

Update every `PaymentProviderRuntime { .. }` construction:
- `apps/forge-admin/server/src/host.rs` (WeChat/AliPay factories)
- `crates/modules/forge-module-payment/tests/config.rs`

Update every `PaymentBindingRuntime { .. }` construction:
- `tests/{webhooks,service,reconcile,native_flow,config}.rs`

- [x] **Step 4: Implement the WeChat verifier and refund URL**

- Add `refund_notify_url: String` to `WechatCredentials`; include it in
  `Debug` as a URL (not a secret). Update `WechatNativeAdapter` constructors
  (`from_client`, `from_client_for_scene`) to accept it.
- Implement `PaymentRefundNotificationVerifier` for `WechatNativeAdapter` using
  `handler.handle_verified_refund_notify(&request)`; this returns normalized
  `RefundNotifyData`. Do **not** call `validate_order` with local expectations
  here; the adapter verifies/decrypts/normalizes, and the webhook handler
  (Task 5) compares against the local refund and attempt. `amount.total` is the
  original order total and must be compared to `attempt.amount_minor`;
  `amount.refund` is compared to `refund.amount_minor`.
- In `create_refund`, set `notify_url: Some(self.refund_notify_url.clone())`.
- In `host.rs`, build
  `{public_url}/webhooks/payment/wechat/{binding_public_id}/refund`. Keep a
  concrete `Arc<WechatNativeAdapter>` clone before coercing it to
  `Arc<dyn PaymentAdapter>`, then coerce that clone to
  `Arc<dyn PaymentRefundNotificationVerifier>` for `refund_verifier`; Alipay
  uses `None`.

- [x] **Step 5: Add a contract test for the refund notify URL**

Mock the refund request body and assert it contains
`"notify_url":"https://.../refund"`.

- [x] **Step 6: Run task tests**

```text
cargo test -p forge-payment-wechat --test contract
cargo test -p forge-module-payment --test config
cargo check -p forge-admin-server
```

- [x] **Step 7: Commit** (batched with Tasks 1–10 on feature branch)

---

### Task 5: Refund callback route and idempotent apply

**Files**
- Modify: `crates/modules/forge-module-payment/src/webhooks.rs`
- Modify: `crates/modules/forge-module-payment/src/routes_member.rs`
- Modify: `crates/modules/forge-module-payment/src/store/mod.rs`
- Modify: `crates/modules/forge-module-payment/src/store/memory.rs`
- Modify: `crates/modules/forge-module-payment/src/store/postgres.rs`
- Test: `crates/modules/forge-module-payment/tests/webhooks.rs`
- Test: `crates/modules/forge-module-payment/tests/native_flow.rs` (route mount)

**Interfaces**
- Consumes: Task 4 verifier and runtime field.
- Produces: `PaymentWebhookService::handle_refund(provider, binding_public_id, raw)`;
  `PaymentStore::get_refund_by_out_refund_no(tenant_id, out_refund_no)`.

- [x] **Step 1: Write the handler tests**

Use a fake binding runtime with a `FakeRefundVerifier`:

```rust
#[tokio::test]
async fn refund_notification_applies_success() {
    // full-amount refund -> refund Succeeded; attempt Refunded
    // partial refund -> attempt PartiallyRefunded
}

#[tokio::test]
async fn refund_notification_is_idempotent() { /* second call no error, one updated_at change */ }

#[tokio::test]
async fn refund_notification_for_other_binding_is_rejected() { /* NotFound */ }

#[tokio::test]
async fn refund_notification_amount_mismatch_is_rejected() { /* AmountMismatch, status unchanged */ }

#[tokio::test]
async fn refund_abnormal_then_success_recovers() {
    /* first ABNORMAL -> Failed with PAYMENT_REFUND_ABNORMAL; reservation held;
       a second full refund is rejected; later SUCCESS -> Succeeded + recovered */
}
```

- [x] **Step 2: Run and confirm failure**

Run: `cargo test -p forge-module-payment --test webhooks refund_notification`
Expected: compile error / method missing.

- [x] **Step 3: Implement lookup and handler**

- Add `get_refund_by_out_refund_no` (memory scan; Postgres
  `WHERE tenant_id=$1 AND out_refund_no=$2`).
- `handle_refund` loads the binding by public id, selects `refund_verifier`
  (404 if `None`), verifies over raw bytes, loads the refund by
  `(binding.tenant_id, out_refund_no)`, loads the attempt, and validates:
  attempt binding/provider, `out_trade_no`, merchant id, amount, currency.
  Re-read the refund immediately before the CAS so the expected status is the
  latest one.
- Map status: `SUCCESS -> Succeeded`, `ABNORMAL -> Failed` with
  `failure_code=PAYMENT_REFUND_ABNORMAL` **and keep it in the reserved amount
  until SUCCESS/CLOSED**, enqueue a refund reconcile job for ABNORMAL, and
  `CLOSED -> Closed`.
- If the refund is `succeeded`/`closed`, record `stale` and return `Ok(())`.
  If it is `failed` and the notification is SUCCESS, transition
  `failed -> succeeded` and emit `recovered`.
- Apply with `store.apply_refund_result(updated, refund.status)`; on
  `PAYMENT_STATE_CONFLICT`, reload and acknowledge if terminal.

- [x] **Step 4: Add the route**

```text
POST /webhooks/payment/{provider}/{binding_public_id}/refund
```
- Body limit 2 MiB; same `DefaultBodyLimit` layer.
- Return `{"code":"SUCCESS","message":"成功"}` on success.
- Map `NotFound` to 404, signature errors to 400, internal to 500.
- Add the route to `RouteCatalog`.
- Update the existing exact route-list test in `routes_member.rs` (the legacy
  alias assertion) with the new refund path.

- [x] **Step 5: Add route mount test**

In `tests/native_flow.rs`, assert the refund path is mounted and returns 404
when no refund verifier exists (or 400 for an unsigned body).

- [x] **Step 6: Run task tests**

```text
cargo test -p forge-module-payment --test webhooks
cargo test -p forge-module-payment --test native_flow
cargo test -p forge-module-payment --test store
```

- [x] **Step 7: Commit** (batched with Tasks 1–10 on feature branch)

**Checkpoint B (Tasks 4-5):** verify a refund notification cannot change another
refund; run `cargo test -p forge-module-payment --tests`.

---

### Task 6: Operator refund and admin detail routes

**Files**
- Modify: `crates/modules/forge-module-payment-api/src/types.rs`
- Modify: `crates/modules/forge-module-payment-api/src/service.rs`
- Modify: `crates/modules/forge-module-payment-api/src/lib.rs` (re-exports)
- Modify: `crates/modules/forge-module-payment/src/service.rs`
- Modify: `crates/modules/forge-module-payment/src/lib.rs`
- Modify: `crates/modules/forge-module-payment/src/admin_routes.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Test: `crates/modules/forge-module-payment/tests/service.rs`
- Test: `crates/modules/forge-module-payment/src/admin_routes.rs` (module tests)
- Test: `crates/modules/forge-module-payment/tests/capabilities.rs` (runtime field)

**Interfaces**
- Consumes: `PaymentAttemptRecord`, `PaymentRefundRecord`, `DefaultPaymentService`.
- Produces: `PaymentAttemptDetail`, `PaymentRefundDetail`,
  `PaymentOperatorService`; `PaymentModuleRuntime.operator`;
  admin routes listed in spec §8.2.

- [x] **Step 1: Write the service tests**

```rust
#[tokio::test]
async fn operator_refund_does_not_require_payer_ownership() { /* resolver owner is absent/different */ }

#[tokio::test]
async fn operator_refund_is_tenant_scoped() { /* other tenant -> NotFound */ }

#[tokio::test]
async fn operator_refund_is_idempotent() { /* same key -> same refund id */ }
```

- [x] **Step 2: Implement the operator contract**

- Add `PaymentAttemptDetail` / `PaymentRefundDetail` and the trait in
  `payment-api`.
- Refactor `DefaultPaymentService::refund` into
  `refund_inner(tenant_id, owner: Option<&PaymentPrincipal>, input)` and expose
  it through `refund_as_operator` (the distinct name avoids ambiguity with
  `PaymentService::refund` on the same concrete type):
  - C-end passes `Some(principal)` and keeps resolver ownership.
  - Operator passes `None`, checks `attempt.tenant_id == tenant_id`, and skips
    the resolver.
- `refund_inner` returns `(PaymentRefundRecord, replayed: bool)`;
  `refund_as_operator` returns `OperatorRefundOutcome { refund, replayed }`.
  The handler writes the audit row only when `replayed == false` and includes
  `idempotency_key` plus `reason`.
- Add `attempt_detail` and `refund_detail` mapping helpers.
- `PaymentModuleRuntime.operator: Arc<dyn PaymentOperatorService>`; host sets it
  from the same concrete instance used for `service`:
  ```rust
  let concrete = Arc::new(DefaultPaymentService::new(/* ... */).with_job_queue(/* ... */));
  let service: Arc<dyn PaymentService> = concrete.clone();
  let operator: Arc<dyn PaymentOperatorService> = concrete;
  ```
- Add `operator` to `PaymentAdminState` and populate it from
  `runtime.operator.clone()` in `lib.rs` (`PaymentModule::contribute`), so the
  admin routes can call the operator contract.
- Update `tests/capabilities.rs` with a stub operator implementation.

- [x] **Step 3: Add admin handlers**

- `GET /admin/payment-attempts/{id}` → `PaymentAttemptDetail`, permission
  `payment.query`.
- `POST /admin/payment-attempts/{id}/refunds` →
  `PaymentRefundDetail`, permission `payment.refund`, audit
  `payment.refund.operator`.
- `GET /admin/payment-refunds/{id}` → `PaymentRefundDetail`, permission
  `payment.query`.
- Add route catalog entries.

- [x] **Step 4: Add handler tests**

Inside `admin_routes.rs` tests, build a `CurrentUser` fixture and a
`PaymentAdminState` with an in-memory store + stub operator; call handlers
directly:
- missing `payment.refund` → `Forbidden`;
- tenant `acme` cannot refund `globex` attempt → `NotFound` (set an explicit
  `tenant` attribute; the single-tenant default is not a multi-tenant control);
- successful refund writes one audit entry.

- [x] **Step 5: Run task tests**

```text
cargo test -p forge-module-payment --test service operator_refund
cargo test -p forge-module-payment --lib admin_routes
cargo test -p forge-module-payment --test capabilities
cargo check -p forge-admin-server
```

- [ ] **Step 6: Commit** (deferred — commits only on explicit request)

```bash
git add crates/modules/forge-module-payment-api crates/modules/forge-module-payment \
        apps/forge-admin/server/src/host.rs
git commit -m "feat(payment): add tenant-scoped operator refunds and details"
```

---

### Task 7: Shared rate limiter

**Files**
- Create: `crates/modules/forge-module-payment/src/rate_limit.rs`
- Modify: `crates/modules/forge-module-payment/src/lib.rs`
- Modify: `crates/modules/forge-module-payment/src/schema.rs`
- Modify: `crates/modules/forge-module-payment/src/service.rs`
- Modify: `crates/modules/forge-module-payment/src/webhooks.rs`
- Modify: `crates/modules/forge-module-payment/src/recovery.rs`
- Modify: `crates/modules/forge-module-payment/src/routes_member.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Test: `crates/modules/forge-module-payment/tests/service.rs`
- Test: `crates/modules/forge-module-payment/tests/webhooks.rs`
- Test: `crates/modules/forge-module-payment/tests/native_flow.rs` (route 429)
- Test: `crates/modules/forge-module-payment/src/routes_member.rs` (state fixture)
- Test: `crates/modules/forge-module-payment/tests/schema.rs`
- Test: `crates/modules/forge-module-payment/tests/pg_store.rs` (Task 10)

**Interfaces**
- Consumes: `PgDatabase`, `PaymentError`.
- Produces: `PaymentRateLimiter`, `PgPaymentRateLimiter`,
  `MemoryPaymentRateLimiter`; `PaymentError::RateLimited`; migration fragment 7.

- [x] **Step 1: Unit-test the memory limiter**

```rust
#[tokio::test]
async fn memory_limiter_resets_after_window() {
    let limiter = MemoryPaymentRateLimiter::new();
    assert!(limiter.hit("k", 2, 60).await.unwrap());
    assert!(limiter.hit("k", 2, 60).await.unwrap());
    assert!(!limiter.hit("k", 2, 60).await.unwrap());
    // advance the injected clock by 61s (constructor takes Arc<dyn PaymentClock>)
    assert!(limiter.hit("k", 2, 60).await.unwrap());
}
```

- [x] **Step 2: Implement the limiter and table**

- Add `payment_rate_limits` SQL as spec §9, fragment 7.
- `PgPaymentRateLimiter::hit`: one upsert returning the new count; reset when
  the window elapsed; `count <= limit`.
- `MemoryPaymentRateLimiter`: `Mutex<BTreeMap<String, (u64 window_start, u32 count)>>`.
- Add `PaymentRateLimits { create_per_minute: 10, refund_per_minute: 5,
  webhook_per_minute: 6_000 }` with `Default`, and a
  `with_rate_limits(limits)` builder on both services. Tests use tiny values
  (e.g. 2/1/2) so the 429 cases do not loop 6,000 times.
- Add `PaymentError::RateLimited(String)` (429) and
  `PaymentError::Unavailable(String)` (503) and map them in `payment_error`;
  update admin/capability mappers.
- Extend `DefaultPaymentService` with `with_rate_limiter`; check
  `payment:create:{payer}` `10/60` before payable resolution and
  `payment:refund:{payer}` `5/60` before loading the attempt.
- In `PaymentWebhookService`, add `with_rate_limiter` and check
  `payment:webhook:{provider}:{binding}` `6_000/60` before verification in
  `handle` and `handle_refund`; limiter store errors become
  `PaymentError::Unavailable` (503), exhausted becomes `RateLimited` (429).
- Count verification failures separately with
  `record_domain_failure(DOMAIN_WEBHOOK)`; the runbook alerts at 60 failures/min
  per binding. Do not lower the success-path limit below 6,000/min: providers
  retry 429s and a legitimate campaign burst must not be delayed.
- Add `prune_before(cutoff, 1_000)` to both limiter implementations and call it
  from `PaymentRecovery::with_rate_limiter` once per run (24h cutoff).
- Add `PaymentRecovery::with_rate_limiter` (optional field, existing `new`
  unchanged) and call `prune_before(now - 86_400, 1_000)` after the recovery
  loops; ignore a prune error after logging it.
- Host builds `PgPaymentRateLimiter` and passes it to both constructors.

- [x] **Step 3: Write service and route tests**

```rust
#[tokio::test]
async fn create_is_rate_limited_per_payer() {
    // default policy (10/min): the 11th -> PAYMENT_RATE_LIMITED
}

#[tokio::test]
async fn limiter_store_failure_fails_closed() {
    // limiter returns Err; expect Unavailable (503), and the fake adapter saw 0 calls
}

#[tokio::test]
async fn callback_is_rate_limited_by_binding() { /* route returns 429 */ }
```

The route test builds `PaymentWebhookService::new(...).with_rate_limiter(
Arc::new(MemoryPaymentRateLimiter::new(clock)))`; add the same construction to
`native_flow.rs` and the `routes_member.rs` test module.

- [x] **Step 4: Add schema assertion**

In `tests/schema.rs`, append `"payment-rate-limits"` to the exact fragment-name
vector and assert the SQL contains `payment_rate_limits` and
`payment_rate_limits_window_idx`.

- [x] **Step 5: Run task tests**

```text
cargo test -p forge-module-payment --test service rate_limit
cargo test -p forge-module-payment --test webhooks rate_limit
cargo test -p forge-module-payment --test schema
cargo check -p forge-admin-server
```

- [ ] **Step 6: Commit** (deferred — commits only on explicit request)

```bash
git add crates/modules/forge-module-payment apps/forge-admin/server/src/host.rs
git commit -m "feat(payment): add shared rate limits for create/refund/callbacks"
```

---

### Task 8: Health and CSV report

**Files**
- Modify: `crates/modules/forge-module-payment/src/store/mod.rs`
- Modify: `crates/modules/forge-module-payment/src/store/memory.rs`
- Modify: `crates/modules/forge-module-payment/src/store/postgres.rs`
- Modify: `crates/modules/forge-module-payment/src/admin_routes.rs`
- Modify: `crates/modules/forge-module-payment/Cargo.toml` (add `chrono` for
  `YYYY-MM-DD` parsing)
- Test: `crates/modules/forge-module-payment/tests/store.rs`
- Test: `crates/modules/forge-module-payment/src/admin_routes.rs` (pure tests)
- Test: `crates/modules/forge-module-payment/tests/pg_store.rs` (Task 10)

**Interfaces**
- Consumes: `PaymentStore`.
- Produces: `PaymentHealth`, `payment_health`, `list_attempts_between`,
  `list_refunds_between`, `render_payment_report_csv`,
  `parse_report_range`; admin routes. `PaymentHealth` fields are
  `pending_over_35m`, `unknown_over_15m`, `refund_pending_over_30m`,
  `notifications_last_hour`.

- [x] **Step 1: Write store and renderer tests**

- Memory store: create attempts `pending` (created 100), `unknown` (created
  2_000), one refund `pending` (created 100), one notification (created 2_950);
  call `payment_health("acme", 3_000)` and assert counts 1/1/1/1.
- Pure CSV test: two attempts + one refund → header exactly as spec §8.2 and
  three rows; amounts and RFC3339 timestamps render correctly.
- Range test: `from > to` and 32-day range → `Err`.

- [x] **Step 2: Implement store queries**

Memory: filter by tenant and timestamps.
Postgres:
```sql
-- health counts in one query with FILTER
SELECT
  count(*) FILTER (WHERE status='pending' AND created_at <= to_timestamp($2 - 2_100)),
  count(*) FILTER (WHERE status='unknown' AND created_at <= to_timestamp($2 - 900))
FROM payment_attempts WHERE tenant_id=$1;
-- refunds and notifications similarly
```
`list_*_between` use `created_at >= to_timestamp($2) AND created_at < to_timestamp($3)`
with `ORDER BY created_at, id LIMIT $4`.

- [x] **Step 3: Add admin handlers**

- Add `chrono = { version = "0.4", default-features = false, features = ["std"] }`
  to the payment crate.
- `GET /admin/payment-health` permission `payment.access`.
- `GET /admin/payment-report` permission `payment.access`; parse `from`/`to`
  as UTC dates with `NaiveDate::parse_from_str("%Y-%m-%d")`; reject a range over
  31 days; return CSV with `Content-Disposition`.
- Add route catalog entries.

- [x] **Step 4: Test handlers**

Inside `admin_routes.rs` tests, call the pure `parse_report_range` and
`render_payment_report_csv`; assert invalid ranges are `BadRequest` and the
catalog mounts both routes. Call both handlers with a user lacking
`payment.access` and assert `Forbidden`.

- [x] **Step 5: Run task tests**

```text
cargo test -p forge-module-payment --test store payment_health
cargo test -p forge-module-payment --lib admin_routes
```

- [ ] **Step 6: Commit** (deferred — commits only on explicit request)

```bash
git add crates/modules/forge-module-payment
git commit -m "feat(payment): add payment health and CSV report"
```

**Checkpoint C (Tasks 6-8):** run the admin route catalog test and the full
module suite; verify health/report are read-only and permission-gated.

---

### Task 9: Metrics outcomes and operations docs

**Files**
- Modify: `crates/modules/forge-module-payment/src/service.rs`
- Modify: `crates/modules/forge-module-payment/src/webhooks.rs`
- Modify: `crates/modules/forge-module-payment/src/reconcile.rs`
- Modify: `crates/modules/forge-module-orders/src/payment_bridge.rs`
- Test: `crates/modules/forge-module-orders/tests/payment_bridge.rs`
- Modify: `docs/ops/DASHBOARDS.md`
- Modify: `docs/ops/RUNBOOKS.md`
- Modify: `docs/CONFIGURATION.md`
- Modify: `CHANGELOG.md`

**Interfaces**
- Consumes: existing `forge_web_axum::record_domain_event`.
- Produces: bounded outcomes from spec §12; documented dashboards/runbook.

- [x] **Step 1: Add the bounded outcome calls**

Use only the spec §12 strings. Examples:
- create success: `record_domain_event("payment", "created")`;
- idempotent replay: `"idempotent_replay"`;
- active reuse: `"active_attempt_reused"`;
- create timeout/unavailable: `"unknown"` (already emitted; keep it);
- provider error: `"provider_error"`;
- expiry: `"expired"`;
- callback: `record_domain_event("payment_callback", "accepted" | "rejected" | "duplicate" | "late_paid" | "verify_failed")`;
- reconcile: `"converged" | "expired" | "order_not_found" | "retry"`;
- refund: `"created" | "pending" | "succeeded" | "failed" | "recovered" | "ack" | "stale" | "replayed" | "rejected" | "over_refund"`;
- settlement: `record_domain_event("payment_settlement", "conflict")`.
- limiter block: `record_domain_event("payment_rate_limit", "blocked")`;
- signature failure: `record_domain_failure(forge_web_axum::DOMAIN_WEBHOOK)`.

- [x] **Step 1b: Distinguish settlement conflict from duplicate**

In `OrdersSettlementSink::payment_settled`, when
`mark_paid_from_payment` returns 0 rows, re-read the order status:
- `paid` → `AlreadyApplied` (acknowledged duplicate);
- anything else → `tracing::error!` and return `PaymentError::Conflict`, so the
  job does not report success.
In `PaymentSettlementJob`, map that conflict to
`record_domain_event("payment_settlement", "conflict")` before returning the
job error (the orders module has no web dependency and must not gain one).
Extend `tests/payment_bridge.rs` with a fake executor that returns `draft` on
the first `fetch_one`, then changes to `cancelled` and makes the UPDATE return
0 rows; assert `Conflict` after the re-read. Add a payment-job test that asserts
the conflict outcome is recorded.

- [x] **Step 2: Verify no unbounded strings**

Run: `rg 'record_domain_event\("payment' crates/modules/forge-module-payment/src crates/modules/forge-module-orders/src`
Expected: only the documented outcome strings.

- [x] **Step 3: Update ops docs**

- `DASHBOARDS.md`: panels and PromQL for
  `forge_domain_events_total{kind="payment"}`, `kind="payment_callback"`,
  `kind="payment_reconcile"`, `kind="payment_refund"`, and
  `forge_domain_failures_total{kind="webhook"}`; link `payment-health`.
- `RUNBOOKS.md`: stuck payment (health endpoint + reconcile/close), refund
  pending, signature failure burst, late-paid-after-expiry manual refund review,
  settlement conflict, rate-limit block, migration preflight.
- `CONFIGURATION.md`: TTL constant, rate limits, health thresholds, refund
  notify URL, admin report.
- `CHANGELOG.md`: one entry under Unreleased.

- [ ] **Step 4: Run docs/standards checks** (deferred with Task 10 final verification)

```text
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

- [ ] **Step 5: Commit** (deferred — commits only on explicit request)

```bash
git add crates/modules/forge-module-payment crates/modules/forge-module-orders \
        docs/ops docs/CONFIGURATION.md CHANGELOG.md
git commit -m "docs(payment): document hardening metrics and runbooks"
```

---

### Task 10: Postgres concurrency tests and rollout preflight

**Files**
- Create: `crates/modules/forge-module-payment/tests/pg_store.rs`
- Modify: `docs/UPGRADING.md`
- Modify: `docs/ops/RUNBOOKS.md`

**Interfaces**
- Consumes: all prior tasks.
- Produces: env-gated concurrency evidence; migration preflight SQL.

- [x] **Step 1: Add the env-gated Postgres suite**

```rust
#![cfg(feature = "postgres")]

#[tokio::test]
async fn concurrent_idempotent_create_keeps_one_attempt() {
    let Ok(url) = std::env::var("FORGE_TEST_DATABASE_URL") else {
        assert!(
            std::env::var("FORGE_REQUIRE_PG_TESTS").is_err(),
            "FORGE_REQUIRE_PG_TESTS=1 but FORGE_TEST_DATABASE_URL is unset"
        );
        return;
    };
    let db = PgDatabase::connect(&url).await.unwrap();
    // apply payment_migration_fragments(), truncate payment tables, then run
    // two create_attempt calls concurrently.
    // Assert: one Created, one Existing, one row.
}

#[tokio::test]
async fn concurrent_distinct_keys_keep_one_active_attempt() { /* partial index */ }

#[tokio::test]
async fn duplicate_callback_inserts_one_notification_and_event() { /* apply_notification twice */ }

#[tokio::test]
async fn expiry_health_and_shared_rate_limit_queries() { /* fill rows, assert */ }

#[tokio::test]
async fn expires_at_round_trips_through_postgres() {
    // create with expires_at 1_900; get_attempt returns Some(1_900)
}
```

Use `tokio::join!` for concurrency; assert via `get_attempt`/`count(*)`.
Keep each test independent by truncating
`payment_attempts, payment_notifications, payment_refunds, payment_rate_limits`.

- [x] **Step 2: Run with Postgres**

```text
FORGE_TEST_DATABASE_URL=postgres://... FORGE_REQUIRE_PG_TESTS=1 \
  cargo test -p forge-module-payment --features postgres --test pg_store -- --nocapture
```
Expected: all pass with `running N tests` (N > 0) and no ignored tests; the
release record captures that output. Without the env var the test returns early
only when `FORGE_REQUIRE_PG_TESTS` is unset; in release mode it fails loudly.

- [x] **Step 3: Add migration preflight and rollback notes**

`docs/UPGRADING.md` and `RUNBOOKS.md`:
- preflight SQL for duplicate active attempts before the fragment-6 index
  (already in the review);
- fragment 7 creates a new table, non-destructive;
- attempts created before deploy have `expires_at = NULL`;
- rollback ignores new table/TTL.

- [x] **Step 4: Final verification** (focused package tests + host check)

```text
cargo test -p forge-module-payment -p forge-module-payment-api \
           -p forge-module-integrations-api \
           -p forge-payment-alipay -p forge-payment-wechat \
           -p forge-module-orders --tests
cargo check -p forge-admin-server
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

- [ ] **Step 5: Commit** (deferred — commits only on explicit request)

```bash
git add crates/modules/forge-module-payment/tests/pg_store.rs docs/UPGRADING.md docs/ops/RUNBOOKS.md
git commit -m "test(payment): add postgres concurrency coverage and rollout notes"
```

---

## Self-Review

**Spec coverage**

| Spec | Task |
| --- | --- |
| G1 / D1 / D2 / D3 / D4 / AC1 / AC2 | Tasks 1-2 |
| G2 / D5 / AC3 | Task 3 |
| G3 / D6 / D7 / AC4 | Tasks 4-5 |
| G5 / D8 / AC5 | Task 6 |
| G4 / D9 / AC6 | Task 7 |
| G6 / D10 / D11 / AC7 | Task 8 |
| D12 capability gate | Task 2 |
| AC10 no C-end shape change | Tasks 1-8 |
| D13 / AC2 | Task 2 |
| D14 / AC9 | Task 9 |
| AC8 | Task 10 |
| D15 / AC5 tenant mode | Task 6 |
| AC11 settlement conflict | Task 9 |

**Placeholder scan:** no `TODO`, `TBD`, or "implement later" steps; every test
and interface is named.

**Type consistency:** `PaymentOrderRequest.{timeout_minutes, expires_at_unix}`,
`PaymentError::{OrderNotFound, RateLimited, Unavailable}`,
`PaymentProviderRuntime.refund_verifier`,
`PaymentBindingRuntime.refund_verifier`, `PaymentOperatorService`,
`PaymentRateLimiter`, `PaymentHealth`, `list_expirable_attempts`,
`terminate_attempt`, `get_refund_by_out_refund_no`, `payment_health`,
`list_attempts_between`, `list_refunds_between` are used consistently across
tasks.

**Construction-site checklist:** every `PaymentProviderRuntime`,
`PaymentBindingRuntime`, `PaymentModuleRuntime`, `PaymentAdminState`, and
`PaymentOrderRequest` literal is updated in the task that changes its type,
including host wiring and tests. `PaymentPublicState` is unchanged because the
webhook limiter is injected into `PaymentWebhookService`.

**Sequencing:** Tasks 1→2→3 (lifecycle), 4→5 (refund), 6→8 (operations),
9→10 (docs/verification). Checkpoints A–C are independently shippable.

## Execution Handoff

Plan complete and saved to
`docs/superpowers/plans/2026-12-10-payment-hardening-implementation.md`.

**Execution mode (fixed):** Inline in the current session, no subagents.
Skip commit steps unless the user explicitly requests commits.
Checkpoints A / B / C remain the review gates between phase groups.
