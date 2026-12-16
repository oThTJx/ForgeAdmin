> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Storage Upload Policy Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver a persistent global upload boundary plus extensible named upload policies, with server-authoritative content validation and a unified Admin configuration surface.

**Architecture:** `forge.module.storage` owns the typed format catalog, policy resolver, policy persistence, upload-intent policy snapshots, content inspection, and file metadata. `forge.module.integrations` continues to own provider connectivity. The Admin web app reads both domains through typed APIs and keeps provider configuration independent from upload policy.

**Tech Stack:** Rust 1.88, Axum 0.8, PostgreSQL/SQLx, OpenDAL 0.57, `image 0.25.10`, `infer 0.22`, `zip 7.4.0`, `quick-xml 0.39.4`, `csv 1.4`, React 19, Ant Design, TanStack Query, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-10-storage-upload-policy-design.md`

## Global Constraints

- Use only Module / Bundle / Profile / Seam / Contribution as top-level composition vocabulary.
- Keep provider configuration in `forge.module.integrations`; keep upload policy in `forge.module.storage`.
- Global limits are hard maximums. Named policies may inherit or tighten, never expand.
- Upload policy selection is server-authoritative. The generic file library binds `default`; do not accept a raw policy key from its request.
- Persist an immutable effective-policy snapshot on every upload intent.
- Treat extension and browser MIME as untrusted. Validate actual bytes and bounded image/container structure.
- Do not unbounded-buffer uploaded objects.
- All policy mutations use `expected_revision`, database transactions, and audit records.
- Missing/disabled policies, unknown persisted formats, and revision conflicts fail closed.
- Default safe formats are JPEG, PNG, WebP, GIF, PDF, TXT, CSV, JSON, DOCX, XLSX, PPTX, ZIP.
- Initial global boundary: 20 MiB per file, all phase-one formats, image maximum 8192×8192 and 32 MP, owner quota 0, intent TTL 900 seconds.
- Do not support HTML, JavaScript, SVG, executable files, or macro-enabled Office formats in this phase.
- Remove `FORGE_MAX_UPLOAD_BYTES`, `FORGE_UPLOAD_EXTS`, `FORGE_UPLOAD_INTENT_TTL_SECS`, and `FORGE_STORAGE_QUOTA_BYTES` without compatibility fallbacks.
- Deployment limits are `FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES` (default `536870912`) and `FORGE_STORAGE_ABSOLUTE_MAX_IMAGE_PIXELS` (default `67108864`).
- All controls need keyboard access, associated labels, and non-color status cues.
- Follow repository gates after structural/API/UI changes.

## Review Focus

- A nullable policy override must inherit exactly and must never be interpreted as zero or unlimited unexpectedly.
- Lowering the global boundary must atomically reject every conflicting enabled policy without partial persistence.
- Upload intent state and lease transitions must prevent a second successful PUT from overwriting bytes for the same intent.
- Renamed images, MIME spoofing, malformed images, fake Open XML, and oversized dimensions must be rejected without leaking downloadable metadata.
- The file page must show the same limits and formats enforced by the server after policy changes, including permission and stale-query states.

---

### Task 1: Format Catalog And Policy Resolver

**Files:**
- Create: `crates/modules/forge-module-storage/src/format.rs`
- Create: `crates/modules/forge-module-storage/src/policy.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Test: `crates/modules/forge-module-storage/tests/upload_policy.rs`

**Interfaces:**

- Produces:
  - `pub enum FileFormat { Jpeg, Png, Webp, Gif, Pdf, Txt, Csv, Json, Docx, Xlsx, Pptx, Zip }`
  - `pub struct FormatDescriptor { pub format: FileFormat, pub kind: FormatKind, pub name_zh: &'static str, pub name_en: &'static str, pub content_type: &'static str, pub extensions: &'static [&'static str], pub image: bool }`
  - `pub struct UploadBoundary { pub revision: u64, pub max_file_bytes: u64, pub allowed_formats: BTreeSet<FileFormat>, pub max_image_width: u32, pub max_image_height: u32, pub max_image_pixels: u64, pub quota_bytes_per_owner: u64, pub upload_intent_ttl_secs: u64 }`
  - `pub struct UploadPolicyOverrides { pub max_file_bytes: Option<u64>, pub allowed_formats: Option<BTreeSet<FileFormat>>, pub min_image_width: Option<u32>, pub min_image_height: Option<u32>, pub max_image_width: Option<u32>, pub max_image_height: Option<u32>, pub max_image_pixels: Option<u64> }`
  - `pub struct UploadPolicy { pub key: String, pub name_zh: String, pub name_en: String, pub description_zh: String, pub description_en: String, pub enabled: bool, pub built_in: bool, pub revision: u64, pub overrides: UploadPolicyOverrides }`
  - `pub struct EffectiveUploadPolicy { pub policy_key: String, pub boundary_revision: u64, pub policy_revision: u64, pub max_file_bytes: u64, pub allowed_formats: BTreeSet<FileFormat>, pub min_image_width: Option<u32>, pub min_image_height: Option<u32>, pub max_image_width: u32, pub max_image_height: u32, pub max_image_pixels: u64, pub quota_bytes_per_owner: u64, pub upload_intent_ttl_secs: u64 }`
  - `pub enum PolicyValidationError { FormatNotInBoundary(FileFormat), LimitExceedsBoundary { field: &'static str }, InvalidImageBounds, InvalidPolicy(String), Serialization(String) }`
  - `pub fn resolve_upload_policy(boundary: &UploadBoundary, policy: &UploadPolicy) -> Result<EffectiveUploadPolicy, PolicyValidationError>`
  - `pub fn seeded_upload_policies() -> Vec<UploadPolicy>`
  - `FileFormat::from_extension(&str) -> Option<FileFormat>` and `FileFormat::descriptor(self) -> &'static FormatDescriptor`
  - `EffectiveUploadPolicy::digest(&self) -> Result<String, PolicyValidationError>`

- [ ] **Step 1: Write resolver and catalog tests**

```rust
use std::collections::BTreeSet;
use forge_module_storage::{
    resolve_upload_policy, FileFormat, UploadBoundary, UploadPolicy,
    UploadPolicyOverrides,
};

fn boundary() -> UploadBoundary {
    UploadBoundary {
        revision: 7,
        max_file_bytes: 20 * 1024 * 1024,
        allowed_formats: BTreeSet::from([
            FileFormat::Png,
            FileFormat::Jpeg,
            FileFormat::Pdf,
        ]),
        max_image_width: 4096,
        max_image_height: 4096,
        max_image_pixels: 16_000_000,
        quota_bytes_per_owner: 0,
        upload_intent_ttl_secs: 900,
    }
}

fn policy(overrides: UploadPolicyOverrides) -> UploadPolicy {
    UploadPolicy {
        key: "avatar".into(),
        name_zh: "头像".into(),
        name_en: "Avatar".into(),
        description_zh: String::new(),
        description_en: String::new(),
        enabled: true,
        built_in: true,
        revision: 3,
        overrides,
    }
}

#[test]
fn format_catalog_maps_extensions_and_mimes() {
    assert_eq!(FileFormat::from_extension("JPG"), Some(FileFormat::Jpeg));
    assert_eq!(FileFormat::from_extension("docx"), Some(FileFormat::Docx));
    assert_eq!(FileFormat::Png.descriptor().content_type, "image/png");
    assert!(FileFormat::from_extension("svg").is_none());
}

#[test]
fn policy_inherits_and_tightens_global() {
    let effective = resolve_upload_policy(
        &boundary(),
        &policy(UploadPolicyOverrides {
            max_file_bytes: Some(2 * 1024 * 1024),
            allowed_formats: Some(BTreeSet::from([FileFormat::Png])),
            min_image_width: Some(64),
            min_image_height: Some(64),
            max_image_width: Some(2048),
            max_image_height: Some(2048),
            max_image_pixels: Some(4_000_000),
        }),
    )
    .unwrap();
    assert_eq!(effective.max_file_bytes, 2 * 1024 * 1024);
    assert_eq!(effective.allowed_formats, BTreeSet::from([FileFormat::Png]));
    assert_eq!(effective.max_image_pixels, 4_000_000);
}

#[test]
fn policy_cannot_expand_boundary() {
    let err = resolve_upload_policy(
        &boundary(),
        &policy(UploadPolicyOverrides {
            allowed_formats: Some(BTreeSet::from([
                FileFormat::Png,
                FileFormat::Zip,
            ])),
            ..UploadPolicyOverrides::default()
        }),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        forge_module_storage::PolicyValidationError::FormatNotInBoundary(FileFormat::Zip)
    ));
}

#[test]
fn policy_rejects_impossible_image_bounds() {
    let err = resolve_upload_policy(
        &boundary(),
        &policy(UploadPolicyOverrides {
            min_image_width: Some(3000),
            max_image_width: Some(2000),
            ..UploadPolicyOverrides::default()
        }),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        forge_module_storage::PolicyValidationError::InvalidImageBounds
    ));
}

#[test]
fn effective_policy_digest_is_stable() {
    let effective = resolve_upload_policy(&boundary(), &policy(Default::default())).unwrap();
    assert_eq!(effective.digest().unwrap(), effective.digest().unwrap());
    assert_eq!(effective.digest().unwrap().len(), 64);
}
```

- [ ] **Step 2: Run the failing tests**

Run: `cargo test -p forge-module-storage --test upload_policy`

Expected: FAIL because `format`, `policy`, and the exported types do not exist.

- [ ] **Step 3: Implement the typed format catalog and resolver**

Use a closed enum and static descriptors. Normalize extensions with ASCII lowercasing. Resolve nullable overrides with inheritance, then validate size, format subset, maximum image limits, and minimum/maximum coherence. Use `serde_json::to_vec` on the field-ordered effective policy plus SHA-256 for `digest`.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-storage --test upload_policy`

Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-storage/src/format.rs crates/modules/forge-module-storage/src/policy.rs crates/modules/forge-module-storage/src/lib.rs crates/modules/forge-module-storage/tests/upload_policy.rs
git commit -m "feat(storage): add typed upload policy resolver"
```

---

### Task 2: Policy Persistence, Seeding, And Atomic Updates

**Files:**
- Create: `crates/modules/forge-module-storage/src/policy_migrations.rs`
- Create: `crates/modules/forge-module-storage/src/policy_store.rs`
- Create: `crates/modules/forge-module-storage/src/pg_policy_store.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Modify: `crates/modules/forge-module-storage/Cargo.toml`
- Modify: `apps/forge-admin/server/src/database/migrations.rs`
- Test: `crates/modules/forge-module-storage/tests/policy_store.rs`
- Test: `crates/modules/forge-module-storage/tests/pg_policy_store.rs`

**Interfaces:**

- Produces:
  - `pub struct BoundaryDraft { pub max_file_bytes: u64, pub allowed_formats: BTreeSet<FileFormat>, pub max_image_width: u32, pub max_image_height: u32, pub max_image_pixels: u64, pub quota_bytes_per_owner: u64, pub upload_intent_ttl_secs: u64 }`
  - `pub struct UploadPolicyDraft { pub name_zh: String, pub name_en: String, pub description_zh: String, pub description_en: String, pub enabled: bool, pub overrides: UploadPolicyOverrides }`
  - `pub struct CreateUploadPolicy { pub key: String, pub policy: UploadPolicyDraft }`
  - `pub enum PolicyStoreError { NotFound(String), RevisionConflict { expected: u64, actual: u64 }, Invalid(String), Internal(String) }`
  - `pub type PolicyStoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PolicyStoreError>> + Send + 'a>>`
  - `pub trait UploadPolicyStore` with `get_boundary`, `list_policies`, `get_policy`, `update_boundary`, `create_policy`, `update_policy`, and `set_policy_enabled`.
  - `pub struct MemoryUploadPolicyStore`
  - `pub struct PgUploadPolicyStore`
  - `pub fn upload_policy_migration_fragments() -> Vec<MigrationFragment>`
  - `impl From<UploadBoundary> for BoundaryDraft`

- [ ] **Step 1: Write memory-store behavior tests**

```rust
#[tokio::test]
async fn boundary_update_is_atomic_when_an_enabled_policy_conflicts() {
    let store = forge_module_storage::MemoryUploadPolicyStore::seeded();
    let before = store.get_boundary().await.unwrap();
    let err = store
        .update_boundary(
            before.revision,
            forge_module_storage::BoundaryDraft {
                allowed_formats: [forge_module_storage::FileFormat::Png]
                    .into_iter()
                    .collect(),
                ..before.clone().into()
            },
            "admin",
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("avatar"));
    assert_eq!(store.get_boundary().await.unwrap(), before);
}

#[tokio::test]
async fn stale_policy_revision_returns_conflict() {
    let store = forge_module_storage::MemoryUploadPolicyStore::seeded();
    let policy = store.get_policy("avatar").await.unwrap().unwrap();
    let err = store
        .set_policy_enabled("avatar", policy.revision + 1, false, "admin")
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        forge_module_storage::PolicyStoreError::RevisionConflict { .. }
    ));
}

#[tokio::test]
async fn default_policy_cannot_be_disabled() {
    let store = forge_module_storage::MemoryUploadPolicyStore::seeded();
    let policy = store.get_policy("default").await.unwrap().unwrap();
    let err = store
        .set_policy_enabled("default", policy.revision, false, "admin")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("default"));
}
```

- [ ] **Step 2: Run the failing memory tests**

Run: `cargo test -p forge-module-storage --test policy_store`

Expected: FAIL because the store types do not exist.

- [ ] **Step 3: Implement memory and PostgreSQL stores**

The memory store uses `Arc<Mutex<...>>`. The PostgreSQL store uses transactions and `FOR UPDATE` on the boundary row. Every create/update validates with `resolve_upload_policy`; boundary updates load and validate all enabled policies before updating. Store JSONB for allowed formats and overrides. Add checks for positive byte/limit values.

Conflict errors must list every conflicting enabled policy key, including `avatar` in the test above. Reject changes to the machine key on update, reject disabling `default`, and fail closed when a persisted format id is absent from the current catalog.

- [ ] **Step 4: Add the namespaced migration and seed**

Create `forge_storage_upload_boundary` and `forge_storage_upload_policies`. Seed one boundary at revision `1` with 20 MiB, all phase-one formats, 8192×8192, 32 MP, quota 0, and TTL 900. Seed policies `default`, `image`, `avatar`, `document` with the values from the spec. Make `StorageModule::contribute` use `MigrationContribution::from_fragments(MODULE_ID, upload_policy_migration_fragments())`. Include the same fragments unconditionally in `compiled_module_fragments()`.

- [ ] **Step 5: Write PostgreSQL tests**

Test migration idempotency, deterministic seed, JSONB round-trip, atomic conflict rejection, and stale revision handling. Gate tests with `FORGE_DATABASE_URL` in the same pattern as `upload_intents.rs`.

- [ ] **Step 6: Run policy persistence tests**

Run: `cargo test -p forge-module-storage --test policy_store --test pg_policy_store`

Expected: memory tests PASS; PostgreSQL tests PASS when `FORGE_DATABASE_URL` is set, otherwise report ignored/unverified.

- [ ] **Step 7: Commit**

```powershell
git add crates/modules/forge-module-storage apps/forge-admin/server/src/database/migrations.rs
git commit -m "feat(storage): persist upload policy settings"
```

---

### Task 3: Runtime Deployment Limits And Storage State Wiring

**Files:**
- Modify: `crates/modules/forge-module-storage/src/store.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `apps/forge-admin/server/src/wiring/storage.rs`
- Modify: `crates/modules/forge-module-storage/tests/quota.rs`
- Modify: `crates/modules/forge-module-storage/tests/object_routes.rs`
- Modify: `crates/modules/forge-module-storage/tests/upload_failures.rs`
- Modify: `crates/modules/forge-module-storage/tests/upload_intents.rs`
- Modify: `crates/modules/forge-module-storage/tests/local_upload.rs`

**Interfaces:**

- Consumes: `Arc<dyn UploadPolicyStore>` from Task 2.
- Produces:
  - `pub struct StorageConfig { pub absolute_max_upload_bytes: u64, pub absolute_max_image_pixels: u64 }`
  - `StorageState::new(config, metadata, policies, registry, upload_signing_key)`
  - `StorageState::policy_store(&self) -> &Arc<dyn UploadPolicyStore>`

- [ ] **Step 1: Write config and constructor tests**

```rust
#[test]
fn upload_limits_are_deployment_envelopes_not_business_policy() {
    let cfg = forge_module_storage::StorageConfig {
        absolute_max_upload_bytes: 512 * 1024 * 1024,
        absolute_max_image_pixels: 64_000_000,
    };
    assert_eq!(cfg.absolute_max_upload_bytes, 512 * 1024 * 1024);
    assert_eq!(cfg.absolute_max_image_pixels, 64_000_000);
}
```

Update route fixtures to construct a seeded memory policy store and pass it into `StorageState::new`.

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test -p forge-module-storage`

Expected: FAIL at the old `StorageConfig` fields and `StorageState::new` arity.

- [ ] **Step 3: Replace environment-owned business policy**

Parse `FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES` and `FORGE_STORAGE_ABSOLUTE_MAX_IMAGE_PIXELS` in `StorageConfig::from_env`; reject zero and invalid values. Update `AppConfig::max_body_bytes` to use the absolute upload envelope. Remove reads of `FORGE_MAX_UPLOAD_BYTES`, `FORGE_UPLOAD_EXTS`, `FORGE_UPLOAD_INTENT_TTL_SECS`, and `FORGE_STORAGE_QUOTA_BYTES`.

- [ ] **Step 4: Wire the PostgreSQL policy store**

In `apps/forge-admin/server/src/wiring/storage.rs`, construct `PgUploadPolicyStore::new(db.clone())` and pass it to `StorageState`. Do not read policy values into process-global state.

Update `list_files` to read `quota_bytes_per_owner` from the current boundary instead of deployment configuration. Intent creation and completion use the snapshot values described in Task 5.

- [ ] **Step 5: Run backend compilation and focused tests**

Run:

```powershell
cargo test -p forge-module-storage
cargo test -p forge-admin-server config
```

Expected: PASS.

- [ ] **Step 6: Commit**

```powershell
git add crates/modules/forge-module-storage apps/forge-admin/server/src/config.rs apps/forge-admin/server/src/wiring/storage.rs
git commit -m "refactor(storage): separate deployment limits from upload policy"
```

---

### Task 4: Policy Admin Routes, Permissions, And Capabilities

**Files:**
- Create: `crates/modules/forge-module-storage/src/policy_routes.rs`
- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Test: `crates/modules/forge-module-storage/tests/policy_routes.rs`

**Interfaces:**

- Consumes: `UploadPolicyStore`, `resolve_upload_policy`, `FileFormat::descriptor`.
- Produces:
  - `PolicySettingsResponse { boundary, policies: Vec<PolicyView>, formats, actions }`
  - `PolicyView { policy, effective }`
  - `GET /admin/files/upload-policy-settings`
  - `PUT /admin/files/upload-boundary`
  - `GET /admin/files/upload-policies`
  - `POST /admin/files/upload-policies`
  - `PUT /admin/files/upload-policies/{key}`
  - `POST /admin/files/upload-policies/{key}/disable`
  - Permissions `storage.policies.read`, `storage.policies.manage`
  - `GET /admin/files/capabilities` returns `default_policy`, `format_catalog`, `upload_mode`, provider metadata, and `quota_bytes_per_owner`.

- [ ] **Step 1: Write route contract tests**

```rust
#[tokio::test]
async fn policy_settings_require_read_permission() {
    let fx = policy_fixture(vec!["storage.access"]).await;
    let response = fx.get("/admin/files/upload-policy-settings").await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn capabilities_expose_default_policy_not_environment_extensions() {
    let fx = policy_fixture(vec!["storage.access"]).await;
    let response = fx.get("/admin/files/capabilities").await;
    let body = body_json(response).await;
    assert_eq!(body["default_policy"]["policy_key"], "default");
    assert!(body.get("allowed_exts").is_none());
    assert!(body["format_catalog"].as_array().unwrap().iter().any(
        |format| format["id"] == "png"
    ));
}

#[tokio::test]
async fn stale_boundary_update_returns_conflict() {
    let fx = policy_fixture(vec!["storage.policies.manage"]).await;
    let response = fx.put_boundary_wrong_revision().await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
}
```

- [ ] **Step 2: Run failing route tests**

Run: `cargo test -p forge-module-storage --test policy_routes`

Expected: FAIL because the routes and permissions are absent.

- [ ] **Step 3: Implement handlers and response DTOs**

Validate permissions, invoke the shared resolver, map store errors to 404/409/400/500, append audit rows with before/after policy values, and return normalized complete aggregates. Add route catalog entries and merge the policy router in `protected_routes`.

- [ ] **Step 4: Update capability response and module permissions**

Replace environment-driven `max_bytes` and `allowed_exts` in capabilities with the effective `default` policy. Add both permission codes to `permission_codes()` and document them through the normal Contribution path.

- [ ] **Step 5: Run focused tests**

Run: `cargo test -p forge-module-storage --test policy_routes`

Expected: PASS.

- [ ] **Step 6: Commit**

```powershell
git add crates/modules/forge-module-storage
git commit -m "feat(storage): expose upload policy administration"
```

---

### Task 5: Policy-Snapshotted Upload Intent Lifecycle

**Files:**
- Modify: `crates/runtime/forge-storage/src/signed_url.rs`
- Modify: `crates/runtime/forge-storage/tests/object.rs`
- Modify: `crates/modules/forge-module-storage/src/policy_migrations.rs`
- Modify: `crates/modules/forge-module-storage/src/store.rs`
- Modify: `crates/modules/forge-module-storage/src/pg_store.rs`
- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/tests/upload_intents.rs`
- Modify: `crates/modules/forge-module-storage/tests/upload_failures.rs`

**Interfaces:**

- Produces:
  - `pub enum UploadIntentPhase { Pending, Uploading, Uploaded, Completed, Expired }`
  - `FileUploadIntent` adds `policy: EffectiveUploadPolicy`, `phase`, `upload_lease_until_unix`, `uploaded_at_unix`.
  - `FileStore::claim_upload_intent(id, now, lease_until) -> FileResult<FileUploadIntent>`
  - `FileStore::mark_upload_intent_uploaded(id, now) -> FileResult<()>`
  - `FileStore::release_upload_claim(id) -> FileResult<()>`
  - `pub struct UploadIntentInput { pub filename: String, pub content_type: String, pub expected_size: u64, pub expected_sha256: Option<String> }`
  - `pub struct ReservedUpload { pub intent_id: String, pub url: String, pub object_key: String, pub expires_at_unix: u64, pub headers: BTreeMap<String, String>, pub policy_digest: String }`
  - `pub enum UploadReservationError { PolicyNotFound(String), PolicyDisabled(String), Invalid(String), TooLarge, QuotaExceeded, Internal(String) }`
  - `StorageState::reserve_upload(owner: &str, policy_key: &str, input: UploadIntentInput) -> Result<ReservedUpload, UploadReservationError>` where callers pass a server-owned policy key and `UploadIntentInput` contains filename, canonical content type, and expected size.
  - Token claims add `policy_digest: String`.
  - `sign_upload_token(..., policy_digest, ...)`.

- [ ] **Step 1: Write lifecycle and token tests**

```rust
#[tokio::test]
async fn uploaded_intent_rejects_second_claim() {
    let store = forge_module_storage::MemoryFileStore::new();
    let mut intent = test_policy_intent("i1");
    intent.phase = forge_module_storage::UploadIntentPhase::Uploaded;
    store.create_upload_intent(intent).await.unwrap();
    let err = store
        .claim_upload_intent("i1".into(), 100, 200)
        .await
        .unwrap_err();
    assert!(err.contains("already uploaded"));
}

#[test]
fn token_digest_binds_effective_policy() {
    let token = forge_storage::sign_upload_token(
        b"01234567890123456789012345678901",
        "intent",
        "uploads/a.png",
        "image/png",
        10,
        "policy-digest",
        u64::MAX,
    );
    let claims = forge_storage::verify_upload_token(
        b"01234567890123456789012345678901",
        &token,
    )
    .unwrap();
    assert_eq!(claims.policy_digest, "policy-digest");
}

#[tokio::test]
async fn generic_route_rejects_client_policy_key() {
    let fx = intent_fixture().await;
    let response = fx
        .create_with_json(serde_json::json!({
            "filename": "a.png",
            "content_type": "image/png",
            "expected_size": 10,
            "policy_key": "document"
        }))
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn in_flight_intent_keeps_policy_snapshot_after_policy_update() {
    let fx = intent_fixture().await;
    let intent = fx.reserve_with_policy("avatar").await;
    fx.disable_policy("avatar").await;
    assert_eq!(
        fx.get_intent(&intent.id).await.policy.max_file_bytes,
        intent.policy.max_file_bytes
    );
}
```

- [ ] **Step 2: Run failing tests**

Run:

```powershell
cargo test -p forge-storage token_digest_binds_effective_policy
cargo test -p forge-module-storage uploaded_intent_rejects_second_claim
cargo test -p forge-module-storage generic_route_rejects_client_policy_key
cargo test -p forge-module-storage in_flight_intent_keeps_policy_snapshot_after_policy_update
```

Expected: FAIL because the new fields and methods are absent.

- [ ] **Step 3: Add migration version 2**

Alter intents with `policy_snapshot JSONB NOT NULL`, phase, upload lease, and uploaded timestamp. Intent rows are transient development state, so purge all existing intent rows before adding the non-null snapshot column; do not synthesize a fallback policy. Existing file records remain readable.

- [ ] **Step 4: Implement memory and PostgreSQL state transitions**

Claim only `pending` or lease-expired `uploading` rows atomically. Mark success only from the current claim. Completion requires `uploaded`. Reaper may clean lease-expired `uploading` objects. Keep cleanup attempts and errors retryable.

- [ ] **Step 5: Bind routes through the typed reservation API**

Implement one internal reservation function that accepts a server-owned policy key. The generic route always passes `"default"`; its DTO uses `deny_unknown_fields`, so a request containing `policy_key` returns 400. Feature-specific server handlers may pass another key after their own authorization. Resolve and snapshot the policy during intent creation. Use `intent.policy.upload_intent_ttl_secs` when calculating expiry and `intent.policy.quota_bytes_per_owner` for both early quota checks and completion. Include the policy digest in the signed upload token and compare it in the proxy.

- [ ] **Step 6: Run focused tests**

Run:

```powershell
cargo test -p forge-storage
cargo test -p forge-module-storage --test upload_intents
cargo test -p forge-module-storage --test upload_failures
```

Expected: PASS.

- [ ] **Step 7: Commit**

```powershell
git add crates/runtime/forge-storage crates/modules/forge-module-storage
git commit -m "feat(storage): snapshot upload policy on intents"
```

---

### Task 6: Bounded Inspection Core, Images, And Text Formats

**Files:**
- Create: `crates/modules/forge-module-storage/src/inspection.rs`
- Create: `crates/modules/forge-module-storage/src/inspection/image.rs`
- Create: `crates/modules/forge-module-storage/src/inspection/text.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Modify: `crates/modules/forge-module-storage/Cargo.toml`
- Test: `crates/modules/forge-module-storage/tests/content_inspection.rs`

**Interfaces:**

- Produces:
  - `pub struct InspectedFile { pub format: FileFormat, pub content_type: String, pub size: u64, pub sha256: String, pub image_width: Option<u32>, pub image_height: Option<u32>, pub image_pixels: Option<u64> }`
  - `pub enum InspectionError { TooLarge, FormatMismatch { expected, actual }, InvalidImage(String), InvalidText(String), Unsupported(FileFormat), Internal(String) }`
  - `pub async fn inspect_upload_stream(body: ObjectByteStream, expected: FileFormat, policy: &EffectiveUploadPolicy, absolute_max_image_pixels: u64) -> Result<InspectedFile, InspectionError>`

- [ ] **Step 1: Add dependencies**

Add `image = { version = "0.25.10", default-features = false, features = ["jpeg", "png", "gif", "webp"] }`, `csv = "1.4"`, `tempfile = "3"`, and required Tokio file/process features. Keep `infer` for Task 7.

- [ ] **Step 2: Write failing image and text tests**

```rust
#[tokio::test]
async fn png_named_jpeg_is_rejected() {
    let png = encode_png(2, 2);
    let err = inspect_bytes(png, FileFormat::Jpeg, avatar_policy()).await.unwrap_err();
    assert!(matches!(
        err,
        forge_module_storage::InspectionError::FormatMismatch { .. }
    ));
}

#[tokio::test]
async fn oversized_image_dimensions_are_rejected_before_decode_allocation() {
    let png = encode_png(4096, 4096);
    let err = inspect_bytes(png, FileFormat::Png, small_avatar_policy())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("dimensions"));
}

#[tokio::test]
async fn json_file_must_parse_as_json() {
    let err = inspect_bytes(
        b"not json".to_vec(),
        FileFormat::Json,
        default_policy(),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("JSON"));
}
```

- [ ] **Step 3: Run failing tests**

Run: `cargo test -p forge-module-storage --test content_inspection`

Expected: FAIL because inspection is absent.

- [ ] **Step 4: Implement bounded spooling and hashing**

Stream into a named temporary file while enforcing policy size and SHA-256. Never collect the whole object in memory. Run blocking image/text parsing through `tokio::task::spawn_blocking`.

- [ ] **Step 5: Implement image and text validation**

Use `image::ImageReader` with explicit memory and pixel limits. Verify decoded format, dimensions, minimums, maximums, and total pixels. Stream JSON through `serde_json::from_reader`; stream CSV through the `csv` crate with bounded records; validate TXT as UTF-8 and reject binary control bytes.

- [ ] **Step 6: Run tests**

Run: `cargo test -p forge-module-storage --test content_inspection`

Expected: image and text cases PASS; unsupported PDF/container cases are added in Task 7.

- [ ] **Step 7: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/modules/forge-module-storage
git commit -m "feat(storage): inspect image and text uploads"
```

---

### Task 7: PDF, ZIP, And Open XML Inspection

**Files:**
- Modify: `crates/modules/forge-module-storage/src/inspection.rs`
- Create: `crates/modules/forge-module-storage/src/inspection/container.rs`
- Modify: `crates/modules/forge-module-storage/src/inspection/text.rs`
- Modify: `crates/modules/forge-module-storage/Cargo.toml`
- Modify: `crates/modules/forge-module-storage/tests/content_inspection.rs`

**Interfaces:**

- Consumes: `inspect_upload_stream` and `InspectionError` from Task 6.
- Produces: complete detection for `Pdf`, `Zip`, `Docx`, `Xlsx`, `Pptx`.

- [ ] **Step 1: Add dependencies**

Add `infer = "0.22"`, `zip = { version = "7.4.0", default-features = false, features = ["deflate-flate2-zlib-rs"] }`, and `quick-xml = "0.39.4"`.

- [ ] **Step 2: Write failing container tests**

```rust
#[tokio::test]
async fn plain_zip_named_docx_is_rejected() {
    let zip = plain_zip_bytes();
    let err = inspect_bytes(zip, FileFormat::Docx, default_policy())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Open XML"));
}

#[tokio::test]
async fn docx_with_macro_payload_is_rejected() {
    let docx = openxml_bytes("word/document.xml", Some("word/vbaProject.bin"));
    let err = inspect_bytes(docx, FileFormat::Docx, default_policy())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("macro"));
}

#[tokio::test]
async fn pdf_extension_without_pdf_structure_is_rejected() {
    let err = inspect_bytes(b"<html/>".to_vec(), FileFormat::Pdf, default_policy())
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        forge_module_storage::InspectionError::FormatMismatch { .. }
    ));
}
```

- [ ] **Step 3: Run failing tests**

Run: `cargo test -p forge-module-storage --test content_inspection openxml pdf`

Expected: FAIL because container inspection is absent.

- [ ] **Step 4: Implement PDF and ZIP inspection**

Use `infer` for initial signatures. Validate PDF header and a bounded tail check. Open ZIP from the temporary file; reject encrypted archives, excessive entry counts, and oversized `[Content_Types].xml`.

- [ ] **Step 5: Implement Open XML format discrimination**

Parse `[Content_Types].xml` with `quick-xml`. Require the canonical Word, Excel, or Presentation content type matching the expected file format. Require the corresponding primary part and reject `vbaProject` payloads.

- [ ] **Step 6: Run container tests**

Run: `cargo test -p forge-module-storage --test content_inspection`

Expected: PASS for all supported formats.

- [ ] **Step 7: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/modules/forge-module-storage
git commit -m "feat(storage): validate document containers"
```

---

### Task 8: Enforce Inspection During Upload Completion

**Files:**
- Modify: `crates/modules/forge-module-storage/src/store.rs`
- Modify: `crates/modules/forge-module-storage/src/pg_store.rs`
- Modify: `crates/modules/forge-module-storage/src/policy_migrations.rs`
- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Modify: `crates/modules/forge-module-storage/tests/object_routes.rs`
- Modify: `crates/modules/forge-module-storage/tests/upload_failures.rs`

**Interfaces:**

- Produces:
  - `FileRecord` adds `format`, `policy_key`, `policy_revision`, `image_width`, `image_height`, `image_pixels`.
  - Completion uses `inspect_upload_stream` as the sole source of actual format, canonical MIME, size, hash, and image metadata.

- [ ] **Step 1: Write completion integration tests**

```rust
#[tokio::test]
async fn renamed_image_is_deleted_and_never_enters_file_catalog() {
    let fx = content_fixture().await;
    let intent = fx.create_intent("avatar.jpg", "image/jpeg").await;
    fx.put_intent(&intent, png_named_jpeg_bytes()).await;
    let response = fx.complete(&intent).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(fx.file_count().await == 0);
    assert!(!fx.object_exists(&intent.object_key).await);
}

#[tokio::test]
async fn accepted_image_record_uses_canonical_metadata() {
    let fx = content_fixture().await;
    let record = fx.accepted_png().await;
    assert_eq!(record.content_type.as_deref(), Some("image/png"));
    assert_eq!(record.format, Some(FileFormat::Png));
    assert_eq!(record.image_width, Some(2));
    assert_eq!(record.policy_key.as_deref(), Some("default"));
}
```

- [ ] **Step 2: Run failing tests**

Run:

```powershell
cargo test -p forge-module-storage --test object_routes
cargo test -p forge-module-storage --test upload_failures
```

Expected: FAIL because completion does not inspect content and records lack metadata.

- [ ] **Step 3: Add file metadata migration**

Alter `forge_files` with nullable `format`, `policy_key`, `policy_revision`, `image_width`, `image_height`, and `image_pixels`. New accepted records require format and policy values even though legacy rows remain readable.

- [ ] **Step 4: Replace hash-only completion with inspection and snapshot quota**

Open the object once, pass its stream into `inspect_upload_stream`, compare the resulting hash/size, enforce quota from `intent.policy.quota_bytes_per_owner`, persist canonical metadata, and delete the object on every validation failure.

- [ ] **Step 5: Harden downloads and admin resource schema**

Add `X-Content-Type-Options: nosniff`; continue attachment disposition. Add format, policy, and image metadata fields to the `storage.files` Admin resource.

- [ ] **Step 6: Run focused tests**

Run:

```powershell
cargo test -p forge-module-storage
cargo test -p forge-admin-server
```

Expected: PASS.

- [ ] **Step 7: Commit**

```powershell
git add crates/modules/forge-module-storage apps/forge-admin/server
git commit -m "feat(storage): enforce inspected upload metadata"
```

---

### Task 9: Frontend Policy Types, API, Query Keys, And Helpers

**Files:**
- Create: `apps/forge-admin/web/src/admin/modules/storage/types.ts`
- Create: `apps/forge-admin/web/src/admin/modules/storage/model.ts`
- Create: `apps/forge-admin/web/src/admin/modules/storage/index.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/admin-api.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/types.ts`
- Modify: `apps/forge-admin/web/src/admin/query/keys.ts`
- Modify: `apps/forge-admin/web/src/admin/index.ts`
- Test: `apps/forge-admin/web/tests/admin/storage-policy-model.test.ts`

**Interfaces:**

- Produces:
  - TS types mirroring `PolicySettingsResponse`, format descriptors, boundary, policy, overrides, effective policy, and extended `FileRow`.
  - `adminApi.storagePolicies.settings()`, `.updateBoundary(body)`, `.create(body)`, `.update(key, body)`, `.disable(key, expectedRevision)`.
  - `adminQueryKeys.storage.policySettings()`, `.capabilities()`, `.files(page, pageSize, query)`.
  - `mibToBytes(mib: number): number`
  - `bytesToMiB(bytes: number): number`
  - `acceptedExtensions(formats: StorageFormat[]): string[]`
  - `formatForFilename(formats: StorageFormat[], filename: string): StorageFormat | undefined`
  - `validateCandidateFile(file, policy, formats): string | null`

- [ ] **Step 1: Write helper tests**

```ts
it("converts MiB without binary rounding drift", () => {
  expect(mibToBytes(2)).toBe(2 * 1024 * 1024);
  expect(bytesToMiB(2 * 1024 * 1024)).toBe(2);
});

it("builds accept values and canonical MIME from the server catalog", () => {
  const formats = [
    { id: "png", extensions: ["png"], content_type: "image/png" },
    { id: "jpeg", extensions: ["jpg", "jpeg"], content_type: "image/jpeg" },
  ] as StorageFormat[];
  expect(acceptedExtensions(formats)).toEqual([".png", ".jpg", ".jpeg"]);
  expect(formatForFilename(formats, "avatar.JPG")?.content_type).toBe("image/jpeg");
});

it("rejects oversized and unknown-extension files before intent creation", () => {
  expect(validateCandidateFile(fakeFile("a.svg", 10), policy, formats)).toContain("format");
  expect(validateCandidateFile(fakeFile("a.png", policy.max_file_bytes + 1), policy, formats))
    .toContain("too large");
});
```

- [ ] **Step 2: Run failing tests**

Run: `pnpm --dir apps/forge-admin/web test -- tests/admin/storage-policy-model.test.ts`

Expected: FAIL because the storage module helpers do not exist.

- [ ] **Step 3: Implement types and API calls**

Use plural numeric fields exactly as returned by the Rust DTOs. Add expected revisions to every mutation. Keep `content_type` canonical from the format catalog.

- [ ] **Step 4: Add query keys and exports**

Add all storage queries under one `storage` key namespace. Export public storage types from `src/admin/index.ts`.

- [ ] **Step 5: Run tests and typecheck**

Run:

```powershell
pnpm --dir apps/forge-admin/web test -- tests/admin/storage-policy-model.test.ts
pnpm --dir apps/forge-admin/web typecheck
```

Expected: PASS.

- [ ] **Step 6: Commit**

```powershell
git add apps/forge-admin/web
git commit -m "feat(admin): add storage policy client model"
```

---

### Task 10: Extract Reusable Provider Console

**Files:**
- Create: `apps/forge-admin/web/src/admin/modules/integrations/useProviderCatalog.ts`
- Create: `apps/forge-admin/web/src/admin/modules/integrations/ProviderConsole.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/integrations/IntegrationsPage.tsx`
- Modify: `apps/forge-admin/web/tests/pages/integrations-config.test.tsx`

**Interfaces:**

- Produces:
  - `useProviderCatalog(kind: string)` returning `{ providers, resource, summary }`.
  - `<ProviderConsole kind providers resource allowWrite />` rendering provider switcher, workbench, and storage/messaging related operation links without an `AdminPage`.
- Preserves: existing mail, SMS, channel, and payment behavior.

- [ ] **Step 1: Add a regression test for panel reuse**

Render `MailConfigPage` and assert provider loading, secret clearing, and payment callback behavior still pass unchanged. Add a direct render of `ProviderConsole` with a storage local provider and assert no nested page role/heading duplicate.

- [ ] **Step 2: Run failing test**

Run: `pnpm --dir apps/forge-admin/web test -- tests/pages/integrations-config.test.tsx`

Expected: FAIL because `ProviderConsole` does not exist.

- [ ] **Step 3: Extract data and presentation**

Move provider query, selection, dirty-navigation protection, summary calculations, provider switcher, and workbench into the new hook/component. `IntegrationsKindPage` keeps `AdminPage`, payment callback routing, and non-storage related operations.

- [ ] **Step 4: Run regression tests**

Run:

```powershell
pnpm --dir apps/forge-admin/web test -- tests/pages/integrations-config.test.tsx
pnpm --dir apps/forge-admin/web typecheck
```

Expected: PASS with no behavior changes.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web/src/admin/modules/integrations apps/forge-admin/web/tests/pages/integrations-config.test.tsx
git commit -m "refactor(admin): extract reusable provider console"
```

---

### Task 11: Storage Configuration Page And Policy Workbench

**Files:**
- Create: `apps/forge-admin/web/src/admin/modules/storage/StorageConfigPage.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/storage/UploadBoundaryForm.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/storage/UploadPolicyWorkbench.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/storage/UploadPolicyDrawer.tsx`
- Create: `apps/forge-admin/web/src/styles/storage-policy.css`
- Modify: `apps/forge-admin/web/src/styles.css`
- Modify: `apps/forge-admin/web/src/pages/integrations.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/storage/index.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/permissions.ts`
- Test: `apps/forge-admin/web/tests/pages/storage-config.test.tsx`

**Interfaces:**

- Consumes: `useProviderCatalog`, `ProviderConsole`, storage policy API/types/G; `DIALOG_WIDTHS.formDrawerWide`.
- Produces: `/system/infra/storage` with tabs `Storage backend` and `Upload policies`.

- [ ] **Step 1: Write page tests**

```tsx
it("shows provider and policy tabs without mixing save scopes", async () => {
  wrap(<StorageConfigPage />);
  await screen.findByRole("tab", { name: "Upload policies" });
  expect(screen.getByRole("tab", { name: "Storage backend" })).toBeTruthy();
});

it("edits a purpose policy in a wide drawer and sends its revision", async () => {
  wrap(<StorageConfigPage />);
  fireEvent.click(await screen.findByRole("tab", { name: "Upload policies" }));
  fireEvent.click(await screen.findByRole("button", { name: "Edit Avatar" }));
  expect(DIALOG_WIDTHS.formDrawerWide).toBe(720);
  expect(screen.getByRole("dialog")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() =>
    expect(api.update).toHaveBeenCalledWith(
      "avatar",
      expect.objectContaining({ expected_revision: 1 }),
    ),
  );
});

it("renders conflict details when a boundary update would invalidate policies", async () => {
  api.updateBoundary.mockRejectedValue(
    new Error("avatar: max_file_bytes exceeds boundary"),
  );
  wrap(<StorageConfigPage />);
  await screen.findByText("Global upload boundary");
  fireEvent.click(screen.getByRole("button", { name: "Save boundary" }));
  await screen.findByText(/avatar: max_file_bytes/);
});
```

- [ ] **Step 2: Run failing tests**

Run: `pnpm --dir apps/forge-admin/web test -- tests/pages/storage-config.test.tsx`

Expected: FAIL because the page and workbench do not exist.

- [ ] **Step 3: Implement page composition**

`StorageConfigPage` wraps `AdminPage`, two tabs, and TanStack-backed provider/policy queries. Keep provider and policy mutations independent. Gate policy controls with `storage.policies.read/manage`.

- [ ] **Step 4: Implement boundary and policy editors**

Use MiB inputs, grouped format selection, inherited/override toggles, effective preview, revision propagation, dirty guards, and error mapping. Use `DIALOG_WIDTHS.formDrawerWide` for policy editing. Hide disable for `default` and show confirmation for other policies.

- [ ] **Step 5: Add localized copy and CSS**

Add Chinese/English keys with matching coverage. Style the policy list and effective-value summaries with existing tokens and responsive rules.

- [ ] **Step 6: Run UI tests**

Run:

```powershell
pnpm --dir apps/forge-admin/web test -- tests/pages/storage-config.test.tsx tests/pages/integrations-config.test.tsx
pnpm --dir apps/forge-admin/web lint
pnpm --dir apps/forge-admin/web typecheck
```

Expected: PASS.

- [ ] **Step 7: Commit**

```powershell
git add apps/forge-admin/web
git commit -m "feat(admin): add upload policy workbench"
```

---

### Task 12: Dynamic File Upload Capabilities

**Files:**
- Modify: `apps/forge-admin/web/src/pages/files.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/types.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`
- Test: `apps/forge-admin/web/tests/pages/files-upload.test.tsx`

**Interfaces:**

- Consumes: storage helpers, `adminQueryKeys.storage.capabilities()`, capabilities `default_policy` and `format_catalog`.
- Produces: dynamic `accept`, size hint, client preflight, canonical MIME in create-intent, and file table metadata.

- [ ] **Step 1: Add page-level tests**

```tsx
it("uses the default policy limit instead of hard-coded 20 MB", async () => {
  capabilities.mockResolvedValue({ default_policy: policy({ max_file_bytes: 2 * 1024 * 1024 }) });
  renderFilesPage();
  expect(await screen.findByText(/2 MiB/)).toBeTruthy();
  expect(screen.queryByText(/20 MB/)).toBeNull();
});

it("rejects an unknown extension before creating an upload intent", async () => {
  capabilities.mockResolvedValue(defaultCapabilities());
  renderFilesPage();
  fireEvent.change(fileInput(), { target: { files: [new File(["x"], "bad.svg")] } });
  fireEvent.click(screen.getByRole("button", { name: "Upload" }));
  expect(createUploadUrl).not.toHaveBeenCalled();
});

it("sends the canonical MIME for a JPEG alias", async () => {
  capabilities.mockResolvedValue(defaultCapabilities());
  renderFilesPage();
  chooseFile(new File(["x"], "photo.jpeg", { type: "image/jpeg" }));
  fireEvent.click(screen.getByRole("button", { name: "Upload" }));
  await waitFor(() =>
    expect(createUploadUrl).toHaveBeenCalledWith(
      expect.objectContaining({ content_type: "image/jpeg" }),
    ),
  );
});
```

- [ ] **Step 2: Run failing tests**

Run: `pnpm --dir apps/forge-admin/web test -- tests/pages/files-upload.test.tsx`

Expected: FAIL because the page still hardcodes `accept="*"` and 20 MB copy.

- [ ] **Step 3: Load capabilities through Query**

Add a second `useAsyncResource` for capabilities. Disable upload while unavailable and show a retryable error. Use the default policy for preflight and the format catalog for `accept`/MIME.

- [ ] **Step 4: Replace hard-coded copy and display metadata**

Use interpolated size and format copy from capabilities. Add format/pixel columns when present. Keep server errors actionable.

- [ ] **Step 5: Run UI tests and gates**

Run:

```powershell
pnpm --dir apps/forge-admin/web test -- tests/pages/files-upload.test.tsx
pnpm --dir apps/forge-admin/web typecheck
pnpm --dir apps/forge-admin/web lint
```

Expected: PASS.

- [ ] **Step 6: Commit**

```powershell
git add apps/forge-admin/web
git commit -m "feat(admin): apply upload policy to file library"
```

---

### Task 13: Remove Legacy Configuration, Regenerate Schema, And Verify

**Files:**
- Modify: `.env.example`
- Modify: `docs/CONFIGURATION.md`
- Modify: `docs/USER-GUIDE.md`
- Modify: `docs/TROUBLESHOOTING.md`
- Modify: `docs/GETTING-STARTED.md`
- Modify: `docs/STABILITY.md`
- Modify: `CHANGELOG.md`
- Modify: `apps/forge-admin/web/src/spec/admin-schema.json`
- Modify: `apps/forge-admin/web/src/spec/generated.ts`
- Modify: `apps/forge-admin/web/src/registry.tsx`
- Modify: `apps/forge-admin/server/src/config.rs`
- Test: `apps/forge-admin/server/src/config.rs` unit tests

**Interfaces:**

- Removes all code/doc references to obsolete policy environment variables.
- Publishes only the two deployment envelope variables and Admin-managed policy behavior.

- [ ] **Step 1: Add removal tests**

```rust
#[test]
fn obsolete_upload_policy_environment_is_not_read() {
    std::env::set_var("FORGE_MAX_UPLOAD_BYTES", "1");
    std::env::set_var("FORGE_UPLOAD_EXTS", "exe");
    let cfg = StorageConfig::from_env();
    assert!(cfg.absolute_max_upload_bytes > 1);
}
```

Use env-var serialization in the existing test module so parallel tests do not race.

- [ ] **Step 2: Run removal tests**

Run: `cargo test -p forge-admin-server obsolete_upload_policy_environment_is_not_read`

Expected: PASS only after old fields are gone from `StorageConfig`.

- [ ] **Step 3: Update configuration and product docs**

Document the global boundary, named policies, format catalog, image limits, revision conflicts, server-owned purpose binding, deployment envelopes, and file page behavior. Remove all four obsolete variables and old extension-list claims.

- [ ] **Step 4: Regenerate committed Admin schema**

Run:

```powershell
cargo run -p forge-admin-server --bin export-admin-schema --features module-ai -- apps/forge-admin/web/src/spec/admin-schema.json
pnpm --dir apps/forge-admin/web generate:admin-spec
```

Expected: `storage.files` includes new metadata fields; checksums and generated registry are updated.
Must keep AI Admin resources (`ai_*`) when `module-ai` is part of the product surface.

- [ ] **Step 5: Run focused backend verification**

Run:

```powershell
cargo test -p forge-storage
cargo test -p forge-module-storage
cargo test -p forge-module-integrations
cargo test -p forge-admin-server
cargo check -p forge-admin-server
```

Expected: all executable tests PASS; any skipped live PostgreSQL tests are reported explicitly.

- [ ] **Step 6: Run frontend and structural verification**

Run:

```powershell
pnpm --dir apps/forge-admin/web lint
pnpm --dir apps/forge-admin/web typecheck
pnpm --dir apps/forge-admin/web test
pnpm --dir apps/forge-admin/web build
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
```

Expected: all commands PASS.

- [ ] **Step 7: Audit removal and working tree**

Run:

```powershell
rg -n "FORGE_MAX_UPLOAD_BYTES|FORGE_UPLOAD_EXTS|FORGE_UPLOAD_INTENT_TTL_SECS|FORGE_STORAGE_QUOTA_BYTES|allowed_exts" . --glob "!docs/superpowers/**"
git diff --check
git status --short
```

Expected: no obsolete runtime/documentation references; no whitespace errors; only intended files changed.

- [ ] **Step 8: Commit**

```powershell
git add .env.example docs CHANGELOG.md apps/forge-admin
git commit -m "docs(storage): document upload policy configuration"
```

