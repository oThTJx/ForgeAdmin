---
status: active
audience: operator
title: Forge configuration reference
---

# Configuration reference

Forge uses four configuration layers. They are deliberately separate:

| Layer | Owns | Does not own |
|-------|------|--------------|
| Environment variables | process address, credentials, infrastructure endpoints, operational switches | Module composition |
| Profile TOML | host kind, enabled bundles, AI policy, assistant policy, run policy, optional `[compile].features` (SKU) | whether an optional crate was compiled |
| Bundle TOML | ordered Module rows and patch-by-id overrides | secrets or process networking |
| Cargo features | which optional code is linked into the binary | runtime enablement by itself |

The profile host fails closed when a Profile enables a Module that was not
compiled with the matching Cargo feature. For product SKUs, `[compile].features`
is the build feature list and must cover every non-always-linked module the
profile's bundles enable (`node scripts/build-profile.mjs --check <profile>`).
Profiles that declare `[compile]` are checked against the binary in both
directions: declaring `module-console` without compiling it fails boot, and
omitting `module-console` in a binary that compiled it fails boot as well.
Profiles without `[compile]` (api-minimal / worker / assistant) keep the
legacy one-way validation.

## Profile resolution

The Admin binary resolves configuration in this order:

1. `--profile <path>`
2. `FORGE_PROFILE_DIR`
3. The embedded Admin profile

Use `--bundles-dir <path>` with a file-based profile when the Bundle TOML files
are not in the default repository location. Inspect the result without booting:

```powershell
cargo run -p forge-admin-server --bin forge-admin -- --check-profile
cargo run -p forge-admin-server --bin forge-admin -- --list-modules
```

The same binary exposes the non-Admin profiles:

```powershell
cargo run -p forge-admin-server --bin forge-admin -- --profile apps/api-minimal/profile.toml --role api --check-profile
cargo run -p forge-admin-server --bin forge-admin -- --profile apps/worker/profile.toml --role worker --check-profile
```

## Product SKUs (ADR-034)

A SKU is a Profile with an explicit `[compile].features` list. The default
embedded profile is the **platform** SKU (console on). The commerce private
pilot is `apps/forge-admin/profile.commerce.toml` (base + commerce + payments +
locally enabled `member`, no `module-console`).

Build and check (PowerShell):

```powershell
node scripts/build-profile.mjs --check apps/forge-admin/profile.commerce.toml
$features = node scripts/build-profile.mjs --print-features apps/forge-admin/profile.commerce.toml
# Embed the single-product seed at compile time (path is workspace-relative or absolute).
$env:FORGE_PRODUCTS_FILE = "apps/forge-admin/products.commerce.toml"
cargo build -p forge-admin-server --release --no-default-features --features $features
cargo run -p forge-admin-server --bin export-admin-schema --no-default-features --features $features -- apps/forge-admin/web/src/spec/admin-schema.json
# Then regenerate web lists and build the SPA against that schema.
```

Boot the commerce SKU (file profile; do not rely on the embedded platform profile):

```powershell
$env:FORGE_TENANT_MODE = "single"
cargo run -p forge-admin-server --bin forge-admin --no-default-features --features $features -- --profile apps/forge-admin/profile.commerce.toml
```

Notes:

- `FORGE_PRODUCTS_FILE` is read by `apps/forge-admin/server/build.rs` — changing
  it requires a rebuild; it is not a runtime switch.
- Console “compile-time absence” means the management registration surface is
  absent — routes, route-scope prefixes, menu seeds, permission codes, console
  `AdminResourceSpec` mounts and the generated frontend page list — so console
  API requests return HTTP 404 (route does not exist, not 403 hidden). Handler
  source files remain in `forge-module-system` with `dead_code` tolerance.
- `[compile]` is a bidirectional fail-closed declaration: a console-compiled
  binary rejects a `[compile]` profile that omits `module-console`, and a
  no-console binary rejects one that declares it. Build the binary with the
  profile's own `[compile].features` (`--no-default-features`).
- Strip matrix includes a `commerce-sku` cargo round via
  `scripts/check-strip-matrix.ps1` (plus the `profile_compile` fail-closed
  suite under the commerce feature set).

| Variable | Required | Default | Purpose |
|----------|----------|---------|---------|
| `FORGE_PRODUCTS_FILE` | No (build-time) | `apps/forge-admin/products.toml` | Alternate product seed TOML embedded into the binary |

## Environment file behavior

`deploy/compose.yml` reads `.env` through Docker Compose. A local
`cargo run -p forge-admin-server` does not load `.env` automatically. Export the
required variables in the shell or use your process manager's secret injection.

The Docker/Compose-only variables `POSTGRES_PASSWORD` and `REDIS_PASSWORD`
interpolate the Compose services. The Rust process consumes the resulting
`FORGE_DATABASE_URL` and `FORGE_REDIS_URL`.

## Core process

| Variable | Required | Default | Purpose |
|----------|----------|---------|---------|
| `FORGE_DATABASE_URL` | Admin; worker/scheduler roles | none | PostgreSQL connection string |
| `FORGE_PG_MAX_TENANT_POOLS` | No | `32` (minimum `2`) | Cap on cached per-tenant/per-product connection pools; least-recently-used pools are closed past the cap. The platform and no-tenant pools are pinned and never evicted |
| `FORGE_ADMIN_PASSWORD` | Admin boot | none | Seed password for bootstrap account A (`admin`); weak known values are rejected |
| `FORGE_BOOTSTRAP_ADMIN_USER` | No | `admin` | Username / id for deployment super-admin (account A) |
| `FORGE_BOOTSTRAP_ADMIN_EMAIL` | No | `admin@forge.local` | Email attr for account A |
| `FORGE_BOOTSTRAP_OWNER_USER` | No | `owner` | Username / id for default-tenant Owner (account B; single mode only) |
| `FORGE_BOOTSTRAP_OWNER_EMAIL` | No | `owner@forge.local` | Email attr for account B |
| `FORGE_BOOTSTRAP_OWNER_PASSWORD` | No | same as `FORGE_ADMIN_PASSWORD` | Initial password for account B |
| `FORGE_BOOTSTRAP_FORCE_PASSWORD_CHANGE` | No | `true` | Stamp `must_change_password` on A/B; admin APIs return `403 password_change_required` until change (set `false` in tests) |
| `FORGE_HTTP_ADDR` | No | `127.0.0.1:3020` | Full bind address; takes precedence over host/port |
| `FORGE_HTTP_HOST` | No | `127.0.0.1` | Bind host when `FORGE_HTTP_ADDR` is unset |
| `FORGE_HTTP_PORT` | No | `3020` | Bind port when `FORGE_HTTP_ADDR` is unset |
| `FORGE_PROCESS_ROLE` | No | `all` | `api`, `worker`, `scheduler`, combinations, or `all` |
| `FORGE_PUBLIC_URL` | Production | none | Absolute public origin used for links, cookies, and WebAuthn fallback |
| `FORGE_PROFILE_DIR` | No | embedded | File profile location when `--profile` is absent |
| `FORGE_RUN_SEEDS` | No | `1` for Admin | Run named product seeders after migrations |
| `FORGE_SEED_SAMPLES` | No | `0` | Include orders/CRM demo sample rows (opt-in) |
| `FORGE_SEED_FORCE` | No | `0` | Re-run a seeder when its checksum changed |

`FORGE_ADMIN_PASSWORD` must be at least eight characters and include letters and
digits. Values such as `admin123` and `password1` are explicitly rejected.

## System transactional channel and settings

`system_channel.*` settings keys are deployment-scoped (control shell only,
never visible or writable by tenants): `system_channel.smtp.{host,port,secure,username,password,from}`
and `system_channel.sms.{provider,access_key,secret_key,sign_name}`. Secret
values (`password`, `access_key`, `secret_key`) are sealed at rest with the
platform AEAD key ring: `FORGE_SECRET_ENVELOPE_KEY` (64 hex characters) plus an
optional `FORGE_SECRET_ENVELOPE_VERSION` (default `1`). This is the same key ring
used for platform secrets, so there is one envelope format and one rotation path.
The key is required whenever secret settings are written or read; missing keys
and unencrypted/malformed stored secrets fail closed. Responses mask secrets as
`***`.

Strip SKUs without a settings store resolve the same deployment-only system
channel from environment variables (never from tenant settings):

| Variable | Purpose |
|----------|---------|
| `FORGE_SYSTEM_SMTP_HOST` | System transactional SMTP host |
| `FORGE_SYSTEM_SMTP_PORT` | SMTP port |
| `FORGE_SYSTEM_SMTP_SECURE` | `true`/`false` TLS flag |
| `FORGE_SYSTEM_SMTP_USERNAME` | SMTP username |
| `FORGE_SYSTEM_SMTP_PASSWORD` | SMTP password |
| `FORGE_SYSTEM_SMTP_FROM` | Sender address |
| `FORGE_SYSTEM_SMS_PROVIDER` | SMS provider id |
| `FORGE_SYSTEM_SMS_ACCESS_KEY` | SMS access key |
| `FORGE_SYSTEM_SMS_SECRET_KEY` | SMS secret key |
| `FORGE_SYSTEM_SMS_SIGN_NAME` | SMS signature name |

System channel sends never read business capability connection config; business
sends never read `system_channel.*`.

Settings and Hosted capability configuration use three explicit scopes:
`deployment` (Platform self-use, control shell), `tenant` (tenant_base shell) and
`tenant_product` (product shell pinned to the session's `tenant_product_id`).
There is no implicit cross-scope fallback: an unset product-scoped key returns
its registered default (or configuration-incomplete at call sites), never the
tenant or deployment row. Integrations, AI provider connections, payment
bindings/methods and business messaging accept the same scope on their config
APIs; product shells always resolve `tenant_product`.

The typed registry currently registers only deployment-scoped
`system_channel.*` keys, so the tenant and product settings pages render an
explicit empty state. `settings.tenant.write` / `settings.product.write` exist
for the scope mechanism; a tenant/product key must not ship until a consumer
reads it, otherwise it authorizes nothing.

## Authentication and sessions

| Variable | Default | Notes |
|----------|---------|-------|
| `FORGE_SESSION_TTL_SECS` | `43200` | Twelve-hour session lifetime; malformed or zero values fail boot |
| `FORGE_CAPTCHA` | `on` | Set `off` only for controlled automation |
| `FORGE_COOKIE_SECURE` | auto | Auto-enables Secure when `FORGE_PUBLIC_URL` is HTTPS |
| `FORGE_MFA_PEPPER` | required off loopback | MFA secret encryption / recovery pepper |
| `FORGE_API_KEY_PEPPER` | required off loopback | API key HMAC pepper |
| `FORGE_INTEGRATIONS_PEPPER` | required off loopback | Integrations vault encryption pepper |
| `FORGE_WEBAUTHN_RP_ID` | derived | WebAuthn relying-party id (bare hostname only) |
| `FORGE_WEBAUTHN_ORIGIN` | public URL origin fallback | Browser origin allowed for WebAuthn (scheme + authority only; path/query/fragment rejected) |
| `FORGE_MEMBER_CORS_ORIGINS` | same-origin only | Comma-separated C-end browser origins |
| `FORGE_CUSTOMER_SESSION_SECRET` | required for customer assistant | At least 32 bytes for signed customer bearer tokens |

Peppers are cryptographic roots. Rotate them with a migration plan; changing one
without re-encrypting dependent data can make existing enrollments or vault
entries unreadable.

The browser SPA authenticates with the HttpOnly `forge_session` cookie. CLI / M2M
clients that need a bearer token must send `X-Forge-Return-Token: true` on
`POST /auth/login`; the default response never exposes the token to page JavaScript.

## PostgreSQL and Redis

| Variable | Default | Notes |
|----------|---------|-------|
| `FORGE_DB_MAX_CONNECTIONS` | adapter default | Maximum pool size |
| `FORGE_DB_MIN_CONNECTIONS` | adapter default | Minimum idle pool size |
| `FORGE_DB_ACQUIRE_TIMEOUT_SECS` | adapter default | Connection acquisition timeout |
| `FORGE_DB_IDLE_TIMEOUT_SECS` | adapter default | Idle connection timeout |
| `FORGE_DB_MAX_LIFETIME_SECS` | adapter default | Maximum connection lifetime |
| `FORGE_REDIS_URL` | none | Session, captcha, and login-lockout backend |
| `FORGE_EVENT_RELAY_BATCH` | `100` | Outbox relay batch size; must be positive |
| `FORGE_JOB_IDLE_MS` | `1000` | Worker idle delay; must be positive |
| `FORGE_JOB_CONCURRENCY` | `1` | Concurrent in-flight jobs per worker process (1–64). Raise for I/O-bound handlers; keep `1` when handlers assume serialization |
| `FORGE_WORKER_PROBE_PATH` | `.dev/worker.probe` | Worker liveness probe file (mtime / JSON `ok`) |

PostgreSQL remains the authority for users, permissions, sessions, jobs, runs,
audit, and product data. A cache can accelerate reads but must not become the
source of truth for authorization.

## Storage

| Variable | Default | Notes |
|----------|---------|-------|
| `FORGE_STORAGE_LOCAL_ROOT` | `./data/files` | Deployment-owned local object root |
| `FORGE_STORAGE_UPLOAD_SIGNING_KEY` | loopback dev key | HMAC key for local upload URLs; required off loopback, at least 32 bytes |
| `FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES` | `536870912` (512 MiB) | Deployment envelope; Admin policies cannot exceed it |
| `FORGE_STORAGE_ABSOLUTE_MAX_IMAGE_PIXELS` | `64000000` | Deployment envelope for image decode safety |

Business upload limits are **not** environment variables. Configure them in
Admin → File storage → Upload policies:

- **Global boundary** — hard maximums for size, formats, image dimensions/pixels,
  per-owner quota, and upload-intent TTL. Named policies may inherit or tighten
  these values, never expand them.
- **Named policies** — purpose-specific limits (for example `default`, `avatar`)
  with optimistic `revision` checks on write.
- **Format catalog** — server-owned JPEG/PNG/WebP/GIF/PDF/text/CSV/JSON/Office/ZIP
  descriptors; uploads bind formats by extension and canonical MIME.

`GET /admin/files/capabilities` exposes the effective `default` policy and
format catalog for the Files page. Product surfaces bind a purpose on the
server; clients do not choose policy keys.

Local storage is the first-boot default. S3/OSS-compatible bucket, endpoint,
region, path/virtual-host addressing, and credential mode are persisted in
Admin → File storage. File records retain their provider identity and fail
closed if the configured backend no longer matches.

### Direct upload (S3/OSS)

Optional S3 provider fields (Admin → File storage → provider form):

| Field | Default | Notes |
|-------|---------|-------|
| `direct_upload` | `false` | When true and the backend can presign PUT, `upload-url` returns `delivery: "direct"` |
| `public_endpoint` | unset | Browser-reachable endpoint used only for presign; leave empty to reuse the configured endpoint |

Local storage always uses `api_proxy` (`PUT /files/upload?token=...`). Direct
uploads still call `POST /admin/files/{intent_id}/complete` as the sole
authority for size, type, hash, and quota. Presigned PUT TTL follows the Admin
upload-intent TTL (boundary). Soft-deleted files stay hidden for **7 days**
before the `storage.purge_deleted` job removes object bytes and metadata.

Bucket CORS example when `direct_upload` is on (origins must match the Admin
UI origin):

```json
[{
  "AllowedOrigins": ["https://admin.example.com"],
  "AllowedMethods": ["PUT"],
  "AllowedHeaders": ["content-type"],
  "ExposeHeaders": ["ETag"],
  "MaxAgeSeconds": 3000
}]
```

Complete still runs through the Admin API and is subject to the host HTTP
timeout (commonly ~30s). The Admin Files UI always declares `expected_sha256`
from a client-side digest so complete can reject tampered bytes early; format
inspection still streams object bytes through the Admin path.

## Messaging and integrations

SMTP may be bootstrapped from env before the first Admin vault apply. After a
vault save, the active `smtp` connection (including `from_name`) is
authoritative; env values only seed the pre-apply default.

| Variable | Required | Notes |
|----------|----------|-------|
| `FORGE_SMTP_HOST` | with SMTP bootstrap | SMTP server |
| `FORGE_SMTP_PORT` | when host is set | SMTP port |
| `FORGE_SMTP_FROM` | when host is set | Sender address |
| `FORGE_SMTP_FROM_NAME` | No | Display name seed for env-bootstrap SMTP only |
| `FORGE_SMTP_TLS` | No | `starttls` or `wrapper` (implicit TLS); plaintext SMTP is rejected |
| `FORGE_SMTP_USER` | No | Must be paired with password |
| `FORGE_SMTP_PASSWORD` | No | Must be paired with user |
| `FORGE_MESSAGING_UNSUBSCRIBE_KEY` | for marketing email | HMAC key for public unsubscribe tokens; loopback may mint an ephemeral key with a warning |
| `FORGE_PUBLIC_URL` | with unsubscribe key | Absolute HTTPS origin used to build unsubscribe links |
| `FORGE_MESSAGING_TEST_SEND_ALLOW` | No | Comma-separated emails allowed as template test-send destinations in addition to the operator's own email; invalid addresses fail boot |

Off loopback, missing key or `FORGE_PUBLIC_URL` leaves the signer unset: marketing
email capability stays off and publish rejects that channel until both are set
(transactional email/SMS still work). Loopback mints an ephemeral signer.

Channel capability truth comes from the live drivers: unconfigured email/SMS is
reported as disabled with a reason, and campaign publish rejects that channel.
Campaign SMS uses messaging templates (`sms_mapping` / opt-out mode), not the
integrations verification `template_code` / `template_id`.

Delivery statuses include `pending`, `sending`, `sent`, `failed`, `skipped`, and
`uncertain`. Ambiguous provider outcomes and crashed leases become `uncertain`
(UI: Accepted / 已受理 for provider-accepted sends; `uncertain` is never auto-
retried — use manual retry). Logs/metrics carry `channel`, `provider`, `intent`,
`outcome`, `error_class`, `template_key`, `locale`, duration, and provider id;
never a verification code, full address, token, or header signature.

Verification-code security and channel test controls:

- `FORGE_VERIFICATION_PEPPER` signs destination/code digests and encrypts the
  test inbox. It is required off loopback and must be independent from other
  peppers.
- Aliyun requires an approved `template_code`;
- Tencent requires an approved `template_id`.

Synthetic identity switches:

- `FORGE_WECHAT_DRY_RUN`
- `FORGE_OAUTH_DRY_RUN`

Set a dry-run switch to `0` only after the matching live adapter and vault
credentials are configured.

## HTTP, proxy, and tenancy

| Variable | Default | Notes |
|----------|---------|-------|
| `FORGE_TRUST_FORWARDED` | `0` | Set to `1` only behind a trusted proxy that overwrites forwarded headers. The bundled `deploy/nginx-spa.conf` does so, and `.env.example` / `deploy/compose.yml` therefore set `1`; use `0` when exposing the API directly |
| `FORGE_WS_ALLOWED_ORIGINS` | same-origin | Comma-separated absolute origins for cross-site WebSocket upgrades |
| `FORGE_MIGRATION_MODE` | `boot` | `boot` applies pending migrations then verifies (dev and the pre-deploy Job); `verify` never writes schema and refuses to start on pending/drift (production pods); `off` skips. See [`MIGRATIONS.md`](MIGRATIONS.md). |
| `FORGE_TENANT_MODE` | `single` | `single` pins the reserved `default` tenant; `multi` resolves a session/principal tenant and fails closed when missing. Legacy `off\|required` is rejected at boot (ADR-031). |
| `FORGE_TENANT_UNSCOPED_ALLOW` | builtins (`system.` / `monitor.` / `storage.` / `messaging.` / `task.` / `integrations.` + exact `ai_*` resource ids) | Exact ids or trailing-`.` prefixes excused from the `tenant_id` AdminResource preflight (boot warns). This never disables RLS or handler scope. |
| `FORGE_MEMBER_TENANT` | `default` | Default C-end tenant for registration / email-mobile / WeChat lookup when no request header overrides |
| `FORGE_MEMBER_TENANT_HEADER` | unset | Optional request header name (e.g. `x-forge-tenant`) for per-request C-end tenant override |
| `FORGE_MEMBER_TENANT_HEADER_REQUIRED` | `0` | When header mode is on: require the header (`1`); auto-required under `FORGE_TENANT_MODE=multi` |
| `FORGE_MEMBER_TENANT_ALLOW` | empty | Optional comma-separated allowlist for resolved C-end tenants (empty = any) |
| `FORGE_MALL_MODE` | `single` | `single` sells only the default merchant; `multi` enables merchant management and per-merchant order splitting/settlement |
| `FORGE_MALL_DEFAULT_MERCHANT` | `default` | Merchant id seeded and enforced by single-merchant mode |
| `FORGE_EXPOSE_DOCS` | loopback only | Serve `/docs` and `/openapi.json` |
| `FORGE_METRICS_TOKEN` | required off loopback | Required as `Authorization: Bearer <token>` on `GET /metrics` |

Do not trust forwarded headers merely because the service is behind a proxy.
Enable forwarding only when the edge overwrites client-supplied values.

Tenant ids are canonical: 1–64 lowercase ASCII letters, digits, `-` or `_`
(`forge_kernel::core::validate_tenant_id`). Invalid session attrs, member headers,
AI scopes or object-key segments fail closed (`tenant_invalid`). In required mode
AI connections/deployments/prompts/rate-limit policies are shared configuration and
require the `*` wildcard to write; tenant admins write tenant route overrides and
budgets.

## Observability

| Variable | Default | Notes |
|----------|---------|-------|
| `RUST_LOG` | `info` | `tracing` filter |
| `FORGE_OTLP_ENDPOINT` | none | OTLP gRPC endpoint; also build with `--features otel` |

Logs go to stderr by default. The metrics endpoint requires the configured bearer
token when it is exposed.

## AI runtime

| Variable | Purpose |
|----------|---------|
| `FORGE_CARGO_FEATURES` | Docker build-only list of features for the API image |
| `OPENAI_API_KEY` | Example provider key referenced by `[ai.providers.openai].api_key_env` |
| `FORGE_CUSTOMER_SESSION_SECRET` | Signs customer-assistant bearer sessions |

Provider API keys are not stored in Profile TOML. Credentials live in the
platform secret store (vault) via the AI Connections Admin UI. See
[`AI-PLATFORM.md`](AI-PLATFORM.md) and [`ops/AI-MODEL-GATEWAY.md`](ops/AI-MODEL-GATEWAY.md).

The checked-in Admin profile uses a slim `[ai]` section. Connections, models,
routes, and prompts are control-plane records (optionally bootstrapped), not
TOML purpose maps:

```toml
[ai]
enabled = true
bootstrap_seed = "default"
```

`bootstrap_seed = "default"` applies the code-owned seed **only** when the
control plane is empty. Runtime AI Admin still requires Cargo feature
`module-ai` plus an enabled `forge.module.ai` row. Assistant chat additionally
needs `module-assistant` **and** a Profile that enables
`forge.module.assistant` (see `profile.assistant.toml`).

## Feature and policy matrix

| Capability | Cargo feature | Profile / runtime policy |
|------------|---------------|--------------------------|
| CRM | `crm` (default) | `admin` Bundle |
| Member identity | `member` (default) | `admin` Bundle |
| Payment | `module-payment` + `payment-wechat` / `payment-alipay` (default) | `admin` Bundle; provider factory must be compiled in |
| Member distribution | `module-distribution` (default) | `commerce` Bundle; 3-level tree + 2-tier commission, disabled until the Admin rule is enabled |
| Commerce (standard single/multi merchant) | `module-mall` (default; needs `forge-module-mall/postgres`) | `commerce` Bundle; single-mode default, `FORGE_MALL_MODE=multi` for marketplaces |
| Content (pages / banners / announcements) | `module-cms` (default) | `commerce` Bundle; tenant-scoped Admin CRUD + public/member reads |
| Unified AI gateway Module | `module-ai` (default) | Enable `forge.module.ai`; slim `[ai]` |
| Operator/customer assistant + KB | `module-assistant` (implies `module-ai`) | Enable `forge.module.assistant` via `assistant` Bundle / `profile.assistant.toml`; `[assistant.*]` policy |
| Durable agent runs | `agent-run` | `[agent.runs]` |
| Case-analysis **Proof** tracer (optional) | `module-case-analysis` | Not a product module and not in any Bundle; enable `forge.module.case_analysis` in the profile + `[agent.runs]`; UI reuses the host Runs page (no duplicate menu) |
| Read-only HTTP MCP | `mcp-http` | No extra profile section |
| OTLP export | `otel` | `FORGE_OTLP_ENDPOINT` |

Default Admin Profile omits the assistant Bundle and `[assistant.*]` policy so a
binary without `module-assistant` still boots. Compiling
`--features module-assistant` alone does not mount routes until the Profile
enables the Module.

## Production checklist

- Replace all sample secrets and keep them outside source control.
- Set `FORGE_PUBLIC_URL` to the real HTTPS origin.
- Set `FORGE_COOKIE_SECURE=1` if auto-detection is not appropriate.
- Keep `FORGE_TRUST_FORWARDED=0` unless the proxy contract is enforced (the bundled compose stack sets `1` because its nginx overwrites the header).
- Require `FORGE_METRICS_TOKEN` on non-loopback binds.
- Keep `/docs` closed on public binds unless intentionally published.
- Use explicit CORS/WebSocket origin allowlists.
- Confirm `--check-profile` succeeds in the exact release image.
- Confirm migration and seed policy before first production boot.

## Payments

Payment provider code is compiled through `payment-wechat` and
`payment-alipay`. The Admin profile enables both by default; strip builds can
omit either feature, and a Profile that enables a provider without its compiled
factory fails closed.

`FORGE_PUBLIC_URL` must be the absolute public HTTPS origin. Callback URLs are
built as:

```text
{FORGE_PUBLIC_URL}/webhooks/payment/wechat/{binding_public_id}
{FORGE_PUBLIC_URL}/webhooks/payment/alipay/{binding_public_id}
```

Payment applications, merchant credentials, and provider trust keys are stored
through the integrations vault. Payment bindings and methods are stored by
`forge.module.payment`. Admin writes rebuild an immutable runtime snapshot and
atomically publish it; an invalid candidate leaves the previous generation
active.

Attempt TTL is the Rust constant `PAYMENT_ATTEMPT_TTL_SECS = 1800`; it is not an
environment variable. Order-not-found grace before expiry is 600s. Shared rate
limits are fixed at create 10/min per payer, refund 5/min per payer, webhook
6000/min per binding; limiter store errors fail closed (503). WeChat refund
notify URL is
`{FORGE_PUBLIC_URL}/webhooks/payment/wechat/{binding_public_id}/refund`.
`FORGE_PUBLIC_URL` is mandatory before enabling WeChat refunds: provider
validation rejects a relative notify URL.
Admin health is `GET /admin/payment-health`; CSV export is
`GET /admin/payment-report?from=YYYY-MM-DD&to=YYYY-MM-DD` (≤31 days). Health
thresholds: pending >35m, unknown >15m, refund submitting/pending/unknown
>30m, notifications in the last hour.
