> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Spec: 文件存储直传与生命周期重构

**Status:** Draft for written-spec approval
**Date:** 2026-12-10
**Owner:** Forge storage
**Scope:** 上传交付方式（直传 / 代理）、完成校验与幂等、元数据查询与租户作用域、下载体验、软删除与对象回收

## 1. 背景

当前文件存储的分层是清楚的：`forge-contracts::storage` 只有端口与 DTO，
`forge-storage` 提供 OpenDAL 适配、backend registry 和 HMAC 上传 token，
`forge-storage-s3` 提供 S3/OSS 兼容适配，`forge-module-storage` 管元数据、上传策略、
内容检测与 HTTP，provider 配置归 `forge.module.integrations`。

元数据、策略与内容校验这部分质量是资产：服务端生成 object key、intent 绑定不可变
策略快照、只信真实字节、后端身份随记录持久化。问题集中在三处：

1. **字节路径**：所有上传字节都经过 Admin API，而 API 上有 30 秒全局超时。
2. **规模化查询**：列表接口全表加载后在内存分页。
3. **生命周期**：删除不是原子的两阶段操作，孤儿对象只靠手动 reaper 清理。

第 1 点就是"直传缺失"。这是上一轮的有意取舍（浏览器无需 CORS），在单机小文件场景
成立；但在 S3 场景与更大文件上，代价已经反转。

## 2. 目标

1. S3/OSS 兼容后端支持浏览器预签名直传；本地后端继续走 API 代理。
2. 完成（complete）仍然是唯一的权威校验点，直传不降低校验强度。
3. 上传意图持久化完整性声明；complete 幂等，可安全重试。
4. 文件列表、搜索、分页在数据库完成；文件记录带租户作用域。
5. 下载支持 Range、ETag/304、RFC 5987 文件名。
6. 删除改为软删除 + 定时回收；intent 清理作业化。
7. 不引入第二套上传协议、第二套缓存或第二套对象存储实现。

## 3. 非目标

- 不实现 S3 multipart 或 tus 断点续传。契约与 intent 状态机为后续扩展留位，但本期不做。
- 不实现按内容哈希去重/秒传。跨租户去重会泄露"文件是否存在"，租户内去重也需要引用计数，
  两者都不在本期收益内。
- 不实现缩略图、图片变换或在线预览。
- 不实现病毒扫描、DLP、文档语义解包。MIME/格式有效不等于内容安全。
- 不实现跨后端对象迁移。历史记录继续按 backend identity 读取。
- 不新增 Prometheus 存储计数器。本期用结构化 tracing 字段（delivery、bytes、outcome）
  记录；指标埋点需要额外 host 接线，单独排期。

## 4. 决策（已定）

| # | 决策 | 结论 | 理由 |
|---|------|------|------|
| D1 | 本轮范围 | 核心重构（审查中的路线 B） | 只修直传会让列表全表加载、删除不原子、租户越权继续带病 |
| D2 | 直传签名方式 | OpenDAL `presign_write_options` 预签名 PUT | 不手写 SigV4；S3 服务已声明 `presign_write: true`；`content_type` 进签名 |
| D3 | 大文件/续传 | 本期不做 | 默认 20 MiB 上限下单次 PUT 足够；没有 >100 MB 续传的真实需求 |
| D4 | 租户作用域 | 文件与 intent 带 `tenant_id`；required 模式缺属性 fail closed | 文件路由完全没有租户条件（`routes.rs:44`、`:177`），`storage.access.all` 会跨租户；免租户白名单只影响 AdminResource provider 行，不覆盖自定义文件路由 |
| D5 | 删除语义 | 软删除 7 天后由作业回收对象与记录 | 误删可恢复；对象回收与记录删除解耦 |
| D6 | 直传 TTL | 等于策略的 `upload_intent_ttl_secs`（默认 900 秒） | 与 intent 生命周期一致，不额外引入配置 |
| D7 | 本地后端 | 始终 `api_proxy`，通过端口能力自动回退 | 本地 FS 没有预签名，回退不是特例而是能力探测结果 |

假设（若与你预期不符，实施前指出）：

- 超级权限 `*` 不受租户过滤，可跨租户运维；`storage.access.all` 只在租户内放大可见范围。
- 租户模式 `required` 且 principal 缺 `tenant` 属性时，storage 返回 403（与
  `docs/ops/MULTI-TENANCY.md` 一致）；`off` 模式不做租户过滤。
- 直传默认关闭，由 provider 的 `direct_upload` 显式开启：升级后桶 CORS 尚未配置时，
  默认开启会让所有上传失败；关闭时能力探测返回 `api_proxy`，行为与现在一致。
- 软删除保留期是部署常量 7 天，不进入上传策略。

## 5. 当前证据

- 交付方式写死：`upload_mode` 返回常量 `api_proxy`（`crates/modules/forge-module-storage/src/routes.rs:249`），
  前端类型同样写死（`apps/forge-admin/web/src/admin/modules/storage/types.ts:99`），
  `resolveUploadTarget` 对 `direct` 直接抛错（`apps/forge-admin/web/src/admin/modules/integrations/model.ts:103`）。
- 代理上传受 30 秒全局超时约束：handler 在请求内消费完整个 body
  （`crates/modules/forge-module-storage/src/routes.rs:504`，`apps/forge-admin/server/src/wiring/http.rs:205`）。
- `expected_sha256` 未写入 intent，complete 从 query 读取
  （`crates/modules/forge-module-storage/src/store.rs:50`，`routes.rs:377`）。
- complete 非幂等：已完成 intent 再提交返回 400（`routes.rs:314`）。
- `FileStore::list()` 无过滤参数（`store.rs:73`），列表在内存分页（`routes.rs:177`）。
- 删除先删对象再删记录，无软删除（`routes.rs:596`）。
- `storage.` 在默认免租户白名单（`apps/forge-admin/server/src/config.rs:560`）。该白名单只影响
  AdminResource provider 的行过滤；文件路由本身没有租户条件，`can_access` 只看 owner 或
  `storage.access.all`（`routes.rs:44`、`:177`）。
- 下载无 Range/ETag，文件名只做 ASCII 降级（`routes.rs:528`、`routes.rs:696`）。
- reaper 只有手动路由（`routes.rs:760`）；平台已有 `JobHandler` + `ScheduleSpec`，
  task/payment/messaging 都已作业化。

## 6. 领域模型

### 6.1 交付方式

```text
UploadDelivery
  api_proxy  // 服务端代理，token 授权
  direct     // 浏览器直传对象存储，预签名 URL 授权
```

交付方式在创建 intent 时由服务端决定，写入 intent 并随响应返回；客户端不能选择
更宽松的方式。

### 6.2 上传意图

在现有字段上增加：

```text
expected_sha256: Option<String>  // 64 位小写十六进制；服务端持久化并在 complete 校验
tenant_id: String                // 默认 "default"
delivery: UploadDelivery
file_id: Option<String>          // 完成时写入，用于幂等返回
```

规则：

- `expected_sha256` 由创建请求声明；非法格式在创建时拒绝，不进入 intent。
- complete 只从 intent 读取该值，不再接受 query 参数。
- direct intent 的 phase 允许 `pending` 或 `uploaded`；proxy intent 仍必须经过
  `uploading → uploaded`。
- 已完成 intent 再次 complete 返回既有文件记录（200），不返回 400。

### 6.3 文件记录

增加：

```text
tenant_id: String
deleted_at_unix: Option<u64>
```

`content_type`、`format`、`sha256` 仍由服务端检测结果写入；`sha256` 同时作为下载 ETag。

### 6.4 租户作用域

- 租户来源是会话 principal 属性 `tenant`：
  - `required` 且属性缺失 → 403（fail closed）；不猜 `default`；
  - `off` 且属性缺失 → 不做租户过滤（单租户语义），新记录 `tenant_id` 写 `default`。
- 列表、下载、删除只返回当前租户的记录；`*` 权限绕过该过滤。
- `storage.access.all` 只在当前租户内扩大可见范围（看到同租户他人的文件）。
- 上传策略（`upload_boundary` / `upload_policies`）保持部署级全局，不按租户复制。

### 6.5 软删除

- 删除接口写 `deleted_at_unix` 并审计，不立即删对象。
- 列表、下载、complete 幂等返回都排除已删除记录。
- 回收作业删除 `deleted_at_unix < now - 7d` 的记录对应对象，再删记录；
  对象删除失败时保留记录并在下次重试。

## 7. 端口契约变更

### 7.1 ObjectStore

新增两个带默认实现的方法，默认返回 `Unsupported("presign_put")` /
`Unsupported("open_range")`；未覆写的适配器保持 fail closed：

```rust
pub struct PresignedUpload {
    pub url: String,
    pub method: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at_unix: u64,
}

fn presign_put<'a>(
    &'a self,
    key: &'a ObjectKey,
    content_type: &'a str,
    expires: Duration,
) -> ObjectStoreFuture<'a, PresignedUpload>;

fn open_range<'a>(
    &'a self,
    key: &'a ObjectKey,
    start: u64,
    end_inclusive: u64,
) -> ObjectStoreFuture<'a, ObjectRead>;
```

实现位置：

- `OpendalObjectStore`：`presign_write_options` 绑定 `content_type`；
  `reader(key)` 后 `into_bytes_stream(start..=end)` 返回范围流（不额外使用 `reader_with().range()`，
  避免 reader 自身范围与流范围叠加）。
- `S3ObjectStore`：委托给 inner；`direct_upload = false` 时 inner 不提供预签名。
- `LocalObjectStore`：只实现 `open_range` 委托；`presign_put` 用默认实现。
- `MemoryObjectStore`：实现 `open_range` 切片；`presign_put` 用默认实现。

### 7.2 FileStore

```rust
pub struct FileListQuery {
    pub tenant_id: Option<String>,   // None = 不过滤（超级权限）
    pub owner_id: Option<String>,    // None = 不过滤（access.all）
    pub search: Option<String>,
    pub limit: u64,
    pub offset: u64,
}

pub struct FilePage {
    pub rows: Vec<FileRecord>,
    pub total: u64,
}

trait FileStore {
    fn list(&self, query: FileListQuery) -> FileFuture<'_, FilePage>;
    fn owner_usage_bytes(&self, tenant_id: String, owner_id: String) -> FileFuture<'_, u64>;
    fn mark_deleted(&self, id: String, deleted_at_unix: u64) -> FileFuture<'_, ()>;
    fn list_deleted_before(&self, before_unix: u64, limit: u64) -> FileFuture<'_, Vec<FileRecord>>;
    fn purge_file(&self, id: String) -> FileFuture<'_, ()>;
}
```

`complete_upload_intent` 的事务同时写入 `file_id`、接受 `pending|uploaded` phase，
配额统计按 `(tenant_id, uploaded_by)` 且排除 `deleted_at_unix IS NOT NULL`。

行映射不改用更长的 tuple：sqlx 0.8 的 tuple `FromRow` 上限 16 元，本 crate 也未启用 `derive`。
`PgFileStore` 用 `sqlx::Row` 按列名 `try_get` 构造 `FileRecord` / `FileUploadIntent`。

## 8. 上传链路

### 8.1 创建 intent

1. 解析全局边界与绑定策略，生成 `EffectiveUploadPolicy` 快照。
2. 校验文件名扩展名、声明 MIME、`expected_size` 与 `expected_sha256` 格式。
3. 校验 owner 在当前租户内的配额余量。
4. 解析 active backend：
   - `presign_put` 成功 → `direct`，URL 来自预签名，`expires_at = now + TTL`；
   - 返回 `Unsupported` → `api_proxy`，签发只绑定该 intent 的 HMAC token；
   - 其它错误 → `api_proxy` 并记录 warning（与 capabilities 一致；credential/网络故障会在
     代理写入时继续暴露，不让 UI 认为 direct 可用却创建 intent 500）。
5. 持久化 intent（含 delivery、tenant、expected_sha256），返回 delivery 与上传目标。

### 8.2 direct 上传

- 浏览器 `PUT` 到预签名 URL，必须携带服务端返回的 `content-type` 头。
- 请求不携带 Admin 凭据；预签名 URL 本身就是限时能力。
- 不签名 `if_not_exists`：object key 由 UUID 生成，重复写只会覆盖同一个未完成 intent
  的对象，兼容性优先。
- 桶必须配置 CORS：允许 Admin 源、`PUT`、`content-type` 头；文档给出 S3/MinIO 示例。
- provider 字段：`public_endpoint`（浏览器可达的 S3 端点，可选）、`direct_upload`
  （开关，默认关）。预签名使用独立 operator，host 已在签名内，不能事后改写。

### 8.3 proxy 上传

保持现状：token 校验 → 与 intent 比对 → claim + lease → 流式写对象 → 标记 uploaded。
额外要求 `intent.delivery == api_proxy`，否则 400。

### 8.4 complete

固定顺序：

1. 校验 intent 存在、owner、租户、过期时间。
2. 若已完成：`file_id` 存在则返回记录（幂等）；记录已软删 → 404；legacy 行无
   `file_id` → 409。
3. 校验 phase ∈ {`pending`（direct）, `uploaded`（proxy）}。
4. HEAD：对象存在、大小严格等于 `expected_size`、content-type 等于规范值；
   不满足则 best-effort 删除对象并拒绝。
5. 回读对象做 SHA-256、真实格式、图片/容器检测（现有逻辑）。
6. 若 intent 声明了 `expected_sha256`，与之比对。
7. 事务内再次校验配额，写入记录（tenant）与 `file_id`，完成 intent。
8. 审计。

任何一步失败都 best-effort 删除对象，不产生可下载记录。

### 8.5 能力探测

`GET /admin/files/capabilities` 对当前 active backend 调用一次
`presign_put("forge/probe", "application/octet-stream", 60s)`：

- 成功 → `upload_mode = "direct"`；
- `Unsupported` → `"api_proxy"`；
- 其它错误 → `"api_proxy"`，并记录 tracing 警告。

## 9. 下载链路

- 授权与作用域检查不变（租户 + owner/access.all）。
- 已删除记录返回 404。
- 响应头：`Content-Type`、`Content-Length`、`Content-Disposition`、`nosniff`、
  `Accept-Ranges: bytes`、`ETag: "<sha256>"`、`Cache-Control: private, max-age=0`。
- `If-None-Match` 命中 ETag 返回 304，不打开对象。
- `Range: bytes=start-end` / `bytes=start-`：返回 206、`Content-Range`；
  起点越界返回 416 与 `Content-Range: bytes */size`；只支持单区间。
- `Content-Disposition` 使用 ASCII 回退 + `filename*=UTF-8''<percent-encoded>`，
  消除 CR/LF、引号与中文降级问题。

## 10. 列表与租户

- `GET /admin/files` 接受 `q`、`page`、`page_size`，下推为 SQL 过滤 + `LIMIT/OFFSET`。
- 搜索匹配 `name ILIKE`，通配符 `%`/`_` 在服务端转义。
- 排序固定 `created_at_unix DESC, id ASC`。
- `total` 为过滤后的计数，`usage_bytes` 为当前租户 + owner 的未删除字节数。
- 内存实现提供相同语义，供测试与样例使用。

## 11. 生命周期与作业

| 作业 | 名称 | 计划 | 行为 |
|------|------|------|------|
| intent 清理 | `storage.reap_upload_intents` | 每 5 分钟 | 复用现有 reaper 逻辑，删除过期 intent 与其对象 |
| 软删除回收 | `storage.purge_deleted` | 每天 04:00 | 删除 7 天前软删除记录的对象与记录 |

- 两个作业由 host 在 `wiring::jobs` 注册，模块导出 handler 类型；
  调度只在 `role_plan.scheduler` 时 seed，且按 schedule id 幂等。
- 作业审计使用系统主体 `system`。
- 手动 `POST /admin/files/reaper` 保留，复用同一函数。

## 12. 持久化与迁移

新增 Storage Module migration fragment 版本 4（追加，不修改 1–3）：

```sql
ALTER TABLE forge_files ADD COLUMN IF NOT EXISTS tenant_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE forge_files ADD COLUMN IF NOT EXISTS deleted_at_unix BIGINT;
CREATE INDEX IF NOT EXISTS forge_files_tenant_created_idx
    ON forge_files (tenant_id, created_at_unix DESC)
    WHERE deleted_at_unix IS NULL;
CREATE INDEX IF NOT EXISTS forge_files_owner_created_idx
    ON forge_files (uploaded_by, created_at_unix DESC)
    WHERE deleted_at_unix IS NULL;
ALTER TABLE forge_file_upload_intents ADD COLUMN IF NOT EXISTS expected_sha256 TEXT;
ALTER TABLE forge_file_upload_intents ADD COLUMN IF NOT EXISTS tenant_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE forge_file_upload_intents ADD COLUMN IF NOT EXISTS delivery TEXT NOT NULL DEFAULT 'api_proxy';
ALTER TABLE forge_file_upload_intents ADD COLUMN IF NOT EXISTS file_id TEXT;
CREATE INDEX IF NOT EXISTS forge_file_upload_intents_tenant_idx
    ON forge_file_upload_intents (tenant_id, expires_at_unix);
```

生产由 fragment 4 执行；`PgFileStore::ensure_schema` 同步执行该 SQL，仅用于保证测试库与
新鲜数据库同形（该函数除测试外无调用点）。历史行由 `DEFAULT 'default'` 回填，不需要修复脚本。

## 13. HTTP API 变更

| 端点 | 变化 |
|------|------|
| `POST /admin/files/upload-url` | 响应新增 `delivery`、`method`；`headers` 为必需上传头；移除响应中的 `expected_sha256` |
| `PUT /files/upload` | 仅接受 `delivery=api_proxy` 的 intent |
| `POST /admin/files/{id}/complete` | 幂等；不接受 `expected_sha256` query；direct intent 可处于 `pending` |
| `GET /admin/files` | 服务端分页/搜索；租户过滤 |
| `GET /admin/files/{id}/download` | Range/304/416；RFC 5987 文件名；软删除 404 |
| `DELETE /admin/files/{id}` | 软删除 |
| `GET /admin/files/capabilities` | `upload_mode` 由能力探测决定 |

不改 `AdminResourceSpec`：`tenant_id`、`deleted_at_unix` 只出现在文件 API 响应里。增加资源字段会
改变 `/admin/meta` 的 `artifact_checksum`，触发前端 schema drift guard 并让所有写请求 409。

## 14. 前端

- `StorageCapabilities.upload_mode` 改为 `"direct" | "api_proxy"`。
- `resolveUploadTarget` 返回 `{ url, method, headers }`：`direct` 原样使用绝对 URL，
  `api_proxy` 拼接 Admin base。
- 上传改用 XHR helper 以提供进度与取消；失败时映射可操作错误：
  - 用户取消 → 提示已取消，不套用 CORS 文案；
  - `0`/网络错误且 delivery 为 direct、非取消 → 提示检查桶 CORS 或关闭直传；
  - 非 2xx 展示状态码与服务端错误文本。
- 上传弹窗展示进度条与取消按钮；取消后不调用 complete。
- 文件行显示上传方式不新增列；capabilities 用于提示（direct/proxy）。
- 查询 key 不新增；上传成功后失效 `storage.files` 查询。

## 15. 配置与文档

- Provider 新增字段：`public_endpoint`（可选 URL）、`direct_upload`（开关，默认 false）。
- 环境变量不新增；软删除保留期是常量。
- 文档更新：`docs/CONFIGURATION.md`（CORS 与直传）、`docs/STABILITY.md`（上传交付方式）、
  `docs/UPGRADING.md`（破坏性变更）、`docs/USER-GUIDE.md`、`docs/TROUBLESHOOTING.md`。
- CORS 示例（S3）：

```json
[{
  "AllowedOrigins": ["https://admin.example.com"],
  "AllowedMethods": ["PUT"],
  "AllowedHeaders": ["content-type"],
  "ExposeHeaders": ["ETag"],
  "MaxAgeSeconds": 3000
}]
```

## 16. 安全与威胁模型

必须防御：

- 客户端选择 object key 或更宽松的交付方式；
- 预签名 URL 被复用写入错误类型/超大对象；
- 跨租户通过列表或下载读取文件；
- 中文/换行文件名造成响应头注入；
- Range 请求造成整数溢出或越界读取；
- 软删除记录通过幂等 complete 重新暴露。

接受并限制（不能完全防御）：

- 预签名 URL 泄露后在 TTL 内替换未完成 intent 的字节：用短 TTL、单次 complete 与可选的
  `expected_sha256` 收窄；客户端未声明哈希时无法完全阻止，这是预签名 PUT 的固有代价。

不承诺：

- 预签名 PUT 在上传前强制 Content-Length；大小与类型由 complete 权威校验，
  超限对象 best-effort 删除。需要上传前硬限制时再引入 POST policy。
- 对允许格式做病毒扫描或语义安全判定。
- 对象存储侧的生命周期规则；部署方应配置 7 天清理 `uploads/` 前缀的兜底规则。

## 17. 测试

### 17.1 端口与适配器

- memory：`presign_put` 返回 Unsupported；`open_range` 返回正确切片。
- OpenDAL FS：`open_range` 读取正确字节。
- S3：预签名 URL 含签名参数、`method=PUT`、`content-type` 头；`direct_upload=false`
  返回 Unsupported；`public_endpoint` 改变签名 host。

### 17.2 领域与持久化

- intent 往返保留 delivery/tenant/expected_sha256/file_id。
- 列表按租户、owner、搜索过滤并返回正确 total。
- 软删除后列表与下载不可见。
- 配额统计排除已删除记录。
- migration fragment 4 在空库与既有库上均可重复执行。

### 17.3 上传

- 支持预签名的后端返回 `direct`；不支持时返回 `api_proxy`。
- direct intent 不能走代理 PUT。
- 重复 complete 返回同一记录。
- `expected_sha256` 不匹配删除对象且不建记录。
- 直接写入对象后 complete 成功（模拟直传）。
- 其它租户不能 complete 或读取。

### 17.4 下载与生命周期

- Range 返回 206 与正确切片；越界 416。
- `If-None-Match` 返回 304。
- 中文文件名下载头包含正确的 `filename*`。
- reaper 作业清理过期 intent；purge 作业回收 7 天前软删除记录。

### 17.5 前端

- `resolveUploadTarget` 支持 direct 与 api_proxy。
- 直传网络错误展示 CORS 提示。
- 上传进度与取消路径有测试。

### 17.6 工程门禁

```powershell
cargo test -p forge-storage -p forge-storage-s3 -p forge-module-storage
cargo test -p forge-admin-server
cargo check -p forge-admin-server
pnpm --dir apps/forge-admin/web lint
pnpm --dir apps/forge-admin/web typecheck
pnpm --dir apps/forge-admin/web test
pnpm --dir apps/forge-admin/web build
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
```

## 18. 验收标准

- S3 provider 开启直传时，浏览器直接把字节写到对象存储；本地 provider 仍走代理。
- 关闭直传后无需重启即回退为代理。
- complete 是唯一权威校验点；直传与代理走同一校验与配额路径。
- 网络重试 complete 不产生重复记录，也不返回误导性失败。
- 文件列表在数据库分页；租户之间互不可见；`access.all` 仅在租户内放大。
- 删除后列表与下载不可见，7 天后对象被回收。
- 下载支持 Range、304、中文文件名。
- 过期 intent 由定时作业清理，不再依赖人工点击。
- 上述门禁全部通过。

## 19. 实施边界

允许：

- 扩展 `ObjectStore` 与 `FileStore` 端口，新增默认方法；
- 重构 storage Module 的 intent/record 模型、路由与持久化；
- 新增 migration fragment 版本 4 与 Pg/Memory 存储实现；
- 新增 storage 作业 handler 并在 host 接线；
- 修改前端上传路径与 provider 字段；
- 删除 `validate_upload` / `guess_content_type` 这类重复辅助函数。

禁止：

- 手写 SigV4 或其它存储签名算法；
- 在浏览器提交 `policy_key`、object key 或交付方式；
- 用 `api_proxy` 之外的第二套上传协议（本期）；
- 在客户端把"格式有效"展示为"内容安全"；
- 在模块外另建文件元数据或策略实现；
- 修改已应用的 migration fragment 1–3。
