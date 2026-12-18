# TenantProduct 实例作用域与分层配置实施计划

**Goal:** 落地 [TenantProduct 实例作用域与分层配置设计](../specs/2026-12-18-tenant-product-scoping-design.md)：稳定产品实例、三层配置作用域、产品业务数据隔离、Context/RLS/任务事件传播与前端适配；pre-release 基线重置，不做迁移/兼容。  
**Spec:** [../specs/2026-12-18-tenant-product-scoping-design.md](../specs/2026-12-18-tenant-product-scoping-design.md)  
**Supersedes:** 2026-12-17 计划中“业务连接只加 deployment/tenant、不加 product 列”的约束。

## Global Constraints

- 删除旧 `forge_tenant_products` 分配表语义，替换为 `forge_tenant_product_instances`（稳定 id、软卸载保留）。
- 三层配置作用域 `Platform(deployment) | Tenant | TenantProduct`；**禁止跨作用域隐式 fallback**。
- 业务数据按 `tenant_product_id` 隔离；身份与租户资产保持 `tenant_id`；平台不读取租户业务数据。
- Context/RLS/Job/Event/Queue 全链路携带 product 维度；缺失产品上下文的产品读写 fail closed。
- 所有 schema/API 变更直接改基线（fresh DB 重建），刷新 migration lock，不写兼容/回填代码。
- 仅用户要求时 commit；提交信息中文。

## File map

| 区域 | 路径 |
|---|---|
| 实例模型 | system 模块基线/`ensure_schema`/`catalog`/`memory_tenants`/`pg_tenants`、租户/产品/初始化路径 |
| 会话/上下文 | `forge-auth` session/service/postgres/redis/middleware/extract、`forge-kernel` tenant_context/id/attr、`forge-data-postgres` pool |
| 配置作用域 | `forge-contracts/settings`、`forge-module-settings`、hosted integrations/ai/payment/messaging-business 迁移与路由、前端 `admin-api`/scope resolver/设置页/产品页 |
| 业务数据 | mall/cms/crm/distribution/payment/ai/messaging-business 基线、存储、store 查询、schema 门禁 |
| RLS/门禁 | `apps/forge-admin/server/src/database/rls/*`、`rls/mod.rs`、`scripts/check-tenant-schema.mjs` |
| Jobs/Events | `forge-contracts/events`/data outbox、`forge-events`、`forge-jobs`、`forge-admin-runtime` outbox/audit、workers |
| 生成物 | OpenAPI/admin-schema/generated.ts/active-keys/bundled-pages |

---

## T1：TenantProduct 实例模型

- [x] 基线替换 `forge_tenant_products` → `forge_tenant_product_instances`（id/tenant_id/product_id/status/assigned/updated，唯一 `(tenant_id, product_id)`, 状态 active|disabled|uninstalled）；更新 `pg_catalog` `SCHEMA_SQL`。
- [x] `TenantStore` 增加实例读取/解析/核对方法；`update_tenant_with_products` 与 `provision_tenant` 保留实例 id、软卸载未保留项、重装复用 id；内存与 PG 双实现。
- [x] 租户开通/对齐（`tenant_provision`/`product_bootstrap`/`feature_gate`）切到实例；单租户默认实例稳定；产品 `product_in_use` 只看 active/已安装实例。
- [x] 测试：创建/对齐/取消/重装实例 id 稳定；旧表/旧列不存在。

## T2：Session / CurrentUser / 上下文

- [x] `SessionRecord` 增加 `tenant_product_id`；合法组合校验（product 必需，其他必须为空）；DB/Redis/Memory 持久化与 schema 更新。
- [x] 登录/产品选择/壳切换：产品候选返回 `tenant_product_id`；bind 校验 active 实例并写入 session；切租户/切产品/回底座轮换 id 与清/设实例。
- [x] `/auth/me` / identity 返回 `tenant_product_id` 与壳作用域；前端产品选择/上下文指示使用实例。
- [x] `CurrentUser`/中间件增加 `tenant_product_id`；kernel 增加 `TenantProductScope` task-local（`with_tenant_product`/`current_tenant_product_id`）；中间件设置 tenant+product 上下文。
- [x] `PgDatabase` 池 key 按 tenant+product 区分，`after_connect` 设置 `app.tenant_product_id`；无产品上下文设为空串。
- [x] 测试：会话非法组合拒绝、切壳轮换、me 字段、上下文与 PG 池设置。

## T3：配置作用域 Platform / Tenant / TenantProduct

- [x] `SettingsScope`/`SettingsWriteAuthority` 增加 `TenantProduct`；schema 增加 `tenant_product_id` 与约束/唯一索引；service 严格按显式作用域读取/写入（移除跨层 fallback）；routes 按壳解析并校验 pinned 实例；权限码与菜单种子；测试覆盖三层隔离/无 fallback/越权拒绝。
- [x] integrations：`ConnectionScope::{Deployment,Tenant,TenantProduct}`；迁移/存储（memory+PG）/路由/前端 resolver 与 API 传参；`integration_applications`/`integration_merchant_credentials` 同步加作用域；测试三层隔离。
- [x] AI：`ConnectionScope` 增加 TenantProduct；provider connection 迁移/存储/路由/前端；平台 bootstrap/default 与产品配置分离无 fallback；测试。
- [x] messaging-business：`BusinessConfigScope` 增加 TenantProduct；model/store/routes/迁移/前端页作用域；测试。
- [x] payment：`payment_bindings`/`payment_methods` 作用域扩展；路由校验与存储查询支持三层；前端支付配置页发对应 scope；测试。
- [x] 前端 scope resolver 按 `identity.scope` 返回 deployment/tenant/tenant_product；所有配置 API 发送显式 data_scope；设置页按壳展示对应 scope。

## T4：业务数据 TenantProduct 隔离 + RLS

- [x] 业务表清单与分类：mall 全表（含原无 tenant_id 子表补 tenant_id+tenant_product_id）、cms_content、crm_*、distribution_*、payment_attempts/notifications/refunds/rate_limits、AI invocation/attempt/media_job/usage_daily/budget 账本及产品配置关联表；列默认 `current_setting('app.tenant_product_id', true)`（空→NULL，NOT NULL fail closed）、索引/检查。
- [x] RLS 生成器：识别 `tenant_product_id` 表；tenant 池要求 tenant_id + tenant_product_id 匹配且非空；配置表按 data_scope 三分支；platform 池不读取租户产品业务数据；更新 exempt/分类门禁与 `rls/mod.rs`。
- [x] schema 门禁（`check-tenant-schema.mjs`）：产品模块表必须显式 `tenant_product_id NOT NULL`/check/index，tenant 表不得误带；配置表三分支约束校验。
- [x] Store/路由：产品业务查询在 product 上下文执行；Memory store 适配 product 维度（至少核心 store/测试夹具）；缺失 product 上下文 fail closed。
- [x] 测试：同租户 P1/P2 数据隔离、跨租户隔离、无产品上下文拒绝、取消产品不删除其他产品数据。

## T5：Jobs / Events / Outbox 传播

- [x] `EventEnvelope`/`PendingEvent`/`JobEnvelope`/`JobInvokeContext` 增加 optional `tenant_product_id`；job/outbox schema 加列（默认空）；序列化兼容当前新格式。
- [x] 入队/发事件时从当前上下文自动写 product id；relay/worker 执行时设置 tenant+product 上下文；claim 仍 Global。
- [x] 测试：产品上下文任务/事件携带 product，worker 上下文有产品；缺失 product 的 product 读写 fail closed。

## T6：前端/生成物/文档/门禁

- [x] 产品/租户/设置/配置 UI 适配实例与作用域；`/auth/me` 类型更新；测试更新。
- [x] 重新生成 `admin-schema.json`/`generated.ts`/`active-keys.ts`/`bundled-pages.ts`，OpenAPI paths/schema 同步。
- [x] 更新 ADR-030/031、UPGRADING、MULTI-TENANCY、CONFIGURATION；说明三层作用域、稳定实例、软卸载、上下文/RLS、Hosted 消费模型。
- [x] 门禁：`check-standards`、`check-dep-edges`、`check-admin-frontends`、`check-migrations`、docs 检查、tenant schema 检查、SKU strip、前后端测试全绿。

## T7：复查缺口收口（2026-12-18 复查）

- [x] 成员/公开产品业务路由显式 `X-Forge-Tenant-Product` 头 + active 实例校验；租户级成员身份/收件箱路由豁免；缺失/非法 fail closed。
- [x] CMS `cms_content` 去除全局内容语义，公开/成员读取要求产品上下文；Memory store 按 TenantProduct 隔离并测试 fail closed。
- [x] mall / distribution Memory store 按 TenantProduct 分区；integrations Memory admin snapshot 按当前产品 scope 过滤并补测试。
- [x] 真实 PostgreSQL：`migrations_gate`（fresh baseline/RLS/parity/upgrade）与 `rls_product_scope_pg`（非 superuser 角色下 P1/P2、跨租户、无产品上下文、platform 拒绝、settings 三作用域）通过；修复 RLS 括号与运行时 SCHEMA_SQL 漂移。
- [x] 真实宿主启动收口：mall 默认商家/分类改为产品上下文首次请求懒加载；`forge.module.messaging_business` 进入 commerce bundle；补齐 `/admin/session/base`、邀请/激活 OpenAPI 元数据；CRM/租户样例按 TenantProduct 上下文写入并修复 user FK 顺序。
