# ADR-028：build / adopt 冻结表

- **状态**：Accepted
- **日期**：2026-11-27
- **前置**：ADR-000 / ADR-001 / ADR-004

## 决定

快速开发底座只**拥有契约面**；商品化实现优先 adopt。下表冻结后，禁止再开「迷你 ORM / 迷你路由器商品化」专项。

| 面 | Build（自有契约） | Adopt（成熟库 / 外置） | 禁止 |
|----|-------------------|------------------------|------|
| HTTP 语义 | `forge-web` Router / Extract / Middleware / Error envelope | axum 仅 Adapter（`forge-web-axum`） | 再写第二套 HTTP 框架 |
| 数据访问 | `forge-data` Executor / Query AST / Migration / Scope→Condition | sqlx via `forge-data-postgres` | 迷你 ORM、自研连接池 |
| 授权 | 四维 Authz + Session + Entry | — | 把授权下沉到 UI 框架 |
| Admin UI | Refine REST 形状 + Access API | Refine（前端） | 自研 Admin SPA |
| Jobs | enqueue / worker / retry / `JobActor` | PG 队列；Temporal **外置** | 内嵌 Temporal History |
| Agent | Run / Tool / Checkpoint / TraceSink | LLM SDK 或 Python sidecar；Langfuse **外置** | 通用 Planner 框架商品化 |
| 可观测 | `AccessLogSink` / `tracing` 事件 | OTLP（`forge-obs/otel`）、Langfuse | 迷你 APM / 迷你 Langfuse |
| 密码 | `PasswordHasher` 契约 | Argon2 实现 | 自研 KDF |
| 配置 | TOML + env overlay | toml crate | 自研配置 DSL |

## 变更流程

若要破例 Build：先开 ADR 说明「契约缺口」与「为何不能 Adapter」，合并前更新本表。

## 重评说明（非破例）

下列曾被口头「推迟」但**不在上表禁止列**，允许作为 Capability 补齐：

- `forge-auth` → 可选 `jobs` feature：`DirectoryJobActorValidator`（Jobs 不反向依赖 Auth）
- OpenAPI：`bearerAuth` + `ErrorEnvelope` 组件（仍不做 schema codegen）
- CLI：`generate --wire` 标记接线（仍不自研 Admin SPA）

CSRF：Bearer 默认路径不适用；仅当引入 Cookie 会话时再开 ADR。
