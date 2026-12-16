> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Verification Messaging Design

Status: Approved

Date: 2026-12-10

## 1. Context

Forge has separate email and SMS paths, but only SMS has a member
verification-code flow. That flow generates codes from a UUID, stores an
unsalted SHA-256 digest, and depends on `FORGE_SMS_DRY_RUN`. The Aliyun and
Tencent transports in the Admin host are placeholders: their live paths fail
and their dry-run paths are controlled by a process-wide environment variable.

The integration workbench cannot express the required verification-code
controls:

- no email verification flow;
- no channel-scoped test mode;
- no test-recipient allowlist that remains active when test mode is off;
- no separation between provider probes and verification test delivery;
- no approved SMS verification templates;
- no secure operator-visible test code delivery.

The repository is under active development. This is a clean cutover: no old
route aliases, dual table reads, compatibility migration, fallback driver, or
deprecated environment variable.

## 2. Goals

1. Make email and SMS verification codes one channel-aware feature with one
   security and rate-limit policy.
2. Implement real Aliyun and Tencent SMS delivery in adapter code.
3. Keep SMTP on the mature `lettre` implementation and harden its operational
   behavior.
4. Add channel-scoped test mode and a normalized test-recipient allowlist.
5. Make an allowlisted recipient use test delivery even when test mode is off.
6. Limit test controls to verification codes; general notifications,
   campaigns, and provider probes are unaffected.
7. Generate codes with an OS CSPRNG and store keyed digests.
8. Enforce expiry, single use, resend cooldown, bounded attempts, and trusted
   client-address rate limiting.
9. Provide an audited operator test inbox without exposing codes from public
   C-end APIs.
10. Preserve the Module, typed host service, Axum, and integration-vault
    architecture.
11. Restrict test-code authentication to explicitly marked test members.

## 3. Non-goals

- Building a general template-management or notification product.
- Adding WhatsApp, push, or providers other than SMTP, Aliyun, and Tencent.
- Keeping `/member/auth/sms/*`, `forge_member_sms_codes`, or
  `FORGE_SMS_DRY_RUN` as compatibility surfaces.
- Sending free-text SMS through providers that require approved templates.
- Returning a verification code from a public send endpoint.
- Applying verification test mode to campaigns or generic messages.
- Exposing provider SDK or wire types through messaging or member contracts.

## 4. Architecture

```text
forge-module-messaging-api
  VerificationChannel
  VerificationRequest
  VerificationDelivery
  VerificationDeliveryReceipt
  VerificationDeliveryError

forge-module-member
  challenge issuance and verification
  unified email/SMS authentication routes
  member email and mobile identities

forge-module-integrations
  provider configuration
  channel verification policy
  Admin policy API and test inbox

forge-admin-server
  typed adapter construction and slots
  trusted client-address policy

forge-messaging-smtp
  SMTP transport and VerificationDelivery

forge-messaging-sms
  Aliyun and Tencent clients
  provider-local signing and wire contracts
  VerificationDelivery
```

The member module depends only on `forge-module-messaging-api`. It does not
read integration rows, secrets, or provider-specific configuration.

## 5. Contracts

```rust
pub enum VerificationChannel {
    Email,
    Sms,
}

pub struct VerificationRequest {
    pub channel: VerificationChannel,
    pub destination: String,
    pub code: String,
    pub expires_in_secs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationDeliveryMode {
    Live,
    Test,
}

pub struct VerificationDeliveryReceipt {
    pub mode: VerificationDeliveryMode,
    pub provider_request_id: Option<String>,
}

pub trait VerificationDelivery: Send + Sync {
    fn channel(&self) -> VerificationChannel;
    fn send<'a>(
        &'a self,
        request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt>;
}
```

The member module normalizes the destination before constructing the request.
Adapters may validate provider-specific syntax but do not rewrite identity.
Requests never contain client-supplied subjects, bodies, signatures, or
template identifiers.

```rust
pub enum VerificationDeliveryError {
    Disabled(String),
    InvalidDestination(String),
    OutcomeUnknown(String),
    ProviderRejected {
        code: String,
        request_id: Option<String>,
    },
    ProviderUnavailable(String),
    InvalidConfiguration(String),
}
```

Public errors are generic. Provider codes and request IDs are retained only
when safe for operator diagnostics.

## 6. Verification Policy

Test controls belong to the channel because the integration model has one
active email provider and one active SMS provider.

```text
VerificationPolicy
  channel             email | sms
  test_mode           bool
  test_recipients     normalized destinations
  updated_at
```

Selection is deterministic:

```text
if destination in test_recipients:
    Test
else if test_mode:
    Test
else:
    Live
```

Therefore:

- an allowlisted destination uses test delivery with test mode off;
- test mode sends every destination through test delivery;
- a non-allowlisted destination with test mode off uses the live provider;
- email is trimmed and lowercased;
- SMS removes whitespace, hyphens, and parentheses;
- invalid destinations fail before policy matching.

`VerificationDelivery` is the only policy boundary. General message delivery
and provider probe endpoints bypass it.

## 7. Provider Configuration

### 7.1 SMTP

SMTP keeps `lettre`. Add:

- `connection_timeout_seconds`, default `10`;
- `timeout_seconds`, default `20`;
- optional `reply_to`.

TLS modes are `starttls` and `ssl`. Verification messages include the configured
sender, optional Reply-To, generated Message-ID, Date, subject, and plain-text
body. SMTP errors map to sanitized unavailable or rejected errors.

Production SMTP supports only `starttls` and `ssl`. The `none` mode is removed
from the provider catalog and UI; local development uses the log transport.
The adapter must never send credentials or verification content over plaintext
SMTP.

### 7.2 Aliyun SMS

Add:

- `template_code`, required for verification delivery;
- `template_param_key`, default `code`;
- `endpoint`, default derived from `region`.

The adapter invokes Dysmsapi `SendSms` with the normalized phone, configured
sign name, template code, and a template parameter map. It never falls back to
free text or synthetic success.

The request uses the pinned production endpoint
`https://dysmsapi.aliyuncs.com`, OpenAPI V3 action `SendSms`, version
`2017-05-25`, and `ACS3-HMAC-SHA256` request signing. Contract fixtures must
cover the exact Authorization header, signed headers, canonical request,
request body hash, nonce, and date format. This signing algorithm is separate
from the verification-code HMAC.

### 7.3 Tencent SMS

Add:

- `template_id`, required for verification delivery;
- `template_param_index`, default `0`.

The adapter invokes Tencent Cloud SMS `SendSms` with the app ID, sign name,
template ID, phone set, and one template parameter. Configuration validation
rejects an out-of-range parameter index.

### 7.4 Probe Versus Verification Test

The provider test action performs the live provider probe selected by the
operator. It is not overridden by verification policy and creates no challenge.
Verification test delivery uses the policy-selected test path and creates a
challenge. The UI and API use distinct labels and results.

## 8. Test Delivery and Test Inbox

Test delivery is observable but makes no provider network request.

```text
VerificationTestMessage
  id
  challenge_key
  channel
  destination_masked
  code_ciphertext
  expires_at
  created_at
  revealed_at
  revealed_by
```

- Public APIs return `delivery = "test" | "live"` and never the code.
- Test rows expire with the challenge.
- `challenge_key` is unique and identifies the exact test challenge.
- List responses expose only a masked destination.
- Code ciphertext uses AES-GCM with the existing integrations pepper.
- Listing does not decrypt codes.
- Reveal requires `integrations.verification_test.reveal` and writes an audit
  row.
- Repeated reveals do not create a second copy.

Admin routes:

```text
GET  /admin/integrations/verification-policies
PUT  /admin/integrations/verification-policies/{channel}
GET  /admin/integrations/test-messages
POST /admin/integrations/test-messages/{id}/reveal
```

Policy updates and code reveals are audited.

## 9. Challenge Storage

The SMS-only table is removed. One channel-aware table replaces it.

```text
forge_verification_challenges
  channel
  destination_key
  code_hash
  attempts
  delivery_mode
  provider_request_id
  last_sent_at
  expires_at
  created_at
  PRIMARY KEY (channel, destination_key)
```

`destination_key` is HMAC-SHA256 over:

```text
channel NUL normalized_destination
```

`code_hash` is HMAC-SHA256 over:

```text
forge.verification-code NUL channel NUL destination NUL code
```

The key comes from `FORGE_VERIFICATION_PEPPER`, which is independent from
integration, API-key, and MFA peppers and is required off loopback.

The challenge table never stores the plaintext destination. Verification uses
the normalized destination submitted by the caller. Test-inbox rows store only
the masked destination.

Durable rate-limit state is stored separately so multiple host replicas share
the same limits:

```text
forge_verification_rate_limits
  scope_key
  window_started_at
  count
  updated_at
  PRIMARY KEY (scope_key)
```

`scope_key` includes the operation, channel, and normalized destination or
trusted client IP. Window increment and reset are one atomic PostgreSQL
operation. Process memory is allowed only in non-PostgreSQL test stores.

## 10. Challenge Lifecycle

```text
code length             6 digits
challenge TTL           300 seconds
resend cooldown         60 seconds
maximum wrong attempts  5
maximum sends           5 per destination / 10 minutes
maximum sends           20 per trusted client IP / 10 minutes
maximum verifications   10 per destination / 10 minutes
maximum verifications   40 per trusted client IP / 10 minutes
```

### 10.1 Send

1. Normalize and validate destination.
2. Atomically apply destination and IP limits in durable storage.
3. Atomically reject sends inside the cooldown using the challenge row's
   `last_sent_at`.
4. Generate six digits with an OS CSPRNG and rejection sampling.
5. Select `Live` or `Test`.
6. Persist the challenge.
7. Persist the encrypted test-inbox row for test delivery.
8. Call the active live sender for live delivery.
9. Record the provider request ID after an accepted live response.
10. Delete challenge and test-inbox rows for a definite provider rejection or
   unavailable result before the request reaches the provider.
11. Preserve the challenge on an ambiguous timeout or transport failure and
    return an outcome-unknown error, because the provider may have delivered it.
12. Return accepted status, delivery mode, and expiry only.

Concurrent sends replace the prior challenge atomically. The newer challenge
invalidates the older code.

### 10.2 Verify

1. Apply destination and IP limits.
2. Find by channel and keyed destination.
3. Delete an expired challenge and reject.
4. Compare keyed digests in constant time.
5. On success, delete the challenge and test-inbox row in one transaction.
6. On failure, increment attempts and delete at the maximum.

A challenge is single-use under concurrency.

## 11. C-end API and Identity

Replace SMS-only routes with:

```text
POST /member/auth/verification/send
POST /member/auth/verification/login
POST /member/auth/verification/bind
```

Send:

```json
{
  "channel": "sms",
  "destination": "+8613900000000"
}
```

Login and bind add the verification `code` and use a member bearer token for
binding.

The member table gains a nullable case-insensitive unique email identity and a
`test_only` flag. `MemberStore` gains email lookup and binding and uses one
identity-aware create operation. The old mobile-only create signature is
replaced, not wrapped.

Login creates a member when the verified identity does not exist. Bind rejects
an identity owned by another member. Disabled members cannot log in through
either channel.

Test delivery may authenticate only a member explicitly marked `test_only`.
Production test destinations must be provisioned as test members before they
are added to a channel allowlist. Test delivery cannot create a normal member,
and payment payer authentication rejects `test_only` members. An Admin action
sets or clears this flag with audit.

A test-delivery send for an unknown destination or a normal member fails before
creating a challenge. Live delivery keeps the normal first-login creation flow.

## 12. Trusted Client Address

The member module no longer reads forwarding headers directly. A host-bound
`ClientAddressResolver`:

- reads the first `X-Forwarded-For` value only when
  `FORGE_TRUST_FORWARDED=1`;
- then falls back to `X-Real-IP`;
- otherwise uses the Axum connection peer address;
- ignores invalid forwarded values.

Proxy deployments must overwrite forwarding headers.

## 13. SMS Adapter Strategy

Create `crates/adapters/forge-messaging-sms` with provider-local HTTP clients.

The reviewed community SDKs do not meet the repository requirements:

- `aliyun-openapi` uses an older HTTP stack and has no typed Dysmsapi contract;
- `tencentcloud-sdk-sms` uses `reqwest` 0.11 and lacks required connection and
  response controls.

The adapter implements documented provider wire contracts with the existing
HTTP and cryptography dependencies. This avoids a second HTTP stack and keeps
signing behavior under contract tests.

Requirements:

- pinned HTTPS endpoints;
- no redirects;
- 5-second connect timeout;
- 10-second total timeout;
- bounded response bodies;
- no credentials or verification code in tracing;
- provider request IDs retained when returned;
- no retry for validation, authentication, template, or recipient errors;
- no automatic retry for a timeout, connection failure, or provider 5xx,
  because SMS providers do not guarantee an idempotency key and the operation
  may already have been accepted;
- ambiguous transport results return `OutcomeUnknown`;
- deterministic contract constructors and vault-backed host constructors.

## 14. Integration Runtime

The integration runtime holds:

```text
generic EmailTransport
generic SmsTransport
email VerificationDelivery
sms VerificationDelivery
verification policy store
test-message inbox
```

Apply order:

```text
load row and secrets
  -> validate provider verification fields
  -> build generic transport
  -> build verification delivery
  -> atomically replace active facades
```

An invalid template marks the configuration `apply_error` and never leaves a
free-text SMS fallback active. The member module receives one
`VerificationDelivery` slot that dispatches by channel and fails closed on a
channel mismatch.

## 15. Admin Workbench

The email and SMS pages gain one channel-level verification section above the
provider selector:

- test mode;
- normalized allowlist editor;
- plain-language effective policy;
- current test-message drawer.

Provider cards keep credentials and provider templates. They do not duplicate
test mode or the allowlist.

The test-message drawer lists time, channel, masked destination, and status.
Reveal uses a confirmation and a short-lived modal. TanStack Query invalidates
only the affected channel policy and message queries.

The Members page exposes a `test_only` switch guarded by `member.update`.
Operators must provision allowlisted destinations as test members before using
test delivery. Test-only members are visibly marked and audited when changed.

```text
POST /admin/members/{id}/test-only
Body: { "test_only": true | false }
```

## 16. Clean Cutover

Delete:

- `apps/forge-admin/server/src/wiring/providers.rs`;
- host-owned Aliyun/Tencent transports;
- `FORGE_SMS_DRY_RUN`, `sms_dry_run()`, and its exports/callers;
- SMS-only member handlers, routes, stores, and repositories;
- duplicate frontend SMS-only verification logic.

Published migration fragments 1-3 remain text-immutable. Add fragment 4 that:

- adds the unique member email column and index;
- creates verification challenges;
- creates verification test messages;
- creates verification policies;
- drops `forge_member_sms_codes`.

Development rows in the old SMS-code table are discarded. There is no copy,
dual-read, fallback, or compatibility table.

Remove `FORGE_SMS_DRY_RUN` from environment examples, deployment, kernel bind
checks, documentation, and tests. Add `FORGE_VERIFICATION_PEPPER`.

## 17. Errors and Observability

| Condition | HTTP result |
|---|---|
| invalid channel or destination | 400 |
| resend cooldown or rate limit | 429 |
| invalid or expired code | 401 |
| test delivery for a normal or unknown member | 403 |
| provider disabled | 503 |
| provider rejected | 502 |
| provider unavailable | 503 |
| provider outcome unknown | 503 |
| reveal without permission | 403 |

Metrics and logs include channel, delivery mode, provider, outcome, provider
request ID, and duration. They never include a code, full destination, secret,
or request signature. Sanitized failures increment the existing `delivery`
domain failure metric.

## 18. Testing

All implementation follows test-first development.

Contract tests:

- channel serialization and dispatch;
- test mode and allowlist selection;
- live selection and exact provider call count;
- probe bypass of verification policy;
- channel mismatch;
- success and provider error mapping.

Challenge tests:

- six-digit CSPRNG generation;
- pepper-dependent HMAC;
- attempts, maximum attempts, expiry, cooldown, and single use;
- destination and IP limits;
- rate limits remain identical across two store instances;
- newer challenge invalidates the prior challenge;
- definite provider failure cleanup;
- ambiguous provider result preserves the challenge.

Identity tests:

- email and SMS login/create;
- owned and conflicting bindings;
- disabled members;
- normalized uniqueness.
- test-only members can use test codes;
- normal members cannot authenticate with test codes;
- payment payer authentication rejects test-only members.

Admin/frontend tests:

- policy normalization and effective state;
- update/reveal permissions and audit;
- masked listing without code decrypt;
- query-key invalidation.

Provider contract tests:

- exact Aliyun action, endpoint, region, signature headers, canonical request,
  request body hash, `ACS3-HMAC-SHA256` authorization, template, parameters,
  and phone;
- exact Tencent TC3 authorization, endpoint, action, version, app ID, template,
  parameters, and phone set;
- accepted, auth, template, invalid-number, throttling, timeout, and 5xx paths.
- timeout and 5xx paths make exactly one provider request.

Live provider tests are opt-in, excluded from ordinary CI, and use dedicated
credentials and recipients.

Repository gates:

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

## 19. Acceptance Criteria

1. Email and SMS verification use one channel-aware flow.
2. Test mode affects verification only.
3. An allowlisted recipient uses test delivery with test mode off.
4. A non-allowlisted recipient with test mode off uses the live provider.
5. Public APIs never return codes.
6. Test codes are available only through a permission-controlled audited
   surface and expire with the challenge.
7. Aliyun and Tencent use real documented operations and approved templates.
8. SMTP uses `lettre` with correct headers and timeouts.
9. Codes use CSPRNG generation and keyed hashes.
10. Codes expire, are single-use, and are bounded by attempts and cooldown.
11. Forwarding headers are trusted only when explicitly configured.
12. Old SMS routes, schema, environment variable, host providers, and dry-run
    behavior are absent.
13. No compatibility alias, dual-read, fallback, or migration copy exists.
14. Rate limits are shared across replicas and survive process restarts.
15. Test delivery cannot authenticate a normal production member.
16. Required Rust, frontend, standards, dependency, and admin gates pass.

## 20. Documentation Impact

Update:

- `docs/CONFIGURATION.md`;
- `docs/ops/INTEGRATIONS.md`;
- `docs/TESTING.md`;
- `docs/TROUBLESHOOTING.md`;
- `docs/USER-GUIDE.md`;
- `.env.example`;
- `deploy/compose.yml`;
- `CHANGELOG.md`.

Document test mode, allowlist behavior, test-inbox security, provider templates,
the new pepper, and removal of the SMS dry-run variable.
