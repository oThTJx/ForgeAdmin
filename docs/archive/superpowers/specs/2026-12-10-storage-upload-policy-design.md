> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Spec: 文件配置与上传策略

**Status:** Draft for written-spec approval  
**Date:** 2026-12-10  
**Owner:** Forge storage / integrations  
**Scope:** 全局上传边界、命名上传策略、文件真实性校验、Admin 配置面与上传链路

## 1. 目标

文件配置必须覆盖两个独立问题：

1. 文件存在哪里：本地磁盘、S3 或 OSS 兼容存储。
2. 什么文件可以上传：大小、格式、图片尺寸、像素数和用途限制。

当前实现把两个问题混在 provider 配置、环境变量和扩展名字符串中。
前端还固定提示 20 MB，而后端默认上限为 10 MiB。本次重构建立：

- 一个持久化、带 revision 的全局上传硬边界；
- 一组可创建、编辑、停用的命名上传策略；
- 一个由服务端决定用途、客户端不能越权选择的策略绑定方式；
- 一套基于真实字节、实际格式和图片元数据的权威校验；
- 一个统一的 Admin 配置面与动态文件上传提示。

项目仍处于开发阶段。删除旧环境变量和旧扩展名规则，不提供兼容读取、
双写或静默回退。

## 2. 非目标

- 不实现在线对象迁移。切换存储后端后的历史对象仍按文件记录的 backend
  identity 读取。
- 不实现病毒扫描、DLP、图片内容审核或压缩包深层内容扫描。
- 不把任意 MIME、扩展名或格式描述脚本开放给管理员自由输入。
- 不增加第二套文件上传协议、第二套前端缓存或独立对象存储实现。
- 不把上传策略放进本地或 S3 的 provider JSON。
- 不为已删除的环境变量、请求字段或旧扩展名配置提供兼容别名。

## 3. 当前证据

- `StorageConfig` 只包含大小、扩展名、intent TTL 和 owner quota。
- `validate_upload` 只检查文件名扩展名和声明大小。
- 浏览器提交的 `content_type` 被直接写入 intent，完成上传时仅与对象存储
  metadata 比较，没有识别真实文件内容。
- 图片没有宽、高、像素数或解码安全限制。
- `apps/forge-admin/web/src/pages/files.tsx` 固定使用 `accept="*"`，文案固定
  为 20 MB。
- provider 配置由 integrations vault 管理，上传策略没有持久化模型。
- 文件页和上传 intent 都没有记录实际格式、策略 key、策略 revision 或图片
  元数据。

## 4. 方案比较

### 方案 A：扩展 provider config

把 `max_bytes`、扩展名和图片限制写入 `local` / `s3` provider JSON。

不采用。切换 provider 会重复配置，同名文件在不同 provider 下产生不同业务
规则，且上传策略会被误当成基础设施连接参数。

### 方案 B：只扩展环境变量

保留环境变量权威，增加全局格式和图片限制。

不采用。Admin 无法可靠配置，无法按用途分类，多实例变更需要重启，也不能给
上传 intent 留下可审计的策略快照。

### 方案 C：Storage Module 内的上传策略聚合

在 `forge.module.storage` 内建立全局边界、命名上传策略、策略解析器和内容
校验器；provider 仍由 `forge.module.integrations` 管理。

采用。它保持 provider 可替换，策略与业务语义独立，并能通过数据库事务、
revision 和审计保证配置一致性。

## 5. 领域模型

### 5.1 存储后端

`forge.module.integrations` 继续拥有 provider 配置和 secret vault。文件字节的
位置、backend fingerprint、provider 切换与本地默认值语义不变。

上传策略不读取 provider 类型。本地和 S3 使用完全相同的策略与校验链路。

### 5.2 全局上传边界

系统中只有一个 `UploadBoundary` 单例：

```text
UploadBoundary
  revision
  max_file_bytes
  allowed_formats
  max_image_width
  max_image_height
  max_image_pixels
  quota_bytes_per_owner
  upload_intent_ttl_secs
```

语义：

- `revision` 每次成功修改递增，用于乐观并发控制和上传意图快照。
- `max_file_bytes > 0`。
- `allowed_formats` 是封闭格式目录的子集，不能为空。
- 图片限制适用于所有属于 image kind 的允许格式。
- 图片最大宽、高和总像素必须大于零；用途策略的最小宽高不得大于最终最大
  宽高。
- `quota_bytes_per_owner = 0` 表示不限制。
- `upload_intent_ttl_secs > 0`。
- 全局边界不能被禁用或删除。
- 修改后若使任何已启用命名策略越界，整次更新失败并返回冲突策略列表；
  不静默裁剪、禁用或改写用途策略。

### 5.3 命名上传策略

每个 `UploadPolicy` 表示一个明确用途：

```text
UploadPolicy
  key
  name
  description
  enabled
  built_in
  revision
  max_file_bytes_override?
  allowed_formats_override?
  min_image_width_override?
  min_image_height_override?
  max_image_width_override?
  max_image_height_override?
  max_image_pixels_override?
  updated_at_unix
  updated_by
```

规则：

- `key` 是稳定机器标识，匹配 `[a-z][a-z0-9._-]{0,63}`，创建后不可修改。
- 显示名称和说明可本地化；默认至少提供中文和英文。
- 空 override 表示继承全局。
- 允许格式 override 必须是非空子集。
- 所有图片 override 只能收紧全局边界。
- 图片最小值、最大值和总像素组合必须在保存时统一校验，不能等到上传时才
  发现不可能满足。
- `default` 是普通文件上传的保留策略，不能停用或删除。
- 其他内置策略可以编辑和停用，但不能删除。
- 自定义策略可以创建、编辑和停用；停用代替物理删除，保留审计引用。
- 已停用策略不能创建新的上传 intent，但已有 intent 按快照完成。

初始内置策略：

| key | 用途 | 初始收紧规则 |
|-----|------|--------------|
| `default` | 普通文件库 | 全部继承全局 |
| `image` | 普通图片 | 只允许 JPEG、PNG、WebP、GIF；最大 8192×8192、32 MP |
| `avatar` | 头像 | 只允许 JPEG、PNG、WebP；最多 2 MiB；64×64 至 2048×2048、4 MP |
| `document` | 办公文档 | 只允许 PDF、TXT、CSV、JSON、DOCX、XLSX、PPTX |

这些值只是可编辑的初始 seed，不是代码中的第二套硬编码规则。

全局边界初始 seed：

- 单文件最大 20 MiB；
- 允许全部第一阶段格式；
- 图片最大 8192×8192、32 MP；
- owner quota 为 0（不限制）；
- intent TTL 为 900 秒。

### 5.4 有效策略

解析结果是一个完整、可序列化的 `EffectiveUploadPolicy`：

```text
max_file_bytes = min(boundary.max_file_bytes, policy.max_file_bytes_override)
allowed_formats = boundary.allowed_formats ∩ policy.allowed_formats_override
max_image_width = min(boundary.max_image_width, policy.max_image_width_override)
max_image_height = min(boundary.max_image_height, policy.max_image_height_override)
max_image_pixels = min(boundary.max_image_pixels, policy.max_image_pixels_override)
```

`min_image_width` / `min_image_height` 没有全局下限，只用于用途策略进一步要求
图片质量。

解析器必须在保存策略和创建上传 intent 时共用。禁止 Admin API 与上传 API
分别实现一套合并规则。

### 5.5 用途绑定

业务用途的策略 key 由服务端上传入口决定：

- 通用 Admin 文件库绑定 `default`。
- 头像等业务上传入口在服务端绑定 `avatar`、`document` 或管理员定义的稳定
  key。
- 浏览器可以选择文件，但不能在通用上传请求里提交任意策略 key 来获得更宽松
  的业务限制。

新增用途需要服务端接线；新增限制组合不需要修改上传链路。这样可扩展性和
服务端权威边界同时成立。

Storage Module 暴露的内部 intent 创建函数接收已经解析的服务端策略绑定，
不接受来自浏览器的裸 `policy_key`。通用文件库路由只解析 `default`。绑定
指向不存在或已停用的策略时 fail closed，不回退到 `default` 或全局最大值。
通用 HTTP DTO 使用 `deny_unknown_fields`；请求中出现 `policy_key` 等未知字段
时直接返回 400。

实现应提供一个 typed internal upload reservation API，供其他服务端上传入口
以常量或受控配置绑定策略 key。通用 HTTP request 不包含 policy key；业务
入口由服务端代码选择绑定，然后调用同一 reservation 函数。

## 6. 格式目录

Storage Module 拥有一个封闭、类型化的 `FileFormat` 目录。Admin 只选择格式，
不直接维护扩展名、MIME 和检测器之间的映射。

每个格式描述至少包含：

```text
FileFormat
  id
  localized_name
  kind: image | document | archive | text
  canonical_content_type
  extensions
  detector
  image_inspection: yes | no
```

第一阶段目录：

| kind | formats |
|------|---------|
| image | JPEG、PNG、WebP、GIF |
| document | PDF、TXT、CSV、JSON、DOCX、XLSX、PPTX |
| archive | ZIP |

安全默认：

- 不接受可执行文件、脚本、HTML、JavaScript、SVG、宏启用 Office 文档。
- 不采用“任意扩展名 + MIME 字符串”的自定义格式。
- 新格式必须有真实检测和测试夹具，不能只增加扩展名。
- 文件格式和图片格式共用同一个允许格式集合，避免两个 allowlist 冲突。
- 归档文件不自动展开；下载始终以 attachment 和 `nosniff` 提供给浏览器。

格式检测优先使用成熟 crate；若现有 Rust SDK 只提供 MIME 猜测而不提供所需
结构校验，则在 Storage Module 内实现窄而可测试的格式检测器。不得手写加密、
签名或图片解码算法。

文本格式必须通过有界内容校验：

- JSON 通过受深度限制的 JSON parser；
- CSV 校验 UTF-8 和基础行列结构；
- TXT 校验 UTF-8 并拒绝二进制控制字节；
- PDF 校验文件头和可识别结构，不能只检查扩展名。

Open XML 检测必须验证容器内与 DOCX/XLSX/PPTX 对应的 content type 和关系
结构，并拒绝宏 payload。格式目录版本随 policy settings API 返回；持久化策略
中出现当前二进制不认识的格式时 fail closed，不能静默删除。

## 7. 上传与校验链路

### 7.1 创建 intent

1. 服务端解析本次上传绑定的策略。
2. 生成并持久化完整的 `EffectiveUploadPolicy` 快照，包括 boundary revision
   和 policy revision。
3. 校验文件名、预期大小、声明 MIME 和扩展名与格式目录一致。
4. 校验声明的预期大小不超过有效策略。
5. 校验当前 owner 的配额余量；最终配额仍由完成事务权威校验。
6. 签发只绑定该 intent、对象 key、最大字节数、过期时间及策略摘要的 token。

浏览器声明值只用于早期反馈，不能作为最终事实。

创建和完成上传都必须从 intent 内保存的策略快照读取 quota 和 TTL；策略在
上传过程中被修改时，不重新解析为当前值。

### 7.2 流式上传

intent 至少有 `pending`、`uploading`、`uploaded`、`completed`、`expired`
五个阶段，并记录上传 lease：

1. PUT 开始时原子地将 `pending` 或 lease 已过期的 `uploading` 转为
   `uploading`；已处于有效 `uploading`、`uploaded` 或 `completed` 的 intent
   返回 409。
2. token 必须绑定现有 intent；成功写入后状态转为 `uploaded`，不能被第二次
   PUT 成功覆盖。
3. 流式写入期间硬性限制有效策略大小，超过即终止并清理对象。
4. 写失败时删除部分对象；清理成功且进程仍存活时允许安全释放 lease，否则由
   reaper 在 lease 过期后清理。
5. 不接受客户端选择的 object key。
6. 对象在 intent 完成校验前不可通过文件库下载。

### 7.3 完成 intent

完成路径按固定顺序执行：

1. 校验 intent owner、状态、过期时间和策略快照。
2. 校验对象存在、实际大小与 intent 完全一致。
3. 在有限内存或受控临时文件中流式计算 SHA-256，不无界缓冲对象。
4. 根据真实字节识别唯一格式。
5. 校验真实格式在策略允许集合内。
6. 校验真实格式与规范化扩展名、canonical content type 一致。
7. 图片执行有像素上限的受限解码，校验真实图片格式、宽、高、最小尺寸、
   最大尺寸和总像素数。
8. DOCX、XLSX、PPTX 校验 Open XML 容器结构，不能只按 ZIP 接收。
9. ZIP 只允许作为显式格式使用；限制条目扫描范围，不展开内容。
10. 在数据库事务中再次校验 owner quota，写入文件记录并完成 intent。
11. 任一步失败都 best-effort 删除对象，不创建可下载记录。

实际格式、宽高、像素数、策略 key 和 policy revision 写入文件记录，供审计、
UI 和后续运维使用。

### 7.4 文件记录

新增持久化字段：

```text
format
policy_key
policy_revision
image_width?
image_height?
image_pixels?
```

`content_type` 改为 detector 产出的 canonical content type，不再采用浏览器
声明值。

下载时：

- 使用 canonical content type；
- 使用 attachment disposition；
- 添加 `X-Content-Type-Options: nosniff`；
- 继续执行 owner/scope 授权后才打开对象。

MIME 校验不是病毒扫描。系统不能把“格式有效”展示为“内容安全”。

## 8. 持久化

上传策略由 Storage Module 提供的 Migration Contribution 创建和 seed：

- `forge_storage_upload_boundary`：单例边界、revision、更新者、更新时间。
- `forge_storage_upload_policies`：命名策略、override、启用状态、revision。
- 格式集合以规范化的 JSONB 数组存储，但写入前必须通过 Rust 类型校验。
- `forge_file_upload_intents` 增加 `policy_snapshot JSONB NOT NULL`。
- `forge_file_upload_intents` 增加 phase、upload lease 和 upload timestamp。
- `forge_files` 增加第 7.4 节字段；`format`、策略字段和图片字段允许为空只用于
  尚未完成或无法识别格式的历史记录，新上传不得写入空策略。

字节、尺寸、像素、TTL 和 revision 使用非负整数并在数据库中设置 check
constraint；API deserialization 直接拒绝负数，不依赖 UI 限制。

迁移是前向的。开发期未完成 intent 可被清理，不为它们合成旧策略快照。旧环境
变量规则和旧扩展名 allowlist 不迁移。

所有策略写操作在同一事务内：

1. 校验请求 revision；
2. 校验边界或策略聚合；
3. 若更新 boundary，校验所有已启用策略仍合法；
4. 写入并递增 revision；
5. 写审计事件。

冲突返回 HTTP 409，不采用最后写入覆盖。

策略读取以 PostgreSQL 为权威。第一版每个解析请求直接读取最新行，不保存
进程内可长期陈旧的策略副本，避免多实例配置漂移。

## 9. HTTP API

新增受保护的管理端点：

- `GET /admin/files/upload-policy-settings`
- `PUT /admin/files/upload-boundary`
- `GET /admin/files/upload-policies`
- `POST /admin/files/upload-policies`
- `PUT /admin/files/upload-policies/{key}`
- `POST /admin/files/upload-policies/{key}/disable`

读取响应包含：

- 全局边界及 revision；
- 所有策略、override、effective value 和 revision；
- 格式目录及本地化名称；
- 当前用户可执行的写动作。

写请求包含 `expected_revision`。服务端返回规范化后的完整聚合，不只返回输入
字段。

现有 `GET /admin/files/capabilities` 改为返回通用文件库实际绑定的 `default`
有效策略、格式目录和动态上传限制。它不再返回“环境变量当前值”。

权限：

- 查看策略设置：`storage.policies.read`。
- 修改全局边界或策略：`storage.policies.manage`。
- 上传仍使用 `storage.upload`。
- provider 配置仍使用 integrations 权限。
- 所有策略修改写审计，secret 不参与策略模型。

## 10. Admin UI

`/system/infra/storage` 从纯 provider 页面重构为两个一级页签：

1. **存储后端**
2. **上传策略**

### 10.1 存储后端

保留现有本地优先、S3/OSS 兼容 provider 工作台。provider 状态、secret 轮换、
连接测试和 backend identity 警告不变。

### 10.2 全局边界

显示并编辑：

- 单文件最大大小（字节 API，UI 以 MiB 输入并明确换算）；
- 允许格式（按图片、文档、归档分组）；
- 图片最大宽、高、总像素；
- 每用户配额；
- intent TTL；
- 当前 revision 和最后修改信息。

保存前即时校验；服务端错误映射到具体字段。降低全局边界导致策略冲突时，
展示所有冲突策略及具体字段。

### 10.3 命名策略

策略列表显示：

- 名称和 key；
- 启用状态；
- 最大大小；
- 允许格式摘要；
- 图片限制摘要；
- 是否为内置；
- effective value 与 inherited 标记。

策略编辑包含名称、说明、启用状态、格式集合和多项继承/覆盖字段，超过短表单
阈值，使用 `DIALOG_WIDTHS` 中的 Drawer 720 以保留策略列表上下文。编辑器支持：

- 名称和说明；
- 启用开关；
- 每个限制的继承/覆盖模式；
- 覆盖值输入；
- 格式分组多选；
- 最终生效值预览。

`default` 不显示停用操作。停用前确认其影响。策略表单离开前保留未保存保护。

所有查询使用 TanStack Query 显式 key；保存后失效策略、capabilities 和文件配置
查询。不得增加平行内存缓存。

### 10.4 文件库

- 上传弹窗从 capabilities 获取实际格式和大小限制。
- `accept` 根据允许格式生成，不再使用 `*`。
- 提示显示动态大小，不再硬编码 20 MB。
- 客户端在创建 intent 前检查大小和明显扩展名错误。
- 服务端错误直接显示可操作原因，例如实际格式不符、图片超像素或策略大小超限。
- 通用文件库上传固定使用 `default` 策略，不显示可绕过业务用途的任意策略选择器。

## 11. 配置与删除项

保留的部署环境变量：

- `FORGE_STORAGE_LOCAL_ROOT`
- `FORGE_STORAGE_UPLOAD_SIGNING_KEY`
- 进程级绝对资源护栏（名称在实施计划中确定）

删除：

- `FORGE_MAX_UPLOAD_BYTES`
- `FORGE_UPLOAD_EXTS`
- `FORGE_UPLOAD_INTENT_TTL_SECS`
- `FORGE_STORAGE_QUOTA_BYTES`

前两项的业务语义迁入全局边界，TTL 和 quota 也由 Admin 管理。进程级绝对护栏
仅防止误配置耗尽进程资源，不是业务配置，不能用于按环境维护不同用途策略。

同步更新：

- `.env.example`
- `docs/CONFIGURATION.md`
- `docs/USER-GUIDE.md`
- `docs/TROUBLESHOOTING.md`
- `docs/GETTING-STARTED.md`（如有相关说明）
- `docs/STABILITY.md`
- `CHANGELOG.md`

## 12. 安全与威胁模型

必须防御：

- 通过伪造扩展名绕过格式 allowlist；
- 通过浏览器 MIME 欺骗绕过格式校验；
- 通过超大声明值、分段上传或错误 token 绕过大小限制；
- 通过高维图片或解压炸弹触发内存/CPU 消耗；
- 使用被替换的 ZIP 冒充 DOCX/XLSX/PPTX；
- 在上传过程中修改策略造成 intent 与完成校验不一致；
- 两个管理员并发编辑策略造成静默覆盖；
- 通用上传入口选择更宽松用途策略；
- 任一步失败后留下可被文件库枚举或下载的孤儿对象。

不承诺：

- 所有允许文件都不含恶意内容；
- 对文档和压缩包做杀毒或完整语义解包；
- 为外部对象存储提供 DLP。

## 13. 测试

### 13.1 领域与持久化

- global boundary 只能被用途策略收紧，不能被突破。
- 空 override 正确继承，显式 override 正确覆盖为更严格值。
- 修改 boundary 导致策略冲突时整次更新失败。
- revision 冲突返回 409 且无部分写入。
- 停用策略不能创建新 intent，已有 intent 仍使用快照。
- 绑定的策略缺失或被停用时 fail closed，不回退到 `default`。
- `default` 不能停用。
- 审计记录包含 before/after，但不包含 secret。

### 13.2 上传

- 扩展名正确但真实格式错误被拒绝。
- 浏览器 MIME 与真实格式不符被拒绝。
- 声明大小与实际流大小不一致被拒绝。
- 有效上传完成后，同一 token 的第二次 PUT 返回冲突且不能覆盖对象。
- 上传 lease 过期后，reaper 能清理孤儿对象并允许后续安全重试。
- PNG/JPEG/WebP/GIF 的重命名与 MIME 欺骗夹具被拒绝。
- 超宽、超高、超像素、最小尺寸不满足的图片被拒绝。
- 伪造图片头或无法解码的图片被拒绝。
- DOCX/XLSX/PPTX 必须通过 Open XML 结构校验。
- 普通 ZIP 不能因 ZIP 签名冒充 Open XML 文档。
- JSON、CSV、TXT 使用文本内容校验，伪造前缀不能通过。
- 失败校验删除对象且不创建文件记录。
- 校验不通过无界内存加载整个文件。
- 成功文件记录保存 canonical format、MIME、宽高、像素和策略 revision。

### 13.3 API 与 UI

- policy settings 读取返回 catalog、effective values 和 revision。
- 并发保存显示冲突而不覆盖。
- 文件上传弹窗展示 capabilities 的真实限制和格式。
- 上传被拒绝时展示服务端可操作错误。
- 非管理权限不能修改策略。
- 通用文件库请求不能指定更宽松的用途策略。

### 13.4 工程门禁

```powershell
cargo test -p forge-module-storage
cargo test -p forge-module-integrations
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

## 14. 验收标准

- Admin → 文件配置同时呈现存储后端和上传策略，两个区域独立保存。
- 本地存储仍是默认且可见的第一后端。
- Admin 可以配置全局大小、格式和图片限制。
- Admin 可以创建、编辑、停用命名上传策略。
- 用途策略无法突破全局边界。
- 服务端根据真实内容校验格式、扩展名、MIME、图片尺寸和像素。
- 上传意图绑定不可变有效策略快照。
- 通用上传入口不会接受浏览器任意指定更宽松策略。
- 文件页的格式提示、大小提示和后端实际限制一致。
- 所有策略写操作带 revision、审计和冲突保护。
- 旧大小、扩展名、TTL、quota 环境变量规则被删除，无兼容回退。
- 聚焦测试、前端测试和结构门禁通过。

## 15. 实施边界

允许：

- 重构 `StorageConfig`，只保留部署级运行参数；
- 新增 Storage Module 的 policy store、resolver、format catalog 和 validator；
- 重构上传 intent 与 file record schema；
- 拆分 storage 配置页面和文件上传 UI；
- 新增必要的 Rust 格式/图片/容器检测依赖；
- 删除旧配置读取路径和前端硬编码。

禁止：

- 在 provider JSON 中存上传策略；
- 在客户端把策略选择当安全边界；
- 仅凭扩展名或 MIME 声称格式已验证；
- 让 Rust 与 TypeScript 各自维护一份格式目录；
- 为旧环境变量或旧字段保留兼容分支；
- 绕过 `forge.module.storage` 在 host 中另建文件策略实现。

