# File Storage Direct Upload and Lifecycle Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `subagent-driven-development` when it is in this session's skill catalog (advanced bundle); otherwise use `executing-plans`. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 为文件存储补齐浏览器预签名直传、幂等完成、租户作用域、服务端分页、Range 下载与软删除回收，同时保持 complete 是唯一权威校验点。

**Architecture:** `ObjectStore` 增加带默认实现的 `presign_put` / `open_range`，S3 适配器用 OpenDAL 预签名；reservation 按后端能力协商 `direct | api_proxy`；complete 统一做 HEAD、内容检测、哈希与配额事务。`FileStore` 改为带租户/owner/搜索的分页查询，删除改软删除，intent 清理与对象回收改成 host 接线的定时作业。

**Tech Stack:** Rust 1.88、Axum、OpenDAL 0.57、sqlx/PostgreSQL、React 19 + Ant Design + TanStack Query、vitest。

**Spec:** `docs/superpowers/specs/2026-12-10-file-storage-direct-upload-design.md`

## Global Constraints

- OpenDAL 固定 0.57.0；不手写 SigV4，不新增对象存储 SDK。
- 默认上传边界仍是单文件 20 MiB、intent TTL 900 秒；`FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES` 仍是 512 MiB 部署硬上限。
- 预签名 TTL = `upload_intent_ttl_secs`；软删除保留期 = `7 * 24 * 3600` 秒。
- object key 只能由服务端生成，形态 `uploads/{uuid}.{ext}`；浏览器不能提交 key、policy key 或交付方式。
- 租户属性键固定为 `"tenant"`，缺失视为 `"default"`；超级权限 `"*"` 不受租户过滤。
- 不新增 HTTP 框架、前端缓存层或第二套上传协议。
- migration fragment 1–3 已冻结；只追加 fragment 4。
- 权限码不变：`storage.access` / `storage.access.all` / `storage.upload` / `storage.delete` / `storage.policies.read` / `storage.policies.manage`。

## Review Focus

- 浏览器直传被桶 CORS 拒绝时：界面必须给出"检查 CORS 或关闭直传"的可操作提示，而不是裸 `status 0`。
- complete 响应丢失后的重试：必须返回同一文件记录，不能 400。
- 中文、引号、换行文件名：下载头必须是合法 `filename*`，且 CR/LF 被消除。
- 租户 A 且持有 `storage.access.all`：列表、下载、删除都不得触达租户 B。
- 预签名 URL 被用来写超大/错误类型/超时对象：complete 拒绝并 best-effort 删除，不产生可下载记录。

## Risks and Mitigations

| Risk | Impact | Mitigation |
|------|--------|------------|
| MinIO/OSS 对预签名 PUT 的签名头行为差异 | Med | 只绑定 `content-type`，不签 `if_not_exists`；provider 可关闭直传回退代理 |
| `public_endpoint` 配置错误导致直传全部失败 | Med | 预签名使用独立 operator；UI 错误映射 + 文档；关闭开关立即回退 |
| 512 MiB 对象在 30 秒全局超时内完成回读检测 | High | 保持 20 MiB 默认；文档说明提高硬上限需同步反向代理超时；complete 增加耗时 tracing |
| 租户过滤改变现有可见性 | Med | 历史行回填 `default`；双租户测试；`*` 保留跨租户运维 |
| 软删除改变 DELETE 语义 | Low | 7 天后回收；文档与验收测试覆盖 |
| fragment 追加与 host ledger 混用 | Low | 只新增 fragment 4，`ensure_schema` 同步执行，重复执行幂等 |

## Open Questions

None. 假设已写入 spec 第 4 节（`*` 跨租户、直传默认关闭、保留期 7 天）。

## File Map

- 端口：`crates/contracts/forge-contracts/src/storage/mod.rs`
- 运行时适配：`crates/runtime/forge-storage/src/{opendal,object,lib}.rs`
- S3 适配：`crates/adapters/forge-storage-s3/src/lib.rs`
- Provider 目录：`crates/modules/forge-module-integrations/src/catalog.rs`
- Host provider 驱动：`apps/forge-admin/server/src/wiring/integration_drivers.rs`
- Storage Module：`crates/modules/forge-module-storage/src/{store,pg_store,pg_policy_store,reservation,routes,download,jobs,lib}.rs`
- Host 接线：`apps/forge-admin/server/src/host.rs`、`apps/forge-admin/server/src/wiring/jobs.rs`
- 前端：`apps/forge-admin/web/src/admin/modules/storage/{types,model,upload}.ts`、`apps/forge-admin/web/src/pages/files.tsx`、`apps/forge-admin/web/src/admin/shell/{admin-api.ts,i18n/zh-CN.ts,i18n/en-US.ts}`

---

### Task 1: ObjectStore presign and byte-range contract

**Files:**
- Modify: `crates/contracts/forge-contracts/src/storage/mod.rs`
- Modify: `crates/runtime/forge-storage/src/opendal.rs`
- Modify: `crates/runtime/forge-storage/src/object.rs`
- Modify: `crates/runtime/forge-storage/src/registry.rs`
- Modify: `crates/runtime/forge-storage/src/lib.rs`
- Test: `crates/runtime/forge-storage/tests/object.rs`

**Interfaces:**
- Consumes: existing `ObjectStore`, `ObjectRead`, `ObjectMetadata`, `ObjectKey`.
- Produces:
  - `pub struct PresignedUpload { pub url: String, pub method: String, pub headers: BTreeMap<String, String>, pub expires_at_unix: u64 }`
  - `ObjectStore::presign_put(&self, key: &ObjectKey, content_type: &str, expires: Duration) -> ObjectStoreFuture<'_, PresignedUpload>`（默认 `Unsupported`）
  - `ObjectStore::open_range(&self, key: &ObjectKey, start: u64, end_inclusive: u64) -> ObjectStoreFuture<'_, ObjectRead>`（默认 `Unsupported`）

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test]
async fn memory_object_store_rejects_presign_by_default() {
    let store = MemoryObjectStore::new(b"k");
    let err = store
        .presign_put(&ObjectKey::new("a.png").unwrap(), "image/png", Duration::from_secs(60))
        .await
        .unwrap_err();
    assert!(matches!(err, ObjectStoreError::Unsupported(_)));
}

#[tokio::test]
async fn memory_object_store_reads_a_byte_range() {
    let store = MemoryObjectStore::new(b"k");
    let key = ObjectKey::new("a.bin").unwrap();
    store.put(PutObject { key: key.clone(), bytes: Bytes::from_static(b"0123456789"), content_type: "application/octet-stream".into() }).await.unwrap();
    let mut read = store.open_range(&key, 2, 4).await.unwrap();
    assert_eq!(read.metadata.size, 3);
    let mut out = Vec::new();
    while let Some(chunk) = read.body.next().await { out.extend_from_slice(&chunk.unwrap()); }
    assert_eq!(out, b"234");
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-storage --test object memory_object_store_reads_a_byte_range`
Expected: FAIL — method `open_range` does not exist.

- [ ] **Step 3: Implement contract + adapters**

Add `PresignedUpload` and the two trait methods with `Err(Unsupported(...))` defaults in `forge-contracts`. Implement `open_range` in `OpendalObjectStore` with `self.operator.reader(key.as_str()).await?.into_bytes_stream(start..=end).await?` (the range argument is absolute, so do not also configure `reader_with().range()`); build `ObjectRead` metadata with `size = end - start + 1` and the `stat` content type. `LocalObjectStore` delegates `open_range` to inner. `MemoryObjectStore` returns `Invalid` when `start > end` or `end >= len`, otherwise slices bytes. `RegistryFacade` delegates both new methods to the active store. Export `PresignedUpload` from `forge-storage`.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-storage --test object`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/contracts/forge-contracts/src/storage/mod.rs crates/runtime/forge-storage
git commit -m "feat(storage): add presign and range ports"
```

### Task 2: S3 presigned PUT with public endpoint

**Files:**
- Modify: `crates/adapters/forge-storage-s3/src/lib.rs`
- Test: `crates/adapters/forge-storage-s3/tests/s3.rs`

**Interfaces:**
- Consumes: Task 1 `PresignedUpload`, `presign_put`, `open_range`.
- Produces: `S3Config { pub public_endpoint: Option<String>, pub direct_upload: bool, .. }`; `S3ObjectStore::presign_put`；fingerprint 不包含新字段。

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test]
async fn s3_presigned_put_binds_content_type() {
    let store = S3ObjectStore::connect(static_config(S3AddressingStyle::Path, "https://s3.example.com")).unwrap();
    let signed = store.presign_put(&ObjectKey::new("objects/a.png").unwrap(), "image/png", Duration::from_secs(600)).await.unwrap();
    assert!(signed.url.contains("X-Amz-Signature="));
    assert_eq!(signed.method, "PUT");
    assert_eq!(signed.headers.get("content-type").map(String::as_str), Some("image/png"));
}

#[tokio::test]
async fn s3_direct_upload_disabled_is_unsupported() {
    let mut config = static_config(S3AddressingStyle::Path, "https://s3.example.com");
    config.direct_upload = false;
    let store = S3ObjectStore::connect(config).unwrap();
    let err = store.presign_put(&ObjectKey::new("objects/a.png").unwrap(), "image/png", Duration::from_secs(60)).await.unwrap_err();
    assert!(matches!(err, ObjectStoreError::Unsupported(_)));
}

#[tokio::test]
async fn s3_public_endpoint_is_used_for_presign() {
    let mut config = static_config(S3AddressingStyle::Path, "https://internal.example.com");
    config.public_endpoint = Some("https://cdn.example.com".into());
    let store = S3ObjectStore::connect(config).unwrap();
    let signed = store.presign_put(&ObjectKey::new("objects/a.png").unwrap(), "image/png", Duration::from_secs(60)).await.unwrap();
    assert!(signed.url.starts_with("https://cdn.example.com"));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-storage-s3 --test s3 s3_presigned_put_binds_content_type`
Expected: FAIL — unknown fields / missing method.

- [ ] **Step 3: Implement**

Extract `fn build_operator(config: &S3Config, endpoint: Option<&str>) -> Result<Operator, ObjectStoreError>`. Add `public_endpoint` / `direct_upload` to `S3Config` (`direct_upload = true`, `public_endpoint = None`), and update every `S3Config` literal in `tests/s3.rs` (`static_config` plus the fingerprint cases). Validate `public_endpoint` like `endpoint` (http only with `allow_http`, otherwise http/https). Build `presign_inner: Option<OpendalObjectStore>` when `direct_upload`; endpoint override = trimmed `public_endpoint` if present, else configured endpoint. `presign_put` delegates to `presign_inner`, else returns `Unsupported("presign_put")`. `open_range` delegates to inner. `fingerprint` unchanged.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-storage-s3 --test s3`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/adapters/forge-storage-s3
git commit -m "feat(storage-s3): presign direct uploads"
```

### Task 3: Provider fields and host driver

**Files:**
- Modify: `crates/modules/forge-module-integrations/src/catalog.rs`
- Modify: `apps/forge-admin/server/src/wiring/integration_drivers.rs`
- Test: `crates/modules/forge-module-integrations/tests/catalog_metadata.rs`

**Interfaces:**
- Consumes: Task 2 `S3Config`.
- Produces: provider fields `public_endpoint`（url, optional）与 `direct_upload`（switch, default `"false"`）；`pub fn s3_config_from_values(config: &Value, access_key_id: Option<String>, secret_access_key: Option<String>, session_token: Option<String>, external_id: Option<String>) -> Result<S3Config, String>`。

- [ ] **Step 1: Write failing tests**

In `catalog_metadata.rs`:

```rust
#[test]
fn s3_catalog_exposes_direct_upload_fields() {
    let s3 = find_provider("s3").expect("s3 provider");
    assert!(s3.fields.iter().any(|field| field.key == "public_endpoint" && field.control == "url"));
    assert!(s3.fields.iter().any(|field| field.key == "direct_upload" && field.control == "switch" && field.default_value.as_deref() == Some("false")));
}
```

In `integration_drivers.rs` `#[cfg(test)] mod tests`:

```rust
#[test]
fn s3_config_reads_public_endpoint_and_direct_upload() {
    let cfg = serde_json::json!({"bucket":"b","region":"r","endpoint":"https://s3.example.com","public_endpoint":"https://cdn.example.com","direct_upload":false});
    let parsed = s3_config_from_values(&cfg, None, None, None, None).unwrap();
    assert_eq!(parsed.public_endpoint.as_deref(), Some("https://cdn.example.com"));
    assert!(!parsed.direct_upload);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-integrations --test catalog_metadata s3_catalog_exposes_direct_upload_fields`
Expected: FAIL — field missing.

- [ ] **Step 3: Implement**

Add the two `FieldSpec`s to `S3_FIELDS`. Refactor `build_s3_from_vault` to read secrets then call `s3_config_from_values`, mapping `public_endpoint` (trim, drop empty), `direct_upload` (`as_bool().unwrap_or(false)`), and the existing keys unchanged.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-integrations --test catalog_metadata && cargo test -p forge-admin-server s3_config_reads_public_endpoint_and_direct_upload`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-integrations/src/catalog.rs apps/forge-admin/server/src/wiring/integration_drivers.rs
git commit -m "feat(integrations): storage direct upload settings"
```

### Checkpoint: after Tasks 1–3

- [ ] `cargo test -p forge-storage -p forge-storage-s3 -p forge-module-integrations` passes
- [ ] `cargo check -p forge-admin-server` passes
- [ ] Human review before schema work

### Task 4: Intent/record schema, tenant, soft delete, query ports

**Files:**
- Modify: `crates/modules/forge-module-storage/src/store.rs`
- Modify: `crates/modules/forge-module-storage/src/pg_store.rs`
- Modify: `crates/modules/forge-module-storage/src/pg_policy_store.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Modify: `crates/modules/forge-module-storage/src/routes.rs`（仅编译适配：`list` / `owner_usage_bytes` 调用签名）
- Test: `crates/modules/forge-module-storage/tests/{upload_intents,quota}.rs`

**Interfaces:**
- Produces:
  - `pub enum UploadDelivery { ApiProxy, Direct }`（serde snake_case）
  - `FileRecord { tenant_id: String, deleted_at_unix: Option<u64>, .. }`
  - `FileUploadIntent { expected_sha256: Option<String>, tenant_id: String, delivery: UploadDelivery, file_id: Option<String>, .. }`
  - `FileListQuery { tenant_id: Option<String>, owner_id: Option<String>, search: Option<String>, limit: u64, offset: u64 }`、`FilePage { rows: Vec<FileRecord>, total: u64 }`
  - `FileStore::{list(query), owner_usage_bytes(tenant_id, owner_id), mark_deleted(id, at), list_deleted_before(before, limit), purge_file(id)}`
  - `FILE_DELIVERY_TENANT_SQL` 常量与 fragment 4 `file-delivery-tenant-v4`。

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test]
async fn memory_list_page_filters_tenant_owner_and_search() {
    // record_with(id, tenant_id, owner, name) builds a FileRecord for the fixture.
    let store = MemoryFileStore::new();
    store.insert(record_with("a", "tenant-a", "alice", "report.png")).await.unwrap();
    store.insert(record_with("b", "tenant-b", "alice", "report.png")).await.unwrap();
    store.insert(record_with("c", "tenant-a", "bob", "notes.txt")).await.unwrap();
    let page = store.list(FileListQuery { tenant_id: Some("tenant-a".into()), owner_id: Some("alice".into()), search: Some("report".into()), limit: 10, offset: 0 }).await.unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.rows[0].id, "a");
}

#[tokio::test]
async fn memory_soft_delete_excludes_from_list() {
    let store = MemoryFileStore::new();
    store.insert(record_with("a", "default", "alice", "a.png")).await.unwrap();
    store.mark_deleted("a".into(), 10).await.unwrap();
    let page = store.list(FileListQuery { tenant_id: Some("default".into()), owner_id: None, search: None, limit: 10, offset: 0 }).await.unwrap();
    assert_eq!(page.total, 0);
    assert_eq!(store.list_deleted_before(20, 10).await.unwrap().len(), 1);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-storage --test upload_intents memory_list_page_filters_tenant_owner_and_search`
Expected: FAIL — field/type missing.

- [ ] **Step 3: Implement domain and stores**

Add fields to the two structs and enum. Update `MemoryFileStore` and `PgFileStore`: `SELECT_COLS`/`INTENT_COLS` and row tuples gain the new columns; `list` uses `sqlx::QueryBuilder` with `deleted_at_unix IS NULL`, optional `tenant_id`/`uploaded_by`, escaped `ILIKE` search, `ORDER BY created_at_unix DESC, id ASC`, `LIMIT/OFFSET`, plus a separate `COUNT(*)` query. Make `owner_usage_bytes(tenant_id, owner_id)` a required trait method (delete the list-based default) and filter both `tenant_id` and `deleted_at_unix IS NULL` there and in the complete-transaction quota sum. `complete_upload_intent` writes `file_id` and accepts `phase IN ('uploaded','pending')`. Add `FILE_DELIVERY_TENANT_SQL` (spec §12) to `ensure_schema` and fragment 4. Adjust the two `routes.rs` call sites (`list`, `owner_usage_bytes`) with placeholder tenant/owner values so the crate compiles; Task 7 replaces them with real scoping. Remove `validate_upload` / `guess_content_type` and their exports (delete the `validates_extension_and_size` unit test); keep `sha256_hex`.

- [ ] **Step 4: Compile-driven fixture updates**

Run: `cargo test -p forge-module-storage --no-run`
Add `tenant_id: "default".into(), deleted_at_unix: None` to every `FileRecord` literal and `expected_sha256: None, tenant_id: "default".into(), delivery: UploadDelivery::ApiProxy, file_id: None` to every `FileUploadIntent` literal in `tests/`. Update direct store calls: `list()` becomes `list(FileListQuery { tenant_id: None, owner_id: None, search: None, limit: 100, offset: 0 })`; `owner_usage_bytes("alice".into())` becomes `owner_usage_bytes("default".into(), "alice".into())`.

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-module-storage --test upload_intents --test quota`
Expected: PASS (PostgreSQL cases remain `#[ignore]` without `FORGE_DATABASE_URL`).

- [ ] **Step 6: Commit**

```bash
git add crates/modules/forge-module-storage
git commit -m "feat(storage): tenant-scoped records and query ports"
```

### Task 5: Delivery negotiation on upload-url and capabilities

**Files:**
- Modify: `crates/modules/forge-module-storage/src/reservation.rs`
- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`（`StorageHttpState` 增加 `tenant_scoped`）
- Test: `crates/modules/forge-module-storage/tests/{upload_intents,object_routes}.rs`
- Test support: `crates/modules/forge-module-storage/tests/support/mod.rs`

**Interfaces:**
- Consumes: Task 1 `presign_put`; Task 4 intent fields.
- Produces: `StorageHttpState { storage, audit, tenant_scoped: bool }`；`pub(crate) fn tenant_attr(user: &CurrentUser, tenant_scoped: bool) -> Result<String, WebError>`（attr，缺省时 required → 403，否则 `default`）；`pub(crate) fn tenant_scope(user: &CurrentUser, tenant_scoped: bool) -> Result<Option<String>, WebError>`（`*` → `None`，否则 `Some(tenant_attr(...)?)`）；`StorageState::reserve_upload(&self, owner: &str, tenant: &str, policy_key: &str, input: UploadIntentInput) -> Result<ReservedUpload, UploadReservationError>`；`ReservedUpload { intent_id, delivery: UploadDelivery, url, method, headers: BTreeMap<String,String>, object_key, expires_at_unix, policy_digest }`。
- HTTP: upload-url 响应 `{ intent_id, delivery, method, url, headers, key, expires_at }`。

- [ ] **Step 1: Write failing tests**

Add a `PresignStore` test double (wraps `Arc<MemoryObjectStore>`, delegates five methods, returns `PresignedUpload { url: "https://cdn.example.com/bucket/key?X-Amz-Signature=x", method: "PUT", headers: {"content-type": "image/png"}, expires_at_unix }`) and a `fixture_with(store)` helper that mirrors the existing `fixture()` but takes the backend.

```rust
#[tokio::test]
async fn upload_url_returns_direct_when_backend_presigns() {
    let fixture = fixture_with(PresignStore::new()).await;
    let body = body_json(call(&fixture.router, "POST", "/admin/files/upload-url", &fixture.session, json!({
        "filename": "a.png", "content_type": "image/png", "expected_size": 7
    })).await).await;
    assert_eq!(body["delivery"], "direct");
    assert_eq!(body["method"], "PUT");
    assert_eq!(body["headers"]["content-type"], "image/png");
    assert!(!body["url"].as_str().unwrap().contains("/files/upload"));
}

#[tokio::test]
async fn proxy_put_rejects_direct_intent() {
    // create direct intent, then PUT /files/upload?token=... => 400
}

#[tokio::test]
async fn capabilities_report_proxy_without_presign_support() {
    // memory backend => upload_mode == "api_proxy"
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-storage --test upload_intents upload_url_returns_direct_when_backend_presigns`
Expected: FAIL — extra/missing fields.

- [ ] **Step 3: Implement**

In `reserve_upload`: validate `expected_sha256` as 64 lowercase hex when present; use `ObjectKey::generate("uploads", &extension)`; pass `tenant` into `enforce_quota`; call `active.store.presign_put(&key, content_type, Duration::from_secs(policy.upload_intent_ttl_secs))`; on `Ok` persist `Delivery::Direct` with that URL/method/headers and `expires_at`; on `Unsupported` sign the HMAC token and persist `ApiProxy`; on other errors return `Internal`. `create_upload_url` resolves `tenant_attr(&user, state.tenant_scoped)?` and returns the new JSON shape. `local_upload_proxy` rejects intents whose delivery is not `ApiProxy`. `storage_capabilities` probes `presign_put("forge/probe", "application/octet-stream", 60s)` and reports `direct` / `api_proxy`, with a tracing warning on non-Unsupported errors. Add `storage_app_with_tenant(auth, storage, audit, tenant_scoped)` in test support; `storage_app` delegates with `false`.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-storage --test upload_intents --test object_routes`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-storage
git commit -m "feat(storage): negotiate direct or proxied uploads"
```

### Task 6: Idempotent complete with persisted hash

**Files:**
- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/src/pg_store.rs`
- Modify: `crates/modules/forge-module-storage/src/store.rs`
- Test: `crates/modules/forge-module-storage/tests/{upload_failures,upload_intents}.rs`

**Interfaces:**
- Consumes: Task 4 `file_id`, `expected_sha256`; Task 5 delivery.
- Produces: complete 幂等语义；`complete_upload_intent` 在事务中写 `file_id`。

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test]
async fn repeated_complete_returns_the_same_record() {
    // Arrange: seed intent "intent-1" through the fixture's existing issue/mark-uploaded helpers.
    let path = "/admin/files/intent-1/complete";
    let first = body_json(call(&fx.router, "POST", path, &fx.session, json!(null)).await).await;
    let second = call(&fx.router, "POST", path, &fx.session, json!(null)).await;
    assert_eq!(second.status(), StatusCode::OK);
    assert_eq!(first["data"]["id"], body_json(second).await["data"]["id"]);
}

#[tokio::test]
async fn declared_sha256_mismatch_deletes_object() {
    // intent with expected_sha256 = "00"*32, upload PNG, complete => 400, object gone
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-storage --test upload_failures repeated_complete_returns_the_same_record`
Expected: FAIL — second call returns 400.

- [ ] **Step 3: Implement**

In `complete_upload`: load intent; enforce owner; when `tenant_scope(&user, state.tenant_scoped)?` is `Some(tenant)`, require `intent.tenant_id == tenant`; if `phase == Completed`, load the `file_id` record, return 404 when it is missing or soft-deleted, return 200 with it when present, and return 409 when a legacy completed intent has no `file_id`; allow `Pending` (direct) and `Uploaded` (proxy); read `expected_sha256` from the intent (remove the query extractor); set `tenant_id` on `FileRecord` from the intent. In `PgFileStore::complete_upload_intent`, bind `file_id = record.id` in the intent update and accept both phases. When the transaction reports "not completed" (the concurrent-complete race), re-load the intent and return the existing record if it is now completed, otherwise propagate the error. Update/remove the `hash_mismatch_query_rejected` test in favour of the intent-based test.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-storage --test upload_failures --test upload_intents`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-storage
git commit -m "feat(storage): idempotent completion with declared hash"
```

### Checkpoint: after Tasks 4–6

- [ ] Focused storage tests pass
- [ ] `cargo check -p forge-admin-server` passes
- [ ] Direct and proxy uploads both complete through the same validation path
- [ ] Human review before query/lifecycle work

### Task 7: Server-side listing, tenant scope, soft delete route

**Files:**
- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Test: `crates/modules/forge-module-storage/tests/object_routes.rs`

**Interfaces:**
- Consumes: Task 4 `FileListQuery`, `mark_deleted`.
- Produces: list/download/delete 的租户过滤（复用 Task 5 的 `tenant_scope` / `tenant_attr`）；`DELETE` 返回软删除。

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test]
async fn access_all_does_not_cross_tenants() {
    // Extend the fixture users with AttrMap::new().set("tenant", "tenant-a" | "tenant-b").
    // alice(tenant-a, storage.access.all), bob(tenant-b); insert one record per tenant
    // alice list => only tenant-a; download tenant-b id => 404
}

#[tokio::test]
async fn delete_is_soft_and_hides_the_file() {
    // delete => list total 0, download 404, metadata row still has deleted_at
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-storage --test object_routes access_all_does_not_cross_tenants`
Expected: FAIL — tenant filter missing.

- [ ] **Step 3: Implement**

`tenant_scope(&user, state.tenant_scoped)` replaces the T5 placeholder in `list_files`: it drives `FileListQuery.tenant_id`, owner filter (`None` when `storage.access.all`), `q`, `limit`, `offset`; keep response shape. `can_access` becomes tenant check + (access.all | owner). `download_file` 404s on `deleted_at_unix.is_some()`. `delete_file` calls `mark_deleted(now)` instead of deleting bytes. Replace `delete_missing_object_still_removes_metadata_and_audits` with a soft-delete assertion (metadata row remains with `deleted_at_unix`, object untouched). Add `tenant_id` / `deleted_at_unix` read-only fields to the `storage.files` resource spec.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-storage --test object_routes`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-storage
git commit -m "feat(storage): tenant-scoped listing and soft delete"
```

### Task 8: Range, ETag and RFC 5987 downloads

**Files:**
- Create: `crates/modules/forge-module-storage/src/download.rs`
- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Test: `crates/modules/forge-module-storage/tests/object_routes.rs`

**Interfaces:**
- Produces: `pub(crate) enum RangeRequest { Full, Partial { start: u64, end: u64 }, Unsatisfiable }`；`pub(crate) fn parse_range(value: Option<&str>, size: u64) -> RangeRequest`；`pub(crate) fn attachment_disposition(name: &str) -> http::HeaderValue`。

- [ ] **Step 1: Write failing tests**

```rust
#[test]
fn range_parsing_covers_open_ended_and_invalid() {
    assert!(matches!(parse_range(Some("bytes=2-4"), 10), RangeRequest::Partial { start: 2, end: 4 }));
    assert!(matches!(parse_range(Some("bytes=5-"), 10), RangeRequest::Partial { start: 5, end: 9 }));
    assert!(matches!(parse_range(Some("bytes=20-"), 10), RangeRequest::Unsatisfiable));
    assert!(matches!(parse_range(None, 10), RangeRequest::Full));
}

#[test]
fn disposition_encodes_utf8_and_strips_controls() {
    let value = attachment_disposition("报告\r\n.pdf").to_str().unwrap().to_string();
    assert!(value.contains("filename*=UTF-8''"));
    assert!(!value.contains('\r') && !value.contains('\n'));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-storage --lib download`
Expected: FAIL — module missing.

- [ ] **Step 3: Implement**

Parse single-range `bytes=start-end` and `bytes=start-`; clamp `end` to `size - 1`; `start >= size` is `Unsatisfiable`. Download handler: compute ETag `"<sha256>"`; `If-None-Match` match → 304; `Full` → `open`, `Partial` → `open_range`, `Unsatisfiable` → 416 with `Content-Range: bytes */size`. Set `Accept-Ranges`, `Content-Range` on 206, `Cache-Control: private, max-age=0`, `nosniff`, and `attachment_disposition(&record.name)`. Percent-encode per RFC 5987 attr-char set. Route-level range tests use a fixture backed by `MemoryObjectStore` (which implements `open_range`); the existing `FakeObjectStore` returns `Unsupported` for ranges, so do not add range assertions to it.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-storage --test object_routes --lib`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-storage
git commit -m "feat(storage): ranged downloads and unicode filenames"
```

### Task 9: Intent reaper and trash purge jobs

**Files:**
- Create: `crates/modules/forge-module-storage/src/jobs.rs`
- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/jobs.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Test: `crates/modules/forge-module-storage/tests/upload_failures.rs`

**Interfaces:**
- Produces: `pub const REAP_INTENTS_JOB: &str = "storage.reap_upload_intents"`；`pub const PURGE_DELETED_JOB: &str = "storage.purge_deleted"`；`pub struct ReapUploadIntentsJob`、`pub struct PurgeDeletedFilesJob`（均实现 `JobHandler`，构造参数 `SharedStorage` + `SharedAudit`）；`pub(crate) async fn reap_expired_intents(state: &StorageState) -> Result<ReaperReport, String>`。

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test]
async fn purge_job_removes_soft_deleted_objects_and_rows() {
    let id = "deleted-1";
    let key = ObjectKey::new("objects/deleted.png").unwrap();
    // insert the object plus a record with deleted_at_unix = now - 8 days, then:
    let jc = JobContext {
        execution: forge_kernel::context::ExecutionContext::new(),
        job_id: "1".into(),
        attempt: 1,
    };
    let principal = JobPrincipal::anonymous();
    let job = PurgeDeletedFilesJob::new(state.clone(), audit.clone());
    job.invoke(JobInvokeContext {
        job: &jc,
        principal: &principal,
        payload: json!({"limit": 10}),
    })
    .await
    .unwrap();
    assert!(objects.head(&key).await.is_err());
    assert!(metadata.get(id.into()).await.unwrap().is_none());
}

#[tokio::test]
async fn reaper_job_purges_expired_intents() {
    // same assertions as the existing route test, through the job
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-storage --test upload_failures purge_job_removes_soft_deleted_objects_and_rows`
Expected: FAIL — job type missing.

- [ ] **Step 3: Implement**

Move the reaper body from `routes.rs` into `jobs.rs`; route keeps permission + audit; the job audits with `Some("system")`. `PurgeDeletedFilesJob` uses `list_deleted_before(now - 7d, limit)`, resolves each record's backend, deletes the object (NotFound ok), then `purge_file`; failures keep the row. Export job types and constants from `lib.rs`. In `wiring/jobs.rs`, add both entries with `.permission("storage.delete")`; when `role_plan.scheduler`, seed `storage.reap.intents.every-5-minutes` (`*/5 * * * *`) and `storage.trash.purge.daily` (`0 4 * * *`) if the id is absent. In `host.rs`, build storage before `wiring::jobs::build` and pass `storage.clone()` + `audit.clone()`.

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-storage --test upload_failures && cargo check -p forge-admin-server`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-storage apps/forge-admin/server/src/wiring/jobs.rs apps/forge-admin/server/src/host.rs
git commit -m "feat(storage): scheduled intent reaping and trash purge"
```

### Checkpoint: after Tasks 7–9

- [ ] Storage tests pass; jobs wired and scheduled
- [ ] Tenant isolation, soft delete and purge covered by tests
- [ ] Human review before frontend work

### Task 10: Direct upload in the Admin UI

**Files:**
- Modify: `apps/forge-admin/web/src/admin/modules/storage/types.ts`
- Modify: `apps/forge-admin/web/src/admin/modules/integrations/model.ts`
- Create: `apps/forge-admin/web/src/admin/modules/storage/upload.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/admin-api.ts`
- Modify: `apps/forge-admin/web/src/pages/files.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`
- Test: `apps/forge-admin/web/tests/pages/files-upload.test.tsx`
- Test: `apps/forge-admin/web/tests/admin/storage-upload.test.ts`

**Interfaces:**
- Consumes: Task 5 upload-url response.
- Produces:
  - `type UploadDelivery = "direct" | "api_proxy"`；`StorageCapabilities.upload_mode: UploadDelivery`
  - `resolveUploadTarget(baseUrl: string, upload: { delivery: string; url: string; method?: string }): { url: string; method: string }`
  - `uploadWithProgress(target: { url: string; method: string; headers: Record<string,string> }, file: File, onProgress: (ratio: number) => void): { promise: Promise<void>; abort: () => void }`
  - `describeUploadFailure(delivery: string, status: number): "files.uploadCorsHint" | "files.uploadFailed"`

- [ ] **Step 1: Write failing tests**

```ts
it("resolves direct uploads without the admin base", () => {
  expect(resolveUploadTarget("/api", { delivery: "direct", url: "https://cdn.example.com/k?x=1", method: "PUT" }))
    .toEqual({ url: "https://cdn.example.com/k?x=1", method: "PUT" });
});

it("maps network failures to the CORS hint for direct uploads", () => {
  expect(describeUploadFailure("direct", 0)).toBe("files.uploadCorsHint");
  expect(describeUploadFailure("api_proxy", 0)).toBe("files.uploadFailed");
  expect(describeUploadFailure("direct", 403)).toBe("files.uploadFailed");
});

it("reports progress and resolves on 2xx", async () => {
  class FakeXhr {
    upload = { onprogress: null as ((event: { lengthComputable: boolean; loaded: number; total: number }) => void) | null };
    status = 0;
    onload: (() => void) | null = null;
    onerror: (() => void) | null = null;
    open() {}
    setRequestHeader() {}
    send() {
      this.upload.onprogress?.({ lengthComputable: true, loaded: 5, total: 10 });
      this.status = 200;
      this.onload?.();
    }
  }
  vi.stubGlobal("XMLHttpRequest", FakeXhr);
  const ratios: number[] = [];
  await uploadWithProgress({ url: "/u", method: "PUT", headers: {} }, new File(["x"], "a.png"), (ratio) => ratios.push(ratio)).promise;
  expect(ratios).toContain(0.5);
});
```

Update `files-upload.test.tsx`: remove `file_upload_rejects_unknown_delivery`; change `file_upload_resolves_api_proxy_against_admin_base` to expect `{ url: "/api/files/upload?token=abc", method: "PUT" }`; assert direct resolution; mock `uploadWithProgress` resolving.

- [ ] **Step 2: Run to verify failure**

Run: `pnpm --dir apps/forge-admin/web test -- tests/pages/files-upload.test.tsx`
Expected: FAIL — direct now resolves / helper missing.

- [ ] **Step 3: Implement**

Update types and `resolveUploadTarget` (direct returns absolute URL; api_proxy prefixes `client.baseUrl`). Add `upload.ts` with XHR progress/abort and `describeUploadFailure`. Update `adminApi.createUploadUrl` response type (`delivery`, `method`) and drop the `expectedSha256` argument from `completeUpload`. In `files.tsx`, replace `fetch` with `uploadWithProgress`, track `progress`/`abortRef`, render a progress bar and cancel button, map errors through `describeUploadFailure`. Add i18n keys `files.uploadCorsHint`, `files.uploadFailed`, `files.uploadProgress`, `files.cancelUpload` in both locales.

- [ ] **Step 4: Run tests and typecheck**

Run: `pnpm --dir apps/forge-admin/web test -- tests/pages/files-upload.test.tsx tests/admin/storage-upload.test.ts && pnpm --dir apps/forge-admin/web typecheck`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/web/src apps/forge-admin/web/tests
git commit -m "feat(web): direct upload with progress and cancellation"
```

### Task 11: Documentation and full gates

**Files:**
- Modify: `docs/CONFIGURATION.md`
- Modify: `docs/STABILITY.md`
- Modify: `docs/UPGRADING.md`
- Modify: `docs/USER-GUIDE.md`
- Modify: `docs/TROUBLESHOOTING.md`

**Interfaces:**
- Consumes: all previous tasks.

- [ ] **Step 1: Update docs**

Document `public_endpoint` / `direct_upload`, bucket CORS example (spec §15), presigned TTL, soft-delete retention, the breaking API changes (upload-url shape, complete idempotency, DELETE semantics, tenant scoping), and the 30-second completion caveat.

- [ ] **Step 2: Run backend gates**

Run:

```powershell
cargo test -p forge-storage -p forge-storage-s3 -p forge-module-storage
cargo test -p forge-admin-server
cargo check -p forge-admin-server
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

Expected: PASS.

- [ ] **Step 3: Run frontend gates**

Run:

```powershell
pnpm --dir apps/forge-admin/web lint
pnpm --dir apps/forge-admin/web typecheck
pnpm --dir apps/forge-admin/web test
pnpm --dir apps/forge-admin/web build
node scripts/check-admin-frontends.mjs
```

Expected: PASS.

- [ ] **Step 4: Commit**

```bash
git add docs
git commit -m "docs: describe direct uploads and storage lifecycle"
```

### Checkpoint: after Tasks 10–11

- [ ] All gates green
- [ ] Manual check: S3 provider with direct upload on, upload a 15 MiB PNG through the UI; local provider falls back to proxy
- [ ] Manual check: delete a file, confirm it disappears, reaper/purge paths audited
- [ ] Human review before merge
