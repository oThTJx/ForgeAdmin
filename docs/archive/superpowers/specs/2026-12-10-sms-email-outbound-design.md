> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# SMS / Email Outbound Pipeline Design

Status: Revised after independent review (standards + plan-fidelity)

Date: 2026-12-10

Extends `2026-12-10-verification-messaging-design.md`: the verification
challenge lifecycle, channel policy, and provider adapters stay as designed
there; this document changes how verification *content* is produced and how
every outbound channel reports truth.

## 1. Context

Two outbound stacks do not meet the product bar:

- `forge-messaging-smtp` sends `text/plain` only, with subject and body as raw
  strings: verification mail hardcodes an English subject/body, no branding, no
  locale, no HTML, no unsubscribe header.
- `forge-messaging-sms` implements only `VerificationDelivery`. Every apply path
  swaps in `DisabledSmsTransport` ("generic SMS campaigns require an explicit
  campaign template contract"), so campaign SMS is impossible by construction.
- `forge_sms_templates` exists in the integrations DDL with zero references.
- `ChannelCapabilities` reports `email: true` unconditionally; without SMTP the
  host wires `LogEmailTransport` (log only). Operators select Email, see
  success, reach nobody.
- `notify_user` idempotency is an in-process `HashSet`: not shared, lost on
  restart, unbounded.
- Campaign fan-out runs inside the HTTP request; a failed `enqueue` leaves a
  `pending` row nothing revisits.
- Transports return `ApiError`/`String`, so a permanent address error is retried
  five times, and `sent` conflates accepted with delivered.

Mainstream products (Novu, Knock, Courier, Postmark, SendGrid, SES,
Aliyun/Tencent SMS) share one shape: template registry with locale and
variables, a policy layer (intent, consent, quiet hours), a delivery record
with provider identity and a classified outcome, and asynchronous fan-out with
scheduled retries.

## 2. Goals

1. One outbound pipeline — template → render → policy → delivery record →
   transport → classified outcome — for verification, `notify_user`, campaigns.
2. Capability reporting is true and computed from real state: driver
   configured, and for the selected intent a usable template exists.
3. Email is a first-class artifact: HTML + plain-text alternative, locale,
   sender display name, Reply-To, `List-Unsubscribe`,
   `List-Unsubscribe-Post`, `Auto-Submitted`, deterministic `Message-ID`.
4. Marketing email and SMS have a working opt-out that records a durable
   per-user opt-out; transactional messages are exempt from opt-out but remain
   subject to hard-bounce suppression.
5. SMS broadcast is real: approved provider templates are addressable business
   templates with typed parameters; Aliyun/Tencent implement `SmsTransport` for
   both intents; the host actually binds the vendor client to the campaign slot.
6. Campaign fan-out is asynchronous and restart-safe: frozen recipient
   snapshot, keyset paging, idempotent row inserts, per-delivery atomic claim,
   redispatch sweeper, at most one delivery per recipient/channel.
7. Idempotency is durable, shared, and claim/commit: one table, one protocol,
   legacy keys backfilled.
8. Outcomes are classified: permanent terminal, transient/rate-limited retried
   by the database, ambiguous outcomes and crashed leases `uncertain`, never
   auto-retried.
9. Addresses and recipient order are normalized once, in the contract crate and
   in the snapshot.

## 3. Non-goals

- No new provider families (SendGrid, SES, Resend, WhatsApp, push).
- No user-facing preference center; opt-out + suppression + intent cover
  compliance in this pass.
- No per-recipient locale: campaigns carry one operator-selected locale,
  `notify_user` one per call; both default `zh`.
- No delivered/opened/bounced tracking (no provider event source). `sent` means
  provider accepted; UI says 已受理 / Accepted.
- No rich-text WYSIWYG: controlled HTML + sandboxed preview.
- No scheduled campaigns, no per-provider QPS governor (see §17).
- No attachments, BCC, arbitrary header passthrough.
- No second HTTP framework, ORM, or resource cache.

## 4. Anti-goals

- Reporting a delivery that did not happen.
- Logging a verification code, full address, secret, or unsubscribe token.
- Exposing a per-recipient unsubscribe token to every delivery reader.
- Free-text SMS to providers that require approved templates.
- Compatibility aliases, dual reads, fallback drivers, or a second table for
  the same fact.

## 5. Approaches

**A. Patch in place** — keep `send(to, subject, body)`, add optional HTML.
Cheapest, cannot express provider template mapping, keeps capability lies and
request-path fan-out. Rejected.

**B. Unified pipeline (chosen)** — typed contracts, template registry, policy
layer, state machine with atomic claims, classified errors, job fan-out. Each
piece has one owner; the seams already exist.

**C. Separate notification product** — a Novu-like second app. Rejected:
ADR-021 forbids a second product surface.

## 6. Architecture

```text
forge-module-messaging-api
  Channel / MessageCategory / MessageIntent / MessageLocale
  EmailMessage, SmsMessage, DeliveryReceipt, SendError, SendErrorClass
  EmailTransport, SmsTransport, SenderInfo
  MessageTemplate, RenderedMessage, SmsTemplateMapping, SmsOptOut, TemplateCatalog
  normalize_address(channel, raw)
  ChannelCapability, ChannelCapabilities

forge-module-messaging
  template store + renderer, campaign email rendering
  campaign recipient snapshot, fan-out job, deliver job,
  redispatch sweeper, idempotency GC
  delivery state machine (claim / finish / defer / reset)
  idempotency store (claim → commit → release), opt-out store, suppression store
  unsubscribe signer + public routes
  templates as an Admin resource; preview/test-send routes

forge-module-member
  verification challenge lifecycle unchanged
  passes MessageLocale; its log SMS driver implements the new SmsTransport

forge-messaging-smtp
  EmailMessage → multipart/alternative + compliance headers
  VerificationDelivery renders `verification.code` via TemplateCatalog

forge-messaging-sms
  Aliyun / Tencent implement VerificationDelivery and SmsTransport
  mapping precedence: message mapping > provider config default

forge-admin-server
  wiring/messaging_runtime.rs builds catalog, signer, policy, stores
  injects them through ModuleBuilds; mounts public unsubscribe routes
  integrations apply binds the vendor client to the campaign SMS slot
```

No module reads another module's tables. Provider wire types stay in adapters.

## 7. Contracts

### 7.1 Enums and addresses

```rust
pub enum MessageIntent { Transactional, Marketing }
#[derive(Default)] pub enum MessageLocale { #[default] Zh, En }   // wire "zh" | "en"

pub fn normalize_address(channel: Channel, raw: &str) -> Result<String, AddressError>;
// email: trim, lowercase, validate via email_address::EmailAddress
// sms:   trim, strip spaces/-/(/)/. , keep leading '+', digits only, 6..=15 digits
// in_app: rejected
```

`normalize_verification_destination` becomes a thin wrapper so verification and
campaigns cannot drift.

### 7.2 Email

```rust
pub struct SenderInfo { pub driver: String, pub configured: bool, pub reason: Option<String> }

pub struct EmailMessage {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
    pub reply_to: Option<String>,
    pub list_unsubscribe: Option<ListUnsubscribe>,
    pub auto_submitted: bool,
    pub message_id: Option<String>,
}
pub struct ListUnsubscribe { pub url: String, pub one_click: bool }

pub trait EmailTransport: Send + Sync {
    fn sender(&self) -> SenderInfo;
    fn send<'a>(&'a self, message: &'a EmailMessage) -> SendFuture<'a, DeliveryReceipt>;
}
```

`send(to, subject, body)` is removed. SMTP adapter:

- `multipart/alternative` (text then html) when `html` is present;
- `From` with display name, optional `Reply-To`;
- `List-Unsubscribe`, `List-Unsubscribe-Post: List-Unsubscribe=One-Click`,
  `Auto-Submitted: auto-generated`;
- rejects CR/LF in header values and the address;
- deterministic `Message-ID: <uuid@from-domain>`, returned in the receipt;
- `connection_timeout` and `timeout` set on the correct builder slots.

### 7.3 SMS

```rust
pub struct SmsMessage {
    pub to: String,
    pub template_code: String,
    pub params: Vec<(String, String)>,   // provider key → value, mapping order
    pub text: String,                    // log/preview body, never sent as free text
    pub sign_name: Option<String>,
}

pub trait SmsTransport: Send + Sync {
    fn sender(&self) -> SenderInfo;
    fn send_message<'a>(&'a self, message: &'a SmsMessage) -> SendFuture<'a, DeliveryReceipt>;
}
```

The existing default `send_message` and the free-text `send(to, body)` are
deleted; `send_message` becomes the only method. Keyed params are required
because Aliyun's `TemplateParam` is a JSON object; Tencent sorts values by the
mapping's declared order.

Mapping precedence:

1. business template `SmsTemplateMapping { provider_key, template_code,
   param_keys: Vec<String>, opt_out: Option<SmsOptOut> }`;
2. otherwise the provider config default — Aliyun: `template_code` +
   `template_param_key`; Tencent: `template_id` + ordered `template_param_index`.
   This is the verification fallback and needs no business template.

Marketing SMS requires a mapping and a declared opt-out mode (§9.3).

### 7.4 Outcomes

```rust
pub struct DeliveryReceipt { pub provider_message_id: Option<String> }
pub enum SendErrorClass { Permanent, Transient, RateLimited, UnknownOutcome, Disabled }
pub struct SendError { pub class: SendErrorClass, pub code: Option<String>,
                       pub message: String, pub retry_after: Option<Duration> }
```

Classification precedence (one pure function per provider, shared with tests):

1. provider business code present (HTTP 200 + `Code`): table below;
2. HTTP status: 5xx → `Transient`; 4xx → `Permanent`;
3. no HTTP status (transport failure): request not written → `Transient`;
   request written → `UnknownOutcome`.

| Signal | Class |
|---|---|
| invalid address/number, template/sign mismatch, auth failure | Permanent |
| throttling (`isv.BUSINESS_LIMIT_CONTROL`, `LimitExceeded.*`), quota | RateLimited + `retry_after` |
| provider 5xx | Transient |
| provider 4xx (request malformed/auth) | Permanent |
| timeout/IO after the request may have been written | UnknownOutcome |
| driver not configured / log driver | Disabled |

SMTP: lettre permanent (5xx after DATA) → `Permanent`; transient (4xx) →
`Transient`; every other error (IO, timeout, TLS) → `UnknownOutcome`.

### 7.5 Capability (asynchronous, real state)

```rust
pub struct ChannelCapability {
    pub configured: bool,
    pub driver: String,                 // "log" | "smtp" | "aliyun_sms" | "tencent_sms" | "disabled"
    pub reason: Option<String>,
    pub supports_transactional: bool,
    pub supports_marketing: bool,
}
pub struct ChannelCapabilities { in_app, email, sms: ChannelCapability }

pub trait MessagePublisher {
    fn channel_capabilities(&self) -> MsgFuture<'_, ChannelCapabilities>;
}
```

`ChannelCapabilities::default()` reports everything unconfigured except
`in_app`, so a messaging-disabled host cannot claim email works.

Rules (evaluated by the publisher, which owns the template store read):

- `email.configured` = driver configured (SMTP) — false for log/disabled.
- `email.supports_transactional = configured && transactional email template`.
- `email.supports_marketing = configured && signer present (key + public URL)
  && marketing email template exists`.
- `sms.supports_transactional = configured && enabled transactional SMS template
  with a provider mapping`.
- `sms.supports_marketing = configured && enabled marketing SMS template with a
  provider mapping and a declared opt-out mode`.

Publish validation re-checks the same predicate; the UI is not the gate.

### 7.6 Locale source

- Verification: `VerificationRequest.locale`, default `zh`.
- Campaign: `messaging_campaigns.locale`, operator-selected, default `zh`.
- `notify_user`: optional `NotifyRequest.locale`, default `zh`.

No per-recipient locale (preference center = Not Doing). Repo BCP-47 tags
(`zh-CN`) map to `zh`; documented at the boundary.

## 8. Templates

### 8.1 Table (fragment 8)

```sql
CREATE TABLE messaging_templates (
    id TEXT PRIMARY KEY,
    template_key TEXT NOT NULL,
    channel TEXT NOT NULL CHECK (channel IN ('email','sms')),
    locale TEXT NOT NULL CHECK (locale IN ('zh','en')),
    category TEXT NOT NULL,
    intent TEXT NOT NULL CHECK (intent IN ('transactional','marketing')),
    subject TEXT,
    text_body TEXT NOT NULL DEFAULT '',
    html_body TEXT,
    variables JSONB NOT NULL DEFAULT '[]'::jsonb,
    sms_mapping JSONB,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    version INT NOT NULL DEFAULT 1,
    updated_by TEXT,
    updated_at BIGINT NOT NULL,
    created_at BIGINT NOT NULL,
    UNIQUE (template_key, channel, locale)
);
```

Seeded rows:

| key | channel | locales | intent | purpose |
|---|---|---|---|---|
| `verification.code` | email | zh, en | transactional | verification mail (HTML + text) |
| `verification.code` | sms | zh, en | transactional | template-editor preview only; runtime uses provider config |
| `notification.generic` | email | zh, en | transactional | `notify_user` and transactional campaign email |
| `notification.broadcast` | email | zh, en | marketing | `announce` campaign email; declares `unsubscribe_url` |
| `notification.transactional` | sms | zh, en | transactional | campaign SMS for system/security/ops/biz |
| `notification.broadcast` | sms | zh, en | marketing | campaign SMS for announce |

SMS campaign seeds start with `sms_mapping = null`; an operator maps them to
approved provider templates before the channel is selectable for that intent.

### 8.2 Rendering

- `{{name}}`; HTML-escaped in `html_body` only. Subject and text are plain text;
  CR/LF and control characters are stripped from the subject.
- Unknown placeholder, missing variable, or >64KB output → `ApiError::Invalid`.
- `variables` is the authoritative allowlist.
- Locale fallback exact → `zh` → error.
- `html_body` requires `text_body` (validated on save).

### 8.3 TemplateCatalog

```rust
pub trait TemplateCatalog: Send + Sync {
    fn render<'a>(&'a self, key: &'a str, channel: Channel,
                  locale: MessageLocale, vars: &'a BTreeMap<String, String>)
        -> TemplateFuture<'a, RenderedMessage>;
}
pub struct RenderedMessage {
    pub subject: Option<String>, pub text: String,
    pub html: Option<String>, pub sms_mapping: Option<SmsTemplateMapping>,
}
```

The SMTP adapter holds `Arc<dyn TemplateCatalog>` and renders
`verification.code`; `VerificationRequest` never carries a subject or body.

## 9. Policy

### 9.1 Intent

Derived from category: system/security/ops/biz → transactional; announce →
marketing. Stored for display, used for template and consent selection.
Cross-intent template use is `ApiError::Invalid`.

### 9.2 Consent

Delivery-time checks:

1. suppression by normalized address — every intent;
2. opt-out by `(user_id, channel)` — marketing only;
3. template availability for channel + intent;
4. marketing SMS window 08:00–21:00 Asia/Shanghai.

Publish rejects marketing SMS outside the window. A delivery that reaches the
boundary is **deferred** to the next opening (`defer_delivery`), never
permanently skipped. Fan-out does not need to stop: rows wait.

### 9.3 Opt-out

```sql
CREATE TABLE messaging_optouts (
    user_id TEXT NOT NULL,
    channel TEXT NOT NULL,
    source TEXT NOT NULL,             -- unsubscribe | admin
    created_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, channel)
);
```

Token: `base64url(v1.{user_id}.{channel}.{hmac})`, HMAC-SHA256 over
`v1\0{user_id}\0{channel}` with `FORGE_MESSAGING_UNSUBSCRIBE_KEY`. Tampered or
malformed → 400, no write. No expiry; key rotation invalidates links.

```text
GET  /messaging/unsubscribe?token=...   -> confirmation page with a POST form; NO write
POST /messaging/unsubscribe?token=...   -> writes opt-out, 200 text/plain "ok" (RFC 8058)
```

GET must not mutate: mail gateways prefetch every link, and a prefetch must not
unsubscribe a user. Both routes are idempotent and audit
`user_id/channel/source` without logging the token.

Email marketing requires the signer (**both** `FORGE_PUBLIC_URL` and
`FORGE_MESSAGING_UNSUBSCRIBE_KEY`), plus the marketing template; delivery adds
`List-Unsubscribe` + `List-Unsubscribe-Post` and a footer when the rendered
body lacks the URL.

SMS marketing: CN providers rarely allow URLs in templates, so the mapping
declares `opt_out`:

- `Link { param_key }` — URL is substituted into that param (default
  `unsubscribe_url`);
- `CarrierKeyword` — provider/carrier keyword mechanism; no URL param.

A marketing mapping without `opt_out` is invalid.

## 10. Delivery pipeline

### 10.1 Data

`messaging_deliveries` gains `payload_json` (internal only, never serialized by
the Admin API), `provider`, `provider_message_id`, `error_class`,
`next_attempt_at`, `lease_until`.

`payload_json` is the rendered message for **that delivery**; it is the only
place a per-recipient opt-out link may live. `DeliveryRecord` marks it
`#[serde(skip_serializing)]` and the CSV export lists explicit fields, so
`messaging.delivery.read` cannot harvest tokens.

Statuses: `pending`, `sending`, `sent`, `failed`, `skipped`, `uncertain`.

```sql
-- fragment 5, before the unique index: keep the newest per scope
DELETE FROM messaging_deliveries a USING messaging_deliveries b
WHERE a.campaign_id IS NOT NULL AND a.campaign_id = b.campaign_id
  AND a.user_id = b.user_id AND a.channel = b.channel
  AND (a.updated_at < b.updated_at OR (a.updated_at = b.updated_at AND a.id < b.id));
CREATE UNIQUE INDEX messaging_deliveries_scope_idx
    ON messaging_deliveries (campaign_id, user_id, channel)
    WHERE campaign_id IS NOT NULL;
```

`messaging_campaigns` gains `locale`, `fanout_cursor TEXT NULL`,
`snapshot_frozen BOOLEAN NOT NULL DEFAULT FALSE`, `fanout_attempts`,
`fanout_updated_at`. Statuses: draft, queued, sending, sent, failed, cancelled.

```sql
CREATE TABLE messaging_campaign_recipients (
    campaign_id TEXT NOT NULL, user_id TEXT NOT NULL,
    PRIMARY KEY (campaign_id, user_id)
);
```

`DeliveryStats` gains `uncertain` (fragment 5), so
`total = pending+sent+failed+skipped+uncertain`.

### 10.2 Fan-out

`publish_campaign`: validate (links, channels, intent, locale, template by
intent, body size, marketing window, capability) → claim idempotency
(`scope=campaign`) → create campaign (`queued`) → enqueue → return id.

`messaging.fanout`:

1. load campaign; stop on cancelled;
2. if `NOT snapshot_frozen`: resolve audience once, dedupe, sort ascending, cap
   50 000 (fail above), `insert_many` (`ON CONFLICT DO NOTHING`), set
   `snapshot_frozen = TRUE`;
3. page `WHERE user_id > cursor ORDER BY user_id LIMIT 250` (keyset);
4. per recipient: inbox row via `create_if_absent` with
   `deterministic_inbox_id(campaign_id, user_id)`; render the delivery payload
   for that recipient (the only per-recipient part is the signed opt-out
   URL/param, which must never leak across recipients); insert via
   `insert_delivery_if_absent`; enqueue `messaging.deliver` only for inserted
   rows; publish the realtime inbox event only when the inbox row was inserted;
5. persist cursor + `fanout_updated_at`; re-enqueue while rows remain;
6. set `sent`, `sent_at` at the end.

### 10.3 Deliver

`messaging.deliver` payload `{delivery_id}`:

1. `claim_delivery(id, now, 120)` — `pending` or expired `sending`; loser
   returns `Ok`;
2. if `!sender.configured` → `failed(disabled)`, no send (log drivers can never
   report `sent`);
3. re-check consent (suppression, opt-out, window; window → `defer_delivery`);
4. send;
5. `finish_delivery(id, status, error_class, provider, provider_message_id,
   attempts, now)` for terminal results, or `defer_delivery(id,
   next_attempt_at, error_class, attempts, now)` for
   transient/rate-limited (attempts ≥ 5 → failed).

### 10.4 Redispatch

`messaging.redispatch` every 60s on scheduler roles:

- `list_due_pending(now, 100)` — `status='pending' AND attempts < 5 AND
  (next_attempt_at IS NULL OR next_attempt_at <= now)` → enqueue
  `unique_key = delivery:{id}` (queue dedupe covers pending duplicates; the DB
  claim is the real at-most-once guarantee);
- `reset_expired_leases(now)` — `sending` with expired lease → `uncertain`,
  `error_class = unknown` (a dead worker is an ambiguous send; never retry);
- stalled campaigns (`queued`/`sending`, `fanout_updated_at < now-120`) →
  enqueue `unique_key = fanout:{id}`; 20 attempts → `failed`.

## 11. Idempotency (claim → work → commit)

```sql
CREATE TABLE messaging_idempotency (
    scope TEXT NOT NULL, key TEXT NOT NULL,
    subject_id TEXT NOT NULL DEFAULT '',   -- '' = in progress
    payload_hash TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (scope, key)
);
```

```rust
enum ClaimOutcome { New, Replay { subject_id: String }, InProgress, Conflict }
trait IdempotencyStore {
    async fn claim(&self, scope, key, payload_hash) -> Result<ClaimOutcome, String>;
    async fn commit(&self, scope, key, subject_id) -> Result<(), String>;
    async fn release(&self, scope, key) -> Result<(), String>;
    async fn purge_before(&self, cutoff: u64) -> Result<u64, String>;
}
```

`claim` = `INSERT ... ON CONFLICT DO NOTHING`; on conflict read the row:
`subject_id=''` → `InProgress`, hash mismatch → `Conflict`, else `Replay`.
`commit` sets `subject_id`; `release` deletes. Any failure after `New` calls
`release`, so a transient error never consumes the key invisibly (the reviewer's
lost-notification defect). `notify_user` and campaigns share scope strings
`notify` / `campaign`.

Legacy campaign keys are backfilled by fragment 7 with `payload_hash = ''`;
`Replay` for such a row returns the campaign without payload comparison.

`messaging.idempotency_gc` daily purges rows older than 30 days (including
stale `subject_id=''`).

## 12. Retry clocks

- The deliver `JobDefinition` is `retryable(false).max_attempts(1)`: the queue
  must not retry, because the database owns retry state (`attempts`,
  `next_attempt_at`). Only the job itself increments `attempts`.
- Honoured at sweeper granularity (≤60s). The 1/2/4/8/16s schedule is a
  *content* of `next_attempt_at`; actual latency is bounded by the sweeper.
  This is stated in §16 tests.
- `Permanent`/`Disabled` → `failed`; `Transient` → `pending` + defer;
  `RateLimited` → defer with `retry_after`; `UnknownOutcome` → `uncertain`;
  crashed lease → `uncertain`. `uncertain` and `failed` are both manually
  retryable (`claim_retryable_delivery`, attempts reset to 0).

## 13. Admin API

Templates are an **Admin resource** (not hand-rolled CRUD):
`AdminResourceSpec::new("messaging.templates", "messaging.template.read")` with
`.version_field("version")`, `.capability_audit(true)`, JSON-aware fields, and a
`ResourceProviderContribution` backed by `TableResourceProvider` over
`messaging_templates`. Stale versions return 409, writes are audited, and
mass-assignment is rejected by the shared field allow-list.

Hand-written routes only for actions the resource cannot express:

```text
POST /admin/messaging/templates/{id}/preview     -> rendered subject/text/html/sms
POST /admin/messaging/templates/{id}/test-send   -> {destination, variables}
GET  /admin/messaging/optouts
POST /admin/messaging/optouts/{user_id}/{channel}/revoke
```

Permissions: `messaging.template.read` (resource access),
`messaging.template.manage` (resource write), `messaging.template.test_send`,
`messaging.optout.manage`. Each permission must appear on a menu/link/button
node (repo gate), so the Templates menu seeds buttons for manage/test-send.

`preview` returns HTML for a sandboxed iframe; the app never injects it.
`test-send` bypasses suppression/opt-out, prefixes `[TEST]`, is rate-limited
5/operator/minute **per process** (not a cluster control), and audits.

## 14. Data migration

Messaging fragments 5–8 (1–4 immutable):

| version | name | content |
|---|---|---|
| 5 | `messaging-delivery-pipeline` | dedupe deliveries, unique scope index, delivery columns, campaign columns, snapshot table, stats |
| 6 | `messaging-idempotency-optouts` | idempotency + optouts + suppression source, dedupe/normalize suppressions |
| 7 | `messaging-idempotency-backfill` | legacy campaign keys |
| 8 | `messaging-templates` | templates table + seeds |

Integrations fragment 10 drops `forge_sms_templates` (1–9 immutable).

Suppression normalization (fragment 6, one transaction): delete duplicates
keeping newest per `(channel, normalized address)`, then rewrite addresses
(email lower/trim; SMS `regexp_replace(address,'[^0-9+]','','g')`), recreate the
unique index on the normalized expression.

No dual-read, no fallback driver, no compatibility route.

## 15. Config and observability

| Env | Default | Meaning |
|---|---|---|
| `FORGE_MESSAGING_UNSUBSCRIBE_KEY` | required off loopback when marketing email exists | HMAC key; loopback ephemeral + warning |
| `FORGE_PUBLIC_URL` | unset | absolute HTTPS base for unsubscribe links; required with the key |
| `FORGE_SMTP_FROM_NAME` | unset | env-bootstrap SMTP display name only |

Startup fails off loopback when marketing email is configured and either the
key or `FORGE_PUBLIC_URL` is missing, with one actionable error.

The vault `from_name` is authoritative for SMTP; the env var only seeds the
pre-apply default.

Logs/metrics add `channel`, `provider`, `intent`, `outcome`, `error_class`,
`template_key`, `locale`, duration, provider id. Never a code, full address,
token, or header signature: transports log a masked address
(`m***@example.com`, `+86139****0000`). The `delivery` domain counter increments
for classified failures only.

## 16. Testing

Contracts: normalization matrix; locale wire/default; renderer escaping,
missing/unknown variable, 64KB cap, subject CR/LF; classification precedence
including 200-with-error-body, throttling, lettre permanent/transient/IO;
SMTP multipart, header presence/absence, CR/LF rejection, display name,
Message-ID; SMS keyed params for Aliyun and ordered params for Tencent.

Store/pipeline: idempotency New/Replay/InProgress/Conflict, legacy replay,
release after failure; claim race; duplicate insert returns false; redispatch
due predicate; expired lease → uncertain; snapshot dedupe/sort, cap, frozen
flag, keyset paging; replayed chunk produces no extra rows; transient defer,
rate-limit defer, 5th attempt fails; uncertain manual retry resets attempts;
capability rejects publish for unconfigured/absent-template; quiet-hour
boundary defers (not skips); suppression normalization matches legacy rows.

HTTP/UI: GET unsubscribe writes nothing; POST idempotent; MAC-valid-forged
token rejected; template resource 409/audit/preview/test-send rate limit;
frontend capability gating per intent, SMS template required, `uncertain` tag,
locale selector; menu/archetype gate passes.

Gates:

```text
cargo check --workspace --all-features
cargo test -p forge-module-messaging-api -p forge-module-messaging \
  -p forge-messaging-smtp -p forge-messaging-sms -p forge-module-member \
  -p forge-module-integrations -p forge-admin-server
pnpm --filter forge-admin-web run lint && pnpm --filter forge-admin-web run typecheck \
  && pnpm --filter forge-admin-web run test && pnpm --filter forge-admin-web run build
node scripts/check-admin-frontends.mjs
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

## 17. Not Doing (explicit)

Scheduled campaigns; per-provider QPS governor/daily quota; delivered/opened/
bounce tracking; per-recipient locale and preference center; rich-text editor;
new ESPs; attachments/BCC/arbitrary headers; inbound SMS stop-word webhook;
cluster-wide test-send limiter.

## 18. Acceptance

1. No SMTP → email reported unconfigured, unselectable, publish rejected.
2. Verification mail renders HTML+text in the requested locale with display
   name, Reply-To, Auto-Submitted, Message-ID; no hardcoded subject/body.
3. Marketing email carries List-Unsubscribe and a working POST one-click;
   GET alone unsubscribes nobody; missing key or public URL → unavailable.
4. Opted-out marketing is skipped; the same user still receives transactional.
5. Aliyun/Tencent back campaign SMS for both intents **through the host apply
   path**; without a mapping the intent is unavailable.
6. 50 000-recipient publish returns quickly; snapshot frozen; chunks replay
   without duplicate rows or events; no stranded `pending`.
7. Same notify key across processes → same id; different payload → conflict;
   legacy campaign key replays; failed work releases the key.
8. Permanent once; transient/rate-limited deferred; ambiguous/crashed lease
   uncertain, not retried; manual retry works.
9. Normalized suppression everywhere; legacy rows match.
10. All gates pass, including workspace check and menu/archetype coverage.

## 19. Documentation impact

`docs/ops/INTEGRATIONS.md`, `docs/CONFIGURATION.md`, `.env.example`,
`docs/USER-GUIDE.md`, `docs/TROUBLESHOOTING.md`, `docs/TESTING.md`,
`CHANGELOG.md`; also fix `docs/STANDARDS.md` §4.4, whose i18n path is stale
(`src/core/platform/i18n` is the real location).