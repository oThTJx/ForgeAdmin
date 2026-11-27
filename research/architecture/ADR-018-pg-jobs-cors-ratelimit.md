# ADR-018：PgJobQueue + CORS / RateLimit

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-011 / ADR-012 / ADR-017

## 决定

### 1. Async `JobQueue`

- `enqueue` / `dequeue` / `len` 返回 `JobQueueFuture`，便于 IO 型适配器。  
- `MemoryJobQueue` / `FileJobQueue` 同步逻辑包进 async；契约统一。

### 2. `PgJobQueue`（`forge-jobs` feature `postgres`）

- 表 `forge_jobs`；`dequeue` 用 `FOR UPDATE SKIP LOCKED` 事务认领并删除。  
- `ensure_schema` 幂等建表；依赖可选 `forge-data-postgres` / sqlx。  
- 伞形：`jobs-postgres` = `jobs` + `postgres` + `forge-jobs/postgres`。  
- `jobs-cli`：`FORGE_DATABASE_URL` + `--features postgres` 可选走 Postgres。

### 3. Web：CORS + 限流

- `CorsMiddleware`：响应加 CORS 头；`OPTIONS` → `204` 短路。  
- `RateLimitMiddleware`：固定窗口、内存计数；键取 `x-forwarded-for` / `x-real-ip`。  
- 超限 → `WebError::TooManyRequests`（429）。  
- 仍是 HTTP 无关洋葱层；**不**引入 tower-http。

## 不做什么

- 延迟/优先级队列、死信、多租户隔离表  
- Redis / 分布式限流、按路由差异化配额  
- 完整 CORS 凭证 / 动态 Origin 白名单 DSL  

## 验收

- [x] JobQueue 全异步；Memory / File / Worker 单测  
- [x] `PgJobQueue` 实现 + ignored 集成测（需 `FORGE_DATABASE_URL`）  
- [x] Cors / RateLimit 导出与单测；`forge-api` 挂层  
- [x] 伞形 `jobs-postgres`；`check-dep-edges` 通过  
