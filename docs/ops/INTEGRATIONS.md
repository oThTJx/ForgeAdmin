---
audience: operator
status: active
title: Integrations + C-end member API
---

# Integrations + C-end member API

Forge Admin is the **configuration surface**. The same host also exposes **C-end** HTTP for Web / H5 / App / mini-programs.

## Modules

| Module | Id | Role |
|--------|-----|------|
| `forge-module-integrations` | `forge.module.integrations` | Encrypted provider vault, applications, merchant credentials, trust keys, and Admin menus under 系统 → 基础设施 |
| `forge-module-member` | `forge.module.member` (Cargo feature `member`) | Member identity + `/member/auth/*`; Seam `requires integrations.vault` |
| `forge-module-payment` | `forge.module.payment` | Payment bindings, methods, attempts, callbacks, refunds, snapshots, and operations |

## Secrets

- Table `forge_integration_secrets` stores AES-GCM ciphertext.
- Pepper: `FORGE_INTEGRATIONS_PEPPER` (fail-closed off loopback; ephemeral warning on loopback).
- Admin API never returns plaintext; UI shows configured field names only.
- Save/disable writes audit rows (`integrations.connection`) with secret field names only (`set`/`clear`), never values.
- Precedence: enabled DB connection overrides env bootstrap on save (HotSwap apply).
- Exclusive default kinds (`email` / `sms` / `storage`): enabling one provider
  demotes other enabled siblings of the same kind to standby.
- Concurrent kinds (`payment` / `channel`): multiple providers may remain
  enabled at once (WeChat Pay + Alipay, OA + mini-program, …).

## Admin routes

- `GET /admin/integrations` — catalog + masked connections
- `PUT /admin/integrations/{provider_key}` — upsert config/secrets
- `POST /admin/integrations/{provider_key}/test`
- `POST /admin/integrations/{provider_key}/disable`
- `GET/PUT /admin/integration-applications`
- `GET/PUT /admin/integration-merchant-credentials`
- `GET/PUT /admin/integration-trust-keys`
- `GET/PUT /admin/payment-bindings`
- `GET/PUT /admin/payment-methods`
- `GET /admin/payment-attempts`
- `GET /admin/payment-attempts/{id}`
- `POST /admin/payment-attempts/{id}/reconcile`
- `POST /admin/payment-attempts/{id}/refunds`
- `GET /admin/payment-notifications`
- `GET /admin/payment-notifications/{id}`
- `POST /admin/payment-notifications/{id}/redrive`
- `GET /admin/payment-refunds`
- `GET /admin/members` — member list

The payment area is one configuration workbench for applications, merchants,
trust keys, bindings, and methods. Attempts, notifications, and refunds live on
a separate payment operations page.

All Admin payment configuration and operation writes are audited. Audit
payloads contain resource identities, apply state, and sanitized provider
outcomes; they never contain merchant secrets, signing keys, or raw callback
bodies.

Provider identities are immutable after creation: application provider/type/
AppID, merchant provider/merchant ID, binding public ID/application/merchant,
and payment method binding/provider/scene cannot be edited in place. Create a
new record instead. Display names, enabled state, allowlists, and secrets can
still be updated.

## C-end routes (server paths)

Do **not** register a second `/api` prefix on the Rust router (SPA already proxies `/api` → backend).

| Path | Purpose |
|------|---------|
| `POST /member/auth/verification/send` | Send an email or SMS verification code using the channel test policy |
| `POST /member/auth/verification/login` | Email or SMS verification login / first registration |
| `POST /member/auth/verification/bind` | Bind a verified email or mobile identity |
| `POST /member/auth/wechat/mnp/login` | Mini-program code login |
| `POST /member/auth/wechat/oa/login` | Official Account / H5 code |
| `GET /member/auth/oauth/{provider}/start` | OAuth start (**dry-run only** until IdP adapter) |
| `POST /member/auth/oauth/{provider}/callback` | OAuth callback (**dry-run only** until IdP adapter) |
| `GET /member/auth/me` | Bearer `mbr_…` session |
| `GET /member/payment-methods` | Enabled methods for the authenticated payer |
| `POST /member/payments` | Create a server-authoritative payment from `payable` + `method_id` |
| `GET /member/payments/{attempt_id}` | Read an owned payment attempt |
| `POST /member/payments/{attempt_id}/close` | Close an owned pending payment |
| `POST /member/payments/{attempt_id}/refunds` | Request an owned refund |
| `GET /member/refunds/{refund_id}` | Query an owned refund |

Member tokens are **outside** `CompositeAuth` (admin session / `forge_` API keys).
Payment creation accepts only `payable`, `method_id`, and an idempotency key.
An optional return URL must exactly match the selected method's HTTPS
allowlist. WeChat H5 uses the observed peer address; unconfigured forwarding
headers are not trusted.

## Payment callbacks

Callbacks are binding-specific:

```text
POST /webhooks/payment/wechat/{binding_public_id}
POST /webhooks/payment/alipay/{binding_public_id}
```

The binding resolves the tenant, application, merchant credential, and provider
trust keys. There is no global callback fallback.

- WeChat API v3 callbacks are verified over the original body bytes, use the
  `Wechatpay-Serial` key ID, enforce the 300-second window, then decrypt with
  the merchant API v3 key.
- Alipay callbacks are form-encoded; RSA2 verification uses the decoded,
  sorted parameters excluding `sign` and `sign_type`. All configured trusted
  Alipay public keys are accepted during rotation overlap.
- Application, merchant/seller, tenant, order number, amount, currency, and
  success state are checked before settlement.
- Notification insertion, attempt state transition, and the
  `payment.settled` Outbox event commit in one transaction.
- Duplicate callbacks return success without a second settlement effect.
- Reconciliation requires the provider to return the exact expected amount and
  currency. A paid query result commits the paid transition and a
  `payment.settled` Outbox event in one transaction.
- `payment.reconcile` retries transport-ambiguous creates and active payment
  queries. `payment.refund` queries non-terminal refunds.
- `payment.recover` runs every minute in scheduler-enabled profiles. It moves
  payment/refund records left in `submitting` for more than five minutes to
  `unknown` and queues idempotent provider-query reconciliation.
- Redrive is available only for an applied notification. It enqueues settlement
  delivery again; the business settlement sink remains the final idempotency
  boundary.
- `FORGE_PUBLIC_URL` is required to construct callback URLs.

Merchant connection fields:

| Provider | Signing fields | Verification field |
|----------|----------------|--------------------|
| WeChat | `private_key`, `cert_serial`, `api_v3_key` | `platform_public_key` |
| Alipay | `private_key`, optional `app_cert_sn`, `root_cert_sn`, `alipay_sandbox`, `alipay_gateway_url` | `alipay_public_key` |

Trust-key records use `secret_ref = "<merchant_connection_id>:<field>"`.
Multiple enabled trust keys may overlap during rotation.

Provider code is isolated in `forge-payment-wechat` and
`forge-payment-alipay`. The WeChat adapter uses pinned `wxpay-rs = 2.1.1`.
The Alipay adapter uses adapter-local RSA2 because the reviewed SDK candidates
failed build or license gates.

Refund reservation is atomic. The transaction locks the original attempt,
checks all non-failed/non-closed refunds, inserts the idempotent refund request,
and moves the attempt to `refunding`. Provider completion derives
`partially_refunded` or `refunded` from successful totals.

`/metrics` exposes bounded `payment`, `payment_refund`, `payment_callback`, and
`payment_settlement` domain event counters in addition to the HTTP metrics.

## HotSwap apply

Saving/enabling `smtp` / `aliyun_sms` / `tencent_sms` / `s3` rebuilds process drivers without restart (assembly is wire-once; interior `HotSwap`).

AI model credentials are **not** integrations HotSwap. They live in `forge.module.ai` (control plane + credential pool). Legacy `openai_compat` / `ai.*` vault cards are ignored or rejected on apply/probe — configure connections in AI Admin.

Admin OIDC for **operators** remains enterprise-auth / `forge-auth-oidc`. Vault `oidc` with `audience=admin|member` is the config surface only.

## Verification codes

Email and SMS verification share the same flow:

- `POST /member/auth/verification/send` accepts `channel` plus a normalized
  destination.
- `POST /member/auth/verification/login` accepts the same identity plus code.
- `POST /member/auth/verification/bind` verifies an identity before binding it
  to the current member.

Channel policy is configured at `PUT /admin/integrations/verification-policies/{channel}`.
An allowlisted recipient always uses the local test inbox; otherwise test mode
uses the inbox for every recipient. With both off, delivery uses the active
provider.

Only members explicitly marked test-only may authenticate with a test code.
Use `POST /admin/members/{id}/test-only` to provision one. Test-only members
cannot create payments.

Test inbox rows are masked and stored encrypted. Listing uses
`GET /admin/integrations/test-messages`; revealing a code requires
`integrations.verification_test.reveal` and is audited.

Aliyun and Tencent SMS require approved verification template IDs for member
verification codes. Campaign / marketing SMS uses messaging templates
(`ops.messaging.templates`) with per-template `sms_mapping` and opt-out mode;
the integrations vault `template_code` / `template_id` remain verification
defaults only. Without a mapping for the campaign intent, SMS stays
unselectable and publish rejects the channel.

SMTP verification requires STARTTLS or implicit TLS; plaintext SMTP is not
available. Marketing email needs `FORGE_MESSAGING_UNSUBSCRIBE_KEY` and
`FORGE_PUBLIC_URL` off loopback so List-Unsubscribe one-click tokens verify;
GET `/messaging/unsubscribe` never writes, POST is idempotent.

## CORS

Set `FORGE_MEMBER_CORS_ORIGINS` for browser H5 clients. Mini-programs typically call the API origin directly without cookie CORS.

## Related env

| Env | Default | Meaning |
|-----|---------|---------|
| `FORGE_VERIFICATION_PEPPER` | required off loopback | HMAC key for verification destinations/codes and test-inbox encryption |
| `FORGE_WECHAT_DRY_RUN` | `1` | Synthetic openid until channel secrets + live HTTP |
| `FORGE_OAUTH_DRY_RUN` | off | Loopback-only: synthetic OAuth login; otherwise 503 until IdP adapter |
| `FORGE_PUBLIC_URL` | unset | Absolute public HTTPS base for provider callbacks and messaging unsubscribe links |
| `FORGE_MESSAGING_UNSUBSCRIBE_KEY` | for marketing email | HMAC key for public unsubscribe tokens; without it marketing email stays unavailable |
| `FORGE_PAYMENT_LIVE` | off | Explicit opt-in for live provider tests; never enable in ordinary CI |

Also: `FORGE_SMTP_*` (including optional `FORGE_SMTP_FROM_NAME` bootstrap),
`FORGE_STORAGE_LOCAL_ROOT`, `FORGE_STORAGE_UPLOAD_SIGNING_KEY`, and
`FORGE_INTEGRATIONS_PEPPER`. Campaign SMS/email templates live in the messaging
module; integrations owns verification template defaults only.
