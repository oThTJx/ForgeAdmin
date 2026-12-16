---
audience: maintainer
status: active
title: API 稳定性（0.1）
---

# API 稳定性（0.1）

## Jobs queue / scheduler (stable-intent)

- `JobQueue::dequeue` yields a `ClaimedJob`; `complete`/`renew`/`abandon` are
  fenced by its `Claim.lease_token`. A stale token returns `lease_lost`.
- `unique_key` is active-scoped (`pending` or `running`); see
  [UPGRADING.md](UPGRADING.md) for the one-time behavior change.
- Schedule firing is driven by the persisted `next_fire_at`; the retired
  `forge_job_schedule_fires` ledger is not part of the schema baseline.

当前版本：`0.1.x`（SemVer）。在 `1.0.0` 之前，**次要版本也可能破坏 public API**；破坏会写入 `CHANGELOG.md`。

W1b（2026-12-14）移除了 sample `orders` 与 `affiliate` 的 Admin 路由 / 权限 /
菜单 / seed；`ModuleContributions.distribution_hooks` 槽一并删除。见
[`UPGRADING.md`](UPGRADING.md) 与 `CHANGELOG.md` Unreleased。

| 分级 | 含义 | 示例 |
|------|------|------|
| **stable-intent** | 0.1 起尽量保持形状；破坏需 ADR + CHANGELOG | `AdminPolicy` 四维、`Executor`、Axum `Router` / `WebError` envelope `code` |
| **experimental** | 可随时改 | `forge-agent` Planner、`forge-obs` OTLP、OpenAPI 字段细节、CLI 生成模板 |
| **product-i18n** | 前端 i18next + 菜单/字典 `*_i18n` 已接入；词条可持续补齐 | `apps/forge-admin/web/src/core/i18n`、`MenuSeed.title_i18n` |
| **adapter** | 随上游库升级 | `forge-web-axum`、`forge-data-postgres`、sqlx/axum 版本 |

消费建议：业务依赖 Capability 契约，不要依赖 Adapter 内部类型；用伞形 `forge` feature 裁剪。

## Data / Auth contract maturity (Plan 02)

Aligned with [`PLATFORM-CONTRACTS.md`](PLATFORM-CONTRACTS.md) levels:

| Surface | Level | Notes |
|---------|-------|-------|
| Query plan + `FilterExpr` / typed values | **Stable** | Wire shape owned by `forge-contracts` / `forge-data` |
| Authorization decisions + obligations | **Stable** | `AuthorizationDecision` / field+row obligations fail closed |
| Session / `perm_version` invalidation | **Stable** | Authoritative disablement and entry allowlist checks |
| OIDC authorization-code + PKCE | **Stable** | After local conformance tests in `forge-auth-oidc` |
| API keys | **Beta** | Opaque prefix + keyed hash; store/API surface may grow |
| TOTP MFA (+ recovery codes) | **Beta** | Secrets via `SecretCipher`; enrollment UX may evolve |
| WebAuthn (Admin login MFA, ES256, origin-bound) | **Stable (scoped)** | Scoped ES256 Admin MFA only — not WebAuthn Level 2 |
| Invitations | **Beta** | Hashed-token store; ceremony APIs may widen |
| SAML assertion adapter | **Experimental** | Optional `forge-auth-saml`; compact assertion profile for CI |

## Admin resource specification (Stable v1)

`AdminResourceSpec` (`forge-contracts::admin`, `ADMIN_SPEC_VERSION = 1`) is the
**Stable** public schema for Admin resources. Authorized projections
(`GET /admin/meta*`) and the committed artifact
`apps/forge-admin/web/src/spec/admin-schema.json` are derived from the same specs.

This is a **public API evolution policy**, not a runtime compatibility shim:
hosts and shells may reject unknown major versions; they are not required to
polyfill removed fields.

### Supported surfaces

| Surface | Stable contract |
|---------|-----------------|
| Fields | `key`, `kind`, visibility (`list`/`form`/`detail`), filter/sort/search/export/import flags, optional read/write permissions, optional `FieldValidation` / `default` / `nullable` |
| Field validation | Declared `FieldValidation` constraints are enforced at runtime for create / PATCH / PUT / import; issue codes and HTTP `validation_failed` envelope are **stable-intent** |
| Views | Explicit field lists for list / create / edit / detail; empty list = all non-hidden fields |
| Filters | Stable `key` + `field` references into declared fields |
| Relations | `name`, `kind`, local/remote keys, target resource id, readable/writable |
| Actions | `name`, `kind`, permission, selection, `visible`, audit/idempotency/transactional flags |
| Capabilities | soft-delete, optimistic lock, audit, idempotency markers on the resource |

**0.1 compatibility note:** previously declared but unenforced field constraints are now enforced. Clients that sent values violating metadata should expect `400` / `validation_failed` instead of silent persistence. Existing `error` / `code` / `message` envelope keys remain; `details.validation` is additive.

### Evolution rules

**Additive (allowed in v1 without major bump):**

- New optional fields on specs (serde `default` / `Option` / empty vec).
- New `FieldKind` / `RelationKind` / `ActionKind` variants when consumers treat
  unknown values as opaque (prefer `#[non_exhaustive]`-style handling).
- New resources, fields, filters, relations, or actions in host catalogs.
- New optional metadata endpoints beside `/admin/meta*`.

**Breaking (require `ADMIN_SPEC_VERSION` major bump + CHANGELOG + ADR):**

- Renaming or removing a required JSON property.
- Changing the meaning of an existing enum value or permission code shape.
- Changing checksum algorithm semantics used by published artifacts without a
  parallel version field.
- Requiring previously optional properties for a successful validate/register.
- Removing a Stable HTTP route or changing its authorization envelope.

**Replacements:**

- Prefer introducing a new field/action/resource id and documenting the
  successor; keep the old id until the deprecation window ends.
- Do not silently reinterpret an existing id.

**Deprecation window:**

- Minimum **two minor releases** or **90 days** (whichever is longer) after the
  CHANGELOG deprecation notice before removal in a new major `ADMIN_SPEC_VERSION`.
- Deprecated items must remain loadable and documented until removal.

### Artifact drift

CI regenerates the schema and fails when
`apps/forge-admin/web/src/spec/admin-schema.json` differs from the committed file.
Checksum updates ship in the same change that alters the artifact.

## Optional cache (experimental)

| Surface | Level | Notes |
|---------|-------|-------|
| `forge-contracts::cache` (`CacheKey` / `CacheTtl` / `CacheStore` / `CacheError`) | **Stable-intent** | Opaque bytes; missing/expired → `None`; backend errors never look like misses |
| `forge-cache` memory store + namespaced `Cache` facade | **Experimental** | Umbrella feature `cache` |
| `forge-cache-redis` adapter | **Adapter** | Umbrella feature `cache-redis`; optional Redis SDK |

Cache is never authority for identity, permissions, user status, or sessions.

## Object storage / S3 (experimental)

| Surface | Level | Notes |
|---------|-------|-------|
| `forge-contracts::storage` (`ObjectStore` / `ObjectKey` / upload DTOs) | **Stable-intent** | Keys are server-generated; `presign_put` / `open_range` default Unsupported |
| `forge-storage` OpenDAL local/memory adapters | **Experimental** | Local is the first-boot default; local uploads stay `api_proxy` |
| Host messaging SMTP (`forge-messaging-smtp`) | **Experimental** | Opt-in via `FORGE_SMTP_HOST` + `FORGE_SMTP_FROM`; else log transport |
| `forge-storage-s3` OpenDAL S3 adapter | **Adapter** | Path/virtual-host addressing; optional `direct_upload` + `public_endpoint` |
| Admin file routes + upload intents | **Experimental** | Delivery `direct \| api_proxy`; complete is authoritative and idempotent; soft delete + scheduled purge |

S3/OSS-compatible storage is configured at runtime in Admin → File storage.
Upload size/format/quota/intent TTL are Admin-managed upload policies; deployment
envelopes use `FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES` and
`FORGE_STORAGE_ABSOLUTE_MAX_IMAGE_PIXELS`. Upload delivery is negotiated per
backend capability (`GET /admin/files/capabilities` → `upload_mode`).

## Named seeders (experimental)

| Surface | Level | Notes |
|---------|-------|-------|
| `forge-seed` (`Seeder` / `SeedRegistry` / `SeedRunner` / `SeedLedger`) | **Experimental** | Umbrella feature `seed` |
| Postgres ledger + advisory lock | **Experimental** | Host baseline `0001_baseline.sql` (`forge_seed_history`) |
| Host `FORGE_RUN_SEEDS` / `FORGE_SEED_FORCE` | **Experimental** | Default run on, force off |

Seed IDs are stable (`forge.host.admin`, `forge.module.system.menus`, extension samples). A changed checksum under the same version requires force. The ledger prevents repeat success; authors must keep seed writes idempotent — the advisory lock does not make arbitrary pool writes transactional.

## Observability / doctor codes (stable-intent)

| Surface | Level | Notes |
|---------|-------|-------|
| W3C `traceparent` + `capability.id` on capability attempt spans | **Stable-intent** | Deny-before-execute has no handler span |
| `forge_http_requests_total` / `forge_capability_calls_total` | **Stable-intent** | Registered once in `forge-web-axum::Metrics` |
| Doctor codes `CONTRACT_VERSION` / `FEATURE_MISSING` / `STARTUP_DI` / `RUNTIME_DOWN` | **Stable-intent** | Machine code ≠ human hint text |

## Assistant / Agent runtime (experimental → stable-intent path)

| Surface | Level | Notes |
|---------|-------|-------|
| Turn/run/event HTTP + SSE (`/admin/assistant/...`) | **Experimental** | Durable `AgentDriver`; no `/admin/assistant/chat` |
| `AgentTransition` / `AgentEffect` reducer contract | **Stable-intent** | Driver executes effects only; illegal transitions fail closed |
| Messages format v2 + RFC 8785 fingerprints | **Stable-intent** | Single append-only message authority |
| Streaming `AiGateway` parity with invoke | **Stable-intent** | Same admission/budget/ledger/fallback rules |
| Provider-free eval matrix (`assistant-runtime.json`) | **Experimental** | Release evidence; live providers optional |
