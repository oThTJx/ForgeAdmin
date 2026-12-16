> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Verification Messaging Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the SMS-only verification flow with secure unified email/SMS verification delivery, real Aliyun/Tencent adapters, and channel-scoped test mode plus allowlisting.

**Architecture:** Add a purpose-specific `VerificationDelivery` contract to the messaging API, implement channel policy and test-inbox persistence in integrations, and own challenge generation/verification in the member module. Provider wire code lives in `forge-messaging-sms`; the host only constructs typed adapters and slots.

**Tech Stack:** Rust, Axum, sqlx/PostgreSQL, `lettre`, `reqwest`, HMAC-SHA256, AES-GCM, React, Ant Design, TanStack Query, Vitest

**Spec:** [`docs/superpowers/specs/2026-12-10-verification-messaging-design.md`](../specs/2026-12-10-verification-messaging-design.md)

## Global Constraints

- Use only `email` and `sms` verification channels.
- Challenge TTL is 300 seconds; resend cooldown is 60 seconds.
- Maximum wrong attempts is 5; a successful verification consumes the challenge.
- Send limits are 5 per destination and 20 per trusted IP per 10 minutes.
- Verify limits are 10 per destination and 40 per trusted IP per 10 minutes.
- Generated codes are exactly 6 digits from an OS CSPRNG.
- Code and destination digests use HMAC-SHA256 with `FORGE_VERIFICATION_PEPPER`.
- Public APIs never return a verification code.
- Test controls apply only to `VerificationDelivery`, never campaigns or generic notifications.
- An allowlisted destination uses test delivery when test mode is off.
- Delete old SMS routes, schema, host providers, and `FORGE_SMS_DRY_RUN`; add no compatibility aliases or dual reads.
- Integration secrets remain write-only and encrypted by the existing vault.
- Provider calls use a 5-second connect timeout, a 10-second total timeout, no redirects, bounded responses, and no automatic retry.
- Verification rate limits are stored atomically in PostgreSQL and shared by every replica.
- Verification challenges do not store plaintext destinations.
- Test codes can authenticate only members explicitly marked `test_only`.
- All production behavior begins with a failing test and ends with its focused suite passing.
- Resolve the existing merge or execute in a clean worktree before the first
  implementation commit. Never stage a directory containing unrelated dirty
  payment work.

## Review Focus

- A public send response must not reveal a code; the tests in Task 9 pin this.
- Allowlisting must win while test mode is off; the tests in Tasks 1 and 7 pin this.
- Generic campaign delivery must bypass verification policy; the test in Task 8 pins this.
- A definite provider failure must delete the challenge, while an ambiguous result preserves it; the tests in Task 9 pin this.
- Forwarded IP headers must not bypass rate limits unless proxy trust is enabled; the tests in Task 9 pin this.
- Two stores must share the same limits; the test in Task 6 pins this.
- Test delivery must not authenticate a normal member; the tests in Tasks 6 and 9 pin this.

---

### Task 1: Verification Contract and Policy Selection

**Files:**

- Modify: `crates/modules/forge-module-messaging-api/src/lib.rs`
- Create: `crates/modules/forge-module-messaging-api/tests/verification.rs`

**Interfaces:**

- Produces: `VerificationChannel`
- Produces: `VerificationRequest`
- Produces: `VerificationDeliveryMode`
- Produces: `VerificationDeliveryReceipt`
- Produces: `VerificationDelivery`
- Produces: `VerificationDeliveryError`
- Produces: `VerificationDeliveryError::OutcomeUnknown(String)`
- Produces: `select_verification_delivery(test_mode: bool, test_recipients: &[String], destination: &str) -> VerificationDeliveryMode`

- [ ] **Step 1: Write the failing contract and selection tests**

```rust
use forge_module_messaging_api::{
    select_verification_delivery, VerificationChannel, VerificationDeliveryMode,
};

#[test]
fn test_mode_selects_test_delivery() {
    assert_eq!(
        select_verification_delivery(true, &[], "member@example.com"),
        VerificationDeliveryMode::Test
    );
}

#[test]
fn allowlist_wins_when_test_mode_is_off() {
    let allow = vec!["member@example.com".to_string()];
    assert_eq!(
        select_verification_delivery(false, &allow, "member@example.com"),
        VerificationDeliveryMode::Test
    );
}

#[test]
fn non_allowlisted_destination_uses_live_when_test_mode_is_off() {
    let allow = vec!["tester@example.com".to_string()];
    assert_eq!(
        select_verification_delivery(false, &allow, "member@example.com"),
        VerificationDeliveryMode::Live
    );
}

#[test]
fn verification_channels_serialize_as_email_and_sms() {
    assert_eq!(serde_json::to_string(&VerificationChannel::Email).unwrap(), "\"email\"");
    assert_eq!(serde_json::to_string(&VerificationChannel::Sms).unwrap(), "\"sms\"");
}
```

- [ ] **Step 2: Run the tests and verify they fail**

Run: `cargo test -p forge-module-messaging-api --test verification`

Expected: FAIL because the verification types and selector do not exist.

- [ ] **Step 3: Add the contract and pure selector**

Implement `VerificationChannel` with snake-case serde, `VerificationRequest`,
`VerificationDeliveryMode`, `VerificationDeliveryReceipt`,
`VerificationDelivery`, `VerificationDeliveryError`, and the selector. Compare
destinations exactly; normalization belongs to the member and policy stores.
`OutcomeUnknown` means the provider may have accepted a request and no automatic
retry is safe.

- [ ] **Step 4: Run the focused and existing contract tests**

Run: `cargo test -p forge-module-messaging-api`

Expected: PASS with no warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-messaging-api/src/lib.rs \
  crates/modules/forge-module-messaging-api/tests/verification.rs
git commit -m "feat: add verification delivery contract"
```

### Task 2: Aliyun SMS Adapter

**Files:**

- Create: `crates/adapters/forge-messaging-sms/Cargo.toml`
- Create: `crates/adapters/forge-messaging-sms/src/lib.rs`
- Create: `crates/adapters/forge-messaging-sms/src/aliyun.rs`
- Create: `crates/adapters/forge-messaging-sms/tests/aliyun_contract.rs`
- Modify: `Cargo.toml`

**Interfaces:**

- Consumes: `VerificationChannel`, `VerificationRequest`, `VerificationDelivery`, `VerificationDeliveryReceipt`, `VerificationDeliveryError`
- Produces: `AliyunSmsConfig`
- Produces: `AliyunSmsConfig::try_new(access_key_id: String, access_key_secret: String, sign_name: String, template_code: String, template_param_key: String, region: String, endpoint: Option<String>) -> Result<Self, String>`
- Produces: `AliyunSmsClient::new(config: AliyunSmsConfig, http: reqwest::Client) -> Result<Self, String>`
- Produces: `impl VerificationDelivery for AliyunSmsClient`

- [ ] **Step 1: Write Aliyun request and error contract tests**

Use `wiremock` with a deterministic clock and `ACS3-HMAC-SHA256` signing method
exposed only to crate tests. Assert the official request vector:

```rust
#[tokio::test]
async fn sends_expected_verification_template_payload() {
    // Assert host dysmsapi.aliyuncs.com, x-acs-action=SendSms,
    // x-acs-version=2017-05-25, PhoneNumbers, SignName, TemplateCode,
    // TemplateParam={"code":"123456"}, body hash, and signed headers.
}

#[tokio::test]
async fn maps_provider_throttling_to_rejection() {
    // Provider code is "Throttling"; result is ProviderRejected and no retry.
}

#[tokio::test]
async fn timeout_is_outcome_unknown_without_retry() {
    // Exactly one request; result is OutcomeUnknown.
}

#[tokio::test]
async fn server_error_is_outcome_unknown_without_retry() {
    // Exactly one request; result is OutcomeUnknown.
}

#[test]
fn produces_official_acs3_signature_vector() {
    // Fixed key, nonce, date, canonical request, and expected signature.
}
```

- [ ] **Step 2: Run the tests and verify they fail**

Run: `cargo test -p forge-messaging-sms --test aliyun_contract`

Expected: FAIL because the adapter crate and types do not exist.

- [ ] **Step 3: Create the crate and implement the Aliyun wire client**

Add the workspace member and dependency. Build requests for the pinned Aliyun
OpenAPI V3 `SendSms` operation at `https://dysmsapi.aliyuncs.com`, version
`2017-05-25`. Implement `ACS3-HMAC-SHA256` Authorization and canonical request
signing, apply the global HTTP timeout policy, and map success/errors. Never
log the code or access key secret.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-messaging-sms --test aliyun_contract`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock \
  crates/adapters/forge-messaging-sms/Cargo.toml \
  crates/adapters/forge-messaging-sms/src/lib.rs \
  crates/adapters/forge-messaging-sms/src/aliyun.rs \
  crates/adapters/forge-messaging-sms/tests/aliyun_contract.rs
git commit -m "feat: add Aliyun SMS verification adapter"
```

### Task 3: Tencent SMS Adapter

**Files:**

- Create: `crates/adapters/forge-messaging-sms/src/tencent.rs`
- Create: `crates/adapters/forge-messaging-sms/tests/tencent_contract.rs`
- Modify: `crates/adapters/forge-messaging-sms/src/lib.rs`

**Interfaces:**

- Produces: `TencentSmsConfig`
- Produces: `TencentSmsConfig::try_new(secret_id: String, secret_key: String, sdk_app_id: String, sign_name: String, template_id: String, template_param_index: usize, region: String) -> Result<Self, String>`
- Produces: `TencentSmsClient::new(config: TencentSmsConfig, http: reqwest::Client) -> Result<Self, String>`
- Produces: `impl VerificationDelivery for TencentSmsClient`

- [ ] **Step 1: Write Tencent contract tests**

Assert exact TC3 headers, endpoint, action, version, app ID, sign name, phone
set, template ID, and template parameter set. Add tests for accepted response,
credential rejection, template rejection, invalid phone, throttling, timeout,
and 5xx. Timeout and 5xx tests assert exactly one provider request.

- [ ] **Step 2: Run the tests and verify they fail**

Run: `cargo test -p forge-messaging-sms --test tencent_contract`

Expected: FAIL because the Tencent types do not exist.

- [ ] **Step 3: Implement the Tencent TC3 client**

Validate `template_param_index`, sign canonical requests, enforce the shared
HTTP policy, parse serial numbers as provider request IDs, and normalize
errors. Return `OutcomeUnknown` for timeout or transport failure; never retry
an operation that may have been accepted.

- [ ] **Step 4: Run all SMS adapter tests**

Run: `cargo test -p forge-messaging-sms`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/adapters/forge-messaging-sms/src/lib.rs \
  crates/adapters/forge-messaging-sms/src/tencent.rs \
  crates/adapters/forge-messaging-sms/tests/tencent_contract.rs
git commit -m "feat: add Tencent SMS verification adapter"
```

### Task 4: SMTP Verification Delivery

**Files:**

- Modify: `crates/adapters/forge-messaging-smtp/src/lib.rs`
- Create: `crates/adapters/forge-messaging-smtp/tests/verification.rs`

**Interfaces:**

- Modify: `SmtpConfig` to include `connection_timeout: Duration`, `timeout: Duration`, and `reply_to: Option<Mailbox>`
- Produces: `SmtpVerificationDelivery`
- Produces: `impl VerificationDelivery for SmtpEmailTransport`

- [ ] **Step 1: Write failing message-construction tests**

Expose a crate-private `build_verification_message(request) -> Message`.
Assert:

- destination and configured From;
- configured Reply-To;
- six-digit code only in the plain-text body;
- subject is stable;
- `Message-ID` and `Date` headers exist;
- no code in `Debug` output for the request or receipt.
- `none` TLS is absent from the provider configuration enum.

- [ ] **Step 2: Run the test and verify it fails**

Run: `cargo test -p forge-messaging-smtp --test verification`

Expected: FAIL because verification message construction is absent.

- [ ] **Step 3: Implement SMTP configuration and verification delivery**

Apply `connection_timeout` and `timeout` to the lettre builder, map send errors
to sanitized `ProviderUnavailable` or `ProviderRejected`, and use a generated
RFC Message-ID. Remove the plaintext SMTP builder path from production code;
only `starttls` and `ssl` remain.

- [ ] **Step 4: Run SMTP tests**

Run: `cargo test -p forge-messaging-smtp`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/adapters/forge-messaging-smtp/src/lib.rs \
  crates/adapters/forge-messaging-smtp/tests/verification.rs
git commit -m "feat: add SMTP verification delivery"
```

### Task 5: Verification Challenge Core

**Files:**

- Create: `crates/modules/forge-module-member/src/verification.rs`
- Create: `crates/modules/forge-module-member/tests/verification.rs`
- Modify: `crates/modules/forge-module-member/src/lib.rs`
- Modify: `crates/modules/forge-module-member/src/store.rs`
- Modify: `crates/modules/forge-module-member/Cargo.toml`

**Interfaces:**

- Produces: `VerificationDestination`
- Produces: `VerificationDestination::parse(channel: VerificationChannel, raw: &str) -> Result<Self, VerificationError>`
- Produces: `VerificationCodeGenerator`
- Produces: `VerificationSecret`
- Produces: `VerificationChallengeStore`
- Produces: `VerificationChallengeStore::issue`, `record_provider_request_id`, `verify_and_consume`, `delete`
- Produces: `VerificationRateLimitStore::hit`
- `VerificationChallengeStore::issue(channel, destination_key, digest, mode, now) -> Result<IssuedChallenge, VerificationError>`
- `VerificationChallengeStore::record_provider_request_id(channel, destination_key, request_id) -> Result<(), VerificationError>`
- `VerificationRateLimitStore::hit(scope_key, max, window, now) -> Result<(), VerificationError>`

- [ ] **Step 1: Write failing normalization and challenge tests**

```rust
#[test]
fn normalizes_email_and_sms_destinations() {
    // " Member@Example.COM " -> "member@example.com"
    // "+86 139-0000-0000" -> "+8613900000000"
}

#[tokio::test]
async fn wrong_code_uses_one_attempt() {
    // attempts becomes 1 and challenge remains below 5.
}

#[tokio::test]
async fn fifth_wrong_attempt_deletes_challenge() {
    // verify a valid code afterward returns false.
}

#[tokio::test]
async fn successful_verification_is_single_use() {
    // concurrent verify calls return exactly one true.
}

#[tokio::test]
async fn issue_rejects_a_second_send_inside_cooldown() {
    // The stored last_sent_at is 30 seconds old; result is TooSoon.
}
```

- [ ] **Step 2: Run the tests and verify they fail**

Run: `cargo test -p forge-module-member --test verification`

Expected: FAIL because the verification domain does not exist.

- [ ] **Step 3: Implement normalization, HMAC, CSPRNG, and interfaces**

Use `rand_core::OsRng`, rejection sampling, `hmac` + `sha2`, `subtle` constant
time comparison, and Tokio data structures for the in-memory test store. Apply
the exact TTL, cooldown, attempt, and rate-limit values in the Global
Constraints. Persist no plaintext destination in the challenge interface; the
challenge identity is `destination_key`.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-member --test verification`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-member/Cargo.toml \
  crates/modules/forge-module-member/src/lib.rs \
  crates/modules/forge-module-member/src/store.rs \
  crates/modules/forge-module-member/src/verification.rs \
  crates/modules/forge-module-member/tests/verification.rs
git commit -m "feat: add secure verification challenge core"
```

### Task 6: Member Identity and PostgreSQL Verification Storage

**Files:**

- Modify: `crates/modules/forge-module-member/src/schema.rs`
- Modify: `crates/modules/forge-module-member/src/store.rs`
- Modify: `crates/modules/forge-module-member/src/pg_store.rs`
- Modify: `crates/modules/forge-module-member/src/lib.rs`
- Modify: `crates/modules/forge-module-member/tests/member_admin.rs`
- Modify: `crates/modules/forge-module-member/tests/member_limits.rs`

**Interfaces:**

- Produces: `MemberIdentity { Email(String), Mobile(String) }`
- Produces: `MemberStore::find_by_identity`, `create_with_identity`, `bind_identity`
- Produces: `PgVerificationChallengeStore`
- Produces: `PgVerificationRateLimitStore`
- Produces: `MEMBERS_V4_SQL`

- [ ] **Step 1: Write failing memory and persistence tests**

Add tests for email/mobile lookup, duplicate normalized identity rejection,
owned binding, conflicting binding, expired challenge deletion, atomic
challenge consumption, durable rate-limit windows, two stores sharing the same
rate limit, and `test_only` member authorization.

- [ ] **Step 2: Run tests and verify they fail**

Run: `cargo test -p forge-module-member --features postgres`

Expected: FAIL because email identity and the verification table are absent.

- [ ] **Step 3: Add member email identity and migration fragment 4**

Add nullable email, a unique index on `lower(email)`, `test_only BOOLEAN NOT
NULL DEFAULT FALSE`, and one unique index for the canonical mobile identity.
Create `forge_verification_challenges` and
`forge_verification_rate_limits`, then drop `forge_member_sms_codes` in the new
fragment. Do not modify fragments 1-3. Replace the old mobile-only create
signature in every store.

- [ ] **Step 4: Implement the PostgreSQL challenge store**

Use one transaction for verification and deletion. Return only a boolean or
typed verification result. Delete expired rows during lookup. Implement
`VerificationRateLimitStore` with an atomic PostgreSQL window upsert so
restart and replica count do not reset limits.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-module-member --features postgres`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/modules/forge-module-member/src/schema.rs \
  crates/modules/forge-module-member/src/store.rs \
  crates/modules/forge-module-member/src/pg_store.rs \
  crates/modules/forge-module-member/src/lib.rs \
  crates/modules/forge-module-member/tests/member_admin.rs \
  crates/modules/forge-module-member/tests/member_limits.rs
git commit -m "feat: persist unified member verification challenges"
```

### Task 7: Integration Verification Policy and Test Inbox

**Files:**

- Create: `crates/modules/forge-module-integrations/src/verification_policy.rs`
- Create: `crates/modules/forge-module-integrations/tests/verification_policy.rs`
- Modify: `crates/modules/forge-module-integrations/src/schema.rs`
- Modify: `crates/modules/forge-module-integrations/src/lib.rs`
- Modify: `crates/modules/forge-module-integrations/src/routes.rs`

**Interfaces:**

- Produces: `VerificationPolicy`
- Produces: `VerificationPolicyStore`
- Produces: `VerificationTestInbox`
- Produces: `VerificationTestMessage`
- Produces: `VerificationPolicySlot`
- Produces: `VerificationTestInboxSlot`
- Routes: `GET/PUT /admin/integrations/verification-policies[/{channel}]`
- Routes: `GET /admin/integrations/test-messages`
- Route: `POST /admin/integrations/test-messages/{id}/reveal`

- [ ] **Step 1: Write failing policy, permission, and inbox tests**

Assert email/SMS isolation, allowlist normalization, invalid channel rejection,
masked list output, unique `challenge_key`, expired-row exclusion, permission
failure, reveal audit, and no public response field containing `code`.

- [ ] **Step 2: Run tests and verify they fail**

Run: `cargo test -p forge-module-integrations --test verification_policy`

Expected: FAIL because policy and inbox APIs do not exist.

- [ ] **Step 3: Add tables and stores**

Create `forge_verification_policies` and
`forge_verification_test_messages` in
`MigrationFragment::new(9, "integration-verification-policy", ...)`.
`challenge_key` is unique and the test message stores only a masked
destination. Implement memory and PostgreSQL stores. Encrypt test codes with
the existing secret cipher and use the integrations pepper.

- [ ] **Step 4: Add Admin routes, permissions, and audit**

Add `integrations.verification_test.reveal`. Validate channel path values.
Use `append_audit` for policy updates and reveals. List responses contain only
masked destinations.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-module-integrations`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/modules/forge-module-integrations/src/schema.rs \
  crates/modules/forge-module-integrations/src/lib.rs \
  crates/modules/forge-module-integrations/src/routes.rs \
  crates/modules/forge-module-integrations/src/verification_policy.rs \
  crates/modules/forge-module-integrations/tests/verification_policy.rs
git commit -m "feat: add verification policy and test inbox"
```

### Task 8: Policy-Aware Delivery Facade

**Files:**

- Create: `apps/forge-admin/server/src/wiring/verification_delivery.rs`
- Create: `apps/forge-admin/server/tests/verification_delivery.rs`
- Modify: `apps/forge-admin/server/src/wiring/mod.rs`

**Interfaces:**

- Consumes: active email/SMS `VerificationDelivery`
- Consumes: `VerificationPolicyStore`
- Consumes: `VerificationTestInbox`
- Produces: `VerificationDeliverySlot`
- Produces: `PolicyVerificationDelivery::send`

- [ ] **Step 1: Write failing selection and provider-call tests**

Use recording delivery fakes. Assert:

- test mode sends to the test sink and not the provider;
- an allowlisted destination uses the test sink with test mode off;
- a non-allowlisted destination uses the live provider with test mode off;
- generic transports are never called;
- a normal campaign delivery bypasses `PolicyVerificationDelivery` even when
  test mode is on;
- an ambiguous live result returns `OutcomeUnknown` without a retry;
- channel mismatch fails closed.

- [ ] **Step 2: Run tests and verify they fail**

Run: `cargo test -p forge-admin-server --test verification_delivery`

Expected: FAIL because the facade and slot do not exist.

- [ ] **Step 3: Implement the policy-aware facade**

Load the channel policy for each send, select with
`select_verification_delivery`, call the active provider or test sink, and
return the normalized receipt. Keep the general `EmailTransport` and
`SmsTransport` outside this facade.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-admin-server --test verification_delivery`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/server/src/wiring/mod.rs \
  apps/forge-admin/server/src/wiring/verification_delivery.rs \
  apps/forge-admin/server/tests/verification_delivery.rs
git commit -m "feat: route verification through channel policy"
```

### Task 9: Unified Member Verification Routes and Host Wiring

**Files:**

- Modify: `crates/modules/forge-module-member/src/auth.rs`
- Modify: `crates/modules/forge-module-member/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs`
- Modify: `apps/forge-admin/server/src/module_builds.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`
- Create: `apps/forge-admin/server/tests/member_verification.rs`

**Interfaces:**

- Consumes: `VerificationDeliverySlot` from Task 8
- Produces: `VerificationChallengeStoreSlot(pub Arc<dyn VerificationChallengeStore>)`
- Produces: `VerificationRateLimitStoreSlot(pub Arc<dyn VerificationRateLimitStore>)`
- Produces: `ClientAddressResolver::resolve(&self, peer: SocketAddr, headers: &HeaderMap) -> String`
- Routes: `POST /member/auth/verification/send`
- Routes: `POST /member/auth/verification/login`
- Routes: `POST /member/auth/verification/bind`
- Route: `POST /admin/members/{id}/test-only`

- [ ] **Step 1: Write failing HTTP tests**

Use the in-memory member store, deterministic code generator, recording
delivery, and Axum peer address. Cover:

- email and SMS send/login/bind;
- response has `delivery` and expiry but no code;
- allowlist selection through the real facade;
- invalid/expired/reused code;
- disabled member;
- conflicting binding;
- test-delivery send for an unknown destination is rejected without a challenge;
- test code for a normal member is rejected;
- test code for a provisioned `test_only` member succeeds;
- payment payer authentication rejects a `test_only` member;
- an Admin with `member.update` can set or clear `test_only` with audit;
- an Admin without `member.update` cannot change `test_only`;
- definite provider rejection deletes the challenge;
- `OutcomeUnknown` preserves the challenge for a possible provider delivery;
- untrusted `X-Forwarded-For` cannot bypass IP limits;
- trusted proxy mode uses the forwarded address.

- [ ] **Step 2: Run tests and verify they fail**

Run: `cargo test -p forge-admin-server --test member_verification`

Expected: FAIL because the unified routes and slots do not exist.

- [ ] **Step 3: Replace SMS handlers with unified verification handlers**

Delete `SmsSendIn`, `SmsLoginIn`, `BindMobileIn`, SMS-only handlers, and their
route registrations. Implement channel dispatch, challenge issuance,
verification, login, and binding. Do not return a code.

- [ ] **Step 4: Add typed host services and configuration**

Add `FORGE_VERIFICATION_PEPPER`, validate it off loopback, construct the
PostgreSQL challenge store and durable rate-limit store, bind
`VerificationDeliverySlot`, and pass the resolver into member public state.
Reject `test_only` members in `HostPaymentPayerAuth`. Remove the SMS code
slots.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-admin-server --test member_verification`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/modules/forge-module-member/src/auth.rs \
  crates/modules/forge-module-member/src/lib.rs \
  apps/forge-admin/server/src/wiring/modules.rs \
  apps/forge-admin/server/src/module_builds.rs \
  apps/forge-admin/server/src/host.rs \
  apps/forge-admin/server/src/config.rs \
  apps/forge-admin/server/src/wiring/route_mount.rs \
  apps/forge-admin/server/tests/member_verification.rs
git commit -m "feat: add unified email and SMS verification auth"
```

### Task 10: Real Provider Construction and Obsolete Path Removal

**Files:**

- Modify: `apps/forge-admin/server/src/wiring/integrations_runtime.rs`
- Delete: `apps/forge-admin/server/src/wiring/providers.rs`
- Modify: `apps/forge-admin/server/src/wiring/mod.rs`
- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `crates/modules/forge-module-integrations/src/catalog.rs`
- Modify: `crates/modules/forge-module-integrations/src/routes.rs`
- Modify: `crates/kernel/forge-kernel/src/dev_mode.rs`
- Modify: `crates/kernel/forge-kernel/src/lib.rs`
- Modify: `.env.example`
- Modify: `deploy/compose.yml`

**Interfaces:**

- Produces: vault-backed `AliyunSmsClient` and `TencentSmsClient`
- Produces: SMTP `VerificationDelivery`
- Removes: `FORGE_SMS_DRY_RUN`, `sms_dry_run`, and host provider structs

- [ ] **Step 1: Write failing apply/removal tests**

Assert the catalog requires Aliyun template code and Tencent template ID,
provider apply constructs the correct adapter, invalid templates produce
`apply_error`, and `FORGE_SMS_DRY_RUN` no longer affects any path.

- [ ] **Step 2: Run tests and verify they fail**

Run: `cargo test -p forge-admin-server integrations`

Expected: FAIL because provider construction still uses placeholder code and
the old dry-run variable.

- [ ] **Step 3: Rebuild active senders from the vault**

Load each provider secret, construct the generic transport and
`VerificationDelivery`, and atomically replace the active facades. Move all
Aliyun/Tencent wire code into `forge-messaging-sms`.

- [ ] **Step 4: Delete obsolete code and configuration**

Remove the host provider file, SMS-only test functions and error strings,
dry-run environment handling, and deployment examples. Do not leave aliases or
unused exports.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-messaging-sms -p forge-admin-server`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add .env.example deploy/compose.yml \
  apps/forge-admin/server/src/wiring/integrations_runtime.rs \
  apps/forge-admin/server/src/wiring/providers.rs \
  apps/forge-admin/server/src/wiring/mod.rs \
  apps/forge-admin/server/Cargo.toml \
  crates/modules/forge-module-integrations/src/catalog.rs \
  crates/modules/forge-module-integrations/src/routes.rs \
  crates/kernel/forge-kernel/src/dev_mode.rs \
  crates/kernel/forge-kernel/src/lib.rs
git commit -m "refactor: apply real email and SMS verification adapters"
```

### Task 11: Admin Verification Policy and Test Inbox UI

**Files:**

- Create: `apps/forge-admin/web/src/admin/modules/integrations/VerificationPolicyPanel.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/integrations/VerificationTestInbox.tsx`
- Create: `apps/forge-admin/web/tests/pages/verification-policy.test.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/integrations/IntegrationsPage.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/integrations/ProviderConsole.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/integrations/model.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/admin-api.ts`
- Modify: `apps/forge-admin/web/src/admin/query/keys.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`
- Modify: `apps/forge-admin/web/src/styles/integrations.css`
- Modify: `apps/forge-admin/web/src/pages/members.tsx`
- Modify: `apps/forge-admin/web/tests/pages/members.test.tsx`

**Interfaces:**

- Consumes: policy and test-inbox Admin APIs from Task 7
- Produces: `VerificationPolicyPanel`
- Produces: `VerificationTestInbox`

- [ ] **Step 1: Write failing UI tests**

Assert:

- email and SMS pages show only their own policy;
- saving normalizes a comma/newline allowlist;
- the effective-policy explanation covers test mode and allowlist precedence;
- test-message list shows masked destinations and no codes;
- reveal requires the dedicated permission and renders the code in a modal;
- member administration can mark an account as test-only with audit-facing copy;
- member administration rejects test-only changes without `member.update`;
- policy mutation invalidates only that channel's query key;
- provider cards contain no duplicated test-mode or allowlist controls.

- [ ] **Step 2: Run tests and verify they fail**

Run: `pnpm --filter forge-admin-web test -- verification-policy`

Expected: FAIL because the components and API methods do not exist.

- [ ] **Step 3: Add typed API methods and query keys**

Add policy list/update, test-message list, and reveal methods. Keys include the
channel for policy and filtered message queries.

- [ ] **Step 4: Implement the channel panel and test inbox**

Place the panel above the provider selector for email/SMS only. Use Ant Design
forms, a compact drawer for test messages, and a confirmation before reveal.
Add complete ZH/EN copy and responsive styles.

- [ ] **Step 5: Run frontend tests**

Run: `pnpm --filter forge-admin-web lint typecheck test build`

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add apps/forge-admin/web/src/admin/modules/integrations/VerificationPolicyPanel.tsx \
  apps/forge-admin/web/src/admin/modules/integrations/VerificationTestInbox.tsx \
  apps/forge-admin/web/tests/pages/verification-policy.test.tsx \
  apps/forge-admin/web/src/admin/modules/integrations/IntegrationsPage.tsx \
  apps/forge-admin/web/src/admin/modules/integrations/ProviderConsole.tsx \
  apps/forge-admin/web/src/admin/modules/integrations/model.ts \
  apps/forge-admin/web/src/admin/shell/admin-api.ts \
  apps/forge-admin/web/src/admin/query/keys.ts \
  apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts \
  apps/forge-admin/web/src/admin/shell/i18n/en-US.ts \
  apps/forge-admin/web/src/styles/integrations.css \
  apps/forge-admin/web/src/pages/members.tsx \
  apps/forge-admin/web/tests/pages/members.test.tsx
git commit -m "feat: add verification policy workbench"
```

### Task 12: Documentation and Full Cleanup Verification

**Files:**

- Modify: `docs/CONFIGURATION.md`
- Modify: `docs/ops/INTEGRATIONS.md`
- Modify: `docs/TESTING.md`
- Modify: `docs/TROUBLESHOOTING.md`
- Modify: `docs/USER-GUIDE.md`
- Modify: `CHANGELOG.md`
- Modify: `apps/forge-admin/server/src/openapi/ops/member.rs`
- Modify: `apps/forge-admin/web/scripts/generate-admin-spec.mjs`
- Modify: any remaining files found with obsolete symbols

**Interfaces:**

- Consumes: all previous tasks
- Produces: clean repository state with no obsolete verification surfaces

- [ ] **Step 1: Add documentation and OpenAPI coverage**

Document test mode, allowlist precedence, test inbox security, templates,
`FORGE_VERIFICATION_PEPPER`, and removal of `FORGE_SMS_DRY_RUN`. Replace SMS
OpenAPI operations with the unified verification operations.

- [ ] **Step 2: Search for obsolete surfaces**

Run:

```text
rg -n "FORGE_SMS_DRY_RUN|sms_dry_run|SmsCodeStore|PgSmsCodeStore|SmsSendLimiter|/member/auth/sms|wiring/providers" .
```

Expected: no matches.

- [ ] **Step 3: Run all focused and repository tests**

Run:

```text
cargo test -p forge-module-messaging-api
cargo test -p forge-module-member
cargo test -p forge-module-integrations
cargo test -p forge-messaging-smtp
cargo test -p forge-messaging-sms
cargo test -p forge-admin-server
pnpm --filter forge-admin-web lint typecheck test build
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
```

Expected: all commands exit successfully with no warnings or ignored failures.

- [ ] **Step 4: Verify the clean cutover**

Check a fresh development database migration, confirm
`forge_member_sms_codes` is absent, confirm no route alias remains, and confirm
no response body contains a verification code.

- [ ] **Step 5: Commit**

```bash
git add docs/CONFIGURATION.md docs/ops/INTEGRATIONS.md docs/TESTING.md \
  docs/TROUBLESHOOTING.md docs/USER-GUIDE.md CHANGELOG.md \
  apps/forge-admin/server/src/openapi/ops/member.rs \
  apps/forge-admin/web/scripts/generate-admin-spec.mjs
git commit -m "docs: document unified verification delivery"
```
