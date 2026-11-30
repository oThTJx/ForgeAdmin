# Forge standards（AI + 人类共用）

目标：用**可执行的约定**约束实现质量。业务 CRUD 由 AI 按本规范生成即可，不以代码生成器/向导作为主路径。

权威入口：本文件 · [`AGENTS.md`](../AGENTS.md) · [`.cursor/rules/forge-standards.mdc`](../.cursor/rules/forge-standards.mdc)

---

## 1. 仓库所有权

| 放这里 | 放什么 |
|--------|--------|
| `crates/` | 框架：kernel / runtime / adapters / `forge-plugin-api` / umbrella / tools |
| `apps/forge-admin/plugins/` | 产品内置插件（system / task / storage） |
| `plugins/` | 业务与样板插件（如 orders） |
| `apps/forge-admin/server` | **唯一**组装点（`.module(...)`、DI、中间件） |
| `apps/forge-admin/web` | Refine 壳；`componentKey → 页面` |
| `examples/` | 能力切片，不是产品 |
| `docs/archive/` | 历史研究，不指导现行实现 |

**禁边**

- `crates/**` 不得依赖 `apps/**` 或根 `plugins/**`
- 业务插件不得依赖 `forge-admin-server`
- 产品内置插件不得依赖业务样板（`forge-plugin-orders`）
- 校验：`scripts/check-dep-edges.ps1` + `scripts/check-standards.ps1`

---

## 2. 插件契约（必须遵守）

1. 实现 `forge_kernel::module::Module`。
2. 在 `register` 里只用 `forge_plugin_api::merge_admin_bag` 往袋里 **append**：
   - `push_permissions` / `push_menus` / `push_resource` / `merge_router` / `push_migration`
3. `plugin_id` 稳定、反向域名风格：`forge.plugin.<name>`。
4. 迁移 `version` ≥ **100**（host 冻结 1–N）。
5. 菜单：`component_key` 与前端 `registry.tsx` **同名**；`title_i18n` 用 `i18n_map(zh, en)`。
6. 权限码：`{resource}.{action}`；数据范围 `{resource}.scope.dept` / `{resource}.scope.all`；审计读 `audit.read`。
7. Host 显式依赖 + `.module(...)`；可选能力用 Cargo feature（参考 `orders`）。

样板：[`plugins/forge-plugin-orders`](../plugins/forge-plugin-orders)、[`plugins/forge-plugin-crm`](../plugins/forge-plugin-crm)。列表页优先复用 `CrudTable`（含软删/Excel/批量可选能力），不要再为单资源手写 Refine create/edit/show 多路由。

---

## 3. Resource / 鉴权（AdminRuntime）

四维（ADR-002/013）一律显式声明，默认拒绝未声明动作：

| 维 | 约定 |
|----|------|
| Resource | `ResourceDefinition::new(id, "{id}.access")` |
| Action | `.action("create"|"update"|"delete", …)` |
| Record / Field | `.fields([...])`；写路径拒绝 mass assignment |
| Scope | Entry + dept/attr scope；需要行级时 `.scope_by_dept` / attrs |

软删 / 乐观锁 / Excel：

- `.soft_delete("deleted")` → 自动 recycle/restore/purge 路由
- `.optimistic_lock("version")` → `If-Match`
- `mount_resource_crud` 自带 `export.xlsx` / `import`

会话：缓存可有，**权威**以 `perm_version` / 用户状态校验为准；禁用用户必须立即失效会话。

---

## 4. 前端约定

1. 新页：`apps/forge-admin/web/src/pages/<name>.tsx` + `plugins/registry.tsx` 注册。
2. 列表优先复用 `crud-table.tsx` / Refine `useTable`；权限用 Access Provider（`useCan`）。
3. 文案进 `i18n/locales/{zh-CN,en-US}.ts`，禁止硬编码用户可见中文（菜单标题除外：服务端 `title_i18n` 权威）。
4. API：`credentials: "include"`；错误读 envelope `code`/`message`。
5. 路由 path 与菜单 `path` 一致；详情/编辑可用 `tab-context` 特殊 key。

---

## 5. 数据与迁移

- 产品 schema：host `migrations.rs` **1–N 冻结**，已发布版本禁止改 SQL 文本。
- 插件增量：`push_migration`，幂等 `IF NOT EXISTS`。
- Postgres 是产品事实来源；Redis 仅会话/验证码/锁定（可选）。

---

## 6. HTTP / 可观测 / 安全

- 错误对外脱敏；内部细节只进 tracing。
- 登录限流；body 上限；Security headers；同源 SPA 依赖 HttpOnly `forge_session` + SameSite=Lax。
- 跨站 Cookie 场景未做双提交 CSRF → 不要擅自改成宽松 CORS。
- 管理写操作必须进审计（`AuditSink`）；读审计要 `audit.read` + scope/字段投影。
- `/health` `/ready` `/metrics`（metrics 需 token）保持可用。

---

## 7. AI 协作工作流（替代「向导生成」）

实现新业务资源时，按清单一次性交付（可并行写多文件）：

1. `plugins/forge-plugin-<name>/`（Module + Resource + menus + permissions + router）
2. 根 `Cargo.toml` members + workspace.dependency
3. Host feature / `.module(...)` / provider 注入
4. Web page + `registry.tsx` + i18n keys
5. 如需表结构：plugin migration **或**（仅首次产品表）与发布流程对齐的 host 迁移
6. 跑：`cargo check -p forge-admin-server`、相关 test、`scripts/check-standards.ps1`

**不要**：在 `crates/` 下新建业务插件；不要自研第二套 Admin SPA（含 `examples/` 下第二套）；不要引入第二 HTTP 框架 / 迷你 ORM；不要恢复 codegen / `--wire` 主路径。

---

## 8. 稳定性

公开面分级见 [`STABILITY.md`](STABILITY.md)。改 stable-intent API 必须写 CHANGELOG。
