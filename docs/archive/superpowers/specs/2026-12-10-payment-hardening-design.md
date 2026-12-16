> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Payment Hardening v2 Design

Status: Implemented (Tasks 1–10 landed 2026-12-11; commits deferred)

Date: 2026-12-10

Review input: `docs/security/PAYMENT-REVIEW-2026-12-10.md`

Extends: `docs/ADR/027-payment-architecture.md` (Amendment 2026-12-10)

## 1. Context

The 2026-12-10 review fixed the release-blocking protocol defects and the first
round of money-safety controls:

- WeChat merchant order numbers fit the provider's 6-32 character limit.
- Alipay APP returns a signed order string instead of a gateway URL.
- One live attempt per `(tenant, source, payable)` (partial unique index).
- Duplicate callbacks no longer emit a second `payment.settled` event.
- Reads and refunds use the attempt snapshot as the amount authority.
- WeChat `PAYERROR` is terminal `failed`; `succeeded` is derived from
  `trade_state`.
- Provider trust keys are selected inside their validity window.
- Admin upsert cannot cross tenant boundaries.
- Pending refunds are re-queried by the recovery job.

The remaining gaps are operational and lifecycle gaps, not protocol blockers:

1. Abandoned `pending` attempts never expire, and the new one-live-attempt
   invariant means they can block a fresh payment for the same payable.
2. A provider "order does not exist" answer is treated as transient, so an
   `unknown` attempt can be reconciled forever.
3. Refunds rely on polling; WeChat refund notifications are not verified or
   applied. A refund can stay `pending` for an unbounded time.
4. C-end payment/refund and webhook verification have no abuse controls.
5. Operators cannot refund or inspect a failed attempt from Admin.
6. There is no single view of stuck payments, signature failures, or a
   reconcilable daily report.

## 2. Goals

- G1: Every attempt has a bounded lifetime; abandoned attempts are closed at the
  provider and reach a local terminal state without endangering a successful
  payment.
- G2: Provider "order not found" is classified explicitly and resolved after a
  grace period instead of retrying forever.
- G3: WeChat refund notifications are verified, matched, applied idempotently,
  and acknowledged; polling remains a fallback.
- G4: Payment creation, refunds, and provider callbacks are rate-limited through
  a shared store so limits hold across replicas.
- G5: Operators can issue tenant-scoped refunds and inspect attempt/refund
  details with permission, audit, and no payer-session requirement.
- G6: Stuck payments and daily attempt/refund flows are observable through a
  bounded health endpoint, a CSV report, and documented metrics.

## 3. Non-goals

- A general ledger, accounting system, or settlement-fee accounting.
- Multi-tenant member identity: the member module has no tenant dimension, so
  C-end payments remain in the `default` tenant in this delivery. This requires a
  member data-model change and is tracked separately.
- New providers, 3DS/SCA, partial capture, chargeback automation, or refund
  approval workflows.
- Changing the provider SDKs (`wxpay-rs`, Alipay) or adding a second payment
  authority.
- Per-method TTL configuration and Admin UI for TTL/rate limits.
- Auto-refunding a duplicate successful payment (prevented by the live-attempt
  invariant; legacy duplicates require an operator).

## 4. Scope and Phases

Each phase is independently shippable and testable.

| Phase | Contents | Outcome |
| --- | --- | --- |
| A. Lifecycle safety | Attempt TTL, provider timeout, auto-close, not-found terminal | No stuck `pending`/`unknown` attempts |
| B. Refund completion | WeChat refund notification, refund webhook, idempotent apply | Refunds converge without polling dependence |
| C. Abuse and operations | Shared rate limiter, operator refund/detail, health, CSV report | Safe and operable under load and incidents |
| D. Verification and rollout | Postgres concurrency tests, migration preflight, runbooks | Release evidence |

## 5. Decisions

| ID | Decision | Value |
| --- | --- | --- |
| D1 | Attempt TTL | `PAYMENT_ATTEMPT_TTL_SECS = 1_800` (30 minutes), constant in `forge-module-payment`; persisted as `expires_at_unix` |
| D2 | Expiry mechanism | Recovery scans every non-terminal attempt (`submitting`, `pending`, `unknown`) with `expires_at <= now` once per minute; `submitting` first transitions to `unknown`, then `payment.reconcile` closes at the provider and transitions to `expired` |
| D3 | WeChat provider expiry | Use `create_order_with_options` with `PaymentOptions.time_expire` (RFC3339) set to the attempt expiry; keep the local 30-minute close as a second line of defence |
| D4 | Alipay provider expiry | Add `timeout_express=30m` to `biz_content` for page/wap/app/mini creation |
| D5 | Not-found classification | New `PaymentError::OrderNotFound`; adapters map `ORDER_NOT_EXIST` / `ACQ.TRADE_NOT_EXIST`; reconcile holds `unknown` until `PAYMENT_ORDER_NOT_FOUND_GRACE_SECS = 600` measured from `created_at_unix`, then transitions to `expired` with `failure_code = PAYMENT_ORDER_NOT_FOUND` |
| D6 | Refund notification | WeChat only; dedicated `POST /webhooks/payment/{provider}/{binding_public_id}/refund`; Alipay refunds remain synchronous |
| D7 | Refund notification mapping | `SUCCESS -> succeeded`, `ABNORMAL -> failed` (`PAYMENT_REFUND_ABNORMAL`) **while retaining its amount reservation and enqueuing a refund reconcile job**, `CLOSED -> closed`; `failed -> succeeded` is allowed if a later SUCCESS arrives (emit `payment_refund/recovered`), while `succeeded/closed` are final and later notifications are acknowledged as stale |
| D8 | Operator refund | New `PaymentOperatorService`; tenant from the admin session; no payer ownership check; permission `payment.refund`; audit action `payment.refund.operator` |
| D9 | Rate limits | Shared Postgres window per key; create `10/min/payer`, refund `5/min/payer`, webhook `6_000/min/binding` (provider retries on 429); count signature failures separately as global `payment_callback/verify_failed` and alert at 60/min; per-binding attribution is deferred because the bounded event API has no label dimension; fail closed with `PAYMENT_UNAVAILABLE`/503 on limiter store errors |
| D10 | Health thresholds | `pending_over_35m` (TTL+5m), `unknown_over_15m` (not-found grace+5m), `refund_pending_over_30m`, `notifications_last_hour` |
| D11 | Report | `GET /admin/payment-report?from=YYYY-MM-DD&to=YYYY-MM-DD`; UTC days; maximum 31 days; CSV with attempts and refunds |
| D12 | Adapter capability gate | An enabled method requires an adapter with `query_order` and `close_order`; `validate_method` builds the runtime and fails the save, and snapshot publication rechecks |
| D13 | Late callback after expiry | Return conflict, record `Rejected` with `PAYMENT_LATE_CALLBACK`, emit `payment_callback/rejected` and `payment_callback/late_paid`, and surface it in health/rejected notifications for manual refund review; never settle automatically. A close that races a successful payment fails at the provider and the next reconcile settles |
| D14 | Metrics | Existing bounded `record_domain_event(kind, outcome)` only; no new metrics backend or unbounded labels |
| D15 | Tenant source | Operator routes use the shared session-tenant helper. In the current single-tenant deployment a missing attribute resolves to `default`; cross-tenant isolation is claimed only for deployments that populate the attribute and enable required tenant scope. Multi-tenant auth remains out of scope |

## 6. Domain and State Changes

### 6.1 Payment Attempt

Existing statuses and transitions stay. Three transitions become reachable in
more cases:

- `submitting -> unknown -> expired`: recovery first classifies an in-flight
  create as unknown, then the expiry scan reconciles it.
- `pending -> expired`: reconciler confirmed the provider order is still unpaid,
  then `close_order` succeeded.
- `unknown -> expired`: provider returned `OrderNotFound` after the grace period,
  or close succeeded after the provider no longer knows the order.

Invariants:

- An attempt with `expires_at_unix = NULL` is never auto-expired (legacy rows).
- `expired` is terminal; no callback may settle it.
- Expiry is evaluated only when the provider reports `pending`/`unknown` after
  amount and currency validation. A `paid` query settles and is never closed;
  an amount mismatch is a settlement conflict that stays open for operators and
  is never closed.
- `close_order` failure keeps the attempt in its current status; the job retries.
- A paid callback for an `expired` attempt is recorded as `Rejected` with
  `PAYMENT_LATE_CALLBACK`, emits `rejected` and `late_paid`, and appears in the
  health/rejected-notification view for
  manual refund review; it is not auto-settled because the local close already
  told the provider the order is closed.

### 6.2 Refund

Existing statuses stay. WeChat refund notifications may move:

- `pending | unknown | submitting -> succeeded`
- `pending | unknown | submitting -> failed` (ABNORMAL; this refund still
  reserves its amount because a late SUCCESS is possible)
- `pending | unknown | submitting -> closed` (CLOSED)
- `failed -> succeeded` (late SUCCESS after ABNORMAL; emits
  `payment_refund/recovered`)

A notification for a refund that is already `succeeded` or `closed` is
acknowledged without a state change and emits `stale`. A notification whose
refund, attempt, binding, merchant, amount, or currency does not match is
rejected and emits `payment_refund/rejected`; refund notifications are not
stored in the payment-notification table (that table is payment-only), so the
bounded event is the audit trail for this class.

Capacity invariant: the sum of succeeded refunds plus refunds that still reserve
(including ABNORMAL failures) must never exceed `attempt.amount_minor`. Both
`create_refund` and the `-> succeeded` transition enforce this at the store
boundary, so a late SUCCESS cannot silently create an over-refund.

## 7. Contracts

### 7.1 `forge-module-payment-api`

```rust
// types.rs
pub const PAYMENT_ATTEMPT_TTL_SECS: u64 = 1_800;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentAttemptDetail {
    pub id: PaymentAttemptId,
    pub method_id: PaymentMethodId,
    pub binding_id: PaymentBindingId,
    pub scene: PaymentScene,
    pub application_id: String,
    pub merchant_credential_id: String,
    pub source: String,
    pub payable_id: String,
    pub out_trade_no: String,
    pub provider_trade_no: Option<String>,
    pub amount_minor: i64,
    pub currency: String,
    pub status: PaymentAttemptStatus,
    pub action: Option<PaymentAction>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub expires_at_unix: Option<u64>,
    pub paid_at_unix: Option<u64>,
    pub created_at_unix: u64,
    pub updated_at_unix: u64,
    pub config_version: u64,
    pub merchant_key_version_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentRefundDetail {
    pub id: PaymentRefundId,
    pub attempt_id: PaymentAttemptId,
    pub out_refund_no: String,
    pub provider_refund_id: Option<String>,
    pub status: PaymentRefundStatus,
    pub amount_minor: i64,
    pub currency: String,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub created_at_unix: u64,
    pub updated_at_unix: u64,
}
```

```rust
// adapter.rs
pub struct PaymentOrderRequest {
    // existing fields unchanged
    pub timeout_minutes: Option<u32>,
    pub expires_at_unix: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedRefundNotification {
    pub provider_event_id: String,
    pub provider_refund_id: String,
    pub out_refund_no: String,
    pub out_trade_no: String,
    pub merchant_id: String,
    pub amount_minor: i64,
    pub currency: String,
    pub refund_status: String, // SUCCESS | ABNORMAL | CLOSED
}

pub trait PaymentRefundNotificationVerifier: Send + Sync {
    fn provider(&self) -> ProviderKey;

    fn verify_refund_notification<'a>(
        &'a self,
        context: &'a NotificationContext,
        raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedRefundNotification>;
}

pub struct PaymentProviderRuntime {
    pub adapters: Vec<Arc<dyn PaymentAdapter>>,
    pub verifier: Arc<dyn PaymentNotificationVerifier>,
    pub refund_verifier: Option<Arc<dyn PaymentRefundNotificationVerifier>>,
}
```

```rust
// error.rs
PaymentError::OrderNotFound(String)   // code PAYMENT_ORDER_NOT_FOUND
PaymentError::RateLimited(String)     // code PAYMENT_RATE_LIMITED
PaymentError::Unavailable(String)     // code PAYMENT_UNAVAILABLE
```

```rust
// service.rs
pub trait PaymentOperatorService: Send + Sync {
    fn attempt_detail<'a>(
        &'a self,
        tenant_id: &'a str,
        attempt_id: &'a PaymentAttemptId,
    ) -> PaymentFuture<'a, PaymentAttemptDetail>;

    fn refund_as_operator<'a>(
        &'a self,
        tenant_id: &'a str,
        input: CreateRefundInput,
    ) -> PaymentFuture<'a, OperatorRefundOutcome>;

    fn refund_detail<'a>(
        &'a self,
        tenant_id: &'a str,
        refund_id: &'a PaymentRefundId,
    ) -> PaymentFuture<'a, PaymentRefundDetail>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorRefundOutcome {
    pub refund: PaymentRefundDetail,
    pub replayed: bool,
}
```

`DefaultPaymentService` implements both `PaymentService` and
`PaymentOperatorService`. The operator refund path still:
- loads the attempt by `tenant_id`;
- validates `amount_minor > 0` and `amount_minor <= attempt.amount_minor - reserved`;
- reuses the same idempotency and provider-call logic;
- does not resolve the payable and does not require a payer principal.
The Admin handler writes the audit row only when `replayed == false`; the
payload includes `attempt_id`, `amount_minor`, `idempotency_key`, and `reason`.

### 7.2 Payment Module (internal)

```rust
// rate_limit.rs
pub trait PaymentRateLimiter: Send + Sync {
    /// Returns true when the hit is allowed; false when the window is exhausted.
    fn hit<'a>(
        &'a self,
        key: &'a str,
        limit: u32,
        window_secs: u64,
    ) -> PaymentFuture<'a, bool>;

    /// Deletes rows whose window started before the cutoff. Bounded by `limit`.
    fn prune_before<'a>(
        &'a self,
        cutoff_unix: u64,
        limit: u64,
    ) -> PaymentFuture<'a, u64>;
}

pub struct PgPaymentRateLimiter { /* PgDatabase */ }
pub struct MemoryPaymentRateLimiter { /* Mutex<BTreeMap<String, Window>> */ }

#[derive(Debug, Clone, Copy)]
pub struct PaymentRateLimits {
    pub create_per_minute: u32,   // default 10
    pub refund_per_minute: u32,   // default 5
    pub webhook_per_minute: u32,  // default 6_000
}

impl Default for PaymentRateLimits { /* values above */ }
```

```rust
// store/mod.rs additions
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentHealth {
    pub pending_over_35m: u64,
    pub unknown_over_15m: u64,
    pub refund_pending_over_30m: u64,
    pub notifications_last_hour: u64,
}

async fn list_expirable_attempts(
    &self,
    cutoff_unix: u64,
    limit: u64,
) -> Result<Vec<PaymentAttemptRecord>, String>;

async fn get_refund_by_out_refund_no(
    &self,
    tenant_id: &str,
    out_refund_no: &str,
) -> Result<Option<PaymentRefundRecord>, String>;

async fn payment_health(
    &self,
    tenant_id: &str,
    now_unix: u64,
) -> Result<PaymentHealth, String>;

async fn list_attempts_between(
    &self,
    tenant_id: &str,
    from_unix: u64,
    to_unix: u64,
    limit: u64,
) -> Result<Vec<PaymentAttemptRecord>, String>;

async fn list_refunds_between(
    &self,
    tenant_id: &str,
    from_unix: u64,
    to_unix: u64,
    limit: u64,
) -> Result<Vec<PaymentRefundRecord>, String>;
```

`PaymentRuntimeSnapshot` / `PaymentBindingRuntime` add
`refund_verifier: Option<Arc<dyn PaymentRefundNotificationVerifier>>`.
`PaymentModuleRuntime` adds `operator: Arc<dyn PaymentOperatorService>`.
The limiter is injected into `DefaultPaymentService` and
`PaymentWebhookService` through builders; it is not part of the module runtime
snapshot. `PaymentRecovery::with_rate_limiter` optionally prunes limiter rows
older than 24 hours on each run (bounded to 1,000 rows).

## 8. Routes

Existing C-end routes are unchanged except the new 429 mapping and
`expires_at` in attempt details (not exposed to C-end; only Admin detail).

### 8.1 Refund callback

```http
POST /webhooks/payment/{provider}/{binding_public_id}/refund
```

- Resolves the binding, selects `refund_verifier`, verifies and decrypts the
  original body (WeChat v3).
- Matches refund by `(tenant_id, out_refund_no)`.
- Validates attempt belongs to the binding, provider matches, `out_trade_no`,
  merchant, amount, and currency match.
- Applies the mapped status with compare-and-set; duplicate/stale notifications
  are acknowledged.
- Returns WeChat's JSON ACK (`{"code":"SUCCESS","message":"成功"}`) on success.
- Unknown refund returns 404, so the provider retries while ops investigates.
- If the binding has no refund verifier, returns 404.

### 8.2 Admin

Read routes use the existing `payment.query`; aggregate health/report use
`payment.access`; write routes require `payment.refund`.

| Method | Path | Permission | Body | Response |
| --- | --- | --- | --- | --- |
| GET | `/admin/payment-attempts/{id}` | `payment.query` | — | `{ "data": PaymentAttemptDetail }` |
| POST | `/admin/payment-attempts/{id}/refunds` | `payment.refund` | `{ amount_minor, idempotency_key, reason? }` | `{ "data": PaymentRefundDetail }` |
| GET | `/admin/payment-refunds/{id}` | `payment.query` | — | `{ "data": PaymentRefundDetail }` |
| GET | `/admin/payment-health` | `payment.access` | — | `{ "data": PaymentHealth }` |
| GET | `/admin/payment-report?from=YYYY-MM-DD&to=YYYY-MM-DD` | `payment.access` | — | `text/csv` |

Audit payload for operator refund:
`{"attempt_id":"...","amount_minor":123,"idempotency_key":"...","reason":"..."}`,
action `payment.refund.operator`, resource id = refund id. A replay with the same
idempotency key returns the existing refund and emits `payment_refund/replayed`
without a second audit row.

Report CSV header:

```text
kind,id,attempt_id,tenant_id,provider,scene,binding_id,out_trade_no,provider_trade_no,amount_minor,currency,status,created_at,paid_at,updated_at
```

Rows: attempts (`kind=attempt`, `attempt_id` empty) then refunds
(`kind=refund`, `attempt_id` set); dates RFC3339 UTC; limit 100,000 rows; a range
longer than 31 days or `from > to` returns 400.

## 9. Persistence

- `payment_attempts.expires_at` already exists; it is now written at creation and
  read for expiry.
- New migration fragment 7 `payment-rate-limits`:

```sql
CREATE TABLE IF NOT EXISTS payment_rate_limits (
    scope_key TEXT PRIMARY KEY,
    window_started_at TIMESTAMPTZ NOT NULL,
    count INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS payment_rate_limits_window_idx
    ON payment_rate_limits (window_started_at);
```

- No change to attempt/refund/notification tables.
- The recovery job prunes rate-limit rows whose window started more than 24 hours
  ago (bounded to 1,000 rows per run), because payer-key cardinality grows even
  though each key is one row.

## 10. Security Controls

- Refund notifications use the same raw-byte signature/decryption path as payment
  notifications; no parsed-then-verified fallback.
- Refund notification matching is binding + tenant + merchant + amount +
  currency + trade number; a mismatch is a rejection, never a best-effort apply.
- Operator refunds are tenant-scoped by the admin session, permission-checked,
  and audited. They never accept a tenant or payer from the request body. In the
  current single-tenant deployment a missing attribute resolves to `default`;
  cross-tenant isolation is not claimed until member/admin sessions carry a
  tenant and required tenant scope is enabled. The negative test sets an
  explicit tenant attribute.
- Rate limiting fails closed: a limiter store error returns 503, not unlimited
  traffic.
- Webhook rate limiting happens before verification to bound RSA/decrypt work.
- Secrets, provider payloads, and decrypted notification bodies are never logged
  or returned in health/report responses.
- `PaymentAttemptDetail` may include `failure_message`; it is Admin-only.

## 11. Failure Matrix

| Scenario | Expected behavior |
| --- | --- |
| Expiry check sees provider paid | Settle, no close |
| Expiry scan sees `submitting` past `expires_at` | Transition to `unknown`, then reconcile |
| Expiry check sees pending, close succeeds | `expired`, no settlement |
| Expiry check sees pending, close fails | Retry job; status unchanged |
| Payment succeeds during close | Close fails; next reconcile sees paid and settles |
| Callback arrives for `expired` | 409, `Rejected` notification, `payment_callback/late_paid`, manual review, no settlement |
| Provider says order not found before grace | Stay `unknown`, retry |
| Provider says order not found after grace | `expired`, `PAYMENT_ORDER_NOT_FOUND` |
| Paid query with amount mismatch | `AmountMismatch`, no close, operator investigates |
| Refund notification SUCCESS | Refund `succeeded`, attempt derived status updated |
| Refund notification ABNORMAL | Refund `failed`, attempt derived status updated, alert event |
| Refund notification SUCCESS after ABNORMAL | Refund `succeeded`, `payment_refund/recovered` |
| Refund notification mismatch | 4xx, no state change |
| Refund notification duplicate/stale | 200 ACK, no state change |
| Limiter exhausted | 429 `PAYMENT_RATE_LIMITED` (webhook: 429) |
| Limiter store down | 503, no provider call |
| Operator refund on another tenant's attempt (explicit tenant attribute) | 404 |
| Report range invalid | 400 |
| Paid order settles but the order row changes concurrently | Re-read status; `AlreadyApplied` only if paid, otherwise `payment_settlement/conflict` |

## 12. Observability

Bounded domain events:

- `payment`: `created`, `idempotent_replay`, `active_attempt_reused`,
  `unknown`, `provider_error`, `expired`.
- `payment_callback`: `accepted`, `rejected`, `duplicate`, `late_paid`,
  `verify_failed`.
- `payment_reconcile`: `converged`, `expired`, `order_not_found`, `retry`.
- `payment_refund`: `created`, `pending`, `succeeded`, `failed`, `recovered`,
  `ack`, `stale`, `replayed`, `rejected`, `over_refund`.
- `payment_settlement`: `applied`, `already_applied`, `retry`, `conflict`.
- `payment_rate_limit`: `blocked`.
- `record_domain_failure(DOMAIN_WEBHOOK)` on signature/decryption failure.

Health endpoint provides DB-backed counts; dashboards use
`forge_domain_events_total{kind="payment",outcome=...}` and
`forge_domain_failures_total{kind="webhook"}` (see `docs/ops/DASHBOARDS.md`).

## 13. Test Plan

Unit/integration (no database):

- expiry: TTL persisted, Alipay `timeout_express`, WeChat `time_expire`,
  `submitting` past expiry, close-then-expire, paid wins, amount mismatch stays
  open, close failure retries, late callback flagged.
- not-found: before grace stays `unknown`, after grace `expired`.
- refund notification: verified/mapped, mismatch rejected, duplicate/stale ACK,
  ABNORMAL→SUCCESS recovery.
- operator refund: tenant scope, permission, audit, idempotency.
- rate limiter: memory window, 429, fail closed on error.
- health/report: counts, CSV rendering, range validation.
- config: enabled method requires `query_order + close_order`.
- settlement sink: 0-row update for a non-paid order is a conflict, not
  `AlreadyApplied`.

Postgres (`FORGE_TEST_DATABASE_URL`, skipped when unset):

- concurrent create with same idempotency key;
- concurrent create with different keys for one payable (partial unique index);
- two callbacks with the same event id produce one notification and one outbox;
- expiry scan and health queries;
- rate limiter shared across two store instances.

Provider contract:

- WeChat refund notification decrypt/verify/normalize; wrong amount/merchant
  rejected; `create_refund` sends the refund notify URL.
- Alipay order payload includes `timeout_express`; refund behavior unchanged.

Live sandbox remains opt-in (`FORGE_PAYMENT_LIVE=1`) and ignored by default.

## 14. Rollout

1. Deploy migration fragment 7 and the new code together (migrations run on
   startup).
2. Existing attempts have `expires_at = NULL` and are never auto-expired.
3. New attempts expire after 30 minutes; operators should expect auto-close.
4. If rollback is required, the previous binary ignores `expires_at` and the new
   table; no destructive step.
5. Before enabling the refund webhook, configure the WeChat refund notify URL
   derived from `public_url` and verify one sandbox refund end to end.
6. Run the Postgres concurrency suite and the migration preflight query from the
   review report before release.

## 15. Acceptance Criteria

- AC1: A created attempt has `expires_at_unix = created_at_unix + 1800`; the
  Alipay create payload contains `timeout_express=30m`; the WeChat create body
  contains an RFC3339 `time_expire` equal to that instant.
- AC2: An expired `submitting`/pending attempt reaches `unknown` and then
  `expired` via close; a provider `paid` result settles instead and is never
  closed.
- AC3: `OrderNotFound` before 600 seconds from `created_at_unix` keeps the
  attempt `unknown`; after 600 seconds it becomes `expired` with
  `failure_code=PAYMENT_ORDER_NOT_FOUND`.
- AC4: A valid WeChat refund notification updates the refund and derived attempt
  status; a duplicate does not change state; a mismatched amount is rejected.
  An ABNORMAL refund keeps its reservation, so a second full refund is rejected
  until the ABNORMAL refund becomes SUCCESS or CLOSED; a late SUCCESS cannot
  push the succeeded total above `attempt.amount_minor`.
- AC5: An operator refund on a tenant's paid attempt succeeds with permission and
  audit; without `payment.refund` it is 403; with an explicit tenant attribute,
  another tenant's attempt is 404. Multi-tenant fail-closed behavior is not
  claimed in v2 (see D15).
- AC6: The 11th create attempt in one minute for the same payer returns 429; two
  limiter instances share the window; a store error returns 503.
- AC7: Health counts and CSV rows match the store contents; invalid report ranges
  return 400.
- AC8: `FORGE_TEST_DATABASE_URL` set and `FORGE_REQUIRE_PG_TESTS=1`;
  `cargo test -p forge-module-payment --features postgres --test pg_store`
  passes with `running N tests` (N > 0) and no ignored tests, including the
  concurrency cases.
- AC9: `docs/ops/DASHBOARDS.md`, `docs/ops/RUNBOOKS.md`, and
  `docs/CONFIGURATION.md` document the TTL, limits, health, and report.
- AC10: No existing C-end request/response shape changes except the documented
  429 and the internal detail used by Admin.
- AC11: A settlement whose 0-row update is not explained by an already-paid order
  emits `payment_settlement/conflict` and does not return `AlreadyApplied`.

## 16. Open Questions

None. Values in §5 are fixed for v2. Earlier factual uncertainty about
`time_expire` is resolved (SDK supports it); per-method TTL and per-scene limits
remain explicitly deferred.

## 17. Explicit Decisions

- TTL is 30 minutes globally; no per-method override in v2.
- WeChat sets `time_expire` through `create_order_with_options`; the local close
  at 30 minutes remains as a second line of defence.
- Refund notifications are WeChat-only; Alipay refunds stay synchronous.
- Operator refunds are a separate contract, not a relaxed C-end refund.
- Rate limits are Postgres-backed for correctness, even at the cost of one
  write per create/refund/webhook.
- Health and report are read-only; no repair actions are added in v2.
