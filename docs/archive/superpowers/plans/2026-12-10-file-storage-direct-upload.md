> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# File Storage Direct Upload and Lifecycle Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `executing-plans` (inline; do **not** dispatch subagents for this plan). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 为文件存储补齐浏览器预签名直传、幂等完成、租户作用域、服务端分页、Range 下载与软删除回收，同时保持 complete 是唯一权威校验点。

**Architecture:** `ObjectStore` 增加带默认实现的 `presign_put` / `open_range`，S3 适配器用 OpenDAL 预签名；reservation 按后端能力协商 `direct | api_proxy`；complete 统一做 HEAD、内容检测、哈希与配额事务。`FileStore` 改为带租户/owner/搜索的分页查询，删除改软删除，intent 清理与对象回收改成 host 接线的定时作业（模块导出 handler；`wiring/jobs` 注册 + seed schedule，与 task retention 同型）。

**Tech Stack:** Rust 1.88、Axum、OpenDAL 0.57、sqlx/PostgreSQL、React 19 + Ant Design + TanStack Query、vitest。

**Spec:** `docs/superpowers/specs/2026-12-10-file-storage-direct-upload-design.md`

## Plan Review (2026-12-11)

对照仓库后修正下列偏差（其余任务与 spec 对齐，可执行）：

1. **前端路径过期**：不存在 `src/admin/modules/`、`src/pages/files.tsx`、`src/core/platform/i18n/{zh-CN,en-US}.ts`。实际为 `src/modules/infra/storage`、`src/modules/infra/integrations`、`src/modules/ops/files/page.tsx`、i18n `src/core/i18n/locales/{zh,en}/ops.ts`（键 `files.*`）。
2. **`tenant_scoped` 半落地**：`RouteMountInput.tenant_scoped` 已有，但 `StorageHttpState` 仍只有 `{ storage, audit }`，Task 5 只需往 state 接线，不要当成新字段加到 `RouteMountInput`。
3. **作业接线顺序**：`host.rs` 当前先 `wiring::jobs::build` 再 `wiring::storage::build`；Task 9 必须先建 `SharedStorage`，再把 reap/purge handler 推进 `jobs::build`（或等价地在 build 后 push entry），schedule seed 按 job name 幂等检测。
4. **Task 9 测试 imports**：`JobContext` 来自 `forge_kernel::context`；`JobPrincipal` / `JobInvokeContext` / `JobHandler` 来自 `forge_jobs`。
5. **执行约束**：本会话禁止子代理；checkpoint 的 “Human review” 在已授权全量执行时改为自检后继续，不阻塞。

## Global Constraints

- OpenDAL 固定 0.57.0；不手写 SigV4，不新增对象存储 SDK。
- 默认上传边界仍是单文件 20 MiB、intent TTL 900 秒；`FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES` 仍是 512 MiB 部署硬上限。
- 预签名 TTL = `upload_intent_ttl_secs`；软删除保留期 = `7 * 24 * 3600` 秒。
- object key 只能由服务端生成，形态 `uploads/{uuid}.{ext}`；浏览器不能提交 key、policy key 或交付方式。
- 租户属性键固定为 `"tenant"`；`required` 模式缺失返回 403，`off` 模式不过滤；超级权限 `"*"` 不受租户过滤。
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
- 运行时适配：`crates/runtime/forge-storage/src/{opendal,object,registry,lib}.rs`
- S3 适配：`crates/adapters/forge-storage-s3/src/lib.rs`
- Provider 目录：`crates/modules/forge-module-integrations/src/catalog.rs`
- Host provider 驱动：`apps/forge-admin/server/src/wiring/integration_drivers.rs`
- Storage Module：`crates/modules/forge-module-storage/src/{store,pg_store,pg_policy_store,reservation,routes,download,jobs,lib}.rs`
- Host 接线：`apps/forge-admin/server/src/host.rs`、`apps/forge-admin/server/src/wiring/jobs.rs`、`apps/forge-admin/server/src/wiring/route_mount.rs`
- 前端：`apps/forge-admin/web/src/modules/infra/storage/{types.ts,upload.ts}`、
  `apps/forge-admin/web/src/modules/infra/integrations/model.ts`、
  `apps/forge-admin/web/src/modules/ops/files/page.tsx`、
  `apps/forge-admin/web/src/core/http/admin-api.ts`、
  `apps/forge-admin/web/src/core/i18n/locales/{zh,en}/ops.ts`
- 前端测试：`apps/forge-admin/web/tests/pages/files-upload.test.tsx`、
  `apps/forge-admin/web/tests/admin/storage-upload.test.ts`（新建）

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
- 注意：Task 1 只落端口与 `open_range`；`OpendalObjectStore::presign_put` 与 S3 接线在 Task 2。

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
- Modify: `crates/runtime/forge-storage/src/opendal.rs`
- Test: `crates/adapters/forge-storage-s3/tests/s3.rs`

**Interfaces:**
- Consumes: Task 1 `PresignedUpload`, `presign_put`, `open_range`.
- Produces: `OpendalObjectStore::presign_put`（`presign_write_options` 绑定 `content_type`）；`S3Config { pub public_endpoint: Option<String>, pub direct_upload: bool, .. }`; `S3ObjectStore::presign_put`；fingerprint 不包含新字段。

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

Extract `fn build_operator(config: &S3Config, endpoint: Option<&str>) -> Result<Operator, ObjectStoreError>`. Add `public_endpoint` / `direct_upload` to `S3Config` (`direct_upload = true`, `public_endpoint = None`), and update the `static_config` helper in `tests/s3.rs` (the remaining cases clone `base`). Validate `public_endpoint` like `endpoint` (http only with `allow_http`, otherwise http/https). Implement `OpendalObjectStore::presign_put` in `forge-storage/src/opendal.rs` with `self.operator.presign_write_options(key.as_str(), expire, opendal::options::WriteOptions { content_type: Some(content_type.to_string()), ..Default::default() })`, returning `PresignedUpload { url: request.uri().to_string(), method: request.method().as_str().to_string(), headers: request.header().iter().filter_map(...), expires_at_unix: now_unix_ms()/1000 + expires.as_secs() }`; map errors with `map_opendal_error`. Build `presign_inner: Option<OpendalObjectStore>` when `direct_upload`; endpoint override = trimmed `public_endpoint` if present, else configured endpoint. `presign_put` delegates to `presign_inner`, else returns `Unsupported("presign_put")`. `open_range` delegates to inner. `fingerprint` unchanged.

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
- [ ] Self-check before schema work（全量执行授权下不阻塞）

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

Add fields to the two structs and enum. **不要扩展现有 tuple**：sqlx 0.8 的 tuple `FromRow` 上限是 16 元（`sqlx-core/src/from_row.rs`），`Row`/`IntentRow` 加列后会变 18/20 元且本 crate 未启用 `derive`。改为删除 tuple 类型别名，用 `sqlx::Row` 按列名 `try_get` 写 `record_from_row(&PgRow)` / `intent_from_row(&PgRow)`；`SELECT_COLS` 保持字符串并在映射函数里读取新列。

Update `MemoryFileStore` and `PgFileStore`: `list` uses `sqlx::QueryBuilder` with `deleted_at_unix IS NULL`, optional `tenant_id`/`uploaded_by`, escaped `ILIKE` search, `ORDER BY created_at_unix DESC, id ASC`, `LIMIT/OFFSET`, plus a separate `COUNT(*)` query. Make `owner_usage_bytes(tenant_id, owner_id)` a required trait method (delete the list-based default) and filter both `tenant_id` and `deleted_at_unix IS NULL` there and in the complete-transaction quota sum. `complete_upload_intent` writes `file_id` and accepts `phase IN ('uploaded','pending')`. Add `FILE_DELIVERY_TENANT_SQL` (spec §12) to `ensure_schema` and fragment 4; add an `#[ignore]` PostgreSQL test that calls `ensure_schema` twice (fragment repeatability).

所有 `owner_usage_bytes` 调用点都要带 tenant：`routes.rs` 的两份 `enforce_quota`（`:129-149`、`:221` 调用）与 `reservation.rs:165`，以及 `pg_store.rs:610` 的覆盖实现。先传占位 tenant 让 crate 编译；Task 7 换成真实作用域。Remove `validate_upload` / `guess_content_type` and their exports (delete the `validates_extension_and_size` unit test); keep `sha256_hex`.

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
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`（把已有的 `input.tenant_scoped` 传入 `StorageHttpState`；**不要**再给 `RouteMountInput` 加字段）
- Test: `crates/modules/forge-module-storage/tests/{upload_intents,object_routes}.rs`
- Test support: `crates/modules/forge-module-storage/tests/support/mod.rs`

**Interfaces:**
- Consumes: Task 1 `presign_put`; Task 4 intent fields.
- Produces: `StorageHttpState { storage, audit, tenant_scoped: bool }`（host `RouteMountInput.tenant_scoped` 已存在，此处只接线）；`pub(crate) fn tenant_attr(user: &CurrentUser, tenant_scoped: bool) -> Result<Option<String>, WebError>`（有属性 → `Some`；缺失且 `tenant_scoped` → 403 `tenant_required`；缺失且 off → `None`）；`pub(crate) fn tenant_scope(user: &CurrentUser, tenant_scoped: bool) -> Result<Option<String>, WebError>`（`*` → `None`；否则 `tenant_attr(...)`）；`StorageState::reserve_upload(&self, owner: &str, tenant: &str, policy_key: &str, input: UploadIntentInput) -> Result<ReservedUpload, UploadReservationError>`；`ReservedUpload { intent_id, delivery: UploadDelivery, url, method, headers: BTreeMap<String,String>, object_key, expires_at_unix, policy_digest }`。
- HTTP: upload-url 响应 `{ intent_id, delivery, method, url, headers, key, expires_at }`。

- [ ] **Step 1: Write failing tests**

在 `upload_intents.rs` 内加 `PresignStore`（包装 `Arc<MemoryObjectStore>`，五个方法委托，`presign_put` 返回 `PresignedUpload { url: "https://cdn.example.com/bucket/key?X-Amz-Signature=x", method: "PUT", headers: {"content-type": "image/png"}, expires_at_unix }`），并让现有 `fx(direct_upload: bool)` 在 `true` 时注册它（该参数现在被忽略，正好作为开关）。不新增 `fixture_with`；会话字段是 `fx.alice` / `fx.bob`。

```rust
#[tokio::test]
async fn upload_url_returns_direct_when_backend_presigns() {
    let fx = fx(true).await;
    let body = body_json(call(&fx.router, "POST", "/admin/files/upload-url", &fx.alice, json!({
        "filename": "a.png", "content_type": "image/png", "expected_size": 7
    })).await).await;
    assert_eq!(body["delivery"], "direct");
    assert_eq!(body["method"], "PUT");
    assert_eq!(body["headers"]["content-type"], "image/png");
    assert!(!body["url"].as_str().unwrap().contains("/files/upload"));
}

#[tokio::test]
async fn proxy_put_rejects_direct_intent() {
    let fx = fx(true).await;
    let bytes = png_bytes(1, 1);
    let mut intent = sample_intent("direct-1", "alice");
    intent.delivery = UploadDelivery::Direct;
    intent.expected_size = bytes.len() as u64;
    fx.metadata.create_upload_intent(intent.clone()).await.unwrap();
    let token = forge_storage::sign_upload_token(
        b"test-upload-key",
        &intent.id,
        &intent.object_key,
        &intent.content_type,
        intent.expected_size,
        &intent.policy.digest().unwrap(),
        intent.expires_at_unix * 1000,
    );
    let response = call_raw(&fx.router, "PUT", &format!("/files/upload?token={token}"), "x", bytes, Some("image/png")).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn capabilities_report_proxy_without_presign_support() {
    let fx = fx(false).await;
    let body = body_json(call(&fx.router, "GET", "/admin/files/capabilities", &fx.alice, Value::Null).await).await;
    assert_eq!(body["upload_mode"], "api_proxy");
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-storage --test upload_intents upload_url_returns_direct_when_backend_presigns`
Expected: FAIL — extra/missing fields.

- [ ] **Step 3: Implement**

In `reserve_upload`: validate `expected_sha256` as 64 lowercase hex when present; use `ObjectKey::generate("uploads", &extension)`; pass `tenant` into `enforce_quota`; call `active.store.presign_put(&key, content_type, Duration::from_secs(policy.upload_intent_ttl_secs))`. `Ok` → persist `Delivery::Direct` with URL/method/headers/`expires_at`; **任何错误**（含 `Unsupported`）→ 签 HMAC token、persist `ApiProxy`，非 `Unsupported` 时 `tracing::warn!`。`create_upload_url` 解析 `tenant_attr(&user, state.tenant_scoped)?.unwrap_or_else(|| "default".into())` 并返回新 JSON。`local_upload_proxy` 拒绝 delivery ≠ `ApiProxy` 的 intent。`storage_capabilities` 按同一规则探测（任何错误 → `api_proxy` + warn）。Add `storage_app_with_tenant(auth, storage, audit, tenant_scoped)` in test support; `storage_app` delegates with `false`.

测试文件需补 imports：`serde_json::Value`、`http::StatusCode`、`forge_storage::sign_upload_token`、`forge_module_storage::UploadDelivery`、`support::call_raw`；`sample_intent` 在 Task 4 已加 `delivery` 字段。`StorageHttpState` 增加 `tenant_scoped` 后，support 里的构造与两个 `storage_app*` 都要同步。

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
    let fx = fixture(0).await;
    fx.metadata.create_upload_intent(intent("idem", "uploads/idem.txt", 5, forge_auth::unix_now() + 600)).await.unwrap();
    fx.objects.put(PutObject { key: ObjectKey::new("uploads/idem.txt").unwrap(), bytes: b"hello".to_vec().into(), content_type: "text/plain".into() }).await.unwrap();
    mark_uploaded(&fx, "idem").await;
    let path = "/admin/files/idem/complete";
    let first = body_json(call(&fx.router, "POST", path, &fx.session, Value::Null).await).await;
    let second = call(&fx.router, "POST", path, &fx.session, Value::Null).await;
    assert_eq!(second.status(), StatusCode::OK);
    assert_eq!(first["data"]["id"], body_json(second).await["data"]["id"]);
}

#[tokio::test]
async fn declared_sha256_mismatch_deletes_object() {
    let fx = fixture(0).await;
    let mut seeded = intent("sha", "uploads/sha.txt", 5, forge_auth::unix_now() + 600);
    seeded.expected_sha256 = Some("0".repeat(64));
    fx.metadata.create_upload_intent(seeded).await.unwrap();
    fx.objects.put(PutObject { key: ObjectKey::new("uploads/sha.txt").unwrap(), bytes: b"hello".to_vec().into(), content_type: "text/plain".into() }).await.unwrap();
    mark_uploaded(&fx, "sha").await;
    let response = call(&fx.router, "POST", "/admin/files/sha/complete", &fx.session, Value::Null).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(fx.objects.deletes.lock().unwrap().contains(&"uploads/sha.txt".into()));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-storage --test upload_failures repeated_complete_returns_the_same_record`
Expected: FAIL — second call returns 400.

- [ ] **Step 3: Implement**

In `complete_upload`: load intent; enforce owner; when `tenant_scope(&user, state.tenant_scoped)?` is `Some(tenant)`, require `intent.tenant_id == tenant`; if `phase == Completed`, load the `file_id` record, return 404 when it is missing or soft-deleted, return 200 with it when present, and return 409 when a legacy completed intent has no `file_id`; allow `Pending` (direct) and `Uploaded` (proxy); read `expected_sha256` from the intent (remove the query extractor); set `tenant_id` on `FileRecord` from the intent. In `PgFileStore::complete_upload_intent`, bind `file_id = record.id` in the intent update and accept both phases. When the transaction reports "not completed" (the concurrent-complete race), re-load the intent and return the existing record if it is now completed, otherwise propagate the error. Update/remove the `hash_mismatch_query_rejected` test in favour of the intent-based test, and migrate `upload_intents.rs:877 already_completed_intent_rejected`（现断言第二次 400）to assert 200 with the same `data.id`.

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
- [ ] Self-check before query/lifecycle work（全量执行授权下不阻塞）

### Task 7: Server-side listing, tenant scope, soft delete route

**Files:**
- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Test: `crates/modules/forge-module-storage/tests/object_routes.rs`
- Test: `crates/modules/forge-module-storage/tests/upload_failures.rs`

**Interfaces:**
- Consumes: Task 4 `FileListQuery`, `mark_deleted`.
- Produces: list/download/delete 的租户过滤（复用 Task 5 的 `tenant_scope` / `tenant_attr`）；`DELETE` 返回软删除。

- [ ] **Step 1: Write failing tests**

新增测试辅助：`record_in(tenant, id, key)`、`put_object(&objects, key, bytes, content_type)`。

```rust
#[tokio::test]
async fn access_all_does_not_cross_tenants() {
    // fixture 扩展：alice attrs tenant=a 且授予 storage.access.all；bob attrs tenant=b。
    let fx = fixture().await;
    fx.metadata.insert(record_in("tenant-a", "f-a", "uploads/f-a.png")).await.unwrap();
    fx.metadata.insert(record_in("tenant-b", "f-b", "uploads/f-b.png")).await.unwrap();
    let list = body_json(call(&fx.router, "GET", "/admin/files", &fx.session, Value::Null).await).await;
    assert_eq!(list["total"], 1);
    assert_eq!(list["data"][0]["id"], "f-a");
    let denied = call(&fx.router, "GET", "/admin/files/f-b/download", &fx.session, Value::Null).await;
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_is_soft_and_hides_the_file() {
    let fx = fixture().await;
    put_object(&fx.objects, "uploads/f1.png", b"payload", "image/png").await;
    fx.metadata.insert(record_in("default", "f1", "uploads/f1.png")).await.unwrap();
    let deleted = call(&fx.router, "DELETE", "/admin/files/f1", &fx.session, Value::Null).await;
    assert_eq!(deleted.status(), StatusCode::OK);
    let row = fx.metadata.get("f1".into()).await.unwrap().unwrap();
    assert!(row.deleted_at_unix.is_some());
    assert_eq!(fx.objects.delete_count(), 0, "soft delete must not touch the object");
    let download = call(&fx.router, "GET", "/admin/files/f1/download", &fx.session, Value::Null).await;
    assert_eq!(download.status(), StatusCode::NOT_FOUND);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-storage --test object_routes access_all_does_not_cross_tenants`
Expected: FAIL — tenant filter missing.

- [ ] **Step 3: Implement**

`tenant_scope(&user, state.tenant_scoped)` replaces the T5 placeholder in `list_files`: it drives `FileListQuery.tenant_id`, owner filter (`None` when `storage.access.all`), `q`, `limit`, `offset`; keep response shape. `can_access` becomes tenant check + (access.all | owner). `download_file` 404s on `deleted_at_unix.is_some()`. `delete_file` calls `mark_deleted(now)` instead of deleting bytes.

不修改 `AdminResourceSpec`（不把 `tenant_id` / `deleted_at_unix` 加进 `storage.files`）：那会改变 `/admin/meta` 的 `artifact_checksum`，触发前端 schema drift 并让所有写请求 409；这些字段只出现在文件 API 响应。

改写三条既有测试：`upload_failures.rs:265 delete_missing_object_still_removes_metadata_and_audits`（改为记录仍在、对象未删）、`object_routes.rs:349 delete_uses_recorded_backend_after_authz`（`delete_count()==0`，改断言 `deleted_at_unix`），以及新增的租户/软删除用例。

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
- Modify: `crates/modules/forge-module-storage/Cargo.toml`（`forge-jobs = { workspace = true }`）
- Create: `crates/modules/forge-module-storage/src/jobs.rs`
- Modify: `crates/modules/forge-module-storage/src/routes.rs`
- Modify: `crates/modules/forge-module-storage/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/jobs.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Test: `crates/modules/forge-module-storage/tests/upload_failures.rs`

**Interfaces:**
- Produces: `pub const REAP_INTENTS_JOB: &str = "storage.reap_upload_intents"`；`pub const PURGE_DELETED_JOB: &str = "storage.purge_deleted"`；`pub struct ReapUploadIntentsJob`、`pub struct PurgeDeletedFilesJob`（均实现 `JobHandler`，构造参数 `SharedStorage` + `SharedAudit`）；`pub(crate) struct ReaperReport { pub intents: usize, pub objects_deleted: usize, pub object_errors: usize }`；`pub(crate) async fn reap_expired_intents(state: &StorageState) -> Result<ReaperReport, String>`。

- [ ] **Step 1: Write failing tests**

新增测试辅助：`put_object` 复用上一处的 helper；`Fixture` 增加 `storage: SharedStorage` 字段。imports：`forge_jobs::{JobHandler, JobInvokeContext, JobPrincipal}`、`forge_kernel::context::{ExecutionContext, JobContext}`。

```rust
#[tokio::test]
async fn purge_job_removes_soft_deleted_objects_and_rows() {
    let fx = fixture(0).await; // Fixture 需新增 `storage: SharedStorage` 字段
    let id = "deleted-1";
    let key = ObjectKey::new("objects/deleted.png").unwrap();
    let mut record = sample_record(id, "objects/deleted.png");
    record.deleted_at_unix = Some(forge_auth::unix_now() - 8 * 24 * 3600);
    fx.metadata.insert(record).await.unwrap();
    fx.objects.put(PutObject { key: key.clone(), bytes: b"payload".to_vec().into(), content_type: "image/png".into() }).await.unwrap();
    let jc = JobContext {
        execution: ExecutionContext::new(),
        job_id: "1".into(),
        attempt: 1,
    };
    let principal = JobPrincipal::anonymous();
    let job = PurgeDeletedFilesJob::new(fx.storage.clone(), fx.audit.clone());
    job.invoke(JobInvokeContext {
        job: &jc,
        principal: &principal,
        payload: json!({"limit": 10}),
    })
    .await
    .unwrap();
    assert!(fx.objects.head(&key).await.is_err());
    assert!(fx.metadata.get(id.into()).await.unwrap().is_none());
}

#[tokio::test]
async fn reaper_job_purges_expired_intents() {
    let fx = fixture(0).await;
    fx.metadata.create_upload_intent(intent("exp", "uploads/exp.txt", 3, forge_auth::unix_now() - 10)).await.unwrap();
    fx.objects.put(PutObject { key: ObjectKey::new("uploads/exp.txt").unwrap(), bytes: b"abc".to_vec().into(), content_type: "text/plain".into() }).await.unwrap();
    let jc = JobContext { execution: ExecutionContext::new(), job_id: "1".into(), attempt: 1 };
    let principal = JobPrincipal::anonymous();
    ReapUploadIntentsJob::new(fx.storage.clone(), fx.audit.clone())
        .invoke(JobInvokeContext { job: &jc, principal: &principal, payload: json!({}) })
        .await
        .unwrap();
    assert!(fx.objects.head(&ObjectKey::new("uploads/exp.txt").unwrap()).await.is_err());
    assert!(fx.metadata.get_upload_intent("exp".into()).await.unwrap().is_none());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-storage --test upload_failures purge_job_removes_soft_deleted_objects_and_rows`
Expected: FAIL — job type missing.

- [ ] **Step 3: Implement**

在 `crates/modules/forge-module-storage/Cargo.toml` 增加 `forge-jobs = { workspace = true }`（`JobHandler` 来源；`forge-kernel` 已有，测试可用 `ExecutionContext`）。

Move the reaper body from `routes.rs` into `jobs.rs`; route keeps permission + audit; the job audits with `Some("system")`. `PurgeDeletedFilesJob` uses `list_deleted_before(now - 7d, limit)`, resolves each record's backend, deletes the object (NotFound ok), then `purge_file`; failures keep the row. Export job types and constants from `lib.rs`. Extend `wiring::jobs::build` with optional `storage: Option<(SharedStorage, SharedAudit)>`（或在返回前由 host push）：有值时 `handlers.entries.push` 两个 `JobHandlerEntry`，definition 用 `.permission("storage.delete")`（调度入队无 actor，worker 以 `*` 主体执行，不会被拒）。检测 job name 后，当 `role_plan.scheduler` 且 schedule id 不存在时 seed `storage.reap.intents.every-5-minutes` (`*/5 * * * *`) 与 `storage.trash.purge.daily` (`0 4 * * *`)。In `host.rs`，把 `wiring::storage::build` 挪到 `wiring::jobs::build` **之前**，把 `Some((storage.clone(), audit.clone()))` 传入 jobs（storage 仍继续用于后续 route mount）。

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
- [ ] Self-check before frontend work（全量执行授权下不阻塞）

### Task 10: Direct upload in the Admin UI

**Files:**
- Modify: `apps/forge-admin/web/src/modules/infra/storage/types.ts`
- Modify: `apps/forge-admin/web/src/modules/infra/integrations/model.ts`
- Create: `apps/forge-admin/web/src/modules/infra/storage/upload.ts`
- Modify: `apps/forge-admin/web/src/core/http/admin-api.ts`
- Modify: `apps/forge-admin/web/src/modules/ops/files/page.tsx`
- Modify: `apps/forge-admin/web/src/core/i18n/locales/zh/ops.ts`
- Modify: `apps/forge-admin/web/src/core/i18n/locales/en/ops.ts`
- Test: `apps/forge-admin/web/tests/pages/files-upload.test.tsx`
- Test: `apps/forge-admin/web/tests/admin/storage-upload.test.ts`

**Interfaces:**
- Consumes: Task 5 upload-url response.
- Produces:
  - `type UploadDelivery = "direct" | "api_proxy"`；`StorageCapabilities.upload_mode: UploadDelivery`
  - `resolveUploadTarget(baseUrl: string, upload: { delivery: string; url: string; method?: string; headers?: Record<string,string> }): { url: string; method: string; headers: Record<string,string> }`
  - `uploadWithProgress(target: { url: string; method: string; headers: Record<string,string> }, file: File, onProgress: (ratio: number) => void): { promise: Promise<void>; abort: () => void }`
  - `describeUploadFailure(delivery: string, failure: { status: number; aborted: boolean }): "files.uploadCancelled" | "files.uploadCorsHint" | "files.uploadFailed"`

- [ ] **Step 1: Write failing tests**

```ts
it("resolves direct uploads without the admin base", () => {
  expect(resolveUploadTarget("/api", { delivery: "direct", url: "https://cdn.example.com/k?x=1", method: "PUT", headers: { "content-type": "image/png" } }))
    .toEqual({ url: "https://cdn.example.com/k?x=1", method: "PUT", headers: { "content-type": "image/png" } });
});

it("maps network failures to the CORS hint for direct uploads", () => {
  expect(describeUploadFailure("direct", { status: 0, aborted: false })).toBe("files.uploadCorsHint");
  expect(describeUploadFailure("api_proxy", { status: 0, aborted: false })).toBe("files.uploadFailed");
  expect(describeUploadFailure("direct", { status: 403, aborted: false })).toBe("files.uploadFailed");
  expect(describeUploadFailure("direct", { status: 0, aborted: true })).toBe("files.uploadCancelled");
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

Update `files-upload.test.tsx`: remove `file_upload_rejects_unknown_delivery`；`file_upload_resolves_api_proxy_against_admin_base` 改为期望 `{ url: "/api/files/upload?token=abc", method: "PUT", headers: { "content-type": "image/png" } }`；assert direct resolution；mock `uploadWithProgress` resolving。

- [ ] **Step 2: Run to verify failure**

Run: `pnpm --dir apps/forge-admin/web test -- tests/pages/files-upload.test.tsx`
Expected: FAIL — direct now resolves / helper missing.

- [ ] **Step 3: Implement**

Update types and `resolveUploadTarget`（direct 返回绝对 URL，api_proxy 前缀 `client.baseUrl`，两者都透传 `headers`）。Add `modules/infra/storage/upload.ts` with XHR progress/abort（abort 时 reject `{ status: 0, aborted: true }`）and `describeUploadFailure`. Update `adminApi.createUploadUrl` response type (`delivery`, `method`, `headers`) and drop the `expectedSha256` argument from `completeUpload`. In `modules/ops/files/page.tsx`, replace `fetch` with `uploadWithProgress`, track `progress`/`abortRef`, render a progress bar and cancel button, map errors through `describeUploadFailure`. Add nested i18n keys under `files` in `locales/{zh,en}/ops.ts`：`uploadCorsHint`、`uploadFailed`、`uploadProgress`、`cancelUpload`、`uploadCancelled`（页面仍用 `t("files.uploadCorsHint")`）。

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
- [ ] Manual check (optional / post-merge): S3 provider with direct upload on, upload a 15 MiB PNG through the UI; local provider falls back to proxy
- [ ] Manual check (optional / post-merge): delete a file, confirm it disappears, reaper/purge paths audited
- [ ] Ready for finishing-a-development-branch / PR decision
