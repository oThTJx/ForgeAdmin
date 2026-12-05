# 优先级矩阵（Forge Admin）

指标：**规范可执行、AI 可复现、产品可启动**（不以 codegen / 向导为主路径）。  
权威约定：[`STANDARDS.md`](STANDARDS.md) · [`AGENTS.md`](../AGENTS.md)。  
对外叙事：类型化契约单源 + 编译期裁剪 + fail-closed + 单二进制。

## 0.1.x — Release readiness（`v0.1.0`）

Plan 0：[Release Readiness and Contract Fidelity](superpowers/plans/2026-12-04-comprehensive-review-remediation.md) **已完成**；tag `v0.1.0`。

| # | 项 | 状态 | 证据 |
|---|---|---|---|
| R1 | 内嵌 profile / 任意 CWD 启动 | 已落地 | `forge-compose` embedded profile；host `--profile` / `FORGE_PROFILE_DIR` |
| R2 | link-time Module registry + feature fail-closed | 已落地 | `forge-kernel` inventory；`scripts/check-registry-matrix.*` |
| R3 | 单一 host：`--profile` / `--role`（Admin \| Minimal） | 已落地 | `apps/forge-admin/server`；`apps/api-minimal` / `apps/worker` 为 profile 目录 |
| R4 | 启动期 DI 校验 | 已落地 | host `build` 缺绑定失败 |
| R5 | SQL 错误分类 + CJK query decode | 已落地 | `forge-admin-runtime` / `forge-web` / axum adapter tests |
| R6 | schema 派生 Admin 资源表 | 已落地 | `web/src/admin/resources/derive.ts` + i18n coverage |
| R7 | 文档叙事与门禁诚实化 | 已落地 | `scripts/check-docs-links.mjs`；本文件；`scripts/ci.sh` |
| R8 | 登录锁定按 `(username, IP)` + 硬锁升级 | 已落地 | `forge-auth` `login_lockout`；`PeerAddr` |
| R9 | 优雅关闭 join 各 role 任务 | 已落地 | `RoleRuntime::shutdown`；`role_shutdown` |
| R10 | 安全审计硬失败 | 已落地 | `scripts/security-audit.*` + self-test |
| R11 | a11y 图标按钮与对比度门禁 | 已落地 | `web/tests/a11y/*` |

## 已落地底座（摘要，有测试/门禁）

| 域 | 说明 | 证据入口 |
|----|------|----------|
| Auth / RBAC / Scope→SQL / 字段权限 / 审计 | deny-by-default AdminRuntime 写路径 | `cargo test -p forge-auth -p forge-admin-runtime` |
| Jobs PG / OpenAPI / 分页过滤 / obs | 运行时能力 | workspace tests + `scripts/ci.sh` |
| 样本业务 | `forge-module-orders` + `forge-module-crm` | Admin registry + schema drift gate |
| 组合词汇 | Module / Bundle / Profile / Seam / Contribution | [`STANDARDS.md`](STANDARDS.md)；`scripts/check-standards.*` |
| 单一产品前端 | Ant Design Pro at `apps/forge-admin/web` | [`FRONTENDS.md`](FRONTENDS.md)；`node scripts/check-admin-frontends.mjs` |

业务模块 = 按 STANDARDS 写 `crates/modules/forge-module-*` 并挂到 Bundle/Profile。  
`forge new app` 仅可选宿主脚手架；**已移除** `forge generate` / `--wire` / Extension 世界观。

## 0.2+（进行中）

| 版本 | 内容 | 计划 |
|------|------|------|
| 0.2 | 只读 MCP 元工具（`AdminResourceSpec` → `admin.list_resources` 等） | **已落地**：`mcp_admin_tools` + `forge-mcp` stdio；不依赖 Capability catalog |
| 0.2 | Capability catalog / 模块生态 | [Plan 1](superpowers/plans/2026-12-04-foundation-contracts-plan.md)（[ADR-022](ADR/022-contribution-contract-metadata.md) 已批准：Capability = Contribution 携带的从属契约元数据）· [Plan 2](superpowers/plans/2026-12-04-module-ecosystem-plan.md) |
| 0.3 | 模块链接、HTTP MCP、运营/客户助手、可选依赖；受控 metrics/`analytics.snapshot` 缝已落地 | **已落地**（`feature/projections`）：Plan 3A + 3B Tasks 8–12；[Plan 2](superpowers/plans/2026-12-04-module-ecosystem-plan.md) Task 11 |
| 0.4 | KB（audience + citations） | **已落地（MemoryKb + indexer）**：3B Task 13；host `assistant`→`assistant-kb` 启动时装载 `scripts/kb/out/index.json`。`index.sql`/`to_tsvector` 为后续 PG FTS，尚无 live reader |
| 0.5 | Durable agent runs + case-analysis tracer | **已落地**：[Plan 5](superpowers/plans/2026-12-04-durable-agent-runs-plan.md)；host `agent-run`→`PgRunStore` + `RunsGateway` DI |

程序总序见 [`superpowers/README.md`](superpowers/README.md)。Plan 0 已关闭；0.3–0.5 实现列车在 `feature/projections`。

## 约束

| 项 | 裁决 |
|----|------|
| 自研 Admin SPA / 迷你 ORM / Temporal History / 迷你 Langfuse | **冻结**（ADR-028）；产品前端仅 `apps/forge-admin/web` |
| Filament Form DSL / 在线低代码向导 / codegen 主路径 | **不做**（规范 + AI 生成替代） |
| 多套 `web-*` 壳 / 根 `packages/admin-*` | **不做**（已删除，禁止回潮） |
| examples 下第二套产品 SPA | **不做**（仅保留 HTTP smoke） |
| 审计与业务同事务 / 哈希链 | 仍推迟 |
| 双提交 CSRF | 同源 Cookie 场景已够用；跨站再补 |

## 刻意不做（持续）

- 自研第二套 Admin SPA / Temporal History 内嵌 / 迷你 Langfuse / 迷你 ORM
- Extension / plugins / capabilities 世界观
- 审计失败回滚业务写
- 以代码生成器 / Web 向导作为产品卖点
- 0.1.x 引入任何 LLM 运行时依赖
