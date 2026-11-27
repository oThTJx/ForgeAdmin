# ADR-006：Data Runtime 契约

- **状态**：Accepted
- **日期**：2026-11-26
- **前置**：KERNEL-MVP、ADR-001/004

## 决定

1. **`forge-data`**：Statement / Executor / Transaction / Query AST / Row / Migration 契约；**不**依赖具体驱动。  
2. Adapter 见 [ADR-012](./ADR-012-data-postgres.md)；V1 先用 **内存 Executor** 验证事务与查询管道（已通过）。  
3. **禁止**强制通用 CRUD Repository；业务自建 Trait。  
4. **默认不**为每个 HTTP 请求开事务；显式 `transaction` / `begin`。  
5. Query AST 用于可安全改写的列表/过滤；复杂 SQL 保留 Raw `Statement`。  
6. 写操作与 Admin Data Scope 将来共用 AST；本阶段先落地 AST + 参数化 Statement。

## 不做什么（本阶段 / 已移交）

- 真实 PostgreSQL 连接池、Migration 执行器 → **ADR-012**  
- 自动读写分离（仍 Deferred）

## 验收

- [x] `forge-data` 测试：内存库 insert/select + 显式事务 commit/rollback。  
- [x] Kernel / Web 可不依赖 `forge-data`（`minimal-kernel` 不引 data）。  
- [x] Query AST 能编译为 Statement（占位 Dialect）。  
