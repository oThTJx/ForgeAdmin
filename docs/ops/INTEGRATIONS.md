# Integrations + C-end member API

Forge Admin is the **configuration surface**. The same host also exposes **C-end** HTTP for Web / H5 / App / mini-programs.

## Modules

| Module | Id | Role |
|--------|-----|------|
| `forge-module-integrations` | `forge.module.integrations` | Encrypted provider vault, Admin menus under 系统 → 基础设施, payment webhooks |
| `forge-module-member` | `forge.module.member` (Cargo feature `member`) | Member identity + `/member/auth/*`; Seam `requires integrations.vault` |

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
- `GET /admin/members` — member list

Menus (seed version ≥ 3): mail / SMS / storage / channels / payment / AI.

## C-end routes (server paths)

Do **not** register a second `/api` prefix on the Rust router (SPA already proxies `/api` → backend).

| Path | Purpose |
|------|---------|
| `POST /member/auth/sms/send` | Send login code via Sms HotSwap; stores hashed code (TTL 5m) |
| `POST /member/auth/sms/login` | SMS login / register (requires prior send) |
| `POST /member/auth/wechat/mnp/login` | Mini-program code login |
| `POST /member/auth/wechat/oa/login` | Official Account / H5 code |
| `POST /member/auth/bind/mobile` | Bind mobile (Bearer + SMS code from send) |
| `GET /member/auth/oauth/{provider}/start` | OAuth start (**dry-run only** until IdP adapter) |
| `POST /member/auth/oauth/{provider}/callback` | OAuth callback (**dry-run only** until IdP adapter) |
| `GET /member/auth/me` | Bearer `mbr_…` session |
| `POST /member/payments/intent` | C-end prepay skeleton (**requires `mbr_` Bearer**) |

Member tokens are **outside** `CompositeAuth` (admin session / `forge_` API keys).

## Payment webhooks

Public (no admin auth):

| Path | Purpose |
|------|---------|
| `POST /webhooks/payment/wechat_pay` | WeChat Pay notify |
| `POST /webhooks/payment/alipay` | Alipay notify (plain-text `success` body) |
| `GET /webhooks/payment/{provider}` | Ops info |

### Verification (default: live / fail-closed)

Dangerous dry-run overrides (`FORGE_PAYMENT_DRY_RUN`, `FORGE_SMS_DRY_RUN`, `FORGE_OAUTH_DRY_RUN`) default **off**. They only activate when the env is explicitly `1`/`true` **and** the process binds a loopback host; non-loopback + override env → **boot failure**.

- **WeChat Pay v3**: RSA-SHA256 over `timestamp\nnonce\nbody\n` using vault secret `platform_public_key`, plus ±300s timestamp skew.
- **Alipay RSA2**: sorted `k=v` content (excluding `sign`/`sign_type`) using vault secret `alipay_public_key`.
- Missing keys or bad signatures → **401** (fail closed).
- Idempotency: `forge_payment_webhook_events` via `PgPaymentEventStore` (module migration **v2**).
- Live prepay (non–dry-run intent) returns **503** until a provider prepay adapter is bound — no fake success.
- SMS login codes are **never** echoed in HTTP responses (even in dry-run).

## HotSwap apply

Saving/enabling `smtp` / `aliyun_sms` / `tencent_sms` / `s3` rebuilds process drivers without restart (DI still wire-once; interior `HotSwap`).

AI model credentials are **not** integrations HotSwap. They live in `forge.module.ai` (control plane + credential pool). Legacy `openai_compat` / `ai.*` vault cards are ignored or rejected on apply/probe — configure connections in AI Admin.

Admin OIDC for **operators** remains enterprise-auth / `forge-auth-oidc`. Vault `oidc` with `audience=admin|member` is the config surface only.

## CORS

Set `FORGE_MEMBER_CORS_ORIGINS` for browser H5 clients. Mini-programs typically call the API origin directly without cookie CORS.

## Related env

| Env | Default | Meaning |
|-----|---------|---------|
| `FORGE_SMS_DRY_RUN` | off | Loopback-only: synthetic SMS path without echoing codes |
| `FORGE_WECHAT_DRY_RUN` | `1` | Synthetic openid until channel secrets + live HTTP |
| `FORGE_OAUTH_DRY_RUN` | off | Loopback-only: synthetic OAuth login; otherwise 503 until IdP adapter |
| `FORGE_PAYMENT_DRY_RUN` | off | Loopback-only: skip RSA verify / allow dry prepay ids |

Also: `FORGE_SMTP_*`, `FORGE_STORAGE_LOCAL_ROOT`,
`FORGE_STORAGE_UPLOAD_SIGNING_KEY`, and `FORGE_INTEGRATIONS_PEPPER`.
