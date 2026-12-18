---
audience: developer
status: active
title: TenantProduct instance scoping and layered configuration design
---

# TenantProduct 实例作用域与分层配置设计

**Status:** Ready for implement  
**Date:** 2026-12-18  
**Amends:** 2026-12-17 control-plane / dual-scope RBAC design (§3/§4.2/§5.4)  
**Supersedes:** the "business capability connections use only `deployment | tenant` and add no product column" clause of the 2026-12-17 design.

## 0. 摘要与决策

产品目录（`Product` / `forge_products`）是可售蓝图；租户订阅后形成稳定的 **TenantProduct 实例**（`tenant_product_id`）。配置与业务数据的归属作用域统一为三层：

```text
Platform (deployment)
└── Tenant
    └── TenantProduct (stable tenant_product_id)
        └── Apps / Hosted capability bindings
```

- **模块与所有权分离**：App / Hosted 是产品目录声明包含的能力/应用；Hosted 是能力提供方，`hosts` 描述消费/组合关系（平台 + 应用），不是所有权。产品通过 `apps` / `features` 组合应用与 Hosted，执行时产品实例消费 Hosted 端口。
- **配置作用域** `ConfigScope = Platform | Tenant | TenantProduct`：
  - Platform：平台自用（控制面配置；平台也消费短信/邮件/LLM 等 Hosted 能力，但用自己的配置）。
  - Tenant：租户级资产与显式共享资源（用户、角色、部门、审计、组织资料；显式共享连接）。
  - TenantProduct：产品实例级配置（业务短信/邮件、支付、AI、集成、产品开关、配额）。默认归属。
  - **禁止跨作用域隐式回退**：未配置的产品不得读取租户/平台行；缺失返回 404/配置未完成（fail closed）。
  - 共享采用显式资源 + 绑定（例如连接资源可声明属于 Platform/Tenant/TenantProduct，产品实例显式引用），不做继承。
- **业务数据作用域**：
  - Tenant 级：身份、成员、角色、部门、租户资料、审计、登录日志、文件/收件箱等租户资产。
  - TenantProduct 级：产品内业务数据（商城/内容/CRM/分销/支付流水/AI 调用/业务消息等），即使两个产品包含同一 App 也形成两个独立数据域。
  - Platform 级：控制面元数据、产品目录、平台自有系统通道。
- **稳定实例键**：`tenant_product_id` 是数据/配置归属键，不随产品目录升级变化；取消分配为软卸载（保留关联，可重新激活同一实例）；租户删除才级联清理。
- **执行上下文**：`TenantContext`（tenant/global）+ `TenantProductScope`（tenant_id + tenant_product_id）贯穿 HTTP 中间件、任务、事件、Postgres GUC 与 RLS。产品作用域缺失时，product-scoped 读写 fail closed，不退化到租户级。
- **单租户/单产品** 沿用同一模型（`default` 租户 + 默认产品实例），不设特例分支。

## 1. 数据模型

### 1.1 TenantProduct 实例

新表 `forge_tenant_product_instances`：

- `id text PRIMARY KEY`（稳定 `tenant_product_id`）
- `tenant_id text NOT NULL`
- `product_id text NOT NULL`（产品目录 id / ProductEdition）
- `status text NOT NULL DEFAULT 'active'` (`active | disabled | uninstalled`)
- `assigned_at_unix_ms bigint NOT NULL`
- `updated_at_unix_ms bigint NOT NULL`
- `UNIQUE (tenant_id, product_id)`

- 删除 `forge_tenant_products` 旧表；`TenantStore` 保留 `list_tenant_products`（返回 active 产品目录 id）并新增实例查询/解析：
  - `list_tenant_product_instances(tenant_id)`
  - `get_tenant_product_instance(tenant_id, product_id)`
  - `get_tenant_product_instance_by_id(tenant_product_id)`
- `update_tenant_with_products` 做实例对账：保留/重激活已有实例 id，新分配创建新实例，取消分配标记 `uninstalled`（保留），不删除历史。

### 1.2 Session / CurrentUser / Context / RLS

- `SessionRecord` 新增 `tenant_product_id: Option<String>`；合法组合：
  - `control`: tenant Global, product_id None, tenant_product_id None
  - `tenant_base`: tenant binding Tenant, product_id None, tenant_product_id None
  - `product`: tenant binding Tenant, product_id Some(catalog), tenant_product_id Some(instance)
- 登录/切产品解析 active 实例；切壳/切租户/切产品轮换 session id；`/auth/me` 返回 `tenant_product_id` 与产品卡片的实例 id。
- `CurrentUser` 携带 `tenant_product_id`；认证中间件根据 session 设置 `with_tenant_product(TenantProductScope { tenant_id, tenant_product_id })`。
- 成员/公开的产品业务路由使用显式请求头 `X-Forge-Tenant-Product: {tenant_product_id}`：平台层校验该实例属于请求租户且状态为 active，再设置 tenant + product 上下文；非法值在中间件 fail closed（403），缺失时中间件放行、由产品处理器调用 `require_tenant_product_id()` 拒绝（当前 CMS 公开/成员读取已如此）。中间件不能对所有公开路由一刀切 403：同一路由器承载支付 webhook 等无法携带该头的回调。成员身份/收件箱等租户级路由（`/member/auth/*`、`/member/messages*`、`/member/messaging/preferences`）不需要该头。CMS 公开/成员读取必须带产品上下文，旧全局内容（`tenant_id IS NULL`）取消。
- Postgres 连接池会话配置新增 `app.tenant_product_id`（空字符串表示无产品上下文）；池 key 包含 product 维度。
- 所有带 `tenant_product_id` 的表安装 RLS：tenant 池必须 `tenant_id` 与 `tenant_product_id` 同时匹配当前设置；无产品设置 fail closed；`data_scope` 配置表按 deployment/tenant/tenant_product 分别匹配。
- 业务表通过列默认值 `current_setting('app.tenant_product_id', true)` fail closed 捕获缺失产品上下文；所有查询/写入在 product shell 下受 RLS 约束。

### 1.3 配置表作用域扩展

统一 `data_scope ∈ {deployment, tenant, tenant_product}` + `tenant_id` + `tenant_product_id`（按作用域约束）：

- `forge_settings`（+ `SettingsScope::TenantProduct`、`SettingsWriteAuthority::TenantProduct`、严格按作用域解析，不做跨层 fallback）。
- `forge_integration_connections` / `integration_applications` / `integration_merchant_credentials`。
- `forge_ai_provider_connection`。
- `forge_messaging_business_config`。
- `payment_bindings` / `payment_methods`。
- 连接/配置解析统一接受显式 `ConfigScope`；API 要求 session 匹配并校验作用域；`deployment` 仅 Global、`tenant` 需 Tenant binding、`tenant_product` 需 product shell 且 pinned 到 session 的 `tenant_product_id`。

### 1.4 业务数据表

TenantProduct 作用域表增加 `tenant_product_id text NOT NULL`（默认取当前 GUC，缺失插入失败）与索引；RLS 产品策略强制匹配。分类：

- **TenantProduct**：mall 全部表、cms_content、crm_*、distribution_*、payment_attempts/notifications/refunds/rate_limits、AI 业务调用/用量/预算账本类、业务数据子表（即使原先无 tenant_id 的也补 `tenant_id` + `tenant_product_id`）。
- **Tenant**：forge_users、membership/roles/depts/dicts、forge_audit、login_logs、files/upload intents、core inbox/notifications、member 身份、system 等。
- **Platform/Deployment**：forge_tenants、product catalog、activation、control-plane settings，以及控制面 AI bootstrap/route/prompt catalog 等。

### 1.5 Jobs / Outbox / Events

- `EventEnvelope`、`JobEnvelope`、`PendingEvent`、`forge_outbox`/`forge_jobs`/`forge_jobs_dead` 增加可选 `tenant_product_id`。
- 在产品上下文内创建的 job/event 自动附带当前 `tenant_product_id`；worker 领取后同时进入 tenant + product 上下文；缺失产品时产品表 fail closed。
- 队列 claim 仍为 Global，但携带的 envelope 决定执行作用域。

## 2. 模块与访问边界

- App/Product 关系不变：产品目录 `apps` / `features` / `capability_menu_ids` 仍是组合与菜单上限。
- Hosted 是能力端口提供方；平台与产品内应用按 `ConfigScope` 消费（平台 deployment / 产品实例 tenant_product），互不 fallback。
- 租户级 API（tenant_base/control）不得读写 TenantProduct 配置/业务数据，产品作用域缺失返回 403/400/fail closed。
- 产品 shell 的路由作用域/菜单/RBAC 继续由现有 ceiling 逻辑控制，但上下文必须带实例 id。
- 删除/软卸载产品实例：取消分配不删业务数据与配置（保留在实例 id 下）；重装复用同一实例 id；RLS/查询只暴露 active 实例。

## 3. 验收（自包含）

1. Schema/seed：存在 `forge_tenant_product_instances`（旧 assignment 表移除）；租户开通/对齐生成稳定 id；取消分配为 uninstalled 保留，重装复用 id；单租户默认实例存在。
2. Session：product shell 强制带 `tenant_product_id`；非法组合（product 缺实例、tenant_base 带实例等）拒绝；切壳/切租户/切产品轮换 id；`/auth/me`/product cards 携带实例 id。
3. Context/RLS：中间件/Worker 设置 tenant + product 上下文；PG 池设置 `app.tenant_product_id`；带产品列的租户表在无产品上下文下读写 0 行/拒绝；tenant A product P1 与 P2 数据互不可见；跨租户不可见。
4. 配置作用域：settings/AI/integrations/messaging-business/payment 全部支持 `deployment|tenant|tenant_product`，显式匹配 active session；无跨作用域 fallback；产品 A 配置对产品 B 不可见；平台自用 deployment 配置租户/产品不可见。
5. 业务数据：mall/cms/crm/distribution/payment/AI 业务表带 tenant_product_id 默认/索引与产品 RLS；同一租户两个产品含同一 App 时数据隔离；不因卸载产品丢失其他产品数据。
6. Jobs/events/outbox：产品上下文内发起的任务/事件携带实例 id；worker 以对应上下文执行；缺失实例 id 的产品查询 fail closed。
7. 门禁：schema 分类检查（product 表必须显式 tenant_product_id/RLS，tenant 表不得误带产品强制列）、migration lock、OpenAPI/admin-schema/frontend 生成物同步、全套测试绿色。

## 4. 非目标

- 本文不引入 W6+ 的 impersonation、跨租户只读数仓、计费/计量、SSO/SCIM。
- 不做旧数据迁移/兼容列：pre-release 直接重建基线，删除旧表/旧作用域语义。
