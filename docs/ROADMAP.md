---
audience: maintainer
status: active
title: 优先级矩阵（Forge Admin）
---

# 优先级矩阵（Forge Admin）

指标：**规范可执行、AI 可复现、产品可启动**（不以 codegen / 向导为主路径）。
权威约定：[`STANDARDS.md`](STANDARDS.md) · [`AGENTS.md`](../AGENTS.md)。
本文件是状态快照，不是规范；与规范冲突时以 STANDARDS / ADR 为准。

## 0.1.x — Release readiness（`v0.1.0`）

`v0.1.0` tag 保留；全量门禁证据仍按 [`RELEASE.md`](RELEASE.md) 补齐。

| # | 项 | 状态 | 证据 |
|---|---|---|---|
| R1 | 内嵌 profile / 任意 CWD 启动 | 已落地 | `forge-compose` embedded profile；host `--profile` / `FORGE_PROFILE_DIR` |
| R2 | explicit Module registry + feature fail-closed | 已落地 | `apps/forge-admin/server/src/module_registry.generated.rs`；`scripts/check-registry-matrix.*` |
| R3 | 单一 host：`--profile` / `--role`（Admin \| Minimal） | 已落地 | `apps/forge-admin/server`；`apps/api-minimal` / `apps/worker` 为 profile 目录 |
| R4 | 启动期服务绑定校验 | 已落地 | host `build` 缺绑定失败 |
| R5 | SQL 错误分类 + CJK query decode | 已落地 | `forge-admin-runtime` / `forge-web-axum` tests |
| R6 | schema 派生 Admin 资源表 | 已落地 | `web/src/core/resources/derive.ts` + i18n coverage |
| R7 | 文档叙事与门禁诚实化 | 已落地 | `scripts/check-docs-links.mjs`；本文件；`scripts/ci.sh` |
| R8 | 登录锁定按 `(username, IP)` + 硬锁升级 | 已落地 | `forge-auth` `login_lockout`；`PeerAddr` |
| R9 | 优雅关闭 join 各 role 任务 | 已落地 | `RoleRuntime::shutdown`；`role_shutdown` |
| R10 | 安全审计硬失败 | 已落地 | `scripts/security-audit.*` + self-test |
| R11 | a11y 图标按钮与对比度门禁 | 已落地 | `web/tests/a11y/*` |

## 已补齐范围（2026-12-14）

租户治理、AI 控制面、标准商城（单商/多商）、购物车、优惠券、满减、限时秒杀、拼团、砍价、积分商城、RMA 退货、物流事件、评价、发票、订单通知、支付网关回调、销售报表、商品搜索、商户币种与税率、三层两级分销、内容模块（页面/轮播/公告）均已落地。剩余为独立产品方向（承运商 API 轮询、地区税制、PDF 发票渲染、汇率换算、独立 C 端店面），不属于当前商城核心闭环。

## 已落地底座（摘要，有测试/门禁）

| 域 | 说明 | 证据入口 |
|----|------|----------|
| Auth / RBAC / Scope→SQL / 字段权限 / 审计 | deny-by-default AdminRuntime 写路径 | `cargo test -p forge-auth -p forge-admin-runtime` |
| Jobs PG / OpenAPI / 分页过滤 / obs | 运行时能力 | workspace tests + `scripts/ci.sh` |
| 样本业务 | `forge-module-crm` | Admin registry + schema drift gate |
| 消息底座 | `forge-module-messaging`（收件箱 / 广播 / Log 通道 / Realtime 推送） | core：`base` + `worker` bundle；`-api` 发布面 |
| 产品商城 | single/multi merchant commerce（默认 `commerce` bundle） | [`COMMERCE.md`](COMMERCE.md)；`cargo test -p forge-module-mall --features postgres` |
| 生态证明 | distribution（默认 `commerce` bundle；strip matrix 证明可裁剪） | `modules.toml` + strip matrix |
| 组合词汇 | Module / Bundle / Profile / Seam / Contribution | [`STANDARDS.md`](STANDARDS.md)；`scripts/check-standards.*` |
| 单一产品前端 | Ant Design Pro at `apps/forge-admin/web` | [`FRONTENDS.md`](FRONTENDS.md)；`node scripts/check-admin-frontends.mjs` |

业务模块 = 按 STANDARDS 写 `crates/modules/<kind>/forge-module-*` 并挂到 Bundle/Profile。
`forge new app` 仅可选宿主脚手架；**已移除** `forge generate` / `--wire` / Extension 世界观。

## 0.2+（已落地）

| 版本 | 内容 | 证据 |
|------|------|------|
| 0.2 | 只读 MCP 元工具（`AdminResourceSpec` → `admin.list_resources` 等） | HTTP host 接真实 `AdminRuntime`；stdio 通过 `--host-url` 代理到同一 `/mcp` 权限/审计链路 |
| 0.2 | Capability catalog / 模块生态 | host 预检 + `forge inspect --json` 输出 Contribution 观测（[ADR-022](ADR/022-contribution-contract-metadata.md)） |
| 0.3 | 模块链接、HTTP MCP、运营/客户助手、可选依赖；受控 metrics / `analytics.snapshot` 缝 | 模型网关、Capability ToolSource、签名客户会话与 PG 会话存储已接 host |
| 0.4 | KB（audience + citations） | PG FTS `docs.search`、audience 过滤、版本校验和 citations；MemoryKb 仅用于测试 |
| 0.5 | Durable agent runs + case-analysis tracer | host executor、PG dedupe、对象存储 artifacts、review 恢复和 case-analysis tracer |

## 竞争缺口补齐（进行中）

| 项 | 状态 | 证据 |
|----|------|------|
| 多租户产品路径 | **已落地** — `FORGE_TENANT_MODE=single\|multi`（ADR-031）；host IT 样板用 `multi`；CRM/mall 隔离 | [`ops/MULTI-TENANCY.md`](ops/MULTI-TENANCY.md) · [ADR-031](ADR/031-foundational-multi-tenancy.md) |
| MFA / WebAuthn / API Key 可发现 | status API + Profile；WebAuthn **Stable (scoped)** 登录 MFA（ES256） | [`ops/ENTERPRISE-AUTH.md`](ops/ENTERPRISE-AUTH.md) |
| Host / system 瘦身 + `*-api` | **Partial** — OpenAPI shards + CRUD harvest + `forge-module-system-api` + recipients→messaging + ADR-024 LOC soft gate；`ai.rs`/`ops.rs` allowlisted | [ADR-024](ADR/024-host-thinness-budget.md) |
| Docs / DX 硬化 | 阅读路径 + claims 硬化 | [`AI-COLLABORATION.md`](AI-COLLABORATION.md) · `scripts/check-docs-*.mjs` |
| 审计与写路径一致 | 策略文档；host 已同库 UoW+audit | [`ops/AUDIT-CONSISTENCY.md`](ops/AUDIT-CONSISTENCY.md) |
| Temporal 运维样板 | 文档（FailClosed + 无 History 内嵌） | [`ops/WORKFLOW-TEMPORAL.md`](ops/WORKFLOW-TEMPORAL.md) |
| 搜索分级 | L0/L1/L2 文档 | [`ops/SEARCH.md`](ops/SEARCH.md) |
| 浏览器 e2e 门禁 | 可选 `REQUIRE_E2E=1` / `GOLDEN=1` → `e2e-admin` + `ui-golden-path.mjs` | [`FRONTENDS.md`](FRONTENDS.md) |
| Day-2 可观测 / runbook | `/ready` 依赖检查、`forge_domain_failures_total`、worker probe | [`ops/RUNBOOKS.md`](ops/RUNBOOKS.md) · [`ops/DASHBOARDS.md`](ops/DASHBOARDS.md) |
| OpenAPI 客户端 | 导出与生成指南 | [`ops/OPENAPI-CLIENTS.md`](ops/OPENAPI-CLIENTS.md) |
| AI authoring 夹具 | AllFixtures + event-consumer patterns + evidence | `scripts/ai-authoring/` |
| `v0.2.0` 发版证据 | 文档就绪；全量 `ci.sh` / workspace tests / tag 待跑 | [`RELEASE.md`](RELEASE.md) |

## 约束

| 项 | 裁决 |
|----|------|
| 自研 Admin SPA / 迷你 ORM / Temporal History / 迷你 Langfuse | **冻结**（STANDARDS §0 / AGENTS 硬规则） |
| Filament Form DSL / 在线低代码向导 / codegen 主路径 | **不做**（规范 + AI 生成替代） |
| 多套 `web-*` 壳 / 根 `packages/admin-*` | **不做**（已删除，禁止回潮） |
| examples 下第二套产品 SPA | **不做**（仅保留 HTTP smoke） |
| 审计与业务同事务 / 哈希链 | 仍推迟 |
| 双提交 CSRF | 同源 Cookie 场景已够用；跨站再补 |
