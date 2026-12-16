> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Shared Object Storage And S3 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Make Admin file storage use the shared object-store contract for local and S3 bytes, with genuine AWS SDK presigned URLs and a safe direct-upload completion flow.

**Architecture:** `FileStore` owns metadata and upload intents; `ObjectStore` owns bytes. Admin routes authorize first, then use metadata plus either local proxying or S3 redirects. The S3 adapter owns all AWS SDK operations.

**Tech Stack:** Rust 1.85, AWS SDK for S3, SQLx/Postgres, existing forge-storage/local/memory adapters, base64 compatibility endpoint.

**Spec:** [Forge Runtime Completeness And Application Layout Design](../specs/2026-12-02-forge-runtime-completeness-design.md)

## Global Constraints

- Rust MSRV is `1.85`.
- S3 credentials come only from the AWS credential chain.
- Unsigned URLs are never labeled presigned.
- Object keys remain server-generated.
- Upload intents are owner-bound, expiring, and single-use.
- Metadata and upload-intent completion share one Postgres transaction.
- Base64 upload remains for compatibility and small files.
- Deleting a file requires `storage.delete` and visibility scope.

## Review Focus

- A client uploads to a key it chose rather than a generated key.
- A user completes another user's upload intent.
- A presigned URL contains no AWS signature.
- A failed completeness check leaves downloadable metadata.
- A successful object upload leaves orphaned bytes when metadata fails.

These are asserted in Tasks 1-6.

---

### Task 1: Implement Real S3 Presigning

**Files:**
- Modify: `crates/adapters/forge-storage-s3/Cargo.toml`
- Modify: `crates/adapters/forge-storage-s3/src/lib.rs`
- Test: `crates/adapters/forge-storage-s3/tests/s3.rs`

- [x] **Step 1: Write failing presign tests**

Use deterministic fake credentials with a known bucket/region. Assert upload and download URLs
contain `X-Amz-Algorithm`, `X-Amz-Credential`, `X-Amz-Signature`, and the requested expiry.
Assert invalid/zero TTL fails.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-storage-s3 --features live --test s3`

Expected: FAIL because live signing currently formats an unsigned URL.

- [x] **Step 3: Implement SDK presigning**

Use `aws_sdk_s3::presigning::PresigningConfig` and `.presigned(config).await` for PUT and GET.
Set content type on PUT signing where supported. Map SDK errors to
`ObjectStoreError::Backend`.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-storage-s3 --features live --test s3`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/adapters/forge-storage-s3/Cargo.toml crates/adapters/forge-storage-s3/src/lib.rs crates/adapters/forge-storage-s3/tests/s3.rs Cargo.lock
git commit -m "fix: use real s3 presigned urls"
```

### Task 2: Add Upload Intent Metadata Contracts

**Files:**
- Modify: `crates/capabilities/forge-module-storage/src/store.rs`
- Modify: `crates/capabilities/forge-module-storage/src/pg_store.rs`
- Modify: `crates/capabilities/forge-module-storage/src/lib.rs`
- Test: `crates/capabilities/forge-module-storage/tests/upload_intents.rs`

**Interfaces:**

```rust
pub struct FileUploadIntent {
    pub id: String,
    pub object_key: String,
    pub filename: String,
    pub content_type: String,
    pub expected_size: u64,
    pub uploaded_by: String,
    pub expires_at_unix: u64,
    pub completed_at_unix: Option<u64>,
}

pub trait FileStore: Send + Sync {
    // existing methods
    fn create_upload_intent(&self, intent: FileUploadIntent) -> FileFuture<'_, ()>;
    fn get_upload_intent(&self, id: String) -> FileFuture<'_, Option<FileUploadIntent>>;
    fn complete_upload_intent(
        &self,
        id: String,
        record: FileRecord,
    ) -> FileFuture<'_, ()>;
}
```

- [x] **Step 1: Write failing intent-store tests**

Test create/get, one-time completion, missing intent, already-completed intent, and ownership
fields. For Postgres, force an insert conflict and assert no `forge_files` row commits.

- [x] **Step 2: Run tests to verify failure**

Run: `cargo test -p forge-module-storage --test upload_intents`

Expected: FAIL because intent methods/types do not exist.

- [x] **Step 3: Implement memory and Postgres stores**

Add `forge_file_upload_intents`; make `complete_upload_intent` insert metadata and update the
intent in one SQL transaction with `WHERE completed_at_unix IS NULL`.

- [x] **Step 4: Run tests to verify pass**

Run: `cargo test -p forge-module-storage --test upload_intents`

Expected: PASS; Postgres cases skip when unconfigured.

- [x] **Step 5: Commit**

```bash
git add crates/capabilities/forge-module-storage/src/store.rs crates/capabilities/forge-module-storage/src/pg_store.rs crates/capabilities/forge-module-storage/src/lib.rs crates/capabilities/forge-module-storage/tests/upload_intents.rs
git commit -m "feat: add file upload intents"
```

### Task 3: Route Bytes Through ObjectStore

**Files:**
- Modify: `crates/capabilities/forge-module-storage/src/routes.rs`
- Modify: `crates/capabilities/forge-module-storage/src/lib.rs`
- Modify: `crates/capabilities/forge-module-storage/Cargo.toml`
- Test: `crates/capabilities/forge-module-storage/tests/object_routes.rs`

**Interfaces:**

```rust
pub struct StorageState {
    /* config + metadata store + Arc<dyn ObjectStore> */
}

impl StorageState {
    pub fn new(
        config: StorageConfig,
        metadata: Arc<dyn FileStore>,
        objects: Arc<dyn ObjectStore>,
    ) -> Self;
    pub fn object_store(&self) -> &Arc<dyn ObjectStore>;
}
```

- [x] **Step 1: Write failing route tests**

Use a fake `ObjectStore` to assert base64 upload calls `put`, download succeeds through the fake,
delete calls `delete`, authorization happens before both, and backend inconsistency returns
500 without metadata leakage.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-module-storage --test object_routes`

Expected: FAIL because routes access local paths directly.

- [x] **Step 3: Implement object-backed routes**

Keep `POST /admin/files` compatibility. Read via `get_bytes`; delete bytes and metadata with
explicit error handling. For sensitive objects require proxy bytes; otherwise permit a
redirect only when the route explicitly issues a signed URL.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-module-storage --test object_routes`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/capabilities/forge-module-storage/src/routes.rs crates/capabilities/forge-module-storage/src/lib.rs crates/capabilities/forge-module-storage/Cargo.toml crates/capabilities/forge-module-storage/tests/object_routes.rs Cargo.lock
git commit -m "feat: route admin files through object storage"
```

### Task 4: Add Direct Upload Intent Routes

**Files:**
- Modify: `crates/capabilities/forge-module-storage/src/routes.rs`
- Modify: `crates/capabilities/forge-module-storage/src/lib.rs`
- Test: `crates/capabilities/forge-module-storage/tests/upload_intents.rs`

**Interfaces:**
- Produces `POST /admin/files/upload-url`, returning
  `{intent_id,url,key,expires_at,headers}`.
- Produces `POST /admin/files/{intent_id}/complete`, returning a `FileRecord`.
- Produces `GET /admin/files/{id}/download`.

- [x] **Step 1: Write failing HTTP tests**

Cover valid intent, foreign owner, expired intent, missing object, wrong size/content type,
already-completed intent, local-driver unsupported behavior, and successful completion. Assert
an oversized `head` result is rejected and deleted without calling `get_bytes`, and assert
other invalid objects are deleted best-effort.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-module-storage --test upload_intents`

Expected: FAIL because the routes do not exist.

- [x] **Step 3: Implement intent routes**

Generate the key server-side and store the intent before signing. On completion call `head`,
reject oversized objects before downloading, verify content type, read the bounded object,
compute SHA-256, call `complete_upload_intent`, and return a signed download descriptor only
after metadata exists.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-module-storage --test upload_intents`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/capabilities/forge-module-storage/src/routes.rs crates/capabilities/forge-module-storage/src/lib.rs crates/capabilities/forge-module-storage/tests/upload_intents.rs
git commit -m "feat: add direct file upload intents"
```

### Task 5: Wire Local And S3 Drivers Into The Host

**Files:**
- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Modify: `apps/forge-admin/server/src/migrations.rs`
- Modify: `.env.example`
- Modify: `docs/STABILITY.md`
- Test: `apps/forge-admin/server/src/config.rs`

**Interfaces:**
- Adds host migration `14-file-upload-intents`.
- `FORGE_STORAGE_DRIVER=local|s3`.
- `FORGE_UPLOAD_INTENT_TTL_SECS=900`.
- `storage-s3` Cargo feature enables `forge-storage-s3/live`.
- Binds one `Arc<dyn ObjectStore>` selected by config.

- [x] **Step 1: Write failing config/wiring tests**

Assert local builds a `LocalObjectStore`, s3 without bucket fails, invalid driver fails, and
`GET /admin/files` still works with both fake/native stores.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --bin forge-admin`

Expected: FAIL because the driver selection is absent.

- [x] **Step 3: Implement host storage selection**

Keep local file bytes under `FORGE_STORAGE_DIR` using `LocalObjectStore`. Construct
`S3ObjectStore::connect_live(S3Config::from_env()?)` only with `storage-s3`. Add migration 14
and pass both stores into `StorageState`.

- [x] **Step 4: Run tests to verify pass**

Run:

```powershell
cargo test -p forge-admin-server --bin forge-admin
cargo check -p forge-admin-server --features storage-s3
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server/Cargo.toml apps/forge-admin/server/src/config.rs apps/forge-admin/server/src/app.rs apps/forge-admin/server/src/migrations.rs .env.example docs/STABILITY.md Cargo.lock
git commit -m "feat: support local and s3 admin storage"
```

### Task 6: Document Storage Operations

**Files:**
- Modify: `README.md`
- Modify: `docs/UPGRADING.md`
- Modify: `docs/security/THREAT-MODEL.md`
- Modify: `CHANGELOG.md`

**Interfaces:**
- Produces operator guidance for upload intents, presigned URL TTL, object cleanup, and
  credentials.

- [x] **Step 1: Add the checklist**

Document AWS credential-chain setup, S3 feature build, local fallback, URL expiry, private
downloads, bucket CORS requirements for browser PUT uploads, and the fact that upload
completion verifies size before hashing.

- [x] **Step 2: Verify references**

Run: `rg -n "FORGE_STORAGE_DRIVER|upload-url|presign|credential chain" README.md docs/UPGRADING.md docs/security/THREAT-MODEL.md CHANGELOG.md`

Expected: all required operational concepts are present.

- [x] **Step 3: Commit**

```bash
git add README.md docs/UPGRADING.md docs/security/THREAT-MODEL.md CHANGELOG.md
git commit -m "docs: publish object storage operations"
```
