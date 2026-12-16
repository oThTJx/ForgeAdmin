> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Payment Architecture Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the global payment provider cards and skeleton prepay endpoint with a multi-application, multi-merchant payment domain backed by typed contracts, binding-specific callbacks, transactional settlement, and provider adapters.

**Architecture:** Add stable integrations and payment contract crates, a first-class `forge.module.payment` Module, typed host slots for payable resolvers, settlement sinks, adapter registries, and immutable runtime snapshots, plus private WeChat/Alipay adapter crates. Orders remain independent of provider SDKs and participate through `payment-api`. Remove every obsolete payment authority as soon as the new persistence contract lands; no parallel or compatibility path may remain while later scenes are built.

**Tech Stack:** Rust 1.88+, Tokio, Axum, serde, SQLx/Forge Executor, PostgreSQL, Forge Jobs and Outbox, `forge-secret`, `wxpay-rs`, `alipay_sdk_rust`, React 19, Ant Design Pro, TanStack Query, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-09-payment-architecture-design.md`

## Global Constraints

- Module id is `forge.module.payment`; Cargo package is `forge-module-payment`.
- Contracts live in `forge-module-payment-api` and `forge-module-integrations-api`.
- Provider protocol code lives only in `crates/adapters/forge-payment-*`.
- Business modules depend on `payment-api`; the payment Module never depends on orders, mall, or another concrete business module.
- Clients choose `method_id`; they never submit amount, currency, merchant order number, AppID, merchant ID, or signed parameters.
- The payable resolver is the amount and currency authority.
- Checkout callbacks use opaque binding public IDs.
- Provider callbacks are verified over original bytes before parsing.
- Callback merchant, application, seller, tenant, amount, currency, and state must match local expectations.
- Provider transport ambiguity enters `unknown`; it never becomes a definitive failure.
- Payment attempts, notifications, Outbox events, and settlement sinks are idempotent under concurrency.
- Payment state changes use compare-and-set updates.
- Payment configuration is an immutable snapshot swapped only after successful validation and adapter construction.
- Secrets are write-only, never appear in API responses, logs, traces, audit payloads, or error messages.
- Existing integration migration fragments 1-4 remain immutable; add new fragments.
- Do not edit generated `module_registry.generated.rs`; regenerate it from `modules.toml`.
- Do not reintroduce TypeId service lookup, hidden provider branches in request handlers, or a second payment authority.
- Feature only trims the binary; Profile enable without the compiled Module or adapter fails closed.
- Keep vocabulary to Module / Bundle / Profile / Seam / Contribution.
- Use TanStack Query and explicit query keys for Admin pages.
- Run the standards, dependency-edge, module-registry, frontend-isolation, and relevant focused tests before each milestone closes.

## Review Focus

- The same provider application record must drive channel/login and payment;
  editing it once must change both consumers and duplicate identities fail.
- C-end payment must require a trusted payer principal, and one payer must not
  read or create payment attempts for another payer's payable object.
- A caller must not be able to change the amount or merchant order number through payment API input.
- A correctly signed callback from the wrong merchant, application, seller, tenant, amount, or currency must not settle the payment.
- A provider timeout after dispatch must remain `unknown` until query reconciliation resolves it.
- Duplicate creates, callbacks, Outbox deliveries, and settlement jobs must not create duplicate financial effects.
- Missing configuration, key material, adapter feature, or host slot must fail closed while preserving the previous valid runtime snapshot.

## Review Corrections (binding before Task 22)

The Task 21 review found correctness gaps that must close before operations
are built on top of the domain. These are not compatibility work and do not
retain any obsolete payment path.

1. **Audit every payment write.** Binding, method, reconciliation, redrive,
   and refund management mutations append an audit entry with actor, record,
   action, and sanitized before/after data. Secrets and raw callbacks never
   enter audit payloads.
2. **Validate configuration before persistence.** A binding and method must be
   checked against the current integration catalog before their rows are
   committed. A method provider must equal both the scene provider and the
   bound application/merchant provider.
3. **Make the Admin view complete without activating disabled records.** Admin
   lists all bindings/methods. Client-facing runtime methods are enabled-only;
   a valid disabled method may remain in the immutable snapshot for in-flight
   close/query/callback work, while incomplete disabled records never fail
   publication.
4. **Enforce return-URL and client-IP trust boundaries.** Client return URLs
   match the selected method's exact HTTPS allowlist. WeChat H5 uses the
   observed peer address, not an unconfigured trust-all `x-real-ip` header.
5. **Make reconciliation settle business state.** Reconciliation validates the
   exact provider amount/currency, uses CAS with the real clock, and commits a
   paid transition plus the same `payment.settled` Outbox event used by
   callbacks. `payment.reconcile` and `payment.refund` jobs call the same
   operations.
6. **Make refund reservation atomic.** The database transaction locks the
   attempt, checks remaining refundable amount, inserts the idempotent refund,
   and moves the attempt to `refunding`. Provider completion atomically derives
   `partially_refunded` or `refunded` from successful refund totals.
7. **Make close/reconcile identity-safe.** Operations may use current key
   material after rotation, but must fail closed if the method's binding,
   application, merchant, provider, or scene no longer matches the immutable
   attempt identity.
8. **Expose operations end to end.** Add notification redrive, C-end refund
   request/query, binding edit, and the corresponding frontend actions. A
   redrive is permitted only for an applied notification whose settlement
   delivery is explicitly requested again; the settlement sink remains the
   final idempotency boundary.
9. **Emit bounded domain telemetry.** Record payment create, provider error,
   callback rejection, unknown outcome, settlement retry, and refund outcomes
   with bounded names on the host metrics surface.

## Post-Review Remediation

The first complete-branch review found four release blockers. They are now
part of the required payment delivery:

1. Register `payment.settled` with the host Outbox dispatcher and enqueue the
   settlement Job. The subscriber must be feature-gated with the payment Module
   so payment-off hosts still compile.
2. Add scheduled `payment.recover`. Records left in `submitting` beyond the
   configured threshold move to `unknown`, and idempotent reconcile/refund jobs
   are queued. Existing stale `unknown` records are re-queued as a crash-safe
   fallback.
3. Preserve immutable provider identity for in-flight attempts. Provider
   application ID/type, merchant ID, binding identity, and method
   binding/provider/scene cannot be changed in place; create a new record.
   Admin UI locks these fields and the APIs fail closed on attempted identity
   changes.
4. Check payment idempotency before requiring the payable to still be open, so
   a successful request can be replayed after the order is paid.

Additional review hardening: incomplete disabled payment configuration is
ignored instead of poisoning runtime publication, live provider tests are
explicitly ignored unless selected, Alipay sandbox/gateway settings are wired
through merchant configuration, and refund provider-unavailable diagnostics
remain distinct from timeout-unknown.

## Delivery Milestones

- **M1 Contracts and persistence (Tasks 1-11):** API crates, migrations, stores, services, orders bridge, callback transaction core, Module composition.
- **M2 Clean authority and WeChat Native end-to-end (Tasks 12-16):** Admin configuration, immediate removal of the old payment authority, immutable runtime snapshot, WeChat Native adapter, callback verification, C-end flow.
- **M3 Scene expansion and refunds (Tasks 17-21):** remaining WeChat scenes, Alipay scenes, refunds.
- **M4 Operations and cutover (Tasks 22-25):** reconciliation, Admin frontend, obsolete surface removal, release evidence.

---

## File Structure Map

### Contract Crates

- `crates/modules/forge-module-integrations-api/Cargo.toml` — integration contract package.
- `crates/modules/forge-module-integrations-api/src/lib.rs` — stable exports.
- `crates/modules/forge-module-integrations-api/src/types.rs` — IDs, provider, application, merchant, key-version DTOs.
- `crates/modules/forge-module-integrations-api/src/catalog.rs` — `IntegrationCatalog` trait and snapshot.
- `crates/modules/forge-module-payment-api/Cargo.toml` — payment contract package.
- `crates/modules/forge-module-payment-api/src/lib.rs` — stable exports.
- `crates/modules/forge-module-payment-api/src/types.rs` — payable, scene, action, attempt, request/response DTOs.
- `crates/modules/forge-module-payment-api/src/error.rs` — stable payment errors and codes.
- `crates/modules/forge-module-payment-api/src/adapter.rs` — adapter trait, context, raw notification, registries.
- `crates/modules/forge-module-payment-api/src/service.rs` — `PaymentService`, resolver and settlement sink contracts.

### Payment Module

- `crates/modules/forge-module-payment/Cargo.toml` — payment Module package.
- `crates/modules/forge-module-payment/src/lib.rs` — Module descriptor and Contributions.
- `crates/modules/forge-module-payment/src/schema.rs` — payment MigrationContribution fragments.
- `crates/modules/forge-module-payment/src/model.rs` — persisted binding, method, attempt, notification, refund records.
- `crates/modules/forge-module-payment/src/store/mod.rs` — persistence contract.
- `crates/modules/forge-module-payment/src/store/memory.rs` — deterministic test store.
- `crates/modules/forge-module-payment/src/store/postgres.rs` — PostgreSQL store.
- `crates/modules/forge-module-payment/src/config.rs` — immutable runtime snapshot and loader.
- `crates/modules/forge-module-payment/src/service.rs` — create/query/close/refund orchestration.
- `crates/modules/forge-module-payment/src/webhooks.rs` — binding-specific callback orchestration.
- `crates/modules/forge-module-payment/src/routes_admin.rs` — payment configuration and operations HTTP.
- `crates/modules/forge-module-payment/src/routes_member.rs` — C-end payment HTTP.
- `crates/modules/forge-module-payment/src/resources.rs` — Admin resources, permissions, menus.
- `crates/modules/forge-module-payment/src/jobs.rs` — settlement, reconcile, refund jobs.

### Provider Adapters

- `crates/adapters/forge-payment-wechat/Cargo.toml`
- `crates/adapters/forge-payment-wechat/src/lib.rs`
- `crates/adapters/forge-payment-wechat/src/client.rs`
- `crates/adapters/forge-payment-wechat/src/native.rs`
- `crates/adapters/forge-payment-wechat/src/jsapi.rs`
- `crates/adapters/forge-payment-wechat/src/app.rs`
- `crates/adapters/forge-payment-wechat/src/h5.rs`
- `crates/adapters/forge-payment-wechat/src/notify.rs`
- `crates/adapters/forge-payment-wechat/tests/contract.rs`
- `crates/adapters/forge-payment-wechat/tests/fixtures/`
- `crates/adapters/forge-payment-alipay/Cargo.toml`
- `crates/adapters/forge-payment-alipay/src/lib.rs`
- `crates/adapters/forge-payment-alipay/src/client.rs`
- `crates/adapters/forge-payment-alipay/src/page.rs`
- `crates/adapters/forge-payment-alipay/src/app.rs`
- `crates/adapters/forge-payment-alipay/src/mini_program.rs`
- `crates/adapters/forge-payment-alipay/tests/contract.rs`
- `crates/adapters/forge-payment-alipay/tests/fixtures/`

### Integrations and Orders

- `crates/modules/forge-module-integrations/src/schema_v5.rs` — multi-instance migration fragments.
- `crates/modules/forge-module-integrations/src/application_store.rs`
- `crates/modules/forge-module-integrations/src/merchant_store.rs`
- `crates/modules/forge-module-integrations/src/integration_catalog.rs`
- `crates/modules/forge-module-integrations/src/routes.rs`
- `crates/modules/forge-module-orders/src/lib.rs`
- `crates/modules/forge-module-orders/src/payment_bridge.rs`

### Host and Composition

- `apps/forge-admin/server/Cargo.toml`
- `apps/forge-admin/server/src/host_services.rs`
- `apps/forge-admin/server/src/wiring/modules.rs`
- `apps/forge-admin/server/src/module_builds.rs`
- `apps/forge-admin/server/src/wiring/payment.rs`
- `apps/forge-admin/server/src/host.rs`
- `apps/forge-admin/server/src/wiring/route_mount.rs`
- `modules.toml`
- `apps/forge-admin/server/src/module_registry.generated.rs` — generated only.
- `bundles/payments.bundle.toml`
- `bundles/admin.bundle.toml`

### Frontend

- `apps/forge-admin/web/src/admin/modules/payment/api.ts`
- `apps/forge-admin/web/src/admin/modules/payment/types.ts`
- `apps/forge-admin/web/src/admin/modules/payment/PaymentConfigPage.tsx` — one configuration workbench.
- `apps/forge-admin/web/src/admin/modules/payment/ApplicationsPanel.tsx`
- `apps/forge-admin/web/src/admin/modules/payment/MerchantsPanel.tsx`
- `apps/forge-admin/web/src/admin/modules/payment/MethodsPanel.tsx`
- `apps/forge-admin/web/src/admin/modules/payment/PaymentOperationsPage.tsx`
- `apps/forge-admin/web/src/admin/modules/payment/AttemptsPanel.tsx`
- `apps/forge-admin/web/src/admin/modules/payment/NotificationsPanel.tsx`
- `apps/forge-admin/web/src/admin/modules/payment/RefundsPanel.tsx`
- `apps/forge-admin/web/src/admin/modules/payment/index.ts`
- `apps/forge-admin/web/src/admin/query/keys.ts`
- `apps/forge-admin/web/src/admin/shell/admin-api.ts`
- `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`
- `apps/forge-admin/web/src/registry.tsx` — generated.

### Docs and ADR

- `docs/ADR/027-payment-architecture.md`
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

---

### Task 1: Define Integration Contract and Architecture ADR

**Files:**
- Create: `docs/ADR/027-payment-architecture.md`
- Create: `crates/modules/forge-module-integrations-api/Cargo.toml`
- Create: `crates/modules/forge-module-integrations-api/src/lib.rs`
- Create: `crates/modules/forge-module-integrations-api/src/types.rs`
- Create: `crates/modules/forge-module-integrations-api/src/catalog.rs`
- Create: `crates/modules/forge-module-integrations-api/tests/contract.rs`
- Modify: `Cargo.toml`
- Modify: `modules.toml`

**Interfaces:**
- Produces: `ApplicationId`, `MerchantCredentialId`, `TrustedKeyVersionId`, and `ProviderKey`.
- Produces: `IntegrationApplicationType`, `IntegrationApplication`, `MerchantCredential`, `ProviderTrustKey`, and `IntegrationSnapshot`.
- Produces: `IntegrationCatalog` with `load_snapshot(&self, tenant_id: &str) -> IntegrationFuture<'_, Result<IntegrationSnapshot, IntegrationError>>`.
- Produces: `IntegrationApplication::connection_id`, `MerchantCredential::connection_id`, and `IntegrationSnapshot::application`, `merchant`, and `trusted_key`.
- Produces: `IntegrationError` with stable `code()` values.

- [ ] **Step 1: Write the failing integration contract test**

```rust
#[test]
fn snapshot_keeps_multiple_applications_for_one_provider() {
    let snapshot = fixture_snapshot();
    assert_eq!(
        snapshot.applications_for("acme", &ProviderKey::wechat()).len(),
        2
    );
    assert!(snapshot
        .application(&ApplicationId::new("app_mnp"))
        .is_some());
}

#[test]
fn application_ids_reject_empty_values() {
    assert!(ApplicationId::parse("").is_err());
    assert!(ApplicationId::parse("app_mnp").is_ok());
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-integrations-api --test contract -v`
Expected: FAIL because the crate and contract types do not exist.

- [ ] **Step 3: Implement the ADR and integration contracts**

The ADR records the approved module boundaries, dependency direction,
multi-instance integrations, provider count limits, and the decision that
schema ownership stays in the Module that owns the domain.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-integrations-api --test contract -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml modules.toml docs/ADR/027-payment-architecture.md crates/modules/forge-module-integrations-api
git commit -m "feat: define integration contracts for payments"
```

### Task 2: Define Normalized Payment Types

**Files:**
- Create: `crates/modules/forge-module-payment-api/Cargo.toml`
- Create: `crates/modules/forge-module-payment-api/src/lib.rs`
- Create: `crates/modules/forge-module-payment-api/src/types.rs`
- Create: `crates/modules/forge-module-payment-api/src/error.rs`
- Create: `crates/modules/forge-module-payment-api/tests/contract.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: integration IDs from Task 1.
- Produces: `PaymentBindingId`, `PaymentMethodId`, `PaymentAttemptId`, `PaymentNotificationId`, and `PaymentRefundId`.
- Produces: `PaymentScene` variants `WechatNative`, `WechatJsapi`, `WechatMiniProgram`, `WechatApp`, `WechatH5`, `AlipayPage`, `AlipayWap`, `AlipayApp`, and `AlipayMiniProgram`.
- Produces: `PaymentAttemptStatus`, `PaymentNotificationStatus`, and `PaymentRefundStatus`.
- Produces: `PaymentAction` variants `Jsapi`, `App`, `RedirectUrl`, `QrCodeUrl`, `FormHtml`, and `MiniProgramTradeNo`.
- Produces: `PayableRef`, `PayableSnapshot`, `ClientContext`, `CreatePaymentInput`, `PaymentResult`, `PaymentAttemptView`, and `PaymentMethodView`.
- Produces: `PaymentMethodView::allowed_return_urls` and `PaymentPayerAuth`.
- Produces: `PaymentError` and stable error codes.

- [ ] **Step 1: Write the failing payment contract test**

```rust
#[test]
fn payable_requires_positive_amount_and_iso_currency() {
    assert!(PayableSnapshot::new("orders", "o1", 100, "CNY", true).is_ok());
    assert!(PayableSnapshot::new("orders", "o1", 0, "CNY", true).is_err());
    assert!(PayableSnapshot::new("orders", "o1", 100, "cny", true).is_err());
}

#[test]
fn actions_serialize_as_tagged_objects() {
    let value = serde_json::to_value(PaymentAction::QrCodeUrl("weixin://x".into())).unwrap();
    assert_eq!(value["kind"], "qr_code_url");
    assert_eq!(value["url"], "weixin://x");
}

#[test]
fn create_input_has_no_client_amount_or_merchant_order_field() {
    let value = serde_json::to_value(fixture_create_input()).unwrap();
    assert!(value.get("amount_cents").is_none());
    assert!(value.get("out_trade_no").is_none());
}

#[test]
fn return_url_must_match_an_exact_https_allowlist_entry() {
    let method = fixture_payment_method_with_return_urls(vec!["https://shop.example/cb"]);
    assert!(method.allow_return_url("https://shop.example/cb").is_ok());
    assert!(method.allow_return_url("https://shop.example.evil/cb").is_err());
    assert!(method.allow_return_url("http://shop.example/cb").is_err());
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-payment-api --test contract -v`
Expected: FAIL because the payment contract crate does not exist.

- [ ] **Step 3: Implement the types and errors**

Use newtypes for public IDs. Use `#[serde(tag = "kind", rename_all = "snake_case")]`
for `PaymentAction`. Keep provider SDK types out of this crate.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-payment-api --test contract -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml crates/modules/forge-module-payment-api
git commit -m "feat: define normalized payment contracts"
```

### Task 3: Define Adapter, Payable, and Settlement Service Contracts

**Files:**
- Create: `crates/modules/forge-module-payment-api/src/adapter.rs`
- Create: `crates/modules/forge-module-payment-api/src/service.rs`
- Modify: `crates/modules/forge-module-payment-api/src/lib.rs`
- Test: `crates/modules/forge-module-payment-api/tests/adapter.rs`

**Interfaces:**
- Produces: `PaymentContext`, `AdapterCapabilities`, `RawNotification`, `VerifiedNotification`, and `VerifiedSettlement`.
- Produces: `PaymentAdapter` with `create_order`, `query_order`, `verify_notification`, `close_order`, `create_refund`, and `query_refund`.
- Produces: `PaymentAdapterRegistry::new(Vec<Arc<dyn PaymentAdapter>>)`, `get(PaymentScene)`, and `require`.
- Produces: `PayableResolver`, `PayableResolverRegistry`, `PaymentSettlementSink`, and `SettlementSinkRegistry`.
- Produces: `PaymentService` with `list_payment_methods`, `create_payment`, `query_payment`, `close_payment`, `refund`, and `query_refund`.
- Produces: `PaymentFuture<'a, T>`.
- Produces: `SettlementOutcome::{Applied, AlreadyApplied}`.

- [ ] **Step 1: Write the failing adapter contract tests**

```rust
#[test]
fn duplicate_adapter_scene_is_rejected() {
    let err = PaymentAdapterRegistry::new(vec![
        Arc::new(FakeAdapter::new(PaymentScene::WechatNative)),
        Arc::new(FakeAdapter::new(PaymentScene::WechatNative)),
    ])
    .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_DUPLICATE_ADAPTER");
}

#[tokio::test]
async fn unsupported_capability_is_not_reported_as_success() {
    let adapter = FakeAdapter::without_refund(PaymentScene::WechatNative);
    let err = adapter
        .create_refund(&fixture_context(), &fixture_refund())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_UNSUPPORTED_CAPABILITY");
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-payment-api --test adapter -v`
Expected: FAIL because the adapter/service contracts do not exist.

- [ ] **Step 3: Implement the contracts and registries**

Registries fail on duplicate scene ownership at construction. Default
adapter methods return `UnsupportedCapability`; they never synthesize
success.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-payment-api --test adapter -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-payment-api
git commit -m "feat: define payment adapter and service contracts"
```

### Task 4: Add Clean-Cutover Integration Migrations

**Files:**
- Create: `crates/modules/forge-module-integrations/src/schema_v5.rs`
- Modify: `crates/modules/forge-module-integrations/src/lib.rs`
- Test: `crates/modules/forge-module-integrations/tests/payment_config_migration.rs`

**Interfaces:**
- Produces: Migration fragments version 5 `integration-applications`, version 6 `integration-merchant-credentials`, version 7 `integration-provider-trust-keys`, and version 8 `remove-obsolete-payment-authority`.
- Produces tables `integration_applications`, `integration_merchant_credentials`, and `integration_provider_trust_keys`.
- Produces `connection_id` references on application and merchant records so secrets stay in the existing encrypted integration vault.
- Deletes obsolete payment provider rows and the old webhook event table. No payment data is copied or archived.

- [ ] **Step 1: Write the failing migration test**

```rust
#[test]
fn payment_migrations_create_new_authority_and_remove_old_one() {
    let fragments = payment_migration_fragments();
    assert!(fragments.iter().any(|f| f.name == "integration-applications"));
    assert!(fragments.iter().any(|f| f.name == "integration-merchant-credentials"));
    assert!(fragments.iter().any(|f| f.name == "integration-provider-trust-keys"));
    assert!(fragments.iter().any(|f| f.name == "remove-obsolete-payment-authority"));
    assert!(!fragments.iter().any(|f| f.name.contains("backfill")));
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-integrations --test payment_config_migration -v`
Expected: FAIL because the new fragments do not exist.

- [ ] **Step 3: Add the append-only clean-cutover migrations**

Create the new tables with globally unique provider application/merchant
identities and explicit connection references. Delete the old
`wechat_pay`, `alipay`, `wechat_oa`, `wechat_mnp`, and `wechat_open`
provider rows and their secrets. Drop `forge_payment_webhook_events`.
Do not mutate fragments 1-4.

- [ ] **Step 4: Verify SQL and composition**

Run: `cargo test -p forge-module-integrations --test payment_config_migration -v`
Expected: PASS.

Run: `cargo test -p forge-conformance --test module -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-integrations/src/schema_v5.rs crates/modules/forge-module-integrations/src/lib.rs crates/modules/forge-module-integrations/tests/payment_config_migration.rs
git commit -m "refactor: replace obsolete payment integration schema"
```

### Task 5: Implement Integration Catalog and Channel/Login Cutover

**Files:**
- Create: `crates/modules/forge-module-integrations/src/application_store.rs`
- Create: `crates/modules/forge-module-integrations/src/merchant_store.rs`
- Create: `crates/modules/forge-module-integrations/src/integration_catalog.rs`
- Modify: `crates/modules/forge-module-integrations/Cargo.toml`
- Modify: `crates/modules/forge-module-integrations/src/lib.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Modify: `apps/forge-admin/server/src/host_services.rs`
- Modify: `crates/modules/forge-module-member/Cargo.toml`
- Modify: `crates/modules/forge-module-member/src/auth.rs`
- Test: `crates/modules/forge-module-integrations/tests/integration_catalog.rs`
- Test: `crates/modules/forge-module-member/tests/wechat_application_login.rs`

**Interfaces:**
- Consumes: Task 1 `IntegrationCatalog`, IDs, and snapshot types.
- Produces: `PgIntegrationCatalog` implementing `IntegrationCatalog`.
- Produces: `IntegrationSnapshot` generation from current active rows.
- Produces: global provider application and merchant identity uniqueness with tenant ownership.
- Produces: member WeChat login lookup through `IntegrationCatalog` rather than old `wechat_mnp` / `wechat_oa` vault rows.
- Produces: a host slot for `Arc<dyn IntegrationCatalog>`.

- [ ] **Step 1: Write failing catalog tests**

```rust
#[tokio::test]
async fn catalog_keeps_multiple_app_ids_and_rejects_cross_tenant_duplicate_identity() {
    let catalog = fixture_catalog().await;
    let acme = catalog.load_snapshot("acme").await.unwrap();
    let other = catalog.load_snapshot("other").await.unwrap();
    assert_eq!(acme.applications_for("acme", &ProviderKey::wechat()).len(), 2);
    assert!(other.application(&ApplicationId::new("app_mnp")).is_none());
    assert!(catalog
        .create_duplicate_provider_identity("other")
        .await
        .is_err());
}
```

```rust
#[tokio::test]
async fn member_login_uses_the_same_application_as_payment() {
    let harness = fixture_member_login_with_application("app_mnp");
    harness.login_wechat_mnp("code").await.unwrap();
    assert_eq!(harness.exchange_app_id(), "wx_mnp_same");
    assert_eq!(harness.payment_application_id(), "app_mnp");
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-integrations --test integration_catalog -v`
Expected: FAIL because the catalog implementation does not exist.

- [ ] **Step 3: Implement the PostgreSQL catalog**

Read only enabled rows. Return a generation identifier from the maximum
updated timestamp or an explicit configuration generation. Missing
tenant scope is an error, never an implicit `default` fallback. Update the
member login adapter and host binding to resolve `wechat_mnp` and
`wechat_oa` application records through `IntegrationCatalog`; delete the
old direct `store.get("wechat_mnp")` and `store.get("wechat_oa")` paths.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-integrations --test integration_catalog -v`
Expected: PASS.

Run: `cargo test -p forge-module-member --test wechat_application_login -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-integrations apps/forge-admin/server/src/host.rs apps/forge-admin/server/src/host_services.rs crates/modules/forge-module-member
git commit -m "refactor: use integration applications for channels and payments"
```

### Task 6: Add Payment Module Schema

**Files:**
- Create: `crates/modules/forge-module-payment/Cargo.toml`
- Create: `crates/modules/forge-module-payment/src/lib.rs`
- Create: `crates/modules/forge-module-payment/src/schema.rs`
- Test: `crates/modules/forge-module-payment/tests/schema.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Produces: payment migration fragments for `payment_bindings`, `payment_methods`, `payment_attempts`, `payment_notifications`, and `payment_refunds`.
- Produces: table constraints from the spec, including binding public ID, attempt out-trade number, idempotency key, notification event, and refund uniqueness.

- [ ] **Step 1: Write the failing schema contract test**

```rust
#[test]
fn payment_schema_has_expected_fragment_order() {
    let names: Vec<_> = payment_migration_fragments()
        .into_iter()
        .map(|f| f.name)
        .collect();
    assert_eq!(
        names,
        vec![
            "payment-bindings",
            "payment-methods",
            "payment-attempts",
            "payment-notifications",
            "payment-refunds",
        ]
    );
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-payment --test schema -v`
Expected: FAIL because the Module crate and fragments do not exist.

- [ ] **Step 3: Implement the append-only payment schema**

Use explicit tenant columns, foreign keys, check constraints for positive
amounts and three-letter currency, and all uniqueness rules from the spec.
Do not use JSON as the authority for payment state.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-payment --test schema -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml crates/modules/forge-module-payment
git commit -m "feat: add payment persistence schema"
```

### Task 7: Implement Payment Store and Compare-and-Set Transitions

**Files:**
- Create: `crates/modules/forge-module-payment/src/model.rs`
- Create: `crates/modules/forge-module-payment/src/store/mod.rs`
- Create: `crates/modules/forge-module-payment/src/store/memory.rs`
- Create: `crates/modules/forge-module-payment/src/store/postgres.rs`
- Modify: `crates/modules/forge-module-payment/src/lib.rs`
- Test: `crates/modules/forge-module-payment/tests/store.rs`

**Interfaces:**
- Produces: `PaymentStore` with attempt create/get/update, notification claim, refund create/get/update, method lookup, and redrive-list operations.
- Produces: `CreateAttemptResult::{Created, Existing}` and `CreateNotificationResult::{Created, Duplicate}`.
- Consumes: Task 2 IDs and statuses plus Task 3 contract errors.

- [ ] **Step 1: Write failing concurrency tests**

```rust
#[tokio::test]
async fn duplicate_create_returns_existing_attempt() {
    let store = MemoryPaymentStore::new();
    let first = store.create_attempt(fixture_attempt()).await.unwrap();
    let second = store.create_attempt(fixture_attempt()).await.unwrap();
    assert!(matches!(first, CreateAttemptResult::Created(_)));
    assert!(matches!(second, CreateAttemptResult::Existing(_)));
}

#[tokio::test]
async fn stale_state_update_conflicts() {
    let store = MemoryPaymentStore::new();
    let attempt = store.create_attempt(fixture_attempt()).await.unwrap().into_attempt();
    let err = store
        .transition_attempt(
            &attempt.id,
            PaymentAttemptStatus::Pending,
            PaymentAttemptStatus::Paid,
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_STATE_CONFLICT");
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-payment --test store -v`
Expected: FAIL because the store contract does not exist.

- [ ] **Step 3: Implement memory and PostgreSQL stores**

The PostgreSQL implementation uses `INSERT ... ON CONFLICT` for idempotency
and `UPDATE ... WHERE status = $expected` for transitions. The memory
store must enforce the same observable semantics.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-payment --test store -v`
Expected: PASS.

Run: `cargo test -p forge-module-payment --features postgres --test store -v`
Expected: PASS when `FORGE_TEST_DATABASE_URL` is configured; otherwise the PostgreSQL cases are explicitly skipped.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-payment/src/model.rs crates/modules/forge-module-payment/src/store crates/modules/forge-module-payment/src/lib.rs crates/modules/forge-module-payment/tests/store.rs
git commit -m "feat: add payment store with idempotent transitions"
```

### Task 8: Implement Create and Query Orchestration

**Files:**
- Create: `crates/modules/forge-module-payment/src/service.rs`
- Modify: `crates/modules/forge-module-payment/src/lib.rs`
- Test: `crates/modules/forge-module-payment/tests/service.rs`

**Interfaces:**
- Consumes: Task 3 `PaymentService`, `PayableResolverRegistry`, `PaymentAdapterRegistry`, and Task 7 `PaymentStore`.
- Produces: `DefaultPaymentService`.
- Produces: request hash calculation over `source`, `payable_id`, `method_id`, and normalized client context.
- Produces: create behavior for `Created`, `Existing`, missing payable, mismatch, rejected, unavailable, and `unknown`.

- [ ] **Step 1: Write failing service tests**

```rust
#[tokio::test]
async fn service_uses_payable_amount() {
    let service = fixture_service(100);
    let result = service
        .create_payment(&fixture_principal(), fixture_create_input())
        .await
        .unwrap();
    assert_eq!(result.amount_minor, 100);
}

#[tokio::test]
async fn timeout_after_submit_becomes_unknown() {
    let service = fixture_service_with_adapter(FakeAdapter::timeout());
    let result = service
        .create_payment(&fixture_principal(), fixture_create_input())
        .await
        .unwrap();
    assert_eq!(result.status, PaymentAttemptStatus::Unknown);
}

#[tokio::test]
async fn reused_key_with_different_request_is_a_conflict() {
    let service = fixture_service(100);
    service
        .create_payment(&fixture_principal(), fixture_create_input())
        .await
        .unwrap();
    let err = service
        .create_payment(
            &fixture_principal(),
            fixture_create_input_with_method("pm_other"),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_IDEMPOTENCY_CONFLICT");
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-payment --test service -v`
Expected: FAIL because orchestration does not exist.

- [ ] **Step 3: Implement the server-authoritative create/query flow**

Resolve the payable before generating `out_trade_no`. Commit `submitting`
before provider I/O. Never call a provider inside a transaction. A
timeout or ambiguity becomes `unknown` and enqueues reconciliation.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-payment --test service -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-payment/src/service.rs crates/modules/forge-module-payment/src/lib.rs crates/modules/forge-module-payment/tests/service.rs
git commit -m "feat: implement server-authoritative payment service"
```

### Task 9: Add Orders Payable and Settlement Bridge

**Files:**
- Create: `crates/modules/forge-module-orders/src/payment_bridge.rs`
- Modify: `crates/modules/forge-module-orders/src/lib.rs`
- Modify: `crates/modules/forge-module-orders/Cargo.toml`
- Test: `crates/modules/forge-module-orders/tests/payment_bridge.rs`

**Interfaces:**
- Consumes: Task 1 `PayableResolver` and `PaymentSettlementSink`.
- Produces: migration version 4 `orders-payment-amount`.
- Produces: `OrdersPayableResolver` and `OrdersSettlementSink`.
- Produces: order columns `amount_minor BIGINT` and `currency TEXT`.
- Produces: idempotent transition `draft -> paid` from verified settlement.

- [ ] **Step 1: Write failing orders bridge tests**

```rust
#[tokio::test]
async fn order_without_amount_cannot_be_paid() {
    let resolver = fixture_resolver_with_null_amount();
    let err = resolver
        .resolve(&fixture_principal(), "o1")
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_PAYABLE_NOT_PAYABLE");
}

#[tokio::test]
async fn duplicate_settlement_is_acknowledged_once() {
    let sink = fixture_sink_paid_order();
    let first = sink.payment_settled(fixture_settlement()).await.unwrap();
    let second = sink.payment_settled(fixture_settlement()).await.unwrap();
    assert_eq!(first, SettlementOutcome::Applied);
    assert_eq!(second, SettlementOutcome::AlreadyApplied);
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-orders --test payment_bridge -v`
Expected: FAIL because the bridge and migration do not exist.

- [ ] **Step 3: Implement the migration and bridge**

Do not invent amounts for existing orders. Seed sample orders with explicit
positive amounts. The sink rechecks amount/currency and uses a conditional
state transition.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-orders --test payment_bridge -v`
Expected: PASS.

Run: `cargo test -p forge-module-orders -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-orders
git commit -m "feat: bridge orders into payment payable and settlement contracts"
```

### Task 10: Implement Callback Verification and Transactional Outbox Core

**Files:**
- Create: `crates/modules/forge-module-payment/src/webhooks.rs`
- Modify: `crates/modules/forge-module-payment/src/store/mod.rs`
- Modify: `crates/modules/forge-module-payment/src/store/postgres.rs`
- Test: `crates/modules/forge-module-payment/tests/webhooks.rs`

**Interfaces:**
- Consumes: Task 3 `RawNotification` and `VerifiedNotification`.
- Produces: `PaymentWebhookService`.
- Produces: `PaymentStore::claim_notification_and_append_outbox(claim, event)`.
- Produces: Outbox event name `payment.settled`, version `1`.
- Produces: orphan notification recording without settlement.

- [ ] **Step 1: Write failing callback tests**

```rust
#[tokio::test]
async fn wrong_merchant_does_not_append_settlement() {
    let harness = fixture_webhook_harness();
    let result = harness
        .handle(RawNotification::fixture_with_merchant("other-merchant"))
        .await;
    assert_eq!(result.external_status, 409);
    assert!(harness.outbox().is_empty());
}

#[tokio::test]
async fn duplicate_callback_appends_one_outbox_event() {
    let harness = fixture_webhook_harness();
    harness.handle(fixture_notification()).await;
    harness.handle(fixture_notification()).await;
    assert_eq!(harness.outbox().len(), 1);
}

#[tokio::test]
async fn orphan_callback_is_recorded_without_outbox() {
    let harness = fixture_webhook_harness();
    let result = harness.handle(fixture_orphan_notification()).await;
    assert_eq!(result.external_status, 409);
    assert_eq!(harness.notification_count(), 1);
    assert!(harness.outbox().is_empty());
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-payment --test webhooks -v`
Expected: FAIL because callback orchestration does not exist.

- [ ] **Step 3: Implement verification orchestration**

Load the binding, verify through the adapter, validate expected context,
and perform notification + attempt + Outbox writes in one store
transaction. Rejected and orphan callbacks are stored without a
settlement event.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-payment --test webhooks -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-payment/src/webhooks.rs crates/modules/forge-module-payment/src/store crates/modules/forge-module-payment/tests/webhooks.rs
git commit -m "feat: add transactional payment callback processing"
```

### Task 11: Complete Payment Module Contributions and Host Wiring

**Files:**
- Create: `crates/modules/forge-module-payment/src/resources.rs`
- Create: `crates/modules/forge-module-payment/src/jobs.rs`
- Create: `apps/forge-admin/server/src/wiring/payment.rs`
- Create: `bundles/payments.bundle.toml`
- Modify: `crates/modules/forge-module-payment/src/lib.rs`
- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `apps/forge-admin/server/src/host_services.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs`
- Modify: `apps/forge-admin/server/src/module_builds.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Modify: `modules.toml`
- Modify: `bundles/admin.bundle.toml`
- Modify: `apps/forge-admin/server/src/module_registry.generated.rs` — generated only.
- Test: `crates/modules/forge-module-payment/tests/module.rs`
- Test: `apps/forge-admin/server/tests/payment_module_registry.rs`

**Interfaces:**
- Produces: `PaymentAssembleSlots` including integration catalog, adapter registry, payable resolver registry, settlement sink registry, payer auth, job queue, audit, and public base URL.
- Produces: `HostServices::require_payment`.
- Produces: Module descriptor with `provides("payments")`, `provides("jobs.payments")`, and required `integrations.vault`, `jobs.queue`, `platform.secrets`, and `payer.auth` Seams.
- Produces: menu, permissions, migrations, capability bindings, resources, job registrations.
- Produces: feature `module-payment`; Profile enable without the crate fails closed.

- [ ] **Step 1: Write failing composition tests**

```rust
#[test]
fn payment_descriptor_declares_required_seams() {
    let descriptor = PaymentModule::catalog_descriptor();
    assert!(descriptor.provides.iter().any(|s| s == "payments"));
    assert!(descriptor
        .requires
        .iter()
        .any(|s| s == "integrations.vault"));
    assert!(descriptor.requires.iter().any(|s| s == "payer.auth"));
}

#[test]
fn registry_contains_payment_module_once() {
    let ids = module_registry::ids();
    assert_eq!(
        ids.iter().filter(|id| **id == "forge.module.payment").count(),
        1
    );
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-payment --test module -v`
Expected: FAIL because Module Contributions and typed slots do not exist.

- [ ] **Step 3: Implement contributions, slots, features, and Bundle membership**

Run `node scripts/generate-module-registry.mjs` after editing
`modules.toml`. Do not hand-edit the generated registry.

- [ ] **Step 4: Verify composition**

Run: `cargo test -p forge-module-payment --test module -v`
Expected: PASS.

Run: `cargo test -p forge-admin-server --test payment_module_registry -v`
Expected: PASS.

Run: `node scripts/check-module-registry.mjs`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-payment apps/forge-admin/server bundles modules.toml
git commit -m "feat: compose payment module into admin profile"
```

### Task 12: Add Admin APIs for Applications and Merchant Credentials

**Files:**
- Modify: `crates/modules/forge-module-integrations/src/routes.rs`
- Modify: `crates/modules/forge-module-integrations/src/catalog.rs`
- Modify: `crates/modules/forge-module-integrations/src/lib.rs`
- Test: `crates/modules/forge-module-integrations/tests/payment_config_routes.rs`

**Interfaces:**
- Produces protected routes:
  - `GET/POST/PUT /admin/integration-applications`
  - `GET/POST/PUT /admin/integration-merchant-credentials`
- Produces stable `application_id` and `merchant_credential_id` references.
- Consumes: Task 5 catalog/store.

- [ ] **Step 1: Write failing route tests**

```rust
#[tokio::test]
async fn merchant_secret_is_write_only() {
    let app = fixture_admin_app().await;
    let saved = app.put_merchant("mc_1", fixture_merchant_input()).await;
    assert_eq!(saved.status, 200);
    let listed = app.get_merchants().await;
    assert!(!listed.body.to_string().contains("merchant-private-key"));
}

#[tokio::test]
async fn tenant_cannot_read_other_tenant_application() {
    let app = fixture_admin_app().await;
    let response = app.get_application_as("other", "app_acme").await;
    assert_eq!(response.status, 404);
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-integrations --test payment_config_routes -v`
Expected: FAIL because the routes do not exist.

- [ ] **Step 3: Implement Admin routes and write-only secret responses**

Validate provider-specific field schemas through the existing catalog
mechanism. Do not return secret values.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-integrations --test payment_config_routes -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-integrations
git commit -m "feat: add payment application and merchant admin APIs"
```

### Task 13: Add Payment Binding, Method, and Runtime Snapshot APIs

**Files:**
- Create: `crates/modules/forge-module-payment/src/config.rs`
- Create: `crates/modules/forge-module-payment/src/routes_admin.rs`
- Modify: `crates/modules/forge-module-payment/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/payment.rs`
- Test: `crates/modules/forge-module-payment/tests/config.rs`

**Interfaces:**
- Produces protected routes for bindings and methods:
  - `GET/POST/PUT /admin/payment-bindings`
  - `GET/POST/PUT /admin/payment-methods`
- Produces `PaymentRuntimeSnapshot` with `generation`, `bindings`, `methods`, and `adapters`.
- Produces `PaymentRuntime::replace(snapshot)` and `get()`.
- Produces configuration application status `applied` or `apply_error`.
- Produces `PaymentConfigVerificationState` with `invalid`, `keys_loaded`, `provider_reachable`, and `transaction_verified`.
- Produces `allowed_return_urls` on payment methods and rejects malformed or
  non-exact allowlists.

- [ ] **Step 1: Write failing snapshot-swap tests**

```rust
#[tokio::test]
async fn invalid_snapshot_keeps_previous_generation() {
    let runtime = fixture_runtime_with_generation(7);
    let err = runtime.replace(fixture_invalid_snapshot(8)).await.unwrap_err();
    assert_eq!(err.code(), "PAYMENT_CONFIG_INVALID");
    assert_eq!(runtime.current().generation, 7);
}

#[tokio::test]
async fn duplicate_method_scene_is_rejected_per_binding() {
    let err = create_method(fixture_duplicate_method_input()).await.unwrap_err();
    assert_eq!(err.code(), "PAYMENT_METHOD_SCENE_DUPLICATE");
}

#[tokio::test]
async fn key_presence_is_not_reported_as_provider_reachable() {
    let state = probe_configured_method_without_provider_io().await;
    assert_eq!(state, PaymentConfigVerificationState::KeysLoaded);
}

#[tokio::test]
async fn method_rejects_non_https_return_url() {
    let err = create_method(fixture_method_with_return_url("http://shop.example/cb"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_INVALID_REQUEST");
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-payment --test config -v`
Expected: FAIL because runtime snapshots and routes do not exist.

- [ ] **Step 3: Implement snapshot loading and atomic replacement**

Build only after config, relation, key, and adapter validation. Preserve the
previous snapshot on failure. Never read configuration tables in the
request path. A request may read an immutable snapshot, but it must not query
payment configuration tables or the integration catalog to build a payment
context. Admin writes commit the normalized rows first, then rebuild and
publish a new snapshot; if publication fails, the previous snapshot remains
active and the Admin response reports `apply_error`.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-payment --test config -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-payment/src/config.rs crates/modules/forge-module-payment/src/routes_admin.rs crates/modules/forge-module-payment/src/lib.rs apps/forge-admin/server/src/wiring/payment.rs crates/modules/forge-module-payment/tests/config.rs
git commit -m "feat: add payment configuration and runtime snapshots"
```

### Task 13A: Remove the Obsolete Payment Authority Immediately

**Why this moved forward:** Migration v8 has already removed the old webhook
table, while the old fixed callbacks, payment provider cards, payment event
store, client amount/order endpoint, and frontend still exist. Leaving that
half-cutover state until Task 24 makes the running product inconsistent and
creates a second payment authority.

**Files:**
- Modify: `crates/modules/forge-module-integrations/src/lib.rs`
- Modify: `crates/modules/forge-module-integrations/src/catalog.rs`
- Modify: `crates/modules/forge-module-integrations/src/routes.rs`
- Delete: `crates/modules/forge-module-integrations/src/payment_events.rs`
- Delete: `crates/modules/forge-module-integrations/src/payment_verify.rs`
- Delete: `crates/modules/forge-module-integrations/src/webhooks.rs`
- Modify: `crates/modules/forge-module-integrations/tests/payment_config_migration.rs`
- Delete: `crates/modules/forge-module-integrations/tests/payment_settlement.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`
- Modify: `apps/forge-admin/server/src/openapi/ops/integrations.rs`
- Modify: `apps/forge-admin/web/src/admin/modules/integrations/IntegrationsPage.tsx`
- Modify: `apps/forge-admin/web/src/pages/integrations.tsx`
- Modify: `apps/forge-admin/web/src/registry.tsx` — generated only.
- Test: `apps/forge-admin/server/tests/obsolete_payment_removed.rs`

**Interfaces:**
- Deletes the `payment` provider kind and the `wechat_pay` / `alipay`
  integration cards.
- Deletes `PaymentEventStore`, old settlement parsing/verification, fixed
  provider callbacks, the webhook-info route, and `/member/payments/intent`.
- Deletes the old payment workbench projection from the integrations frontend.
- Does not backfill, archive, dual-read, forward, or retain an old authority.
- The new application, merchant, binding, method, attempt, notification, and
  refund authorities remain the only payment implementation.

- [ ] **Step 1: Write failing removal tests**

```rust
#[test]
fn flat_payment_provider_cards_are_absent() {
    let kinds: Vec<_> = forge_module_integrations::catalog()
        .iter()
        .map(|provider| provider.kind)
        .collect();
    assert!(!kinds.contains(&"payment"));
    assert!(forge_module_integrations::find_provider("wechat_pay").is_none());
    assert!(forge_module_integrations::find_provider("alipay").is_none());
}
```

```rust
#[tokio::test]
async fn obsolete_payment_routes_are_not_mounted() {
    let app = fixture_app().await;
    assert_eq!(app.post("/member/payments/intent", "{}").await.status, 404);
    assert_eq!(
        app.post("/webhooks/payment/wechat_pay", "{}").await.status,
        404
    );
    assert_eq!(app.post("/webhooks/payment/alipay", "{}").await.status, 404);
    assert_eq!(app.get("/admin/payment-events").await.status, 404);
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test obsolete_payment_removed -v`
Expected: FAIL because the old catalog entries and routes still exist.

- [ ] **Step 3: Delete the old authority from code and host wiring**

Remove the old modules, exports, route catalogs, state fields, OpenAPI entries,
and frontend payment projection. Keep the encrypted connection vault and the
new integration application/merchant admin APIs. Compilation must prove there
is no remaining reference to the deleted payment event store or fixed callback
implementation.

- [ ] **Step 4: Verify removal**

Run: `cargo test -p forge-admin-server --test obsolete_payment_removed -v`
Expected: PASS.

Run: `cargo test -p forge-module-integrations -v`
Expected: PASS.

Run: `node scripts/check-admin-frontends.mjs`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-integrations apps/forge-admin/server apps/forge-admin/web
git commit -m "refactor: remove obsolete payment authority immediately"
```

### Task 14: Implement WeChat Native Create and Query

**Files:**
- Create: `crates/adapters/forge-payment-wechat/Cargo.toml`
- Create: `crates/adapters/forge-payment-wechat/src/lib.rs`
- Create: `crates/adapters/forge-payment-wechat/src/client.rs`
- Create: `crates/adapters/forge-payment-wechat/src/native.rs`
- Create: `crates/adapters/forge-payment-wechat/tests/contract.rs`
- Create: `crates/adapters/forge-payment-wechat/tests/fixtures/native_prepay.json`
- Modify: `Cargo.toml`
- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `apps/forge-admin/server/src/wiring/payment.rs`

**Interfaces:**
- Consumes: Task 3 `PaymentAdapter`.
- Produces: `WechatPaymentAdapter` for `PaymentScene::WechatNative`.
- Produces: `PaymentAction::QrCodeUrl` from `code_url`.
- Produces: query-order mapping and typed provider errors.
- Produces: host feature `payment-wechat` and a typed adapter registration
  point in `wiring/payment.rs`.

- [ ] **Step 1: Write the failing WeChat Native contract tests**

```rust
#[tokio::test]
async fn native_create_maps_code_url_and_server_amount() {
    let adapter = fixture_adapter_with_response("native_prepay.json");
    let result = adapter
        .create_order(&fixture_context(), &fixture_request(199))
        .await
        .unwrap();
    assert_eq!(
        result.action,
        PaymentAction::QrCodeUrl("weixin://wxpay/native".into())
    );
    assert_eq!(result.amount_minor, 199);
}

#[tokio::test]
async fn unsupported_scene_is_rejected_before_network() {
    let adapter = fixture_adapter();
    let err = adapter
        .create_order(&fixture_context(), &fixture_request_for(PaymentScene::AlipayPage))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_UNSUPPORTED_SCENE");
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-payment-wechat --test contract -v`
Expected: FAIL because the adapter crate does not exist.

- [ ] **Step 3: Wrap `wxpay-rs` for Native create and query**

Pin the selected SDK version exactly. Keep SDK types private. Map transport
ambiguity to `PaymentError::TimeoutUnknown`.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-payment-wechat --test contract -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml apps/forge-admin/server/Cargo.toml apps/forge-admin/server/src/wiring/payment.rs crates/adapters/forge-payment-wechat
git commit -m "feat: add wechat native payment adapter"
```

### Task 15: Implement WeChat Notification Verification and Key Rotation

**Files:**
- Create: `crates/adapters/forge-payment-wechat/src/notify.rs`
- Modify: `crates/adapters/forge-payment-wechat/src/lib.rs`
- Create: `crates/adapters/forge-payment-wechat/tests/fixtures/notify_native.json`
- Test: `crates/adapters/forge-payment-wechat/tests/notify.rs`

**Interfaces:**
- Consumes: `PaymentContext` trusted key versions.
- Produces: `VerifiedNotification` containing merchant ID, AppID, out-trade number, amount, currency, provider trade number, and state.
- Produces: key selection through `Wechatpay-Serial`/configured key ID.

- [ ] **Step 1: Write failing notification tests**

```rust
#[tokio::test]
async fn signature_and_merchant_are_both_validated() {
    let adapter = fixture_adapter_with_keys(["key-1", "key-2"]);
    let notification = fixture_notification("key-2");
    let verified = adapter
        .verify_notification(&fixture_context(), notification)
        .await
        .unwrap();
    assert_eq!(verified.merchant_id.as_deref(), Some("mch_1"));
    assert_eq!(verified.amount_minor, 199);
}

#[tokio::test]
async fn unknown_key_id_is_rejected() {
    let adapter = fixture_adapter_with_keys(["key-1"]);
    let err = adapter
        .verify_notification(&fixture_context(), fixture_notification("key-9"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_SIGNATURE_INVALID");
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-payment-wechat --test notify -v`
Expected: FAIL because notification verification does not exist.

- [ ] **Step 3: Implement raw-body verification and resource decryption**

Verify the original bytes before JSON parsing. Decrypt the API v3 resource
with the API v3 key. Normalize merchant, application, amount, currency,
state, and trade number.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-payment-wechat --test notify -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/adapters/forge-payment-wechat
git commit -m "feat: verify wechat payment notifications"
```

### Task 16: Complete WeChat Native C-end Flow

**Files:**
- Create: `crates/modules/forge-module-payment/src/routes_member.rs`
- Modify: `crates/modules/forge-module-payment/src/webhooks.rs`
- Modify: `crates/modules/forge-module-payment/src/routes_admin.rs`
- Modify: `crates/modules/forge-module-payment/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`
- Test: `apps/forge-admin/server/tests/payment_native_flow.rs`

**Interfaces:**
- Produces:
  - `GET /member/payment-methods`
  - `POST /member/payments`
  - `GET /member/payments/{attempt_id}`
  - `POST /member/payments/{attempt_id}/close`
  - `POST /webhooks/payment/wechat/{binding_public_id}`
- Consumes: Task 8 service, Task 10 webhook core, Task 14/15 adapter.
- Produces: end-to-end Native result with QR action.
- Consumes: `PaymentPayerAuth` slot and the `payer.auth` Seam; routes fail
  closed when the slot is absent.

- [ ] **Step 1: Write failing end-to-end tests**

```rust
#[tokio::test]
async fn native_payment_uses_order_amount_and_settles_once() {
    let app = fixture_admin_app_with_order_amount(199).await;
    let created = app.create_member_payment("o1", "pm_wechat_native", "idem-1").await;
    assert_eq!(created.status, 200);
    assert_eq!(created.body["action"]["kind"], "qr_code_url");

    let callback = app.post_wechat_native_callback(created.binding_public_id).await;
    assert_eq!(callback.status, 200);
    let again = app.post_wechat_native_callback(created.binding_public_id).await;
    assert_eq!(again.status, 200);
    assert_eq!(app.order_status("o1").await, "paid");
    assert_eq!(app.payment_settled_event_count("o1").await, 1);
}

#[tokio::test]
async fn anonymous_and_cross_user_payment_access_is_rejected() {
    let app = fixture_admin_app_with_order_owner("member-a").await;
    assert_eq!(app.create_payment_without_auth("o1").await.status, 401);
    assert_eq!(app.create_payment_as("member-b", "o1").await.status, 404);
    assert_eq!(app.get_payment_as("member-b", "pay_1").await.status, 404);
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test payment_native_flow -v`
Expected: FAIL because the C-end and callback routes are not mounted.

- [ ] **Step 3: Mount the routes and wire the Native adapter**

Call only the normalized payment service and webhook service. Do not add
provider-specific branches to the route handlers.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-admin-server --test payment_native_flow -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-payment apps/forge-admin/server
git commit -m "feat: complete wechat native payment flow"
```

### Task 17: Add WeChat JSAPI, Mini Program, APP, and H5 Scenes

**Files:**
- Create: `crates/adapters/forge-payment-wechat/src/jsapi.rs`
- Create: `crates/adapters/forge-payment-wechat/src/app.rs`
- Create: `crates/adapters/forge-payment-wechat/src/h5.rs`
- Modify: `crates/adapters/forge-payment-wechat/src/lib.rs`
- Modify: `crates/adapters/forge-payment-wechat/tests/contract.rs`
- Test: `crates/adapters/forge-payment-wechat/tests/scenes.rs`

**Interfaces:**
- Produces: scene support for `WechatJsapi`, `WechatMiniProgram`, `WechatApp`, and `WechatH5`.
- Produces: `PaymentAction::Jsapi` with complete invocation parameters.
- Produces: `PaymentAction::App`, `RedirectUrl`, and the correct openid/payer requirements.

- [ ] **Step 1: Write failing scene tests**

```rust
#[test]
fn jsapi_requires_openid_and_emits_complete_signature() {
    let action = fixture_jsapi_action();
    assert_eq!(action.app_id, "wx_mnp");
    assert!(action.package.starts_with("prepay_id="));
    assert!(!action.pay_sign.is_empty());
}

#[test]
fn app_and_h5_return_distinct_actions() {
    assert!(matches!(fixture_app_action(), PaymentAction::App(_)));
    assert!(matches!(fixture_h5_action(), PaymentAction::RedirectUrl(_)));
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-payment-wechat --test scenes -v`
Expected: FAIL because the new scene modules do not exist.

- [ ] **Step 3: Implement the remaining WeChat scene mappings**

JSAPI and Mini Program require a same-AppID openid. H5 and Native do not.
Never reduce JSAPI to a bare prepay ID.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-payment-wechat --test scenes -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/adapters/forge-payment-wechat
git commit -m "feat: support all initial wechat payment scenes"
```

### Task 18: Implement Alipay Page, WAP, APP, and Mini Program Scenes

**Files:**
- Create: `crates/adapters/forge-payment-alipay/Cargo.toml`
- Create: `crates/adapters/forge-payment-alipay/src/lib.rs`
- Create: `crates/adapters/forge-payment-alipay/src/client.rs`
- Create: `crates/adapters/forge-payment-alipay/src/page.rs`
- Create: `crates/adapters/forge-payment-alipay/src/app.rs`
- Create: `crates/adapters/forge-payment-alipay/src/mini_program.rs`
- Create: `crates/adapters/forge-payment-alipay/tests/contract.rs`
- Create: `crates/adapters/forge-payment-alipay/tests/fixtures/`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: Task 3 `PaymentAdapter`.
- Produces: `AlipayPaymentAdapter`.
- Produces: `PaymentAction::FormHtml`, `RedirectUrl`, `App`, and `MiniProgramTradeNo`.
- Produces: Alipay notification verification context with `app_id` and `seller_id`.

- [ ] **Step 1: Write failing Alipay scene tests**

```rust
#[test]
fn alipay_page_returns_form_or_url() {
    let result = fixture_adapters().page_result();
    assert!(matches!(
        result.action,
        PaymentAction::FormHtml(_) | PaymentAction::RedirectUrl(_)
    ));
}

#[test]
fn alipay_mini_program_returns_trade_no() {
    assert!(matches!(
        fixture_adapters().mini_program_result().action,
        PaymentAction::MiniProgramTradeNo(_)
    ));
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-payment-alipay --test contract -v`
Expected: FAIL because the adapter crate does not exist.

- [ ] **Step 3: Wrap `alipay_sdk_rust` and implement the four scenes**

Pin the exact reviewed version. Keep gateway/seller/app validation in the
adapter context. Do not expose SDK types.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-payment-alipay --test contract -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml crates/adapters/forge-payment-alipay
git commit -m "feat: add alipay payment adapter"
```

### Task 19: Implement Alipay Notification Verification

**Files:**
- Create: `crates/adapters/forge-payment-alipay/src/notify.rs`
- Modify: `crates/adapters/forge-payment-alipay/src/lib.rs`
- Test: `crates/adapters/forge-payment-alipay/tests/notify.rs`
- Create: `crates/adapters/forge-payment-alipay/tests/fixtures/notify_success.json`

**Interfaces:**
- Produces: successful trade-state normalization.
- Produces: `app_id`, `seller_id`, order number, amount, currency, and provider trade number validation data.
- Rejects closed, refunded, or mismatched notifications.

- [ ] **Step 1: Write failing Alipay notification tests**

```rust
#[test]
fn closed_alipay_trade_is_not_success() {
    let err = verify_fixture("notify_closed.json").unwrap_err();
    assert_eq!(err.code(), "PAYMENT_PROVIDER_REJECTED");
}

#[test]
fn wrong_seller_is_rejected_even_with_valid_signature() {
    let err = verify_fixture("notify_wrong_seller.json").unwrap_err();
    assert_eq!(err.code(), "PAYMENT_MERCHANT_MISMATCH");
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-payment-alipay --test notify -v`
Expected: FAIL because Alipay notification verification does not exist.

- [ ] **Step 3: Implement RSA2 verification and normalized expectations**

Use raw callback parameters for signature verification. Normalize success
states only after signature, seller, app, amount, and currency checks.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-payment-alipay --test notify -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/adapters/forge-payment-alipay
git commit -m "feat: verify alipay payment notifications"
```

### Task 20: Wire Alipay Runtime and Cross-Provider End-to-End Tests

**Files:**
- Modify: `apps/forge-admin/server/src/wiring/payment.rs`
- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `modules.toml`
- Modify: `bundles/payments.bundle.toml`
- Modify: `apps/forge-admin/server/src/module_registry.generated.rs` — generated only.
- Test: `apps/forge-admin/server/tests/payment_alipay_flow.rs`

**Interfaces:**
- Produces: `payment-alipay` feature.
- Consumes: Task 13 runtime snapshot, Task 18/19 Alipay adapter.
- Ensures one runtime can serve WeChat and Alipay methods concurrently.

- [ ] **Step 1: Write the failing mixed-provider test**

```rust
#[tokio::test]
async fn admin_runtime_exposes_wechat_and_alipay_methods_together() {
    let app = fixture_admin_app_with_both_providers().await;
    let methods = app.member_payment_methods().await;
    assert!(methods.iter().any(|m| m.provider == "wechat"));
    assert!(methods.iter().any(|m| m.provider == "alipay"));
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test payment_alipay_flow -v`
Expected: FAIL because Alipay is not wired into runtime snapshots.

- [ ] **Step 3: Add the Alipay feature and adapter construction**

Regenerate the Module registry and fail closed when the Profile enables
the provider adapter feature that is absent.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-admin-server --test payment_alipay_flow -v`
Expected: PASS.

Run: `node scripts/check-module-registry.mjs`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/server modules.toml bundles/payments.bundle.toml
git commit -m "feat: run wechat and alipay payment adapters together"
```

### Task 21: Implement Refund Orchestration

**Files:**
- Modify: `crates/modules/forge-module-payment/src/service.rs`
- Modify: `crates/modules/forge-module-payment/src/store/mod.rs`
- Modify: `crates/modules/forge-module-payment/src/store/postgres.rs`
- Modify: `crates/adapters/forge-payment-wechat/src/lib.rs`
- Modify: `crates/adapters/forge-payment-alipay/src/lib.rs`
- Test: `crates/modules/forge-module-payment/tests/refund.rs`

**Interfaces:**
- Produces: refund create/query using server-generated `out_refund_no`.
- Produces: `PaymentRefundStatus` transitions with compare-and-set.
- Produces: idempotent repeated refund requests and partial-refund amount checks.
- Consumes: Task 3 refund adapter methods.

- [ ] **Step 1: Write failing refund tests**

```rust
#[tokio::test]
async fn duplicate_refund_request_returns_existing_refund() {
    let service = fixture_refund_service();
    let first = service.refund(&fixture_principal(), fixture_refund_input("r1")).await.unwrap();
    let second = service.refund(&fixture_principal(), fixture_refund_input("r1")).await.unwrap();
    assert_eq!(first.id, second.id);
}

#[tokio::test]
async fn refund_above_remaining_amount_is_rejected() {
    let err = fixture_refund_service()
        .refund(&fixture_principal(), fixture_refund_input_above_remaining())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_AMOUNT_MISMATCH");
}
```

- [ ] **Step 2: Run RED

Run: `cargo test -p forge-module-payment --test refund -v`
Expected: FAIL because refund orchestration does not exist.

- [ ] **Step 3: Implement refund state and provider mapping**

Use unique `out_refund_no` and request hashes. Recheck original payment
state and remaining refundable amount inside the transaction that creates
the refund attempt.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-payment --test refund -v`
Expected: PASS.

Run: `cargo test -p forge-payment-wechat -v`
Expected: PASS.

Run: `cargo test -p forge-payment-alipay -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-payment crates/adapters/forge-payment-wechat crates/adapters/forge-payment-alipay
git commit -m "feat: implement payment refunds"
```

### Task 22: Implement Reconciliation, Redrive, and Payment Operations

**Files:**
- Modify: `crates/modules/forge-module-payment/src/jobs.rs`
- Create: `crates/modules/forge-module-payment/src/reconcile.rs`
- Modify: `crates/modules/forge-module-payment/src/routes_admin.rs`
- Modify: `crates/modules/forge-module-payment/src/resources.rs`
- Test: `crates/modules/forge-module-payment/tests/reconcile.rs`
- Test: `apps/forge-admin/server/tests/payment_operations.rs`

**Interfaces:**
- Produces: jobs `payment.reconcile`, `payment.settled`, and `payment.refund`.
- Produces: Admin notification list/detail, attempt list/detail, redrive, and reconcile actions.
- Produces: metrics for payment creation, provider errors, callback rejects, unknown attempts, and settlement retries.

- [ ] **Step 1: Write failing reconciliation tests**

```rust
#[tokio::test]
async fn unknown_attempt_is_resolved_by_query() {
    let harness = fixture_reconcile_harness(PaymentAttemptStatus::Unknown, "SUCCESS");
    harness.run_reconcile("pay_1").await.unwrap();
    assert_eq!(harness.attempt_status("pay_1").await, PaymentAttemptStatus::Paid);
}

#[tokio::test]
async fn redrive_of_enqueued_notification_is_rejected() {
    let app = fixture_admin_with_enqueued_notification().await;
    assert_eq!(app.redrive("pay_1", "ntf_1").await.status, 409);
}
```

- [ ] **Step 2: Run RED

Run: `cargo test -p forge-module-payment --test reconcile -v`
Expected: FAIL because reconciliation and redrive do not exist.

- [ ] **Step 3: Implement reconciliation and operations**

Only query providers for attempts in `unknown` or pending states that
require closure. Use the stored attempt configuration snapshot. Redrive
only claimed or enqueue-failed notifications.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-payment --test reconcile -v`
Expected: PASS.

Run: `cargo test -p forge-admin-server --test payment_operations -v`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-payment apps/forge-admin/server
git commit -m "feat: add payment reconciliation and operations"
```

### Task 23: Build Payment Admin Frontend

**Files:**
- Create: `apps/forge-admin/web/src/admin/modules/payment/api.ts`
- Create: `apps/forge-admin/web/src/admin/modules/payment/types.ts`
- Create: `apps/forge-admin/web/src/admin/modules/payment/PaymentConfigPage.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/payment/ApplicationsPanel.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/payment/MerchantsPanel.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/payment/MethodsPanel.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/payment/PaymentOperationsPage.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/payment/AttemptsPanel.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/payment/NotificationsPanel.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/payment/RefundsPanel.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/payment/index.ts`
- Modify: `apps/forge-admin/web/src/admin/query/keys.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/admin-api.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`
- Test: `apps/forge-admin/web/tests/admin/payment-model.test.ts`
- Test: `apps/forge-admin/web/tests/pages/payment-config.test.tsx`
- Test: `apps/forge-admin/web/tests/pages/payment-operations.test.tsx`

**Interfaces:**
- Consumes: Tasks 12/13/22 Admin APIs.
- Produces one payment configuration workbench with application, merchant,
  binding, and method panels.
- Produces one separate payment operations page for attempts, notifications,
  refunds, reconcile, and redrive.

- [ ] **Step 1: Write failing frontend tests**

```tsx
it("selects an existing application instead of asking for AppID again", async () => {
  render(<PaymentConfigPage />);
  await user.click(screen.getByRole("tab", { name: "Methods" }));
  expect(await screen.findByLabelText("Application")).toBeInTheDocument();
  expect(screen.queryByLabelText("AppID")).not.toBeInTheDocument();
});

it("does not display merchant secrets after save", async () => {
  render(<PaymentConfigPage />);
  await user.click(screen.getByRole("tab", { name: "Merchants" }));
  expect(await screen.findByText("Configured")).toBeInTheDocument();
  expect(screen.queryByText("merchant-private-key")).not.toBeInTheDocument();
});

it("keeps attempts and callbacks on a separate operations surface", async () => {
  render(<PaymentOperationsPage />);
  expect(screen.getByText("Payment attempts")).toBeInTheDocument();
  expect(screen.getByText("Notifications")).toBeInTheDocument();
});
```

- [ ] **Step 2: Run RED**

Run: `pnpm --filter forge-admin-web test -- payment`
Expected: FAIL because the payment pages do not exist.

- [ ] **Step 3: Implement the payment pages and query keys**

Use the shared Admin API client and TanStack Query. Register all page keys
in the existing query-key file. Do not introduce a second cache.

- [ ] **Step 4: Generate the Admin spec and verify**

Run: `pnpm --filter forge-admin-web generate:admin-spec`
Expected: generated registry includes payment component keys.

Run: `pnpm --filter forge-admin-web test -- payment`
Expected: PASS.

Run: `pnpm --filter forge-admin-web lint typecheck test build`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web
git commit -m "feat: add payment configuration workbench and operations"
```

### Task 24: Audit and Guard Against Obsolete Payment Surfaces

**Files:**
- Modify: `crates/modules/forge-module-integrations/src/schema_v5.rs`
- Modify: `crates/modules/forge-module-integrations/src/routes.rs`
- Modify: `crates/modules/forge-module-payment/src/webhooks.rs`
- Modify: `crates/modules/forge-module-payment/src/routes_member.rs`
- Modify: `apps/forge-admin/web/src/registry.tsx` — generated only.
- Modify: `apps/forge-admin/web/src/pages/integrations.tsx`
- Delete: obsolete payment provider catalog entries, webhook handlers, and client amount/order fields.
- Test: `crates/modules/forge-module-integrations/tests/obsolete_payment_removed.rs`
- Test: `apps/forge-admin/server/tests/obsolete_payment_removed.rs`

**Interfaces:**
- Re-verifies the removal completed in Task 13A after later scene work.
- Adds a permanent drift guard against reintroducing flat payment provider
  cards, fixed provider callbacks, `forge_payment_webhook_events`, or client
  amount/order fields.
- Does not restore, backfill, archive, dual-read, forward, or preserve payment
  data.

- [ ] **Step 1: Write failing migration and removal tests**

```rust
#[test]
fn obsolete_payment_tables_and_catalog_entries_are_absent() {
    assert!(!catalog().iter().any(|p| p.provider_key == "wechat_pay"));
    assert!(!catalog().iter().any(|p| p.provider_key == "alipay"));
    assert!(!migration_sql().contains("forge_payment_webhook_events"));
}

#[tokio::test]
async fn generic_prepay_endpoint_is_not_mounted() {
    let app = fixture_app().await;
  assert_eq!(app.post("/member/payments/intent", "{}").await.status, 404);
  assert_eq!(app.post("/webhooks/payment/wechat_pay", "{}").await.status, 404);
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-integrations --test obsolete_payment_removed -v`
Expected: FAIL because obsolete payment surfaces still exist.

- [ ] **Step 3: Delete obsolete payment surfaces**

Delete old catalog entries, routes, handlers, tables, frontend imports, and
client fields. Do not leave a dual-read, compatibility parse, or forwarding
fallback.

- [ ] **Step 4: Verify removal**

Run: `cargo test -p forge-module-integrations --test obsolete_payment_removed -v`
Expected: PASS.

Run: `cargo test -p forge-admin-server --test obsolete_payment_removed -v`
Expected: PASS.

Run: `node scripts/check-docs-links.mjs`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-integrations crates/modules/forge-module-payment apps/forge-admin/web/src/registry.tsx apps/forge-admin/web/src/pages/integrations.tsx crates/modules/forge-module-integrations/tests/obsolete_payment_removed.rs apps/forge-admin/server/tests/obsolete_payment_removed.rs
git commit -m "refactor: remove obsolete payment authority"
```

### Task 25: Update Documentation and Close Release Gates

**Files:**
- Modify: `docs/STANDARDS.md`
- Modify: `docs/PLATFORM-CONTRACTS.md`
- Modify: `docs/MODULE-AUTHORING.md`
- Modify: `docs/ops/INTEGRATIONS.md`
- Modify: `docs/CONFIGURATION.md`
- Modify: `.env.example`
- Modify: `docs/USER-GUIDE.md`
- Modify: `docs/TESTING.md`
- Modify: `bundles/README.md`
- Modify: `CHANGELOG.md`
- Create: `scripts/check-payment-strip.ps1`
- Create: `crates/adapters/forge-payment-wechat/tests/live_provider.rs`
- Create: `crates/adapters/forge-payment-alipay/tests/live_provider.rs`
- Test: `docs/superpowers/specs/2026-12-09-payment-architecture-design.md`

**Interfaces:**
- Produces: current normative docs for payment Modules, Profiles, configuration, operations, and testing.
- Produces: release evidence for all gates and explicitly separated live-provider tests.

- [ ] **Step 1: Write a failing documentation assertion**

Add a focused docs test or script assertion that `docs/PLATFORM-CONTRACTS.md`
contains both new API crates and that `docs/ops/INTEGRATIONS.md` names the
binding-specific callback path.

```rust
#[test]
fn payment_docs_name_contract_crates_and_binding_callbacks() {
    let contracts = include_str!("../../../../docs/PLATFORM-CONTRACTS.md");
    let ops = include_str!("../../../../docs/ops/INTEGRATIONS.md");
    assert!(contracts.contains("forge-module-payment-api"));
    assert!(contracts.contains("forge-module-integrations-api"));
    assert!(ops.contains("/webhooks/payment/wechat/{binding_public_id}"));
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-payment --test docs -v`
Expected: FAIL because normative docs do not yet reflect the architecture.

- [ ] **Step 3: Update all documentation and release notes**

Document the new Module, features, configuration fields, migration behavior,
Admin/C-end routes, SDK selection gates, live-test caveats, and removal of
obsolete payment surfaces.

Add env-gated live-provider tests. They must skip by default and require
explicit credentials and an explicit opt-in environment variable. The WeChat
test uses a dedicated test merchant and minimum-value real payment; the Alipay
test uses sandbox credentials when available.

Add `scripts/check-payment-strip.ps1` with two explicit checks:

```powershell
cargo check -p forge-admin-server --no-default-features --features orders,crm,member,profile-health,profile-worker
cargo check -p forge-admin-server --no-default-features --features orders,crm,member,module-payment,payment-wechat,payment-alipay,profile-health,profile-worker
```

The first command proves the host compiles without payment; the second
proves the payment Module and adapters compile together.

- [ ] **Step 4: Run the complete verification set**

Run: `cargo test -p forge-module-integrations-api -v`
Expected: PASS.

Run: `cargo test -p forge-module-payment-api -v`
Expected: PASS.

Run: `cargo test -p forge-module-integrations -v`
Expected: PASS.

Run: `cargo test -p forge-module-payment -v`
Expected: PASS.

Run: `cargo test -p forge-module-orders -v`
Expected: PASS.

Run: `cargo test -p forge-payment-wechat -v`
Expected: PASS.

Run: `cargo test -p forge-payment-alipay -v`
Expected: PASS.

Run: `cargo test -p forge-admin-server -v`
Expected: PASS, with live-provider tests explicitly skipped unless their gates are enabled.

Run: `pnpm --filter forge-admin-web lint typecheck test build`
Expected: PASS.

Run: `node scripts/check-docs-links.mjs`
Expected: PASS.

Run: `node scripts/check-admin-frontends.mjs`
Expected: PASS.

Run: `powershell -File scripts/check-standards.ps1`
Expected: PASS.

Run: `powershell -File scripts/check-dep-edges.ps1`
Expected: PASS.

Run: `powershell -File scripts/check-strip-matrix.ps1`
Expected: PASS for the existing base, mall, and full profiles.

Run: `powershell -File scripts/check-payment-strip.ps1`
Expected: PASS for both payment-off and payment-on builds.

- [ ] **Step 5: Commit**

```powershell
git add docs .env.example bundles/README.md CHANGELOG.md scripts/check-payment-strip.ps1 crates/modules/forge-module-payment/tests/docs.rs crates/adapters/forge-payment-wechat/tests/live_provider.rs crates/adapters/forge-payment-alipay/tests/live_provider.rs
git commit -m "docs: document payment architecture and operations"
```

---

## Final Verification

After all tasks:

- [ ] Run `cargo check -p forge-admin-server`.
- [ ] Run `cargo test -p forge-conformance --test module`.
- [ ] Run `cargo run -p forge-admin-server --bin forge-admin -- --check-profile`.
- [ ] Run `cargo run -p forge-admin-server --bin forge-admin -- --list-modules`.
- [ ] Run `node scripts/check-module-registry.mjs`.
- [ ] Run `powershell -File scripts/check-payment-strip.ps1`.
- [ ] Run the complete Task 25 verification set.
- [ ] Review `git diff` for accidental edits to existing migration fragments.
- [ ] Review `git diff` for plaintext secrets, raw callback bodies, or client amount/order fields.
- [ ] Confirm no obsolete payment route or flat payment provider UI remains.
- [ ] Record live WeChat/Alipay testing separately from ordinary CI evidence.
