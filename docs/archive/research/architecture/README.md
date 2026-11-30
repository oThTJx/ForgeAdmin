# 独立架构决策（ADR）

**状态**：按 ADR 实现 Kernel；仓库可大而全，消费方可裁剪（ADR-004）。  
**策略**：[ADR-000](./ADR-000-independent-design.md) 独立设计 + 成熟库；[ADR-004](./ADR-004-composable-harness.md) Harness 组合。

## 当前进度

| 项 | 状态 |
|----|------|
| Kernel MVP | **通过** |
| Web / Data 契约 + 垂直切片 | **通过**（ADR-005/006，`basic-api`） |
| Auth Session 失效 | **通过**（ADR-007） |
| Admin Resource 切片 | **通过**（ADR-008，`forge-admin`） |
| Agent Runtime 切片 | **通过**（ADR-009，`forge-agent` + `agent-cli`） |
| 多入口（多端口）抽象 + Admin HTTP | **通过**（ADR-010，`golden-path`） |
| Jobs Runtime 切片 | **通过**（ADR-011，`forge-jobs` + `jobs-cli`） |
| Postgres Adapter + Migration | **通过**（ADR-012，`forge-data-postgres`；集成测需 URL） |
| Auth/Admin `web` feature + Field 维 | **通过**（ADR-013；`basic-api` 可选 postgres） |
| 伞形 `forge` + Auth async / Pg store | **通过**（ADR-014） |
| AuthGateway + 伞形示例 | **通过**（ADR-015，`forge-api`） |
| PasswordHasher + OpenAPI 骨架 | **通过**（ADR-016） |
| Middleware + ValidatedJson + 持久化 JobQueue | **通过**（ADR-017） |
| PgJobQueue + CORS / RateLimit | **通过**（ADR-018） |
| AccessLog + Worker run_loop | **通过**（ADR-019） |
| AuthSessionMiddleware + Error envelope | **通过**（ADR-020） |
| Router::nest 子栈中间件 | **通过**（ADR-021） |
| Health/Ready + Axum 优雅关停 | **通过**（ADR-022） |
| Timeout + Body 上限 | **通过**（ADR-023） |
| Listen 配置 + Ready 关停 | **通过**（ADR-024） |
| SecurityHeaders 中间件 | **通过**（ADR-025） |
| 405 Method Not Allowed + Allow | **通过**（ADR-026） |
| 可观测 + PgAudit | **通过**（ADR-027，`forge-obs` / `PgAuditLog`） |
| build/adopt 冻结表 | **通过**（ADR-028） |
| Agent = 入口 + Tool | **通过**（ADR-029） |
| ADR-001 依赖禁边检查 | **通过**（`scripts/check-dep-edges.ps1`） |
| P0–P2 路线图勾选 | 见仓库根 [`ROADMAP.md`](../../ROADMAP.md) |

**裁剪方式（业务项目）**：Cargo 不依赖未用 Capability + 不注册对应 Module；无需改 Kernel 源码。

## 文档索引

| 文档 | 内容 |
|------|------|
| [ADR-000](./ADR-000-independent-design.md) | 独立设计 + 成熟库 |
| [ADR-001](./ADR-001-subsystem-boundaries.md) | 子系统依赖禁令 |
| [ADR-002](./ADR-002-authz-and-session.md) | 授权四维 + Session |
| [ADR-003](./ADR-003-kernel-object-model.md) | Kernel 对象模型 |
| [ADR-004](./ADR-004-composable-harness.md) | 大而全 × 可裁剪 / Contribution |
| [ADR-005](./ADR-005-web-runtime.md) | Web Runtime 契约 |
| [ADR-006](./ADR-006-data-runtime.md) | Data Runtime 契约 |
| [ADR-007](./ADR-007-auth-session.md) | Auth / Session 失效 |
| [ADR-008](./ADR-008-admin-runtime.md) | Admin Resource / Scope |
| [ADR-009](./ADR-009-agent-runtime.md) | Agent Run / Tool / Checkpoint |
| [ADR-010](./ADR-010-multi-entry.md) | 多入口（多端口）+ 可扩展 attrs |
| [ADR-011](./ADR-011-jobs-runtime.md) | Jobs 入队 / Worker / 重试 |
| [ADR-012](./ADR-012-data-postgres.md) | PostgreSQL Adapter + Migration 执行器 |
| [ADR-013](./ADR-013-auth-web-feature-and-field.md) | Auth/Admin `web` feature + Field 授权 |
| [ADR-014](./ADR-014-umbrella-and-auth-postgres.md) | 伞形 `forge` + Auth 异步 / Pg Session |
| [ADR-015](./ADR-015-auth-gateway-umbrella-sample.md) | AuthGateway + `forge-api` 伞形消费 |
| [ADR-016](./ADR-016-password-and-openapi.md) | PasswordHasher + OpenAPI 骨架 |
| [ADR-017](./ADR-017-middleware-validate-durable-jobs.md) | Middleware + ValidatedJson + FileJobQueue |
| [ADR-018](./ADR-018-pg-jobs-cors-ratelimit.md) | PgJobQueue + CORS / RateLimit |
| [ADR-019](./ADR-019-access-log-worker-loop.md) | AccessLog Middleware + Worker run_loop |
| [ADR-020](./ADR-020-auth-session-middleware-error-envelope.md) | AuthSessionMiddleware + Error envelope + Logout |
| [ADR-021](./ADR-021-router-nest.md) | Router::nest + 子路由中间件栈 |
| [ADR-022](./ADR-022-health-graceful-shutdown.md) | Health/Ready + Axum 优雅关停 |
| [ADR-023](./ADR-023-timeout-body-limit.md) | TimeoutMiddleware + Body 上限 |
| [ADR-024](./ADR-024-listen-ready-shutdown.md) | HttpListenConfig + Ready 翻转关停 |
| [ADR-025](./ADR-025-security-headers.md) | SecurityHeadersMiddleware |
| [ADR-026](./ADR-026-method-not-allowed.md) | 405 + Allow；put/patch/delete |
| [ADR-027](./ADR-027-observability-audit-pg.md) | TracingAccessLog + forge-obs / PgAuditLog |
| [ADR-028](./ADR-028-build-adopt-freeze.md) | build/adopt 冻结表 |
| [ADR-029](./ADR-029-agent-entry-tool.md) | Agent = 入口 + Tool |
| [AGENT-OPEN-QUESTIONS](./AGENT-OPEN-QUESTIONS.md) | Agent 问题（已由 ADR-009 裁决） |
| [KERNEL-MVP](./KERNEL-MVP-ACCEPTANCE.md) | Kernel 验收 |
| [DI-SPIKE-EXPERIMENTS](./DI-SPIKE-EXPERIMENTS.md) | DI 实验记录 |
| [DESIGN-EVAL-DI-THROUGH-ADMIN](./DESIGN-EVAL-DI-THROUGH-ADMIN.md) | 长文评审 |
