> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Runtime Completeness And Application Layout Design

- **Status:** Approved
- **Date:** 2026-12-02
- **Owner:** Forge maintainers
- **Scope:** Field validation, cache, realtime transport, transactional events, object storage,
  named URL generation, seeders, and application-facing directory conventions
- **Related:** [`STANDARDS.md`](../../STANDARDS.md),
  [`ARCHITECTURE.md`](../../ARCHITECTURE.md),
  [`PLATFORM-CONTRACTS.md`](../../PLATFORM-CONTRACTS.md)

## 1. Executive Summary

Forge already has strong routing, middleware, authentication, authorization, audit, jobs,
Postgres persistence, and migrations. The remaining framework-level gaps are not one feature;
they are capabilities an application author expects to compose without inventing private
infrastructure:

1. Admin field constraints are declared but not enforced.
2. Cache is limited to auth/session internals and has no general contract.
3. The web runtime cannot represent SSE streams or WebSocket upgrades.
4. Transactional outbox primitives exist, but the product host never writes or relays events.
5. S3 live URL generation is not actually signed, and the Admin storage routes bypass the
   object-store abstraction.
6. Routing has no named-route reverse URL generator.
7. Seed logic exists only as host-specific functions.
8. The repository has platform crates without an equally clear application-author layout.

The chosen direction is **platform-native capability completion with Laravel-Rust-inspired
application conventions**. Stable semantics remain in `forge-contracts`; behavior lives in
runtime crates; drivers live in adapters; host wiring remains in `apps/<host>/server`; and
application authors receive a predictable feature-first layout.

Forge will not copy Laravel Rust's single-application directory tree into the platform
workspace, and it will not introduce an ORM solely to make a `models/` directory exist.

## 2. Why

The current platform can build the Forge Admin sample, but several advertised framework
capabilities stop at partial primitives:

- `FieldValidation` is part of the stable Admin schema, yet Admin CRUD only checks field
  declaration, visibility, and permission.
- `forge-events` has an outbox and relay, but `forge-admin-server` does not depend on it.
- `AdminRuntime` uses an in-memory-only unit of work, while product CRUD writes directly
  through Postgres. Audit and event records therefore cannot currently join a business write
  in one database transaction.
- `ResponseBody` can only be empty or bytes, so SSE and WebSocket are impossible without
  bypassing the shared router.
- The S3 adapter's live branch constructs an unsigned `X-Amz-Expires` URL.
- The Admin file routes write and read local paths directly, so selecting another
  `ObjectStore` does not change application behavior.
- URL construction is ad hoc, and seeders cannot be discovered or executed through a common
  contract.

This design removes those partial states. It also makes Forge easier for humans and agents to
navigate without weakening crate boundaries.

## 3. Goals

- Enforce all declared Admin field constraints before persistence, with deterministic errors.
- Provide a transport-neutral cache contract, in-memory implementation, and Redis adapter.
- Provide first-class SSE and WebSocket upgrade support through the existing web router.
- Make Admin business writes, audit, and outbox append atomic on Postgres.
- Relay outbox events in the existing worker role with observable retry failures.
- Make S3 storage production-capable through real SDK presigning and shared storage routes.
- Add named routes and reverse URL generation without introducing a second HTTP framework.
- Add an ordered, named, observable seed subsystem that hosts can use for repeatable setup.
- Publish one application-facing directory convention and apply it first to templates, then
  incrementally to the product host without moving framework ownership into applications.

## 4. Non-Goals

- A general-purpose ORM, ActiveRecord-style models, relation hydration graphs, or entity hooks.
- A template engine, Inertia server-side rendering, or a Forge-owned Admin SPA.
- A second HTTP server, router, middleware system, or WebSocket framework.
- Kafka, NATS, RabbitMQ, Temporal, or another broker as a mandatory platform dependency.
- Cache tags, cache stampede locking, or distributed locks in this iteration.
- Re-architecting HTTP response idempotency so the final response body joins the business
  transaction; existing request idempotency middleware remains unchanged.
- Multi-database support beyond the existing Postgres reference adapter.
- Moving `crates/**` into `apps/**` or allowing applications to own runtime contracts.
- Replacing explicit Admin resource specs with model introspection.

## 5. Anti-Goals

The design fails if any of these are true:

- A validation rule is visible in metadata but silently ignored at runtime.
- A failed outbox append can commit its business row.
- Cache becomes an authority for permissions, user status, or session validity.
- WebSocket support requires business code to import Axum.
- An unsigned S3 URL is presented as a presigned URL.
- The application layout rule creates cross-app imports or host-owned framework code.
- A new module duplicates queue, DB, routing, or migration capabilities.

## 6. Constraints

- Rust MSRV is `1.85`.
- `forge-contracts` remains I/O-free and owns versioned DTOs and stable ports.
- Runtime crates implement behavior; adapter crates own upstream SDK types.
- Only `apps/forge-admin/server` assembles modules, extensions, providers, and process roles.
- Core capability modules remain limited to `system`, `task`, and `storage`.
- Business extensions stay under `apps/<host>/extensions/`.
- Postgres remains the product source of truth.
- Redis remains optional and must not become authoritative application data.
- Existing host migrations `1..11`, and optional extension migrations `100..101`, are frozen.
- `cargo check -p forge-admin-server`, relevant tests, standards checks, dependency checks,
  and frontend checks remain release gates.
- WSS means WebSocket over TLS terminated by a reverse proxy or load balancer. Forge does not
  implement certificate management or TLS termination in the application process.

## 7. Approaches Considered

### 7.1 Chosen: Optional Capability Crates Plus Application Conventions

Add or complete narrow runtime/adaptor crates, wire them into the product through Cargo
features and configuration, and publish an application template/layout. Existing boundaries
remain intact.

Tradeoffs:

- More files and explicit interfaces than concentrating features inside the product.
- Each capability remains removable and independently testable.
- The platform and application views stay separate without duplicating implementations.

### 7.2 Rejected: Laravel-Rust Directory Clone

Move platform behavior into `src/routes`, `src/http`, `src/models`, `src/jobs`, and
`database/` at one repository root.

Rejected because:

- It mixes Kernel, contracts, runtime, adapters, extensions, and product host ownership.
- A `models/` directory encourages the prohibited mini ORM.
- It makes optional capability selection and adapter replacement harder.
- The existing dependency-edge checks would become ambiguous.

### 7.3 Rejected: Product-Only Completion

Implement the missing behavior only in `apps/forge-admin/server`.

Rejected because:

- Other hosts could not reuse validation, streaming, cache, events, URL generation, or seeding.
- It deepens host-specific knowledge that the platform design explicitly removes.
- It would turn Forge Admin into the framework instead of the reference product.

## 8. Application Layout

### 8.1 Platform Tree Remains Authoritative

The existing ownership model remains:

```text
crates/
  kernel/       composition, DI, lifecycle, configuration
  contracts/    stable wire shapes and ports
  runtime/      reusable behavior
  adapters/     Axum, Postgres, Redis, S3, etc.
  capabilities/ core Admin modules
  extensions/   extension infrastructure
apps/
  <host>/
    server/     host assembly
    extensions/ host business features
    web*/       host UI shells
```

### 8.2 Application-Facing Layout

Application hosts and templates use:

```text
apps/<host>/server/
  src/
    main.rs                  process entry only
    app.rs                   configure modules, routes, providers, middleware
    config/                  typed host configuration
    routes/                  explicit route registration
    http/
      handlers/              non-CRUD handlers grouped by feature
      middleware/            host-specific middleware
    jobs/                    host job definitions and handlers
    events/                  host event names and constructors
    listeners/               host event handlers
    database/
      migrations.rs          host-owned frozen migration plan
      seeders/               named seed definitions
    runtime.rs               role orchestration
  tests/
```

Business behavior belongs in `apps/<host>/extensions/<extension>/src/` using a feature-first
shape:

```text
src/
  lib.rs
  resource.rs
  routes.rs
  jobs.rs
  events.rs
  listeners.rs
```

Files that are not needed stay absent. Forge does not require ceremonial empty directories.

### 8.3 Deliberate Differences From Laravel Rust

| Laravel Rust convention | Forge decision |
|---|---|
| `src/models` backed by an ORM | Use `AdminResourceSpec` and providers; no ORM |
| `resources` and Inertia pages | Keep independent `apps/<host>/web-*` shells |
| `public/build` and `bootstrap/ssr` | Owned by each frontend shell's build; no SSR directory |
| Global `services/` | Prefer feature modules; use `services/` only for genuinely cross-feature adapters |
| `src/console/mod.rs` schedule | Keep process-role runtime and persisted schedules |

### 8.4 Product Host Adoption

The product host adopts the convention incrementally:

1. Expose `app`, `config`, and a non-binding host build harness before capability-specific
   integration tests.
2. Extract host demo jobs, non-Admin HTTP handlers, and new event listeners into the documented
   modules.
3. Keep module/extension assembly in `server/src/app.rs` after it is split safely from
   `main.rs`.
4. Keep migrations' SQL text unchanged when moving registration code; migration checksums must
   not change.
5. Do not move business extension code into the server.

## 9. Field Validation

### 9.1 Contract

`forge-contracts::admin::FieldValidation` remains the declarative source. Extend
`AdminSpecError` with configuration errors for:

- `min_length > max_length`
- numeric `min > max`
- empty `enum_values` for `FieldKind::Enum`
- an invalid `pattern`
- constraints used with an incompatible field kind

`AdminRuntime::register` rejects an invalid field definition before the resource is available.

### 9.2 Runtime Validation

Add a reusable request-side validator in `forge-admin-runtime`:

```rust
pub struct AdminValidationIssue {
    pub field: String,
    pub code: &'static str,
    pub message: String,
}

pub fn validate_field_value(field: &FieldSpec, value: &serde_json::Value)
    -> Result<(), Vec<AdminValidationIssue>>;
```

`AdminResourceSpec` registration compiles regex patterns once. Request handling does not
recompile patterns.

Validation order:

1. Reject undeclared fields and write-denied fields as today.
2. Apply create defaults for absent writable fields.
3. Reject `null` when `nullable == false`.
4. Validate `FieldKind`.
5. Apply kind-specific constraints.
6. Reject any collected issues before opening a transaction.

Kind semantics:

| Kind | Accepted JSON | Additional checks |
|---|---|---|
| `text` | string | `min_length`, `max_length`, `pattern` |
| `int` | integer | inclusive numeric `min`, `max` |
| `float` | finite number | inclusive numeric `min`, `max` |
| `decimal` | number or decimal string | parseable decimal; inclusive `min`, `max` |
| `bool` | boolean | none |
| `timestamp` | RFC 3339 string or integer Unix seconds | none |
| `date` | `YYYY-MM-DD` string | valid Gregorian date |
| `uuid` | string | valid UUID |
| `enum` | string | exactly one configured `enum_values` entry |
| `json` | any JSON value | none |

Constraints apply after mass-assignment protection. Imports use the same path because XLSX
import already calls Admin create operations.

PATCH validates only supplied fields. PUT validates the resulting writable record, so omitted
required fields fail. Hidden and read-only behavior remains unchanged.

### 9.3 Errors

Add `AdminError::Validation(Vec<AdminValidationIssue>)`; map it to HTTP `400` with stable
envelope code `validation_failed` and additive details:

```json
{
  "error": "validation failed",
  "code": "validation_failed",
  "message": "validation failed",
  "details": {
    "validation": [
      {"field": "title", "code": "required", "message": "must not be null"}
    ]
  }
}
```

The existing `error`, `code`, and `message` fields remain. Internal validation configuration
failures are not exposed as client errors.

### 9.4 OpenAPI

Admin-generated request schemas include:

- `type`, `nullable`, and defaults
- `minLength`, `maxLength`, `pattern`, `minimum`, `maximum`, and `enum`
- `required` for non-nullable create fields

OpenAPI is descriptive; runtime validation remains authoritative.

## 10. Cache

### 10.1 Crates

- `forge-contracts::cache`: key/value/TTL/error contracts.
- `crates/runtime/forge-cache`: namespace facade, JSON helpers, memory store.
- `crates/adapters/forge-cache-redis`: Redis adapter using a connection manager.

### 10.2 Interface

```rust
pub struct CacheKey(String);
pub struct CacheTtl(Duration);

pub trait CacheStore: Send + Sync {
    fn get<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, Option<Bytes>>;
    fn set<'a>(
        &'a self,
        key: &'a CacheKey,
        value: Bytes,
        ttl: Option<CacheTtl>,
    ) -> CacheFuture<'a, ()>;
    fn delete<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, ()>;
    fn exists<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, bool>;
}
```

`forge_cache::Cache` wraps `Arc<dyn CacheStore>` plus a namespace and offers:

```rust
pub async fn get_json<T: DeserializeOwned>(&self, key: &str) -> CacheResult<Option<T>>;
pub async fn set_json<T: Serialize>(
    &self,
    key: &str,
    value: &T,
    ttl: Option<Duration>,
) -> CacheResult<()>;
pub async fn forget(&self, key: &str) -> CacheResult<()>;
```

Keys are validated and namespaced as `{namespace}:{key}`. Empty keys, control characters, and
keys longer than 512 bytes are rejected.

### 10.3 Semantics

- Missing and expired entries both return `None`.
- Cache errors are returned, not silently converted to misses.
- No implicit get-or-populate helper is provided in v1; callers control stampede behavior.
- Cache values are opaque bytes. JSON helpers enforce serialization.
- Cache is never allowed as authority for identity, permission, or user status.
- Redis disabling falls back to an explicit in-memory store only in tests/examples.
- Product configuration chooses `memory` or `redis`; production defaults to no cache binding
  unless requested.

## 11. SSE And WebSockets

### 11.1 Web Runtime Contracts

Extend `forge-web` without exposing Axum:

```rust
pub trait ByteStream: Stream<Item = Result<Bytes, WebError>> + Send + 'static {}

pub enum ResponseBody {
    Empty,
    Bytes(Bytes),
    Stream(Pin<Box<dyn ByteStream>>),
    Upgrade(WebUpgrade),
}

pub struct SseEvent {
    pub id: Option<String>,
    pub event: Option<String>,
    pub data: Bytes,
    pub retry: Option<Duration>,
}
```

Add `WebResponse::sse(...)` and a `WebUpgrade` enum with a WebSocket variant containing a
transport-neutral callback. Business handlers use `forge_web::WebSocketMessage` and
`forge_web::WebSocketConnection`; Axum types remain adapter-internal.

### 11.2 SSE Behavior

- `Content-Type: text/event-stream`
- `Cache-Control: no-store`
- `X-Accel-Buffering: no`
- heartbeat comment every 15 seconds by default
- no compression for event streams
- connection cancellation on process shutdown
- optional event IDs for reconnect cursors; cursor storage is application-owned

### 11.3 WebSocket Behavior

- Axum adapter enables its `ws` feature.
- Required auth middleware runs before upgrade.
- Browser clients authenticate with the HttpOnly session cookie; native clients may use Bearer.
- Same-origin WebSocket requests are required by default. Allowed origins are configured
  explicitly; missing or foreign `Origin` fails unless a native-client policy is enabled.
- Default limits: 1 MiB inbound message, 30-second heartbeat, 90-second idle timeout, and a
  bounded outbound queue.
- Ping/pong and close frames are handled by the adapter.
- Text and binary messages are exposed through the transport-neutral contract.
- Subprotocol selection is explicit; no implicit fallback.

### 11.4 WSS

Forge serves `ws://` on the private application listener. Production WSS requires TLS
termination at a reverse proxy/load balancer with correct upgrade headers. The application
must still validate `Origin`; TLS termination does not replace origin checking.

### 11.5 Compatibility

`ResponseBody` is marked `#[non_exhaustive]` if required for additive transport variants.
Adapter code handles every supported variant. Long-lived streams are excluded from response
compression and are closed during graceful shutdown.

## 12. Transactional Events And Audit

### 12.1 Required Atomicity

The event capability is accepted only when this chain shares one Postgres transaction:

```text
business write
  + audit append
  + outbox append
  -> commit
```

Any failure rolls back all staged changes. Outbox append must never open an independent
transaction inside an Admin write.

Request-level `Idempotency-Key` completion remains in the existing middleware path. Making a
response body and its business write one database transaction requires a separate design and
is not silently implied by this spec.

### 12.2 Admin Unit Of Work

Replace `AdminRuntime`'s `Option<MemoryDatabase>` dependency with an object-safe transaction
factory:

```rust
pub trait AdminUnitOfWork: Send + Sync {
    fn begin(&self) -> AdminUnitFuture<Box<dyn Transaction + Send>>;
}
```

Compatibility:

- Keep `with_unit_of_work(MemoryDatabase)` as a wrapper for existing tests.
- Add `with_transaction_factory(Arc<dyn AdminUnitOfWork>)`.
- Change `with_outbox(...)` to return `AdminResult<Self>` and fail when no transaction factory is
  configured, so the public API cannot create a non-atomic outbox configuration.
- Implement the factory for `MemoryDatabase` and `PgDatabase`.
- Implement `create_in`, `update_in`, `delete_in`, and `update_if_in` for
  `TableResourceProvider` using the supplied transaction.
- Make `PgOutboxStore::append_in` execute against the supplied transaction, not the pool.

`AdminUnitFuture<T>` is the object-safe future alias:

```rust
pub type AdminUnitFuture<T> =
    Pin<Box<dyn Future<Output = AdminResult<T>> + Send + 'static>>;
```

### 12.3 Relay

The existing `worker` process role starts both jobs and outbox relay loops. The relay:

- claims bounded batches
- reclaims events whose worker claim lease expired
- publishes through a configured `EventPublisher`
- marks success
- records failure and retries later
- preserves at-least-once delivery

An in-process event dispatcher is provided for host listeners:

```rust
pub trait EventHandler: Send + Sync {
    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> EventFuture<'a, ()>;
}
```

Handlers must be idempotent by event ID. A failing listener does not acknowledge the event.

### 12.4 Product Wiring

- Add host dependency on `forge-events`.
- Add frozen host migration `12` for the Postgres outbox schema.
- Configure `AdminRuntime` with the Postgres transaction factory and outbox adapter.
- Register a default trace/listener publisher plus host listeners under `src/listeners/`.
- Start relay with the worker role and cancel it during graceful shutdown.

## 13. Object Storage And S3

### 13.1 Production S3 Signing

The live S3 adapter must use AWS SDK presigning APIs for upload and download. It must never
return an unsigned public URL labeled as presigned.

Requirements:

- parse expiry/TTL before signing
- include content type where supported
- return the SDK presigned URL and expiry
- map SDK failures to `ObjectStoreError::Backend`
- reject TTL outside the adapter's configured safe range

### 13.2 Shared Admin Storage Path

`forge-module-storage` uses `Arc<dyn ObjectStore>` for bytes and `FileStore` only for metadata:

- upload writes through `ObjectStore::put`
- download either streams bytes through the proxy or redirects to a signed download URL
- delete removes metadata and object
- `stored_name` remains the object key
- current base64 upload endpoint remains for compatibility and small files
- add a signed upload URL endpoint for direct S3-compatible upload

Authorization is checked before issuing either bytes or a signed URL.

Direct upload uses an explicit intent/completion flow:

1. `POST /admin/files/upload-url` validates permission, filename, content type, and size; stores
   a pending upload intent; and returns the intent ID plus signed URL.
2. The client uploads directly to the object store.
3. `POST /admin/files/{intent_id}/complete` calls `head`, rejects and deletes an oversized object
   before downloading it, verifies content type, then reads the bounded object, computes its
   SHA-256, creates the `forge_files` metadata row, and marks the intent complete in one
   transaction.
4. `GET /admin/files/{id}/download` authorizes the file, then redirects to a signed URL or
   proxies bytes for local/private storage.

An intent is owned by its creator, expires after a configured TTL, and cannot be reused. A
missing or oversized object fails completion and triggers best-effort object deletion.

### 13.3 Configuration

- `FORGE_STORAGE_DRIVER=local|s3`
- existing local directory/upload limits remain
- S3 uses `FORGE_S3_BUCKET`, `FORGE_S3_REGION`, `FORGE_S3_ENDPOINT`,
  `FORGE_S3_PREFIX`, and `FORGE_S3_PUBLIC_BASE`
- credentials come only from the AWS credential chain, never application configuration
- `forge-admin-server` enables the S3 dependency through a `storage-s3` feature

### 13.4 Consistency

Database metadata and object bytes cannot share one transaction. On upload failure, no
metadata is committed. On metadata failure after object write, the adapter attempts object
cleanup and records an actionable internal error. Deletion failures are observable and do not
silently report success.

## 14. Named Routes And URL Generation

### 14.1 Named Routes

Add route names during Router registration:

```rust
pub fn named(
    self,
    name: impl Into<String>,
    method: Method,
    pattern: impl AsRef<str>,
    handler: Arc<dyn ErasedHandler>,
) -> Self;
```

Duplicate names are rejected when building a `UrlGenerator`.

### 14.2 Generator

```rust
pub struct UrlGenerator {
    /* routes + optional public base */
}

impl UrlGenerator {
    pub fn try_from_router(router: &Router) -> Result<Self, UrlError>;
    pub fn relative(&self, name: &str, params: &[(&str, &str)])
        -> Result<String, UrlError>;
    pub fn absolute(&self, name: &str, params: &[(&str, &str)])
        -> Result<String, UrlError>;
}
```

Semantics:

- substitute every path parameter exactly once
- reject missing or unused parameters
- percent-encode values
- reject route patterns containing `?`; query parameters are not part of named-route
  substitution in v1
- relative URLs begin with `/`
- absolute URLs use `FORGE_PUBLIC_URL`
- invalid configured base URLs fail startup validation
- named routes do not need to be documented OpenAPI routes

Admin's dynamic CRUD routes may remain unnamed unless an explicit name pattern is supplied.

## 15. Seeders

### 15.1 Runtime

Add `crates/runtime/forge-seed` with:

```rust
pub trait Seeder: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> u64;
    fn run<'a>(&'a self, ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport>;
}

pub struct SeedRegistry { /* ordered, named seeders */ }
pub struct SeedRunner<S, L> { /* registry + ledger */ }
```

The context carries the configured DI container. Seeds may resolve host services but may not
depend on `forge-admin-server`.

### 15.2 Ledger And Semantics

Host migration `13` adds `forge_seed_history(seed_id, version, checksum, applied_at_unix)`.

- `seed_id` is stable and unique.
- Version must increase when behavior changes incompatibly.
- Checksum covers seeder ID, version, and declared payload.
- Running a changed checksum under an existing version fails unless `--force` is explicit.
- Successful execution records one ledger row.
- Failed execution records nothing and leaves the error observable.
- Seeds run in explicit dependency order; the registry rejects duplicate IDs.
- Seed functions remain idempotent where they modify existing administrative data.
- Postgres execution holds a transaction-scoped advisory lock so concurrent hosts cannot run
  the same pending seed simultaneously.
- The advisory lock prevents concurrent execution; it does not make arbitrary seed writes
  atomic. `SeedContext` provides access to host services, and each seeder must remain
  idempotent when a failure leaves partial writes that a later rerun must reconcile.

### 15.3 Product Usage

- Convert admin user/role/dept/notification setup to a named seeder.
- Keep extension sample seeding owned by the extension but register it through the host runner.
- Move menu seed application into its own named seeder.
- Hosts may call `run_pending`, `run_one`, or list pending seeds from a binary/command.
- Startup runs pending seeds only after migrations and only in explicitly enabled roles.

## 16. Public Surface And Configuration

New stable-intent crates/modules:

- `forge-contracts::cache`
- `forge-cache`
- `forge-cache-redis`
- `forge-seed`
- web streaming/WebSocket contracts in `forge-web`
- URL generator in `forge-web`
- Admin validation error types

New host configuration:

- `FORGE_PUBLIC_URL`
- `FORGE_CACHE_DRIVER`, `FORGE_CACHE_NAMESPACE`
- `FORGE_WS_ALLOWED_ORIGINS`, `FORGE_WS_MAX_MESSAGE_BYTES`
- `FORGE_EVENT_RELAY_BATCH`
- `FORGE_STORAGE_DRIVER`
- existing S3 settings as documented in section 13

Umbrella `forge` features expose optional cache/Redis/storage-S3 modules. Adding a runtime
feature must not make Redis or AWS SDK a mandatory host dependency.

## 17. Security

- Field validation errors never echo hidden values or internal regex diagnostics.
- Cache keys and values are redacted from logs by default.
- WebSocket rejects invalid Origin before the handler receives the connection.
- Session-authenticated WebSockets use the same authoritative user/perm-version checks as HTTP.
- SSE and WebSocket connections are canceled during graceful shutdown.
- Signed S3 URLs are bearer capabilities and are omitted from access logs.
- Event payload logging follows existing observability redaction rules.
- Outbox and audit writes fail closed when configured as required.
- Seeder errors may expose operator diagnostics but not public HTTP detail.

## 18. Compatibility And Migrations

- Admin resource schema remains v1; new behavior enforces already-declared fields.
- Error envelope fields are additive; existing clients can keep reading `code` and `message`.
- `ResponseBody` additions require adapter and consumer audit; use `#[non_exhaustive]`.
- Existing `with_unit_of_work(MemoryDatabase)` remains as a compatibility wrapper.
- Host migrations:
  - `12-transactional-outbox`
  - `13-seed-history`
  - `14-file-upload-intents`
- Migration SQL text above version 11 is new and frozen after release.
- `STABILITY.md`, `CHANGELOG.md`, and umbrella feature docs are updated in the same change.

## 19. Testing And Acceptance

### Field validation

- every field kind accepts/rejects the specified JSON shape
- nullable/required/default and create/PATCH/PUT semantics
- length, range, regex, enum, and UUID/date errors
- undeclared/read-only fields still fail before validation
- import and bulk actions use the same validator
- OpenAPI constraints match runtime declarations

### Cache

- memory and Redis get/set/TTL/delete/name isolation
- expired keys behave as misses
- backend errors propagate
- no auth/session code treats cache as authority

### Realtime

- SSE framing, heartbeat, reconnect event IDs, shutdown, and disabled compression
- WebSocket auth, Origin rejection, message limits, ping/pong, backpressure, and shutdown
- WSS deployment documentation and reverse-proxy integration smoke

### Events

- forced outbox failure rolls back the business row
- forced audit failure rolls back the business row
- relay success marks published
- listener failure leaves the event retryable
- duplicate delivery is safe for the bundled listener
- shutdown cancellation is bounded

### Storage

- live S3 presigning uses actual AWS SDK signatures
- expired and malformed URLs fail
- local and S3 upload/download/delete share authorization behavior
- metadata cleanup succeeds after partial failure where possible

### URL generation

- named route lookup, substitution, encoding, missing/unused params, duplicates, and base URL
- named routes remain compatible with nested routers

### Seeders

- ordering, duplicate ID rejection, pending/run-one/run-all, ledger, changed checksum, and
  failure behavior
- repeated startup does not duplicate admin data

### Layout

- template compiles and tests
- dependency-edge and standard checks pass
- no cross-app imports or forbidden plugin trees

## 20. Rollout

1. Validation and structured errors.
2. Named route and URL generation.
3. Cache contracts and adapters.
4. Transaction factory and Postgres provider transaction support.
5. Outbox wiring, relay, and listeners.
6. SSE/WebSocket contracts and Axum adapter.
7. Object-store Admin routes, S3 presigning, and host feature.
8. Seeder runtime, host migrations, and CLI/host entry.
9. Application layout docs and template refactor.
10. Incremental product-host module extraction.

Tasks 1-9 may be implemented as independent commits. Steps 4 and 5 must land together before
claiming transactional events. Step 6 must not ship with business-visible Axum types.

## 21. Builder Decisions Left Explicit

- Exact byte-stream type aliases and where `futures-core` is declared.
- Whether `AdminUnitOfWork` lives in `forge-admin-runtime` or `forge-data` after interface
  review; it must remain object-safe and adapter-neutral.
- Exact S3 upload-size enforcement behavior after presigning.
- Whether the event dispatcher is a new runtime module or part of `forge-events`; existing
  `EventPublisher` remains the sink contract.
- Exact CLI entry for seed execution if the host binary is preferred over `forge-cli`.

## 22. Approval Gate

This document is not approved for implementation until the human partner confirms:

- the platform-native capability split,
- the Laravel-Rust-inspired application layout rather than a root directory clone,
- the inclusion of URL generation and generic seeders, and
- transactional audit/outbox as a prerequisite for event delivery.
