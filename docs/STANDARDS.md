# Forge standards（AI + 人类共用）

目标：用**可执行的约定**约束实现质量。业务 CRUD 由 AI 按本规范生成即可，不以代码生成器/向导作为主路径。

权威入口：本文件 · [`AGENTS.md`](../AGENTS.md) · [`.cursor/rules/forge-standards.mdc`](../.cursor/rules/forge-standards.mdc) · [`ADR-021`](ADR/021-module-bundle-profile.md)

---

## 1. 仓库所有权

| 放这里 | 放什么 |
|--------|--------|
| `crates/` | 框架：kernel / contracts / runtime / adapters / compose / umbrella / tools |
| `crates/modules/` | 全部一等 Module（system / task / storage / orders / crm） |
| `crates/compose/forge-compose` | Bundle / Profile TOML resolve + seam preflight |
| `bundles/` | 仅 TOML（无平行业务代码） |
| `crates/runtime/forge-storage` + `forge-storage-s3` | 对象存储契约编排与 S3 适配器 |
| `apps/forge-admin/` | **Admin Profile**：`server` + `web` + `profile.toml` |
| `apps/api-minimal/` | 最小 API Profile（证明底座不绑 Admin） |
| `apps/worker/` | Worker Profile（无 HTTP） |
| `apps/forge-admin/web` | 产品唯一前端：`src/spec` → `src/admin` → UI |
| `examples/` | 能力切片，不是产品 |
| `docs/archive/` | 历史研究，不指导现行实现 |

**禁边**

- `crates/**` 不得依赖 `apps/**`
- 根 `plugins/`、`crates/plugins/`、`apps/*/plugins/`、`crates/capabilities/`、`crates/extensions/`、`apps/*/extensions/` 禁止存在
- 禁止 `forge-extension-*` / `ExtensionHost` / `Extension` trait 回潮
- 根目录不得存在 `packages/`；Admin 前端契约/运行时住在 `apps/forge-admin/web/src/{spec,admin}`
- 禁止多套 `web-*` 模板壳与 `@forge/admin-*` workspace 包回潮
- 校验：`scripts/check-dep-edges.ps1` + `scripts/check-standards.ps1` + `node scripts/check-admin-frontends.mjs` + `scripts/check-frontend-isolation.sh`

---

## 2. Module / Bundle / Profile（必须遵守）

### Module（`crates/modules/`）

1. 实现 `forge_kernel::module::Module`；ID 为 `forge.module.<name>`。
2. 通过 `register()` 写入 Contribution（Router / Menu / Permission / AdminResource / …）；**禁止**供 host 拼装的公开 `menu_seeds()` / `permission_codes()` / `protected_routes()` / `audit_resources()` 旁路。
3. `ModuleDescriptor` 声明 `provides` / `requires`（Seam）。
4. 菜单 `owner_id` = 模块 ID；`component_key` + `title_i18n` 必填。

### Bundle / Profile

1. Bundle = `bundles/*.bundle.toml`（有序 Module 行；同 id 后写覆盖）。
2. Profile = `apps/<name>/profile.toml` + 薄宿主；`forge_compose::resolve_profile` → `ModuleApp`。
3. Host 只消费 Contribution；Cargo feature 仅裁剪体积，不表达第二套协议。

### 权限 / 菜单

- 权限码：`{resource}.{action}`；数据范围 `{resource}.scope.dept` / `{resource}.scope.all`；审计读 `audit.read`。
- 菜单：`component_key` 与 `web/src/registry.tsx` 同名；`title_i18n` 用 `i18n_map(zh, en)`。

样板：[`crates/modules/forge-module-orders`](../crates/modules/forge-module-orders)、[`crates/modules/forge-module-crm`](../crates/modules/forge-module-crm)。列表页优先复用 `CrudTable`。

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

- 十种 `FieldKind` 在 create/update/import 写路径上执行同一套校验。
- create：先补默认值，再校验；缺必填失败。
- **PATCH**：只校验提交字段；**PUT**：按替换后的可写记录校验。
- 失败返回 HTTP 400，envelope `code` = `validation_failed`。

会话：缓存可有，**权威**以 `perm_version` / 用户状态校验为准。

---

## 4. 前端约定

1. **单一产品前端**：仅 `apps/forge-admin/web`（Ant Design Pro）。内部分层：`src/spec` → `src/admin` → UI。
2. **资源定义在运行时层**：改 `web/src/admin`；页面不要维护平行 `resources.ts`。
3. **registry 对齐**：服务端 `component_key` 必须在 `web/src/registry.tsx` 中存在。
4. 文案进 `web/src/admin/shell/i18n/{zh-CN,en-US}.ts`，EN/ZH 键必须对齐。
5. API：`credentials: "include"`；401 由 `@/admin` 客户端统一回登录。
6. 导出 `src/shell/manifest.ts`（`schemaChecksum` + `componentKeys`）。
7. 修改后跑：`pnpm --filter forge-admin-web lint typecheck test build`、`node scripts/check-admin-frontends.mjs`、`scripts/check-frontend-isolation.sh`。

---

## 5. 数据与迁移

- 产品 schema：host `migrations.rs` **1–N 冻结**，已发布版本禁止改 SQL 文本。
- 业务表结构由 profile 进程拥有线性版本；Module 通过 MigrationContribution 登记片段（一种机制）。
- 菜单归属字段仅为 `owner_id`（`forge.module.*`）；无 `plugin_id` / `extension` 双写。
- Postgres 是产品事实来源；Redis 仅会话/验证码/锁定（可选）。

---

## 6. HTTP / 可观测 / 安全

- 错误对外脱敏；内部细节只进 tracing。
- 登录限流；body 上限；Security headers；同源 SPA 依赖 HttpOnly `forge_session` + SameSite=Lax。
- 管理写操作必须进审计（`AuditSink`）。
- `/health` `/ready` `/metrics`（metrics 需 token）保持可用。
- 具名路由用 `resource.action`；反查 URL 走 `UrlGenerator`。

---

## 7. AI 协作工作流

实现新业务资源时，按清单一次性交付：

1. `crates/modules/forge-module-<name>/`（`Module` + Contribution + Resource）
2. 根 `Cargo.toml` members + workspace.dependency + 对应 `bundles/*.bundle.toml` 行
3. Profile host 静态依赖 + feature（可选裁剪）
4. 产品前端资源/i18n + registry/页面
5. 如需表结构：host 迁移（≥100 若延续历史版本约定）
6. 跑：`cargo check -p forge-admin-server`、`scripts/check-standards.ps1`、`node scripts/check-admin-frontends.mjs`

**不要**：复活 `Extension*` / `plugins/` / `capabilities/`；不要在 `examples/` 自研 SPA；不要引入第二 HTTP 框架 / 迷你 ORM；不要恢复 codegen / `--wire` 主路径。

---

## 8. 稳定性

公开面分级见 [`STABILITY.md`](STABILITY.md)。改 stable-intent API 必须写 CHANGELOG。
