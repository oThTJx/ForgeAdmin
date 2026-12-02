# Forge standards（AI + 人类共用）

目标：用**可执行的约定**约束实现质量。业务 CRUD 由 AI 按本规范生成即可，不以代码生成器/向导作为主路径。

权威入口：本文件 · [`AGENTS.md`](../AGENTS.md) · [`.cursor/rules/forge-standards.mdc`](../.cursor/rules/forge-standards.mdc)

---

## 1. 仓库所有权

| 放这里 | 放什么 |
|--------|--------|
| `crates/` | 框架：kernel / contracts / runtime / adapters / umbrella / tools |
| `crates/capabilities/` | 第一方核心能力模块（system / task / storage，白名单）；**不是**扩展 |
| `crates/extensions/` | 可选扩展基础设施（`forge-extension-api` / `forge-extension-host` / `forge-extension-remote`） |
| `crates/runtime/forge-storage` + `forge-storage-s3` | 对象存储契约编排与 S3 适配器 |
| `apps/forge-admin/extensions/` | 宿主业务/样板扩展（orders / crm） |
| `apps/forge-admin/server` | **唯一**组装点（`.module(...)`、`ExtensionHost`、DI、中间件） |
| `packages/admin-*` | 共享 Admin SDK（`admin-spec` / `admin-core` / `admin-react` / `admin-vue`） |
| `apps/forge-admin/web*` | 五套独立构建 Shell；视觉/布局/registry + 直接依赖共享 SDK |
| `templates/` | Host scaffolds（`admin-app` 等）；演示 `src/app.rs` / `database/seeders` 表面，不引入 ORM |
| `examples/` | 能力切片，不是产品 |
| `docs/archive/` | 历史研究，不指导现行实现 |

应用宿主布局见 [APPLICATION-LAYOUT.md](APPLICATION-LAYOUT.md)：`src/app.rs` 组装；
`http/` / `jobs/` / `events/` / `listeners/` / `database/migrations.rs` /
`database/seeders/` 按需存在；**No ORM** `models/`；业务扩展留在
`apps/<host>/extensions/`，不迁入 server。

**禁边**

- `crates/**` 不得依赖 `apps/**`
- 核心能力模块不得依赖扩展基础设施或业务扩展；业务扩展不得依赖 `forge-admin-server`
- 根 `plugins/`、`crates/plugins/`、`apps/*/plugins/` 禁止存在
- 前端 Shell 不得跨 app 导入；Admin 运行时必须依赖 `packages/admin-*`，禁止本地 `src/admin-core` / `src/admin-vue` 副本
- 校验：`scripts/check-dep-edges.ps1` + `scripts/check-standards.ps1` + `node scripts/check-admin-frontends.mjs` + `scripts/check-frontend-isolation.sh`

---

## 2. 能力模块与扩展契约（必须遵守）

### 核心能力模块（`crates/capabilities/`）

1. 实现 `forge_kernel::module::Module`；ID 为 `forge.module.<name>`。
2. **不得**依赖 `forge-extension-api` / `forge-extension-host`。
3. 通过公开函数导出 `menu_seeds` / `permission_codes` / `routes` / `audit_resources`；由 host 组装。
4. 菜单 `owner_id` = 模块 ID。

### 业务扩展（`apps/<host>/extensions/`）

1. 实现 `forge_extension_api::Extension`（含 `Module`）+ 声明式 `ExtensionManifest`。
2. 稳定 ID：`forge.extension.<name>`（反向域名，≥3 段）。
3. 贡献必须在 manifest `contributions` 中声明；`ExtensionHost::preflight` 在副作用前校验冲突与声明匹配。
4. 权限码：`{resource}.{action}`；数据范围 `{resource}.scope.dept` / `{resource}.scope.all`；审计读 `audit.read`。
5. 菜单：`component_key` 与**每个** Shell 的 registry **同名**；`title_i18n` 用 `i18n_map(zh, en)`；`owner_id` = 扩展 ID。
6. Host 显式依赖 + `ExtensionHost::register`；可选能力用 Cargo feature（参考 `orders` / `crm`）。

样板：[`apps/forge-admin/extensions/forge-admin-orders`](../apps/forge-admin/extensions/forge-admin-orders)、[`apps/forge-admin/extensions/forge-admin-crm`](../apps/forge-admin/extensions/forge-admin-crm)。列表页优先复用 `CrudTable`（含软删/Excel/批量可选能力），不要再为单资源手写 Refine create/edit/show 多路由。

---

## 3. Resource / 鉴权（AdminRuntime）

四维（ADR-002/013）一律显式声明，默认拒绝未声明动作：

| 维 | 约定 |
|----|------|
| Resource | `AdminResourceSpec::new(id, "{id}.access")` |
| Action | `.action("create"|"update"|"delete", …)` |
| Record / Field | `.fields([...])`；写路径拒绝 mass assignment |
| Scope | Entry + dept/attr scope；需要行级时 `.scope_by_dept` / attrs |

软删 / 乐观锁 / Excel：

- `.soft_delete("deleted")` → 自动 recycle/restore/purge 路由
- `.optimistic_lock("version")` → `If-Match`
- `mount_resource_crud` 自带 `export.xlsx` / `import`

字段校验（`FieldValidation`，声明即强制）：

- 十种 `FieldKind`（text/int/float/decimal/bool/timestamp/date/uuid/enum/json）在 create/update/import 写路径上执行同一套校验；未声明字段与只读字段仍先走 mass-assignment 拒绝。
- create：先补默认值，再校验；缺必填失败。
- **PATCH**：只校验提交字段；缺省必填字段保留原值；对不可空字段显式 `null` 失败。
- **PUT**：按替换后的可写记录校验；省略必填可写字段失败。
- XLSX import 走同一 create 校验路径。
- 失败返回 HTTP 400，envelope `code` = `validation_failed`，`details.validation[]` 含 `{field,code,message}`；内部 regex/配置错误不得回传客户端。
- OpenAPI 从 `FieldSpec` 派生 `minLength`/`maxLength`/`pattern`/`minimum`/`maximum`/`enum`/`default`/`required`；运行时校验仍是权威。

会话：缓存可有，**权威**以 `perm_version` / 用户状态校验为准；禁用用户必须立即失效会话。

---

## 4. 前端约定

1. **共享 SDK + 独立 Shell**：Admin 契约实现在 `packages/admin-spec|admin-core|admin-react|admin-vue`；Shell 只保留布局、主题、registry 与页面组件。禁止跨 app 导入，禁止本地 `src/admin-core` / `src/admin-vue` 或兼容 re-export。
2. **资源定义在共享包**：字段、编辑器、能力（softDelete/excel/optimisticLock/resetPassword）改 `packages/admin-core`；Shell 不再维护并行 `resources.ts`。
3. **registry 对齐**：服务端 `component_key` 必须在每个 Shell 的 registry 中存在；新增页面按需补对应模板的 registry，并由 `check-admin-frontends` 校验。
4. 文案进 `packages/admin-core/src/shell/i18n/{zh-CN,en-US}.ts`，EN/ZH 键必须对齐；禁止硬编码用户可见中文（菜单标题除外：服务端 `title_i18n` 权威）。
5. API：`credentials: "include"`；错误读 envelope `code`/`message`；401 由 `@forge/admin-core` 客户端的 `onUnauthorized` 统一回登录。
6. 路由 path 与菜单 `path` 一致；多标签应支持直接 URL 打开（菜单加载前不要提前重定向）。
7. 权限按钮用显式权限码（`resourcePermissionPrefix` + `hasPermission`）；系统资源不要走 `resource/action` 探测。
8. 每个 Shell 导出 `src/shell/manifest.ts`（`schemaChecksum: ADMIN_SCHEMA_CHECKSUM` + `componentKeys`）。
9. 修改后跑：`pnpm --filter <pkg> lint typecheck build`、`node scripts/check-admin-frontends.mjs`、`scripts/check-frontend-isolation.sh`，并做 `ui-check` 冒烟。

---

## 5. 数据与迁移

- 产品 schema：host `migrations.rs` **1–N 冻结**，已发布版本禁止改 SQL 文本。
- 业务扩展表结构由 host 迁移拥有（历史插件碎片版本号如 100/101 保持线性历史）；幂等 `IF NOT EXISTS`。
- 菜单归属字段仅为 `owner_id`（`forge.module.*` / `forge.extension.*`）；无 `plugin_id` 双写或别名。
- Postgres 是产品事实来源；Redis 仅会话/验证码/锁定（可选）。

---

## 6. HTTP / 可观测 / 安全

- 错误对外脱敏；内部细节只进 tracing。
- 登录限流；body 上限；Security headers；同源 SPA 依赖 HttpOnly `forge_session` + SameSite=Lax。
- 跨站 Cookie 场景未做双提交 CSRF → 不要擅自改成宽松 CORS。
- 管理写操作必须进审计（`AuditSink`）；读审计要 `audit.read` + scope/字段投影。
- `/health` `/ready` `/metrics`（metrics 需 token）保持可用。
- 具名路由用 `resource.action`；反查 URL 走 `UrlGenerator`（`relative` / `absolute`），不要手写拼接。
- 绝对链接配置 `FORGE_PUBLIC_URL`（需 scheme + authority）；缺失时仅相对路径可用，非法值启动失败。

---

## 7. AI 协作工作流（替代「向导生成」）

实现新业务资源时，按清单一次性交付（可并行写多文件）：

1. `apps/forge-admin/extensions/forge-admin-<name>/`（`Extension` + Resource + menus + permissions + router）
2. 根 `Cargo.toml` members + workspace.dependency
3. Host feature / `ExtensionHost::register` / provider 注入
4. 共享包资源/i18n（`packages/admin-core`）+ 各 Shell registry/页面（需要几套就改几套 registry）
5. 如需表结构：与发布流程对齐的 host 迁移（≥100 若延续历史版本约定）
6. 跑：`cargo check -p forge-admin-server`、相关 test、`scripts/check-standards.ps1`、`pnpm build`、`node scripts/check-admin-frontends.mjs`、`scripts/check-frontend-isolation.sh`

**不要**：在 `crates/capabilities/` 下新建业务扩展；不要重建 `plugins/`；不要在 `examples/` 自研 SPA；不要引入第二 HTTP 框架 / 迷你 ORM；不要恢复 codegen / `--wire` 主路径。模板 Shell 放 `apps/forge-admin/web-*`，依赖共享 Admin SDK（见 `docs/FRONTENDS.md`）。

---

## 8. 稳定性

公开面分级见 [`STABILITY.md`](STABILITY.md)。改 stable-intent API 必须写 CHANGELOG。
