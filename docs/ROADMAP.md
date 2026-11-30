# 优先级矩阵（Forge Admin）

指标从「向导生成 CRUD」转为：**规范可执行、AI 可复现、产品模块可上线**。  
权威约定：[`STANDARDS.md`](STANDARDS.md) · [`AGENTS.md`](../AGENTS.md)。

## 当前主线

| # | 项 | 状态 |
|---|---|------|
| S1 | 标准文档 + Cursor/Agent 规则 + `check-standards` | **完成** |
| S2 | 系统模块发行化（审计筛选导出、死信重试/丢弃、通知种子） | **完成** |
| S3 | 可选 PG 集成测（`scripts/ci-pg.sh`，`FORGE_DATABASE_URL`） | **完成** |
| S4 | OpenAPI 深度（资源/错误 schema 对齐） | **完成**（`openapi_catalog` + CRUD 文档） |
| S5 | 用规范交付一个真实 3～5 表业务 | **完成**（`plugins/forge-plugin-crm`，feature `crm`） |

## 已完成底座（摘要）

P0–P2 历史项（脚手架、Auth、Admin CRUD、Scope→SQL、字段权限、Refine Provider、审计、多入口、Jobs PG、OpenAPI 基础、分页过滤、obs、Agent Tool、ADR-028 冻结）均已落地，细节见 git 历史与 CHANGELOG。

`forge generate resource` / CLI `--wire` 保留为**可选**辅助，**不是**扩展主路径；扩展 = 按 STANDARDS 写插件（AI 或人类）。

## 约束

| 项 | 裁决 |
|----|------|
| 自研 Admin SPA / 迷你 ORM / Temporal History / 迷你 Langfuse | **冻结**（ADR-028） |
| Filament Form DSL / 在线低代码向导 | **不做**（规范 + AI 生成替代） |
| 审计与业务同事务 / 哈希链 | 仍推迟（P3） |
| 双提交 CSRF | 同源 Cookie 场景已够用；跨站再补 |
| Jobs↔Auth Directory 适配器 | 已解锁 |

## 刻意不做（持续）

- 自研 Admin SPA / Temporal History / 迷你 Langfuse / 迷你 ORM
- 审计失败回滚业务写
- 以代码生成器 Web 控制台作为产品卖点
