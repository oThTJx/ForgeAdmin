> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Payment Architecture Design

Status: Proposed

Date: 2026-12-09

## 1. Context

The current checkout exposes payment as two flat provider cards
(`wechat_pay` and `alipay`) inside
`forge-module-integrations`. It stores a single `app_id`, merchant
credentials, a callback URL, and an unused sandbox flag in one JSON
configuration row.

This shape cannot represent the real relationship between payment
applications, merchant accounts, and payment products:

- A WeChat merchant can bind multiple Mini Program, Official Account,
  mobile application, H5, and Native applications.
- A Mini Program AppID used for login is the same application identity
  used by Mini Program payment and must not be entered twice.
- An application can be bound to different merchants in different
  environments or tenants.
- WeChat JSAPI, Mini Program, APP, H5, and Native payment return
  different client actions.
- Alipay APP, Page, WAP, and Mini Program payment have different
  request and response shapes even when they share an application.
- A multi-merchant callback endpoint cannot select a decryption key from
  a global provider record.

The current runtime has no live prepay adapter. The only purchase
endpoint accepts a client-supplied amount and order number, then returns
`503` outside dry-run mode. Webhook verification checks platform
signatures and amounts but does not verify the notification's merchant,
application, or local order amount before settlement.

The payment product therefore needs an architectural rebuild rather
than additional fields on the existing provider cards.

## 2. Goals

1. Model applications, merchant credentials, bindings, payment methods,
   payment attempts, notifications, and refunds without duplicating
   provider identities.
2. Expose one stable payment contract to orders and other business
   modules while keeping provider SDK types private to adapters.
3. Support WeChat and Alipay scenes through provider-specific adapters
   with a normalized internal contract.
4. Make payment creation server-authoritative: clients choose a payment
   method, not an amount or merchant order number.
5. Verify callback merchant, application, tenant, amount, currency, and
   state before settlement.
6. Make duplicate creation, callback delivery, settlement, and refunds
   idempotent under concurrency.
7. Use the existing typed host service and contribution model without a
   TypeId service locator or a second HTTP stack.
8. Permit a Rust SDK implementation now and a remote or different-language
   adapter later without changing the payment domain.

## 3. Non-goals

- Building a general ledger, accounting system, reconciliation product,
  or mini ORM.
- Replacing the existing Job or Outbox infrastructure.
- Supporting every regional payment provider in the first delivery.
- Accepting client-provided amounts, order numbers, or signed payment
  parameters.
- Keeping the current fixed global provider callback routes as a second
  payment authority after migration.
- Treating a real WeChat API v3 sandbox as available when the provider
  does not supply a general-purpose sandbox.
- Migrating, retaining, dual-reading, forwarding, or preserving the old
  payment provider cards, callbacks, events, or client payment fields.
  The repository is under active development; this is a clean cutover.

## 4. Decision Summary

Adopt a payment domain module with provider adapters and shared contract
crates:

```text
forge-module-integrations-api
  application and merchant connection contracts

forge-module-payment-api
  payment DTOs, scenes, actions, adapter contract,
  payable resolver and settlement sink contracts

forge-module-payment
  bindings, methods, attempts, notifications,
  refunds, jobs, routes, permissions, audit

crates/adapters/forge-payment-wechat
crates/adapters/forge-payment-alipay
  provider SDK and protocol implementations
```

`forge-module-integrations` remains the owner of external application,
merchant, and secret configuration. It does not own payment state.

Business modules such as `orders` provide payable objects and settlement
handlers through `forge-module-payment-api`. They do not update payment
tables, and the payment module does not update order tables.

## 5. Current-State Problems to Remove

The following current behaviors are explicitly retired:

| Current behavior | Required replacement |
|---|---|
| One global `wechat_pay` / `alipay` configuration | Multiple application, merchant, binding, and method records |
| `provider_key` is unique in the integration vault | Multiple connection instances selected by stable IDs |
| Payment AppID manually re-entered alongside channel AppID | Payment method references an existing application |
| Client sends `out_trade_no` and `amount_cents` | Server resolves both from a payable object |
| Generic `prepay_id` response for all scenes | Scene-specific `PaymentAction` |
| Fixed `/webhooks/payment/{provider}` route as the only authority | Binding-specific public callback route |
| Dry-run prepay IDs masquerading as payment support | Explicit unavailable or test-mode state that never settles real orders |
| Signature verification without merchant/application binding checks | Full notification context validation |
| Direct settlement job that trusts the notification order number only | Local payable amount and state validation before settlement |
| One platform public key without key ID or rotation | Versioned trusted keys selected by provider key identifier |

## 6. Architecture

### 6.1 Module Boundaries

`forge-module-integrations-api` owns:

- application identity DTOs
- merchant credential DTOs and references
- secret reference identifiers
- connection status and configuration version DTOs

`forge-module-integrations` owns:

- encrypted secret storage
- application and merchant connection persistence
- Admin configuration and validation
- connection snapshot loading for runtime consumers

`forge-module-payment-api` owns:

- `PayableRef`, payable snapshots, and payable errors
- `PaymentScene`
- `PaymentAction`
- payment creation/query/close/refund request and response DTOs
- `PaymentAdapter`
- `PaymentService`
- `PayableResolver`
- `PaymentSettlementSink`
- payment error codes

`forge-module-payment` owns:

- payment bindings and methods
- payment attempts and state transitions
- callback routing, verification orchestration, and idempotency
- refund orchestration
- settlement Outbox and job dispatch
- Admin resources, permissions, routes, menus, audits, and capabilities

`forge-payment-wechat` and `forge-payment-alipay` own:

- SDK or HTTP client usage
- provider request and response schemas
- signature, encryption, certificate, and platform-key handling
- conversion between normalized contracts and provider payloads

No SDK type is re-exported from `payment-api` or stored in payment
tables.

### 6.2 Dependency Direction

```text
orders / mall / subscriptions
              |
              v
forge-module-payment-api
              ^
              |
forge-module-payment ---> forge-module-integrations-api
        |
        v
PaymentAdapter registry
        |
        +--> forge-payment-wechat
        +--> forge-payment-alipay
        +--> future remote payment adapter
```

The payment module does not depend on any concrete business module.
Business modules do not depend on a provider adapter.

### 6.3 Host Services

Add `PaymentAssembleSlots` to the typed host services:

- shared executor
- integration application and merchant catalog
- adapter registry
- payable resolver registry
- settlement sink registry
- job queue
- audit sink
- public base URL configuration

`HostServices.extra.payment` is optional. A Profile that enables
`forge.module.payment` without these slots fails closed during Module
build.

The host constructs concrete adapter instances and passes them through
the registry. The payment module does not scan link-time inventory and
does not use `TypeId` lookup.

## 7. Domain Model

### 7.1 Integration Application

An application is a provider-side application identity.

```text
IntegrationApplication
  id
  tenant_id
  connection_id
  provider
  app_type             wechat_oa | wechat_mnp | wechat_app | alipay_app
  app_id
  display_name
  enabled
  config_version
```

Application secrets are stored by secret reference in the integration
connection named by `connection_id`. `app_id` is not treated as secret.
The same external application must not be configured twice.

The uniqueness rule is:

```text
UNIQUE (provider, app_type, app_id)
```

Applications are tenant-owned in the first delivery. Cross-tenant sharing
of one provider application is not supported; attempts to bind an
application across tenants fail closed.

### 7.2 Merchant Credential

A merchant credential groups provider-side merchant and signing
material.

```text
MerchantCredential
  id
  tenant_id
  connection_id
  provider
  merchant_id
  display_name
  enabled
  config_version
```

Merchant signing material is referenced through the integration connection
identified by `connection_id` and stable key identifiers rather than stored
in payment tables.

WeChat credentials include:

- merchant private key
- merchant certificate serial
- API v3 key

Alipay credentials include:

- application private key or certificate
- seller ID when supplied

The uniqueness rule is:

```text
UNIQUE (provider, merchant_id)
```

Merchant credentials are tenant-owned in the first delivery. Cross-tenant
sharing is not supported.

### 7.2.1 Provider Trust Keys

Provider verification material is not a merchant signing secret. WeChat
platform public keys and platform certificates are provider-level trusted
keys. Alipay verification keys may be application- or merchant-scoped; the
same record carries the scope explicitly.

```text
ProviderTrustKey
  id
  provider
  scope               provider | application | merchant
  scope_id
  key_id
  secret_ref
  valid_from
  valid_until
  enabled
```

Uniqueness:

```text
UNIQUE (provider, scope, scope_id, key_id)
```

Trusted keys support overlap during rotation. Notification verification
selects a key by the provider key identifier and not by "latest".

### 7.3 Payment Binding

A binding records that an application is authorized to use a merchant
credential.

```text
PaymentBinding
  id
  public_id
  tenant_id
  application_id
  merchant_credential_id
  enabled
```

The application, merchant credential, and binding must belong to the same
tenant. Cross-tenant references fail closed.

`public_id` is an opaque, non-secret identifier used in callback URLs.
It is not an API secret and must not be reused after a binding is
deactivated.

Uniqueness:

```text
UNIQUE (public_id)
UNIQUE (application_id, merchant_credential_id)
```

### 7.4 Payment Method

A payment method is the only payment configuration exposed to clients.

```text
PaymentMethod
  id
  tenant_id
  binding_id
  provider
  scene
  display_name
  allowed_return_urls
  enabled
  config_version
```

Examples:

- WeChat Native / PC scan
- WeChat JSAPI / Official Account
- WeChat Mini Program
- WeChat APP
- WeChat H5
- Alipay Page
- Alipay WAP
- Alipay APP
- Alipay Mini Program

The client chooses `method_id`; it never chooses an AppID, merchant ID,
or raw provider scene values.

`allowed_return_urls` is a normalized allowlist used by redirect-return
flows. Empty means no redirect return is allowed. Redirect targets must be
absolute HTTPS URLs, must not contain user-info, and must match an exact
allowlist entry.

The method ID is opaque and stable. Uniqueness:

```text
UNIQUE (binding_id, scene)
```

### 7.5 Payment Attempt

```text
PaymentAttempt
  id
  tenant_id
  method_id
  provider
  scene
  binding_id
  application_id
  merchant_credential_id
  merchant_key_version_id
  config_version
  source
  payable_id
  out_trade_no
  amount_minor
  currency
  status
  idempotency_key
  request_sha256
  provider_trade_no
  client_action_json
  failure_code
  failure_message
  expires_at
  paid_at
  created_at
  updated_at
```

The attempt stores configuration identity and version as an immutable
snapshot so later configuration edits cannot change reconciliation
expectations for an existing attempt.

Uniqueness:

```text
UNIQUE (tenant_id, out_trade_no)
UNIQUE (tenant_id, source, payable_id, idempotency_key)
UNIQUE (provider, binding_id, provider_trade_no)
```

`request_sha256` covers the canonical method, payable, scene, and client
context inputs. Reusing an idempotency key with a different request hash
returns a conflict; it must not create a second attempt or select a
different payment method silently.

### 7.6 Payment Notification

```text
PaymentNotification
  id
  tenant_id
  binding_id
  attempt_id
  provider_event_id
  event_type
  payload_sha256
  sanitized_payload_json
  status
  error_code
  error_message
  verified_at
  processed_at
  created_at
```

Uniqueness:

```text
UNIQUE (binding_id, provider_event_id)
```

`attempt_id` may be null only for an orphaned or rejected callback that
cannot be matched to a local attempt. Such a notification is retained for
operations and security review but can never produce a settlement event.

The raw callback body is not logged. If retained for audit, it must be
encrypted and subject to a documented retention policy. The SHA-256
digest is mandatory for forensic correlation.

### 7.7 Refund

```text
PaymentRefund
  id
  tenant_id
  attempt_id
  out_refund_no
  amount_minor
  currency
  status
  provider_refund_id
  idempotency_key
  request_sha256
  failure_code
  failure_message
  created_at
  updated_at
```

Uniqueness:

```text
UNIQUE (tenant_id, out_refund_no)
UNIQUE (attempt_id, idempotency_key)
```

Refund idempotency follows the same request-hash rule as payment
creation.

## 8. Contracts

### 8.1 Payable Resolution

Payment creation starts from a business payable object, not a client
amount.

```rust
pub struct PayableRef {
    pub source: String,
    pub payable_id: String,
}

pub struct PayableSnapshot {
    pub source: String,
    pub payable_id: String,
    pub owner_id: Option<String>,
    pub amount_minor: i64,
    pub currency: String,
    pub payable: bool,
}

pub struct PayerCredential<'a> {
    pub bearer_token: &'a str,
}

pub trait PaymentPayerAuth: Send + Sync {
    fn require_payer<'a>(
        &'a self,
        credential: PayerCredential<'a>,
    ) -> PaymentFuture<'a, PaymentPrincipal>;
}

pub trait PayableResolver: Send + Sync {
    fn source(&self) -> &str;
    async fn resolve(
        &self,
        principal: &PaymentPrincipal,
        payable_id: &str,
    ) -> Result<PayableSnapshot, PaymentError>;
}
```

The resolver checks tenant scope, ownership, amount, currency, and
whether the payable object can be paid. It must return a positive amount
and a three-letter uppercase currency.

### 8.2 Create Payment

```rust
pub struct CreatePaymentInput {
    pub payable: PayableRef,
    pub method_id: String,
    pub idempotency_key: String,
    pub client_context: ClientContext,
}
```

`ClientContext` contains only trusted, validated scene hints such as the
caller IP, client type, and return URL allowlist result. It never
contains an authoritative amount or merchant order number.

### 8.3 Payment Action

```rust
pub enum PaymentAction {
    Jsapi(JsapiParams),
    App(AppParams),
    RedirectUrl(String),
    QrCodeUrl(String),
    FormHtml(String),
    MiniProgramTradeNo(String),
}
```

`FormHtml` is not display HTML. It may only be submitted through a
controlled form POST or rendered inside a sandboxed iframe with no
same-origin privileges, scripts, top navigation, or access to application
credentials.

The response also includes:

- payment attempt ID
- payment method ID
- normalized status
- expiry

`prepay_id` alone is not a valid public response because it is
insufficient to invoke payment for several provider scenes.

### 8.4 Payment Adapter

```rust
pub trait PaymentAdapter: Send + Sync {
    fn capabilities(&self) -> AdapterCapabilities;

    async fn create_order(
        &self,
        context: &PaymentContext,
        request: &PaymentRequest,
    ) -> Result<PaymentOrderResult, PaymentError>;

    async fn query_order(
        &self,
        context: &PaymentContext,
        request: &PaymentQuery,
    ) -> Result<PaymentQueryResult, PaymentError>;

    async fn verify_notification(
        &self,
        context: &PaymentContext,
        raw: RawNotification,
    ) -> Result<VerifiedNotification, PaymentError>;

    async fn close_order(
        &self,
        context: &PaymentContext,
        request: &PaymentClose,
    ) -> Result<(), PaymentError>;

    async fn create_refund(
        &self,
        context: &PaymentContext,
        request: &RefundRequest,
    ) -> Result<RefundResult, PaymentError>;

    async fn query_refund(
        &self,
        context: &PaymentContext,
        request: &RefundQuery,
    ) -> Result<RefundResult, PaymentError>;
}
```

Methods unsupported by an adapter return
`PaymentError::UnsupportedCapability`; they do not return fabricated
success.

`RawNotification` contains the HTTP headers, query parameters, and
original body bytes. The adapter must never re-serialize the body before
signature verification.

### 8.5 Settlement

```rust
pub trait PaymentSettlementSink: Send + Sync {
    async fn payment_settled(
        &self,
        event: VerifiedSettlement,
    ) -> Result<SettlementOutcome, PaymentError>;
}
```

`VerifiedSettlement` contains:

- tenant
- payment attempt
- payment method
- source and payable ID
- amount and currency
- provider transaction ID
- verified provider state

The sink is idempotent and owns business-state transitions.

## 9. Lifecycle

### 9.1 Payment Attempt State Machine

```text
created -> submitting -> pending -> paid
                    |          |-> closed
                    |          |-> expired
                    |          |-> unknown -> reconcile
                    |-> failed
                    |-> unknown -> reconcile

paid -> refunding -> partially_refunded -> refunded
paid -> refunded
```

Rules:

- `submitting` is committed before the provider call.
- A provider timeout or transport ambiguity enters `unknown`; it never
  enters `failed` without a definitive provider outcome.
- Reconciliation queries the provider with the stored `out_trade_no`.
- A paid attempt cannot return to pending or failed.
- Refund state is tracked independently from the original payment state.
- All transitions use compare-and-set updates on the previous state.

### 9.2 Create Flow

1. Authenticate the caller and establish tenant scope.
2. Resolve the payable object and verify ownership and amount.
3. Resolve the enabled `PaymentMethod`.
4. Return an existing attempt when the idempotency key and request hash
   match; return a conflict when the key matches with a different request.
5. Generate `out_trade_no` on the server.
6. Commit a `submitting` attempt.
7. Call the adapter outside the database transaction.
8. Commit the provider result and client action.
9. On timeout or ambiguous transport failure, commit `unknown` and
   enqueue reconciliation.

Provider network calls are never held inside a database transaction.

### 9.3 Callback Flow

Provider callback URL shape:

```text
/webhooks/payment/wechat/{binding_public_id}
/webhooks/payment/alipay/{binding_public_id}
```

1. Load the binding by `public_id`, including tenant and configuration.
2. Resolve the adapter and versioned trusted key material.
3. Verify the signature over the original request bytes.
4. Decrypt provider payloads when required.
5. Validate provider merchant ID, application ID, seller ID where
   applicable, event type, order number, amount, currency, and state.
6. In one database transaction:
   - insert the notification idempotency row;
   - conditionally update the payment attempt;
   - append a `payment.settled` Outbox event.
7. Commit.
8. Return the provider-specific success response.
9. The Outbox dispatcher sends the job; failures are retryable without
   losing the verified event.

Duplicate notifications return the provider's success response without
creating another settlement event.

Amount, merchant, application, currency, or tenant mismatch records a
rejected notification and an operational alert. It never transitions the
attempt to `paid`.

### 9.4 Settlement Flow

The `payment.settled` job resolves the settlement sink from the event's
`source`. The sink must:

- validate its own payable state;
- verify the amount and currency again against its authoritative record;
- transition the payable object exactly once;
- treat an already-settled payable as an acknowledged success;
- reject mismatches without retry loops that hide the failure.

## 10. Configuration Runtime

Payment runtime configuration is an immutable snapshot:

```text
database -> validation -> adapter construction -> atomic snapshot swap
```

Snapshot contents:

- enabled applications
- enabled merchant credentials
- bindings
- methods
- adapter instances
- provider/application/merchant-scoped trusted key versions
- public callback base URL
- configuration generation

On configuration save:

1. Validate field shape and relation constraints.
2. Load and decrypt the required secrets.
3. Build and validate key material and SDK clients.
4. Build a new immutable snapshot.
5. Swap the snapshot atomically.
6. Mark the configuration applied.

If any required enabled instance fails to build, the previous snapshot
remains active and the new configuration is marked failed. The request
path never constructs an SDK client or reads plaintext secrets.

Key rotation must support overlapping validity. WeChat notifications use
the provider key identifier to select a trusted public key or
certificate. Trusted verification keys are shared through the provider
trust store rather than copied into every merchant record. Merchant
credential versions contain only signing material.

## 11. SDK Strategy

The first implementation uses adapter-local Rust SDKs:

- `wxpay-rs` for WeChat Pay API v3
- `alipay_sdk_rust` for Alipay

Each dependency is pinned to an exact reviewed version. Before production
use, each candidate must pass adapter contract tests covering:

- every enabled scene
- request signing
- callback verification over raw bytes
- merchant and application expectations
- certificate or public-key rotation
- timeout and transport ambiguity
- redacted error handling
- no secret leakage through `Debug` or logs

If a candidate fails a required contract, the adapter may wrap a thinner
HTTP implementation or use a remote adapter. The replacement remains
behind the same `PaymentAdapter` contract. No provider SDK is added
directly to a business module or host request path.

A future remote adapter must use authenticated internal transport, carry
the payment attempt and idempotency key, and preserve the normalized
error model.

## 12. Admin and C-end Surfaces

### 12.1 Admin

The configuration surface is one predictable payment workbench with
sections or tabs:

- applications
- merchant credentials and trust keys
- bindings and payment methods

Runtime operations remain a separate page:

- payment attempts
- notifications
- refunds
- reconciliation failures

Permissions follow the existing action naming convention:

```text
payment.access
payment.create
payment.update
payment.disable
payment.query
payment.refund
payment.notification.redrive
payment.reconcile
```

Secrets remain write-only. Admin responses expose configured field names,
key IDs, validity, configuration version, and apply status only.

Configuration verification states are distinct:

```text
invalid
keys_loaded
provider_reachable
transaction_verified
```

Checking that keys exist cannot display `provider_reachable` or
`transaction_verified`.

### 12.2 C-end

```text
GET  /member/payment-methods
POST /member/payments
GET  /member/payments/{attempt_id}
POST /member/payments/{attempt_id}/close
```

Creation body:

```json
{
  "payable": {
    "source": "orders",
    "id": "o1"
  },
  "method_id": "pm_xxx",
  "idempotency_key": "client-generated-key"
}
```

The C-end API returns only methods enabled for the caller's tenant. Attempt
lookup checks tenant and payable ownership.

The payment Module requires a `payer.auth` Seam. The host binds
`PaymentPayerAuth` through a typed slot, normally implemented by the member
Module. Without payer authentication, C-end payment routes are not mounted
and Module startup fails closed.

Redirect-return URLs are resolved from the method allowlist. A caller
cannot submit an arbitrary return URL. `FormHtml` is returned with an
explicit rendering policy that the client must obey; the Admin/C-end
renderer never uses `dangerouslySetInnerHTML` directly.

### 12.3 Capabilities

The payment module contributes:

```text
payment.create
payment.query
payment.close
payment.refund
payment.reconcile
```

Mutating capabilities require idempotency and audit. Admin and Agent
projections invoke the same capability bindings; they do not create
parallel payment handlers.

## 13. Error Model

| Error | External behavior |
|---|---|
| `InvalidRequest` | 400 |
| `UnsupportedScene` | 400 |
| `Unauthorized` | 401 / 403 |
| `NotFound` | 404 |
| `SignatureInvalid` | 401 and security event |
| `AmountMismatch` | 409 and security event |
| `MerchantMismatch` | 409 and security event |
| `DuplicateRequest` | Return original payment attempt |
| `ProviderRejected` | 422 with sanitized provider code |
| `ProviderUnavailable` | 503 and retryable operation state |
| `TimeoutUnknown` | 202 / 409 and reconciliation |
| `Conflict` | 409 |
| `Internal` | 500 with redacted public message |

Provider raw messages may be stored in restricted diagnostic fields but
must not be returned verbatim when they can expose merchant details,
signatures, keys, personal data, or internal endpoints.

## 14. Security and Tenancy

Mandatory controls:

- Server-side tenant scope on every configuration and payment read/write.
- Payer authentication through `payer.auth`; no anonymous C-end payment.
- Callback tenant resolved from the binding, never from a request header.
- Server-generated merchant order numbers.
- Signature verification before parsing or trusting callback data.
- Merchant, application, seller, amount, currency, and state validation.
- Replay protection through provider timestamps and notification IDs.
- Idempotency constraints in the database, not only in application checks.
- Secret values never returned by Admin and never included in audit.
- Raw callback bodies not logged.
- Redirect return URLs checked against the method allowlist.
- Provider form HTML rendered only in a controlled form POST or sandboxed
  iframe.
- Callback URLs use opaque binding public IDs.
- No fallback to dry-run settlement in production profiles.
- Enabling an invalid configuration keeps the previous snapshot active
  and reports apply failure.

## 15. Clean Cutover

Published migration fragments remain immutable. Add new fragment versions
that establish the new structure and remove obsolete payment structures.
There is no payment-data compatibility migration.

### 15.1 Integrations

1. Add application, merchant credential, connection binding, and provider
   trust-key tables.
2. Add stable connection-instance references for application and merchant
   secrets.
3. Delete old `wechat_pay` and `alipay` payment provider rows and their
   associated secrets.
4. Delete old `wechat_oa`, `wechat_mnp`, and `wechat_open` channel-card rows
   after channel/login consumers switch to the application catalog.
5. Remove the old payment-specific catalog entries from runtime code.
6. Keep secrets encrypted under the existing pepper and store them only by
   connection instance ID.

### 15.2 Payment

Create:

- `payment_bindings`
- `payment_methods`
- `payment_attempts`
- `payment_notifications`
- `payment_refunds`

Drop the old `forge_payment_webhook_events` table. Do not copy, archive, or
read its rows. Delete the old fixed provider callback routes and generic
prepay endpoint.

### 15.3 Orders

Add:

```text
amount_minor
currency
```

Existing orders without a trustworthy amount are not migrated into payment
eligibility. Development databases must be seeded with explicit amounts.
No migration may invent a financial amount.

### 15.4 Verification

Required cutover evidence:

- fresh database initialization;
- migration that removes old payment tables and rows;
- absence of old payment routes, provider cards, event tables, and UI;
- global provider identity uniqueness and tenant-scope tests;
- no plaintext secrets in new application or merchant records.

## 16. Delivery Phases

### Phase 1: Contracts and Storage

- Add `forge-module-integrations-api`, `forge-module-payment-api`, and
  `forge-module-payment`.
- Refactor integrations to multiple instances.
- Add payment and order migrations.
- Add typed host slots and feature/profile wiring.
- Add capability declarations and Admin resource specifications.

### Phase 2: First End-to-End Scene

- Implement WeChat Native / PC scan payment.
- Implement create, query, callback, Outbox, settlement sink, and
  reconciliation for that scene.
- Add the orders payable resolver and idempotent settlement sink.

Native is first because it does not require an openid and exercises the
same signing, callback, amount, and merchant validation required by other
scenes.

### Phase 3: WeChat Scene Expansion

- JSAPI / Official Account
- Mini Program
- APP
- H5

### Phase 4: Alipay Scene Expansion

- Page
- WAP
- APP
- Mini Program

### Phase 5: Refund and Operations

- refund creation and query
- active reconciliation
- notification redrive
- Admin attempts, notifications, refunds, and anomaly surfaces
- dashboards and alerts

### Phase 6: Obsolete Surface Removal

- remove flat payment provider cards
- remove duplicate AppID entry
- remove client amount and order-number fields
- remove fixed global payment callbacks
- remove fake dry-run success semantics from production paths

## 17. Testing

### 17.1 Contract Tests

- Every adapter and supported scene maps normalized requests correctly.
- Unsupported capabilities return a stable error.
- Provider responses map to normalized results and errors.
- Raw callback bytes are verified without re-serialization.
- Tenant and configuration context are honored.

### 17.2 Security Tests

- valid signature but wrong merchant
- valid signature but wrong application
- seller mismatch
- amount and currency mismatch
- tenant crossover
- replayed notification
- stale timestamp
- unknown key ID
- malformed or truncated callback body
- plaintext secret never returned by Admin
- open-redirect return URL
- provider form HTML containing script or top navigation

### 17.3 Concurrency Tests

- duplicate create with the same idempotency key
- duplicate callback under concurrent delivery
- callback before create response persistence
- query and callback racing to complete the same attempt
- duplicate settlement job delivery
- duplicate refund request

### 17.4 Persistence Tests

- uniqueness constraints
- compare-and-set state transitions
- notification plus attempt plus Outbox atomicity
- transactional rollback after a simulated Outbox failure
- clean-cutover migration and old-authority removal

### 17.5 Build and Composition Tests

- Profile enables payment without the compiled Module: fail closed.
- Module is enabled without required host slots: fail closed.
- Provider adapter feature is missing: fail closed.
- API-minimal and worker profiles do not mount Admin payment surfaces.

### 17.6 Frontend Tests

- application selection avoids duplicate AppID entry
- merchant credential write-only behavior
- binding and payment method creation
- scene-specific action rendering
- unknown and reconciliation states
- permission-denied states

### 17.7 Live Tests

Live provider tests are opt-in and excluded from ordinary CI:

- Alipay sandbox where available
- WeChat dedicated test merchant with a real minimum-value payment
- callback and reconciliation verification

The normal test suite uses recorded fixtures and injected HTTP transports.

## 18. Acceptance Criteria

1. The same provider application is entered once and referenced by
   payment methods.
2. Multiple applications and merchant credentials can coexist in one
   tenant, and the same application can be bound to multiple merchants.
3. A callback with a valid provider signature but the wrong merchant,
   application, tenant, amount, or currency cannot settle a payment.
4. A client cannot choose or alter the payable amount or merchant order
   number.
5. Every supported scene returns its correct client action.
6. Duplicate create, callback, settlement, and refund requests are
   idempotent under concurrency.
7. Transport ambiguity enters reconciliation and never creates a false
   failure.
8. Configuration changes swap an immutable runtime snapshot and preserve
   the last valid snapshot on failure.
9. Payment SDK types remain confined to adapter crates.
10. A remote or different-language adapter can implement the same
    contract without changing business modules.
11. The old flat provider payment card and fixed global callback are no
    longer a second source of truth.
12. C-end payments require a valid payer principal; cross-user payable and
    attempt access is rejected.
13. Configuration uses one payment workbench, not one page per entity.
14. All required standards, dependency-edge, profile, Rust, frontend, and
    migration gates pass.

## 19. Risks and Mitigations

| Risk | Mitigation |
|---|---|
| WeChat and Alipay SDK gaps | Adapter contract tests first; replace SDK internals without changing domain |
| Large refactor blast radius | Clean-cutover schema, one scene, then provider expansion |
| Duplicate financial effects | Database uniqueness, compare-and-set transitions, transactional Outbox, idempotent sinks |
| Callback misrouting across merchants | Binding-specific callback ID and key lookup before decryption |
| Unknown provider state treated as failure | Explicit `unknown` state and reconciliation jobs |
| Secret or PII leakage | Write-only Admin, redacted logs, payload hashes, restricted diagnostics |
| Parallel payment authorities | Remove obsolete paths in the same delivery; no forwarding fallback |
| Configuration edits break in-flight payments | Immutable attempt snapshot and versioned trusted keys |

## 20. Documentation Impact

Implementation begins with:

- `docs/ADR/027-payment-architecture.md`

It must also update:

- `docs/STANDARDS.md`
- `docs/PLATFORM-CONTRACTS.md`
- `docs/MODULE-AUTHORING.md`
- `docs/ops/INTEGRATIONS.md`
- `docs/CONFIGURATION.md`
- `.env.example`
- `docs/USER-GUIDE.md`
- `docs/TESTING.md`
- `bundles/README.md`
- `CHANGELOG.md`

The ADR records the module ownership and dependency decision. The
normative implementation details remain in this spec until implementation
and operational documentation are updated.

## 21. Explicit Decisions

- Module id: `forge.module.payment`.
- Contract crates: `forge-module-integrations-api` and
  `forge-module-payment-api`.
- Adapter crates: `forge-payment-wechat` and `forge-payment-alipay`.
- Initial SDK candidates: `wxpay-rs` and `alipay_sdk_rust`, subject to
  contract, security, and license gates.
- First end-to-end scene: WeChat Native / PC scan.
- Payment amount authority: the payable resolver.
- Callback routing authority: binding public ID.
- Settlement delivery: transactional Outbox followed by a job and sink.
- Client-facing payment configuration: `method_id` only.
- C-end payment identity: `PaymentPayerAuth` through a `payer.auth` Seam.
- Configuration UI: one payment workbench plus a separate operations page.
- Obsolete payment configuration and callbacks are removed immediately, not
  maintained in parallel.
