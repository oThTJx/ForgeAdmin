# 优先级矩阵（Forge Admin）

指标：**规范可执行、AI 可复现、产品模块可上线**（不以 codegen / 向导为主路径）。  
权威约定：[`STANDARDS.md`](STANDARDS.md) · [`AGENTS.md`](../AGENTS.md)。

## 当前主线

| # | 项 | 状态 |
|---|---|------|
| S1 | 标准文档 + Cursor/Agent 规则 + `check-standards` | **完成** |
| S2 | 系统模块发行化（审计筛选导出、死信重试/丢弃、通知种子） | **完成** |
| S3 | 可选 PG 集成测（`scripts/ci-pg.sh`，`FORGE_DATABASE_URL`） | **完成** |
| S4 | OpenAPI 深度（资源/错误 schema 对齐） | **完成**（`openapi_catalog` + CRUD 文档） |
| S5 | 用规范交付一个真实 3～5 表业务 | **完成**（`crates/modules/forge-module-crm`，feature `crm`） |
| S6 | 清扫传统路径（codegen / 双 SPA / Refine 多路由特例） | **完成** |
| S7 | 五套自包含模板前端（Ant Design Pro / shadcn / vben / soybean / TailAdmin） | **完成** |
| S8 | 平台 Superpowers（Admin meta、远程扩展、安全门禁、bench、templates、acceptance） | **完成**（Plan 06；证据见 `docs/superpowers/baselines/2026-12-01-platform-acceptance.md`） |

## 已完成底座（摘要）

P0–P2 历史项（Auth、Admin CRUD、Scope→SQL、字段权限、审计、多入口、Jobs PG、OpenAPI、分页过滤、obs、Agent Tool、ADR-028 冻结）均已落地，细节见 git 历史与 CHANGELOG。

业务模块 = 按 STANDARDS 写 `crates/modules/forge-module-*` 并挂到 Bundle/Profile（AI 或人类）。`forge new app` 仅可选宿主脚手架；**已移除** `forge generate` / `--wire` / Extension 世界观。

## 约束

| 项 | 裁决 |
|----|------|
| 自研 Admin SPA / 迷你 ORM / Temporal History / 迷你 Langfuse | **冻结**（ADR-028）；产品前端仅 `apps/forge-admin/web` |
| Filament Form DSL / 在线低代码向导 / codegen 主路径 | **不做**（规范 + AI 生成替代） |
| 多套 `web-*` 壳 / 根 `packages/admin-*` | **不做**（已删除，禁止回潮） |
| examples 下第二套产品 SPA | **不做**（仅保留 HTTP smoke） |
| 审计与业务同事务 / 哈希链 | 仍推迟（P3） |
| 双提交 CSRF | 同源 Cookie 场景已够用；跨站再补 |
| Jobs↔Auth Directory 适配器 | 已解锁 |

## 刻意不做（持续）

- 自研第二套 Admin SPA / Temporal History 内嵌 / 迷你 Langfuse / 迷你 ORM
- Extension / plugins / capabilities 世界观
- 审计失败回滚业务写
- 以代码生成器 / Web 向导作为产品卖点
