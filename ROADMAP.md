# 90 天优先级矩阵（快速开发底座）

指标：`time-to-first-CRUD`、黄金路径 CI（含 PG）、新 Resource 步骤数（目标 ≤3：generate → migrate → 刷新）。

## P0 — 黄金路径能跑通

| # | 项 | 状态 |
|---|---|------|
| 1 | 一键脚手架 `forge new app` | **完成** |
| 2 | 认证产品化（Argon2、Session TTL、Bearer） | **完成** |
| 3 | Admin CRUD HTTP + 稳定错误码 | **完成** |
| 4 | Scope → 真实 SQL（PG 集成测） | **完成** |
| 5 | 字段权限端到端（读投影 + 写侧拒绝 mass assignment + PATCH 保隐藏列） | **完成** |
| 6 | Refine Data/Auth/Access Provider 样例 | **完成** |
| 7 | CI：fmt + clippy `-D warnings` + dep-edges + test `--all-features` + PG + golden-path smoke | **完成** |

## P1 — 能托住真实业务

| # | 项 | 状态 |
|---|---|------|
| 8 | `forge generate resource`（migration + def + Refine stub） | **完成**（路由需手工 wire，有 snippet） |
| 9 | 写操作审计（内存 / PG）+ Admin 可查（`audit.read` + scope/字段投影） | **完成** |
| 10 | 多入口最小可用（用户 `allowed_entries` + Resource/Policy Entry 闸） | **完成** |
| 11 | Jobs 持久化（PG lease/退避/死信）+ 发起人快照 + actor 重校验钩子 | **完成** |
| 12 | OpenAPI 挂黄金路径 + 错误 envelope（内部错误脱敏） | **完成** |
| 13 | 开源包装：README / ARCHITECTURE / CHANGELOG / SemVer 分级 | **完成** |
| 13b | Migration advisory lock + 事务应用；内存 tx generation；Shutdown 顺序/超时 | **完成** |
| 13c | 登录限流（golden-path）；请求体上限（Axum adapter） | **完成** |

**P1 出口**：用底座上线一个内部真实小系统（3～5 张表）— **产品侧验收，不在本仓库自动完成**。

### 约束重评（2026-11-27）

| 原「刻意不做 / 推迟」 | 裁决 | 理由 |
|----------------------|------|------|
| Jobs↔Auth Directory 适配器 | **已解锁** | 低成本、修 Session 同款陈旧风险；`forge-auth/jobs` → `DirectoryJobActorValidator` |
| CSRF 全方案 | **部分落地** | SPA 用 HttpOnly `forge_session` + SameSite=Lax（同源 `/api` 代理）；跨站仍靠 Lax；双提交 CSRF 仍推迟 |
| 审计与业务同事务 / 哈希链 | **仍推迟（P3）** | 有价值，但需 Data 事务跨 Capability 协议；非 0.1 阻断 |
| 自研 Admin SPA | **维持冻结** | Adopt Refine（ADR-028） |
| Temporal History / 迷你 Langfuse / 迷你 ORM | **维持冻结** | 正确外置 / adopt |
| 通用 Agent Planner / LangGraph | **维持冻结** | ADR-029；Tool 环即可 |
| OpenAPI 深度 / CLI `--wire` | **应补齐** | 对比 FastAPI/Loco DX 的真实短板，非架构禁区 |

## P2 — 加速与克制

| # | 项 | 状态 |
|---|---|------|
| 14 | list 分页 / 过滤 / 排序（与 Scope 组合） | **完成** |
| 15 | 可观测：`TracingAccessLog` + `forge-obs`（可选 OTLP）；Langfuse 外置 | **完成**（契约层） |
| 16 | Agent = 入口 + Tool（permission 复用；LLM sidecar） | **完成**（ADR-029；不扩 Planner） |
| 17 | build/adopt 冻结表 | **完成**（ADR-028） |

## 刻意不做（持续）

- 自研 Admin SPA / Temporal History / 迷你 Langfuse / 迷你 ORM
- 审计失败回滚业务写
