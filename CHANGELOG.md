# Changelog

格式大致遵循 [Keep a Changelog](https://keepachangelog.com/)。版本遵循 [SemVer](https://semver.org/)（见 [docs/STABILITY.md](docs/STABILITY.md)）。

## [Unreleased]

### Removed

- `forge generate` / `--wire` codegen path (extension = STANDARDS + plugins only; `forge new app` remains).
- Duplicate Admin SPA `examples/golden-path/ui` and overlapping example `examples/basic-api`.
- Orders Refine create/edit/show multi-route special cases (`App` resources, `tab-context`, registry keys).
- Legacy `localStorage.forge_token` cleanup shim.

### Changed

- `CrudTable` owns soft-delete / Excel / batch-delete / optimistic version; `orders.tsx` is a thin config like CRM.
- Completed i18n plans moved to `docs/archive/superpowers/`.

### Added

- `docs/STANDARDS.md` + `AGENTS.md` + `.cursor/rules/forge-standards.mdc` — AI/human norms; `scripts/check-standards.{ps1,sh}` in CI.
- Audit list filters (`resource_id` / `action` / `actor_user_id`) + CSV/JSON export in UI.
- Job dead-letter `requeue` / `discard` (queue trait + task plugin routes + Jobs UI).
- Optional PG integration gate: `scripts/ci-pg.sh` (honors `FORGE_DATABASE_URL`).
- Welcome notification seed for admin bell.
- `plugins/forge-plugin-crm`: 5-table CRM business plugin (customers/contacts/opportunities/activities/products) with plugin migrations, menus, UI, host feature `crm`.
- Deeper OpenAPI catalog (`apps/forge-admin/server/src/openapi_catalog.rs`) with CRM/entity schemas and documented resource CRUD.

### Changed

- Workspace layout: `crates/{kernel,runtime,adapters,plugins,umbrella,tools}`; product docs under `docs/`; research archived to `docs/archive/`; deploy assets under `deploy/`; golden-path UI nested at `examples/golden-path/ui`.
- Merge six kernel crates into single `forge-kernel` (`core` / `di` / `lifecycle` / `module` / `config` / `context` modules); imports are `forge_kernel::*`.
- Rename capability crate `forge-admin` → `forge-admin-runtime` (product host remains `apps/forge-admin`, package `forge-admin-server`).
- Split plugin ownership: `crates/plugins` keeps only `forge-plugin-api`; product builtins live under `apps/forge-admin/plugins/`; business/sample plugins under repo-root `plugins/` (orders is optional host feature `orders`).
- Roadmap reframed: standards + AI delivery over codegen wizards as the primary extension model.

### Added

- `examples/golden-path/ui`：Refine 管理后台（登录 + Notes/Orders/Audit，对接 `:3010`）
- `forge-auth/jobs`：`DirectoryJobActorValidator`（UserDirectory 重校验 JobActor）
- OpenAPI：`with_bearer_auth` / `with_error_envelope` / `OperationDoc::bearer_auth`
- CLI：`forge generate resource ... --wire`（按 `// forge:wire-*` 标记接线）
- CLI：`new app --out` 在仓库外生成独立项目，不再污染 workspace.members
- 约束重评：解锁 Jobs↔Auth 适配器；CSRF 改为 Bearer 不适用；见 ROADMAP / ADR-028

### Removed

- 死公开面：`BuiltModules` / `into_built`、`ServiceHandle`、`AgentRunContext`、`set_audit`、
  未接线的 `*Contribution` / `BoundedTrace` / `ObsSpan` 族
- 冗余脚手架：`scripts/new-app.ps1`、`apps/smoke-demo`、`apps/audit-demo`、`examples/admin-api`
  （多入口由 `golden-path` 覆盖；脚手架统一 `forge-cli new app`）
- 伞形 feature `auth-argon2`（Argon2 现为 `forge-auth` 必选依赖）

### Changed

- `MemoryNotesStore` 委托 `MemoryJsonStore`，去掉重复 CRUD 实现
- `basic-api` 用 `Arc<dyn Executor>` 消掉 Memory/Postgres 双份业务逻辑
- Entry 闸：优先 `ResourceDefinition::entries`；`require_entries` 标明为全局策略

### Security

- Admin 审计读取需 `audit.read`，并按资源访问 / record scope / 字段投影过滤
- 写路径执行字段权限（拒绝 mass assignment）；PATCH/PUT 基于未投影行合并，不再抹掉隐藏列
- 登录 `entry` 必须落在用户 `allowed_entries`（不可客户端自选提权）
- PG 行解码按 `INT2/INT4/NUMERIC/UUID/TIMESTAMPTZ` 等分类型读取
- Internal/DI 错误对客户端脱敏；golden-path 登录路由挂限流
- Admin 字段 allow-list 改为 fail-closed；过滤/排序/写入仅接受安全标识符
- PG session token 以 SHA-256 摘要落库；登录不再区分禁用/删除/密码错误
- RateLimit 429 返回 `Retry-After`；请求体读取 10s 超时（408）

### Reliability

- Jobs：`FnJobActorValidator` 可对照目录重校验；PG 队列 lease + 退避 + 死信表
- Migration：PG advisory lock + DDL/版本同事务（尽力）
- 内存事务：generation 冲突时拒绝后提交，避免整表覆盖丢写
- Shutdown：模块 hook 先于 DI shut_down；强制清理带二次超时
- Cancel / ShutdownCoordinator：subscribe-before-check，避免丢通知挂死
- Memory/File 队列：持久化 pending/leased 状态、租约过期回收、指数退避、死信；
  File 重启后可恢复，单进程使用（多进程用 PG）
- 长任务自动续租：Worker 每 `lease/2` 心跳 `renew`；PG 队列校验 `locked_by`，
  租约丢失的旧 worker 不能 complete/abandon
- FileJobQueue 文件格式含 lease 状态；旧格式需清空或迁移（0.1 无兼容层）
- SIGTERM 与 Ctrl-C 均触发优雅关闭；请求体读取带超时
- 静态路由优先于 `{param}` 路由；`Query<T>` 支持 bool/int/百分号解码
- 审计 ID 改为 UUID；PG 审计写入失败改为 `tracing::error!`
- CLI 资源/字段名拒绝路径穿越与元字符；`new app` 无 workspace 时生成独立项目

### Fixed

- Query `?limit=20` 数值/布尔强制转换；百分号解码
- golden-path 默认监听 `3010`（与 README 一致）
- CI：clippy `-D warnings`、dep-edges、`--all-features`
- CI：golden-path HTTP smoke（登录 / 数据范围 / 审计 403 / 入口越权 403）
- Admin 过滤按列类型绑定（BOOLEAN/BIGINT），NULL 使用 SQL 字面量
- CLI 复数修正（`category` → `categories`）

## [0.1.0] — 2026-11-27

### Added

- Kernel：DI / Lifecycle / Module / Config / Context
- Capabilities：Web、Data、Auth、Admin、Agent、Jobs
- Adapters：Axum、Postgres、可选 OTLP（`forge-obs`）
- CLI：`forge new app`、`forge generate resource`
- 黄金路径 `golden-path`：Auth + Refine CRUD + Access + Audit + OpenAPI
- Admin：Scope→SQL、字段权限、写审计（内存 / `PgAuditLog`）、list 分页过滤排序、Entry 闸
- Jobs：`PgJobQueue`、`JobActor` 发起人快照
- CI：fmt / test / Postgres 集成测 / dep-edges

### Notes

- `0.1` 为快速开发底座首个可演示版本；API 稳定性分级见 `STABILITY.md`。
