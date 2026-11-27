# ADR-014：伞形 `forge` + Auth 异步存储 / Postgres

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-004 / ADR-007 / ADR-012 / ADR-013

## 决定

### 1. 伞形 crate `forge`

- 仅 **re-export + feature 门闸**，无业务逻辑（落实 ADR-004 §4）。  
- Features：`kernel`（默认）、`web`、`data`、`postgres`、`auth`、`admin`、`agent`、`jobs`、`full`。  
- 业务仍可直接依赖子 crate；伞形为可选糖衣。

### 2. Auth 存储异步化

- `SessionStore` / `UserDirectory` 改为返回 `Future`（与 Data `Executor`、HTTP 一致）。  
- `AuthService` 的 login / authenticate / … 均为 `async`。  
- 内存实现保持；**不**在 sync 路径上 `block_on`。

### 3. Postgres Auth Adapter

- `forge-auth` feature **`postgres`**：`PgUserDirectory` / `PgSessionStore`（sqlx，经 `forge-data-postgres`）。  
- `ensure_schema()` 建 `forge_users` / `forge_sessions`；与业务 Migration 可并存。  
- 无 `postgres` 时 Auth **不**依赖 sqlx。

## 不做什么

- 密码哈希 → **ADR-016**（可插拔；默认明文，feature `argon2`）  
- 强制业务改用伞形 crate  

## 验收

- [x] `cargo check -p forge --features full`  
- [x] `cargo check -p forge --no-default-features --features kernel` 无 web/admin/agent  
- [x] Auth 内存测全绿（async）  
- [x] Pg Auth store 集成测 `#[ignore]` + `FORGE_DATABASE_URL`  
- [x] 禁边：伞形不引入 Kernel→Capability 反向边  
