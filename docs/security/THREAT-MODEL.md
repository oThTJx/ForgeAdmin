---
audience: security
status: active
title: Forge platform threat model
---

# Forge platform threat model

Living document: each section names assets, threats, and primary mitigations
owned by platform contracts. Re-review when a mitigation changes or a new
external boundary is added.

## Session invalidation

- **Asset:** bearer/session cookies, refresh tokens, WebAuthn credentials.
- **Threats:** stolen session after password reset, admin kick, permission
  version bump, or TOTP enrollment change.
- **Mitigations:** `perm_version` / user status checks on session cache; explicit
  session revoke APIs; invitation and API-key rotation invalidate prior grants.

## CSRF

- **Asset:** cookie-authenticated browser sessions mutating Admin state.
- **Threats:** cross-site form posts or `fetch` with credentials.
- **Mitigations:** Product Admin shells use HttpOnly `forge_session` with
  `SameSite=Lax` and `credentials: "include"` (same-origin SPA). Bearer remains
  for native/service clients and as middleware fallback. nginx CSP
  `form-action 'self'`; no wildcard production CORS with credentials. Double-submit
  CSRF tokens are deferred until a cross-site Cookie deployment is required
  (see `docs/ROADMAP.md` / `docs/STANDARDS.md`).

## Tenant / row scope

- **Asset:** multi-tenant row data behind Admin resources.
- **Threats:** IDOR across departments or tenants via list/get/update; a missing
  tenant predicate or RLS policy silently returning another tenant's rows.
- **Mitigations:** deny-by-default `RecordScope`; empty dept subtrees fail closed;
  secured queries attach row constraints before provider I/O; `TenantBinding`
  from the session plus per-tenant pool GUCs; Postgres RLS with
  `FORCE ROW LEVEL SECURITY`; the RLS installer fails closed when a new
  `tenant_id` table is unclassified.

## Field masking

- **Asset:** sensitive columns (`internal_score`, secrets, PII).
- **Threats:** over-fetch in list/detail/export; client reconstructing hidden
  fields from metadata.
- **Mitigations:** per-field read/write permissions; view-aware projection;
  Admin metadata omits unauthorized fields; export/import field allow-lists.

## SSRF / outbound URL policy

- **Asset:** host process network reachability (metadata endpoints, cloud IMDS).
- **Threats:** user-controlled webhook/OIDC/discovery URLs targeting internal
  networks.
- **Mitigations:** outbound URL allow-lists for OIDC/SAML discovery and webhooks;
  block link-local / metadata IP ranges; timeouts on all egress HTTP.

## File upload and content type

- **Asset:** object storage and download endpoints.
- **Threats:** polyglot uploads, path traversal, content-type sniffing XSS,
  client-chosen object keys, stolen/cross-owner upload intents, oversized
  objects left downloadable, credential leakage via app config.
- **Mitigations:** declared MIME/extension allow-list; server-generated object
  keys; `X-Content-Type-Options: nosniff`; size limits on
  nginx/`client_max_body_size` and storage module; upload intents are
  owner-bound, expiring, and single-use; completion calls `head` and rejects
  oversized objects before `get_bytes`/hashing (best-effort delete on failure);
  S3 credentials come only from the AWS credential chain (never
  `FORGE_*` secrets). Bytes travel either through the Admin API proxy
  (`UploadDelivery::ApiProxy`, re-checks authorization and size before writing)
  or directly to the object store (`UploadDelivery::Direct`, signed,
  owner-bound, expiring reservation with a server-generated key). In both modes
  the completion call re-checks the owner, size, and declared content type
  before the file becomes listable/downloadable.

## Rate limiting / resource exhaustion

- **Asset:** login, payment, verification-code, upload, and AI admission paths.
- **Threats:** credential stuffing, provider retry storms, SMS/email pumping,
  oversized or concurrent AI requests, queue flooding.
- **Mitigations:** per-route/per-identity limiters (login, payment webhook,
  verification codes, AI admission); body and upload size caps; fail-closed
  limiters (store outage returns 503, never unlimited); domain failure counters
  (`forge_domain_failures_total`); job unique keys and concurrency caps.

## Module / profile isolation

- **Asset:** host database credentials, broad Admin capabilities.
- **Threats:** a compromised business Module reading secrets outside its seams;
  accidental Admin coupling in non-Admin profiles.
- **Mitigations:** Modules are statically linked per Profile; `forge-compose`
  preflight on seams; Minimal profiles enable only declared modules (health/worker);
  no dynamic `.so` / ExtensionHost / remote extension process (deleted).

## Agent prompt / tool secret leakage

- **Asset:** API keys, tool credentials, customer content in Agent runs.
- **Threats:** prompts or tool results echoing secrets into traces/logs.
- **Mitigations:** redacting `TraceSink` / OTel exporters; tool ledger claims;
  guardrails on outbound tool args; Langfuse via OTLP only (no embedded DB).

## Queue lease duplication

- **Asset:** background job exactly-once / at-least-once semantics.
- **Threats:** double execution from overlapping leases after crash.
- **Mitigations:** unique job keys; lease tokens; delayed/priority indexes;
  worker heartbeat + reclaim; idempotency keys on Admin writes.

## Migration checksum

- **Asset:** applied schema history.
- **Threats:** edited historical SQL silently diverging from checksum.
- **Mitigations:** `forge migrate check` rejects changed applied checksums;
  Module packaging embeds migration digests; the Profile host owns the linear
  ledger and applies Module migration fragments.

## Capability projection observability

- **Asset:** Admin/Agent projections of contribution-bound capabilities.
- **Threats:** denied calls still entering handlers; missing `traceparent` /
  `capability.id` on spans; metrics that invent a second decision authority.
- **Mitigations:** deny-before-execute emits a diagnostic event without a
  handler span (`forge-obs` capability trace recorder); HTTP counters remain
  `forge_http_requests_total`; capability decisions use
  `forge_capability_calls_total{capability,decision}` once; `forge doctor`
  classifies failures with frozen codes (`CONTRACT_VERSION`, `FEATURE_MISSING`,
  `STARTUP_DI`, `RUNTIME_DOWN`).
