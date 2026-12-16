> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Storage OpenDAL Local And S3 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make local filesystem storage the default file backend and replace the
hand-maintained S3 path with an OpenDAL-backed local/S3 storage runtime, direct
uploads, streaming reads, and backend-identity-safe file records.

**Architecture:** Keep `forge-contracts::storage` as the product port and place
OpenDAL behind `forge-storage` and `forge-storage-s3`. Persist provider identity
with every file and intent, resolve each operation through a host-owned registry,
and make both local and S3 use the same upload-intent workflow.

**Tech Stack:** Rust 1.88, OpenDAL 0.57, Axum 0.8, Tokio, SQLx/PostgreSQL,
React 19, TanStack Query, Ant Design.

**Spec:** `docs/superpowers/specs/2026-12-09-storage-opendal-local-s3-design.md`

## Global Constraints

- Repository MSRV is Rust 1.88.
- Use OpenDAL 0.57; do not hand-write SigV4.
- Local storage is the bootstrap and default backend.
- S3-compatible storage is selectable at runtime without a Cargo rebuild.
- Object keys remain server-generated.
- PostgreSQL remains authoritative for metadata and upload intents.
- No compatibility aliases for old storage environment variables, Base64
  upload, fake S3, or signed-download behavior.
- Preserve unrelated user-owned worktree changes.
- Every production behavior change starts with a failing test that is run and
  observed before implementation.
- Frontend reads use TanStack Query keys; no new page-resource cache.
- Commit only files belonging to the current task.

## Review Focus

- A file stored under one provider/fingerprint must never be read from the
  current default provider after a switch.
- A partially uploaded or oversized local object must not become visible
  metadata and must not remain as an undetectable orphan.
- S3/OSS compatible endpoints must distinguish path-style and virtual-host-style
  and must reject implicit plaintext endpoints.
- Upload completion and download must not buffer the complete object in memory.
- Provider apply failure must leave the previous active backend intact.

---

### Task 1: Replace the Object Store Contract And Add OpenDAL Core Runtime

**Files:**

- Modify: `Cargo.toml`
- Modify: `crates/contracts/forge-contracts/Cargo.toml`
- Modify: `crates/contracts/forge-contracts/src/storage/mod.rs`
- Modify: `crates/runtime/forge-storage/Cargo.toml`
- Create: `crates/runtime/forge-storage/src/opendal.rs`
- Create: `crates/runtime/forge-storage/src/registry.rs`
- Modify: `crates/runtime/forge-storage/src/object.rs`
- Modify: `crates/runtime/forge-storage/src/signed_url.rs`
- Modify: `crates/runtime/forge-storage/src/lib.rs`
- Test: `crates/runtime/forge-storage/tests/object.rs`

**Interfaces:**

- Produces:

```rust
pub type ObjectByteStream =
    Pin<Box<dyn Stream<Item = ObjectStoreResult<Bytes>> + Send + 'static>>;

pub struct ObjectRead {
    pub metadata: ObjectMetadata,
    pub body: ObjectByteStream,
}

pub struct PutObject {
    pub key: ObjectKey,
    pub bytes: Bytes,
    pub content_type: String,
}

pub enum UploadDelivery {
    Direct,
    ApiProxy,
}

pub struct SignUploadRequest {
    pub intent_id: String,
    pub key: ObjectKey,
    pub content_type: String,
    pub max_bytes: u64,
    pub ttl: Duration,
}

pub struct SignedUpload {
    pub key: ObjectKey,
    pub delivery: UploadDelivery,
    pub url: String,
    pub expires_at_unix_ms: u64,
    pub content_type: String,
    pub max_bytes: u64,
    pub headers: BTreeMap<String, String>,
}

pub trait ObjectStore: Send + Sync {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata>;
    fn put_stream<'a>(
        &'a self,
        key: ObjectKey,
        content_type: String,
        max_bytes: u64,
        body: ObjectByteStream,
    ) -> ObjectStoreFuture<'a, ObjectMetadata>;
    fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead>;
    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata>;
    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()>;
    fn sign_upload<'a>(
        &'a self,
        req: SignUploadRequest,
    ) -> ObjectStoreFuture<'a, SignedUpload>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectBackendRef {
    pub provider: String,
    pub fingerprint: String,
}

pub struct ActiveObjectStore {
    pub backend: ObjectBackendRef,
    pub store: Arc<dyn ObjectStore>,
}

pub struct ObjectStoreRegistry { /* thread-safe backend map + active ref */ }
```

- Produces `ObjectStoreRegistry::{new, single, register, activate, active,
  resolve, facade}`.
- `registry.facade()` returns an `Arc<dyn ObjectStore>` whose every operation
  resolves the current active backend; readiness and run artifacts use it
  instead of retaining a startup snapshot.
- `ObjectStoreError` adds `RateLimited(String)`, `Unavailable(String)`, and
  `Conflict(String)`, and `Unsupported(String)`.
- `OpendalObjectStore::new(operator, ObjectBackendRef)` maps OpenDAL operations
  to the contract.
- `LocalObjectStore::new(root: PathBuf, signing_key: Vec<u8>)` uses an OpenDAL
  FS operator and HMAC API-proxy tokens.
- `MemoryObjectStore::new` remains test-only; it implements the same stream API.

- [ ] **Step 1: Write failing contract/runtime tests**

Add tests named:

- `local_put_open_round_trip_streams_bytes`
- `local_put_stream_rejects_oversized_body`
- `registry_resolves_recorded_backend_only`
- `registry_reports_missing_backend_as_unavailable`
- `local_upload_token_binds_intent_key_type_size_and_expiry`
- `opendal_permission_denied_maps_to_forbidden`

Assertions:

- Local `head` reports size/content type and `open` yields the original bytes.
- A 65-byte stream against `max_bytes = 64` fails with `TooLarge` and leaves no
  object.
- Registry stores `local` and `s3` under distinct fingerprints; resolving
  `local/one` never returns `s3/two`.
- Missing backend returns `Unavailable`.
- Token verification fails after changing any of intent ID, key, content type,
  max size, or expiry.
- OpenDAL `ErrorKind::PermissionDenied` becomes `ObjectStoreError::Forbidden`.

- [ ] **Step 2: Run tests and verify RED**

Run:

```powershell
cargo test -p forge-storage --test object
```

Expected: compile failure because the new contract, OpenDAL adapter, registry,
and token fields do not exist.

- [ ] **Step 3: Implement the contract, OpenDAL wrapper, local/memory adapters, registry, and token**

Use `futures_util::Stream` and `bytes::Bytes`. OpenDAL reads use
`Reader::into_bytes_stream(..)`; writes use `write_with` or `Writer`.
`put_stream` counts bytes and deletes the target on error. The registry keeps
entries keyed by `ObjectBackendRef` and stores one active reference. Its facade
resolves the active reference on each call and returns `Unavailable` when no
backend is active.

- [ ] **Step 4: Run tests and verify GREEN**

Run:

```powershell
cargo test -p forge-storage
```

Expected: all `forge-storage` tests pass.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml crates/contracts/forge-contracts crates/runtime/forge-storage Cargo.lock
git commit -m "refactor(storage): add opendal object contract"
```

---

### Task 2: Replace AWS SDK Adapter With OpenDAL S3

**Files:**

- Modify: `crates/adapters/forge-storage-s3/Cargo.toml`
- Replace: `crates/adapters/forge-storage-s3/src/lib.rs`
- Replace: `crates/adapters/forge-storage-s3/tests/s3.rs`

**Interfaces:**

- Consumes Task 1 `OpendalObjectStore`, `ObjectBackendRef`,
  `SignUploadRequest`, and `SignedUpload`.
- Produces:

```rust
pub enum S3AddressingStyle {
    Path,
    VirtualHost,
}

pub enum S3CredentialMode {
    Ambient,
    Static,
    AssumeRole,
}

pub struct S3Config {
    pub bucket: String,
    pub region: String,
    pub endpoint: Option<String>,
    pub prefix: String,
    pub addressing_style: S3AddressingStyle,
    pub allow_http: bool,
    pub credential_mode: S3CredentialMode,
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
    pub session_token: Option<String>,
    pub role_arn: Option<String>,
    pub external_id: Option<String>,
}

pub struct S3ObjectStore { /* OpenDAL S3 operator + identity */ }

impl S3ObjectStore {
    pub fn connect(config: S3Config) -> Result<Self, ObjectStoreError>;
    pub fn backend_ref(&self) -> &ObjectBackendRef;
    pub fn fingerprint(config: &S3Config) -> String;
}
```

- Removes `live`, `fake`, AWS SDK, `connect_live`, `connect_static`,
  `public_base_url`, and raw signing-key fields.

- [ ] **Step 1: Write failing S3 tests**

Add tests named:

- `path_style_presign_targets_endpoint_bucket_and_key`
- `virtual_host_presign_puts_bucket_in_host`
- `presign_binds_content_type_header`
- `presign_requires_real_sigv4_query`
- `plain_http_endpoint_requires_opt_in`
- `static_credentials_require_access_and_secret`
- `assume_role_requires_role_arn`
- `fingerprint_changes_with_identity_not_secrets`

Use static credentials and presigning only; no network request.

- [ ] **Step 2: Run tests and verify RED**

Run:

```powershell
cargo test -p forge-storage-s3 --test s3
```

Expected: compile failure because the AWS-SDK-shaped configuration and fake
backend still exist.

- [ ] **Step 3: Implement OpenDAL S3 configuration and presigning**

Build `opendal::services::S3`, set root/region/bucket/endpoint and
`enable_virtual_host_style` when requested. Apply static/session/assume-role
fields only for the selected credential mode. Presign through
`presign_write_with(...).content_type(...)`, require a PUT URI containing SigV4
query keys, and convert response headers to `BTreeMap<String, String>`.

- [ ] **Step 4: Run tests and verify GREEN**

Run:

```powershell
cargo test -p forge-storage-s3
```

Expected: all non-live S3 adapter tests pass.

- [ ] **Step 5: Commit**

```powershell
git add crates/adapters/forge-storage-s3 Cargo.lock
git commit -m "refactor(storage): use opendal for s3"
```

---

### Task 3: Persist Provider Identity And Make Intent Reaping Atomic

**Files:**

- Modify: `crates/modules/forge-module-storage/src/store.rs`
- Modify: `crates/modules/forge-module-storage/src/pg_store.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Modify: `apps/forge-admin/server/src/database/migrations.rs`
- Test: `crates/modules/forge-module-storage/tests/upload_intents.rs`
- Test: `crates/modules/forge-module-storage/tests/quota.rs`

**Interfaces:**

- Adds `storage_provider: String` and `storage_fingerprint: String` to
  `FileRecord` and `FileUploadIntent`.
- Replaces `purge_expired_intents(now) -> count` with
  `take_expired_intents(now) -> Vec<FileUploadIntent>`.
- Host migration 20 named `file-storage-backend-identity` adds the four columns
  to `forge_files` and `forge_file_upload_intents`.

- [ ] **Step 1: Write failing persistence tests**

Update test fixtures with `storage_provider = "local"` and
`storage_fingerprint = "local:test"`. Add:

- `memory_intent_preserves_backend_identity`
- `memory_take_expired_returns_each_intent_once`
- `expired_intent_is_removed_before_object_cleanup`

Postgres tests must assert selected backend columns and one-time expired taking.

- [ ] **Step 2: Run tests and verify RED**

Run:

```powershell
cargo test -p forge-module-storage --features postgres --test upload_intents
```

Expected: compile failure because provider identity fields and
`take_expired_intents` are absent.

- [ ] **Step 3: Implement memory/Postgres fields and migration 20**

Use `DELETE ... RETURNING` in PostgreSQL `take_expired_intents`. Column defaults
for historical rows are `local` and `unavailable`; fingerprint mismatch then
fails closed rather than reading a guessed backend.

- [ ] **Step 4: Run tests and verify GREEN**

Run:

```powershell
cargo test -p forge-module-storage --features postgres --test upload_intents
cargo test -p forge-module-storage --features postgres --test quota
```

Expected: PASS, with unavailable Postgres explicitly skipped.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-storage apps/forge-admin/server/src/database/migrations.rs
git commit -m "feat(storage): persist file backend identity"
```

---

### Task 4: Rewrite File Routes Around Registries, Streaming, And Direct Upload

**Files:**

- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/src/store.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Modify: `crates/modules/forge-module-storage/Cargo.toml`
- Modify: `crates/modules/forge-module-storage/tests/support/mod.rs`
- Modify: `crates/modules/forge-module-storage/tests/object_routes.rs`
- Modify: `crates/modules/forge-module-storage/tests/upload_intents.rs`
- Modify: `crates/modules/forge-module-storage/tests/upload_failures.rs`
- Modify: `crates/modules/forge-module-storage/tests/quota.rs`

**Interfaces:**

- `StorageState::new(config, metadata, Arc<ObjectStoreRegistry>)`.
- `StorageState` exposes `registry()` instead of a single `object_store()`.
- `StorageConfig` removes `root` and `direct_upload`.
- Remove the `base64` dependency and upload helper imports from the storage
  Module.
- Produces `storage_public_routes(state) -> RouterContribution` with
  `PUT /files/upload`.
- Protected routes remove `POST /admin/files` and return upload target
  `delivery`, `url`, `headers`, `expires_at`, and `intent_id`.
- Capabilities return `provider`, `backend_kind`, `direct_upload: true`, limits,
  and extensions.

- [ ] **Step 1: Write failing route tests**

Add/replace tests named:

- `base64_upload_route_is_not_mounted`
- `upload_url_returns_api_proxy_delivery_for_local`
- `local_proxy_upload_streams_body_then_complete_succeeds`
- `local_proxy_rejects_expired_token`
- `local_proxy_rejects_oversized_body_and_deletes_partial_object`
- `download_streams_recorded_backend_after_authz`
- `download_rejects_backend_fingerprint_mismatch`
- `complete_hashes_stream_without_buffering_entire_object`
- `reaper_deletes_objects_for_taken_expired_intents`

- [ ] **Step 2: Run tests and verify RED**

Run:

```powershell
cargo test -p forge-module-storage --features postgres
```

Expected: compile failure and missing public route/registry/stream behavior.

- [ ] **Step 3: Implement streaming routes and local upload proxy**

Use `BodyDataStream` mapped into `ObjectByteStream`; use `Body::from_stream`
for downloads; hash completion data chunk-by-chunk with SHA-256. Resolve the
recorded provider/fingerprint before every object operation. On any proxy
upload failure, call `delete` best-effort against the resolved backend.

- [ ] **Step 4: Run tests and verify GREEN**

Run:

```powershell
cargo test -p forge-module-storage --features postgres
```

Expected: all storage module tests pass, with explicit Postgres skips only when
`FORGE_DATABASE_URL` is unavailable.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-storage
git commit -m "feat(storage): stream direct uploads and downloads"
```

---

### Task 5: Add Local Provider And Provider Registry Apply To Integrations

**Files:**

- Modify: `crates/modules/forge-module-integrations/src/catalog.rs`
- Modify: `crates/modules/forge-module-integrations/src/routes.rs`
- Modify: `crates/modules/forge-module-integrations/tests/catalog_metadata.rs`
- Modify: `crates/modules/forge-module-integrations/tests/integration_permissions.rs`
- Modify: `apps/forge-admin/server/src/wiring/integration_drivers.rs`
- Modify: `apps/forge-admin/server/src/wiring/integrations_runtime.rs`

**Interfaces:**

- Catalog gains `local` first with no editable fields and a validation probe.
- `s3` gains addressing style, credential mode, optional session token,
  role ARN, external ID, and explicit HTTP opt-in.
- `FieldSpec` and `field_json` carry `visible_when: Option<{ key, equals }>` so
  the frontend hides impossible credential combinations.
- `IntegrationsRuntime` owns `Arc<ObjectStoreRegistry>` and registers every
  saved storage provider before activating the enabled one.
- `IntegrationsRuntime::object_facade()` returns `registry.facade()` for
  readiness and runtime consumers.
- `build_s3_from_vault` returns `(Arc<dyn ObjectStore>, ObjectBackendRef)`.
- Produces `ensure_default_storage_provider()` and
  `apply_all_storage_providers()`.

- [ ] **Step 1: Write failing provider tests**

Add tests named:

- `storage_catalog_lists_local_before_s3`
- `local_provider_needs_no_secret_or_config`
- `s3_catalog_exposes_addressing_and_credential_modes`
- `storage_apply_failure_keeps_previous_registry_active`
- `disabled_saved_provider_remains_resolvable`

- [ ] **Step 2: Run tests and verify RED**

Run:

```powershell
cargo test -p forge-module-integrations --test catalog_metadata
cargo test -p forge-module-integrations --test integration_permissions
```

Expected: FAIL because `local` and the new S3 metadata do not exist.

- [ ] **Step 3: Implement catalog and registry apply**

Use typed field metadata and conditional UI control names already supported by
the provider workbench. Build local from host defaults, build S3 through
OpenDAL, register inactive providers without activating them, and set active
only after successful build/probe. Never remove an old registry entry because
saved files can reference it.

- [ ] **Step 4: Run tests and verify GREEN**

Run:

```powershell
cargo test -p forge-module-integrations
```

Expected: all integrations tests pass.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-integrations apps/forge-admin/server/src/wiring/integration_drivers.rs apps/forge-admin/server/src/wiring/integrations_runtime.rs
git commit -m "feat(storage): add local provider runtime"
```

---

### Task 6: Wire Host Configuration And Correct Startup Order

**Files:**

- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Modify: `apps/forge-admin/server/src/wiring/storage.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`
- Modify: `.env.example`
- Modify: `deploy/compose.yml`
- Modify: `deploy/Dockerfile.api`
- Modify: `apps/forge-admin/server/src/config.rs` tests
- Test: `apps/forge-admin/server/tests/profile_boot.rs`

**Interfaces:**

- Adds `StorageRuntimeDefaults { local_root, upload_signing_key }`.
- `AppConfig` removes `storage_driver` and old S3 probes.
- `build_object_store` becomes `build_local_bootstrap`.
- Local bootstrap activation, integration apply, and active facade construction
  run after migrations, not before.
- Route mount inputs receive both `SharedStorage` and public storage state.

- [ ] **Step 1: Write failing host tests**

Add tests named:

- `storage_defaults_root_is_deployment_owned`
- `non_loopback_requires_upload_signing_key`
- `host_seeds_and_applies_storage_after_migrations`
- `host_mounts_local_upload_route_without_session`
- `removed_storage_driver_env_has_no_effect`

- [ ] **Step 2: Run tests and verify RED**

Run:

```powershell
cargo test -p forge-admin-server --test profile_boot
cargo test -p forge-admin-server --bin forge-admin config::tests
```

Expected: compile/test failure because old driver configuration and pre-migration
apply still exist.

- [ ] **Step 3: Implement host wiring and startup ordering**

Create local bootstrap before Module assembly, run migrations, ensure/apply
storage providers, then build `StorageState`. Remove `storage-s3` feature
plumbing and `FORGE_STORAGE_DRIVER`/`FORGE_S3_*` parsing. Mount
`/files/upload` as a public route.

- [ ] **Step 4: Run tests and verify GREEN**

Run:

```powershell
cargo test -p forge-admin-server --test profile_boot --test config_isolation
cargo test -p forge-admin-server --bin forge-admin config::tests
cargo check -p forge-admin-server
```

Expected: all commands exit 0.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/server .env.example deploy/compose.yml deploy/Dockerfile.api Cargo.lock
git commit -m "feat(storage): wire local default and backend apply"
```

---

### Task 7: Update File Configuration And Upload UI

**Files:**

- Modify: `apps/forge-admin/web/src/admin/modules/integrations/model.ts`
- Modify: `apps/forge-admin/web/src/admin/modules/integrations/ProviderWorkbench.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/integrations/IntegrationsPage.tsx`
- Modify: `apps/forge-admin/web/src/pages/files.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/admin-api.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`
- Modify: `apps/forge-admin/web/tests/pages/integrations-config.test.tsx`
- Modify: `apps/forge-admin/web/tests/pages/files.test.tsx` if present
- Create: `apps/forge-admin/web/tests/pages/files-upload.test.tsx`

**Interfaces:**

- Provider fields support `visible_when` as
  `{ key: string, equals: string | boolean }`.
- `adminApi.createUploadUrl` returns
  `delivery: "direct" | "api_proxy"`, `url`, `headers`, `intent_id`, `key`,
  `expires_at`.
- Files page resolves `api_proxy` as `${client.baseUrl}${url}`.

- [ ] **Step 1: Write failing frontend tests**

Add tests named:

- `storage_config_lists_local_first`
- `s3_static_mode_shows_credentials`
- `s3_ambient_mode_hides_static_credentials`
- `file_upload_resolves_api_proxy_against_admin_base`
- `file_upload_uses_direct_url_unchanged`
- `file_page_has_no_base64_fallback`

- [ ] **Step 2: Run tests and verify RED**

Run:

```powershell
pnpm --dir apps/forge-admin/web test -- tests/pages/integrations-config.test.tsx tests/pages/files-upload.test.tsx
```

Expected: FAIL because local ordering, conditional fields, delivery handling,
and no-fallback behavior are absent.

- [ ] **Step 3: Implement provider controls and one upload workflow**

Make local the first catalog item returned by the backend and selected by the
existing first-provider behavior. Add conditional visibility to the workbench.
Resolve upload targets via the API base only for `api_proxy`. Remove Base64
imports/helpers from the files page.

- [ ] **Step 4: Run tests and verify GREEN**

Run:

```powershell
pnpm --dir apps/forge-admin/web test -- tests/pages/integrations-config.test.tsx tests/pages/files-upload.test.tsx
pnpm --dir apps/forge-admin/web typecheck
pnpm --dir apps/forge-admin/web lint
```

Expected: all listed commands exit 0.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web
git commit -m "feat(storage): expose local and unify upload ui"
```

---

### Task 8: Remove Legacy Storage Documentation And Run Full Gates

**Files:**

- Modify: `.env.example`
- Modify: `README.md`
- Modify: `apps/forge-admin/README.md`
- Modify: `docs/CONFIGURATION.md`
- Modify: `docs/GETTING-STARTED.md`
- Modify: `docs/STABILITY.md`
- Modify: `docs/UPGRADING.md`
- Modify: `docs/TROUBLESHOOTING.md`
- Modify: `docs/ops/BACKUP.md`
- Modify: `docs/ops/RUNBOOKS.md`
- Modify: `CHANGELOG.md`

**Interfaces:**

- Documentation names only `FORGE_STORAGE_LOCAL_ROOT`,
  `FORGE_STORAGE_UPLOAD_SIGNING_KEY`, and the remaining unchanged limits.
- Documentation explains local default, S3 credential modes, addressing style,
  API-proxy direct upload, backend identity, and no Base64 fallback.

- [ ] **Step 1: Update documentation**

Remove all active references to `FORGE_STORAGE_DRIVER`, `FORGE_STORAGE_DIR`,
`FORGE_S3_*`, `storage-s3`, fake S3, and Base64 upload.

- [ ] **Step 2: Run legacy-reference search and verify RED for remaining active docs**

Run:

```powershell
rg -n "FORGE_STORAGE_DRIVER|FORGE_STORAGE_DIR|FORGE_S3_|storage-s3|content_base64" README.md apps/forge-admin/README.md docs .env.example deploy CHANGELOG.md -g "!docs/superpowers/**" -g "!docs/archive/**"
```

Expected: no active matches; historical `docs/superpowers` is excluded.

- [ ] **Step 3: Run focused Rust and frontend tests**

Run:

```powershell
cargo test -p forge-storage
cargo test -p forge-storage-s3
cargo test -p forge-module-storage --features postgres
cargo test -p forge-module-integrations
cargo test -p forge-admin-server
cargo check -p forge-admin-server
pnpm --dir apps/forge-admin/web lint
pnpm --dir apps/forge-admin/web typecheck
pnpm --dir apps/forge-admin/web test
pnpm --dir apps/forge-admin/web build
```

Expected: all commands exit 0. Postgres integration tests explicitly report a
skip if `FORGE_DATABASE_URL` is unavailable.

- [ ] **Step 4: Run structural gates**

Run:

```powershell
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
node scripts/check-docs-links.mjs
```

Expected: all commands exit 0.

- [ ] **Step 5: Commit**

```powershell
git add README.md apps/forge-admin/README.md docs .env.example CHANGELOG.md
git commit -m "docs(storage): document local default and s3 runtime"
```

---

## Plan Self-Review

- Spec coverage:
  - Local default/provider: Tasks 5-7.
  - OpenDAL local/S3: Tasks 1-2.
  - Streaming and no Base64: Tasks 1, 4, 7.
  - Provider identity/fingerprint: Tasks 3, 4, 6.
  - Startup ordering: Task 6.
  - Error mapping and security: Tasks 1, 2, 4.
  - Tests/docs/gates: Tasks 1-8.
- Type consistency:
  - `ObjectBackendRef` is defined in Task 1 and consumed unchanged in Tasks 2,
    3, 4, and 6.
  - `take_expired_intents` is defined and consumed as the same name in Tasks 3
    and 4.
  - `delivery` uses exactly `direct | api_proxy` through backend, API, and UI.
- Review-focus tests are assigned in Tasks 1, 2, 4, 5, and 7.
- No compatibility aliases or data migration workflow is planned.
