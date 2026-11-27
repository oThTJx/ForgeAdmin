# ADR-012：PostgreSQL Adapter + Migration 执行器

- **状态**：Accepted（切片通过）
- **日期**：2026-11-27
- **前置**：ADR-006；Memory Executor 已验收

## 决定

1. **`forge-data`** 补齐 **Migration 契约**（`Migration` / `MigrationStore` / `Migrator`）；与驱动无关，内存 Store 可单测。  
2. **`forge-data-postgres`**：首个 Data Adapter；用 **sqlx**（tokio + postgres）实现 `Executor` / `Transaction` / `MigrationStore`。  
3. sqlx 为 **候选锁定的首个实现**，非 Kernel 依赖；换驱动另开 Adapter crate，不改契约。  
4. 参数占位符沿用 Postgres `$1..$n`（与 `SelectQuery::compile_placeholder` 一致）。  
5. 集成测试默认 `#[ignore]`；设置 `FORGE_DATABASE_URL` 后手工/CI 解开。  
6. Kernel / Web / Admin / Agent **不**依赖本 Adapter；业务按需 Cargo 引入。

## 不做什么

- MySQL / SQLite Adapter（另 ADR）  
- 自动读写分离、Schema diff、squashing  
- 在 `forge-data` 内引入 sqlx  

## 验收

- [x] `forge-data`：Migrator + MemoryMigrationStore 单测（apply 顺序、跳过已应用、幂等）  
- [x] `forge-data-postgres`：实现 Executor/Transaction/MigrationStore；无 Web/Admin/Agent 依赖  
- [x] `scripts/check-dep-edges.ps1` 含本 crate  
- [x] 无 `FORGE_DATABASE_URL` 时 `cargo test --workspace` 仍全绿（集成测 ignore）  
