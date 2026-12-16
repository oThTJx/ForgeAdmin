# Forge 模块身份与应用作用域设计

> **Superseded as live guidance.** Decision accepted in
> [`ADR-030`](../../ADR/030-module-kind-and-app-scope.md); W1–W4 implemented.
> Kind rename 2026-12-15: wherever this draft says **Plugin**, read **Hosted**
> (serialized `"hosted"`). Do not implement from the Plugin / sync-hook /
> “awaiting review” wording below.

**Status:** Accepted via ADR-030 (draft text retained for history)
**Date:** 2026-12-14
**Owner:** Composition / Admin runtime
**Depends on:** ADR-021, ADR-022, ADR-025, ADR-027, ADR-028, ADR-029
**Decision record:** `docs/ADR/030-module-kind-and-app-scope.md`
**Plans:** W1a–W4 under `docs/superpowers/plans/2026-12-14-*`

## 1. 审查结论与目标

Forge 的所有组合单元都叫 Module，系统分不清「可单独作为产品启用的业务主体」
和「只能挂在某个业务里的能力」。这不是命名问题，而是缺少产品身份分层，代码里
已经出现具体后果：

1. 商城在编译期依赖分销契约，并在支付结算事务路径里同步调用分销入账；分销失败
   被映射为 `PaymentError::Internal`，已支付订单会对支付层表现为失败。
2. 分销没有 `requires`，一个 profile 可以只启用分销；它的菜单与商城平级。
3. 框架装配聚合 `ModuleContributions` 直接持有
   `Vec<Arc<dyn DistributionHook>>`，框架认识业务插件类型。
4. orders 样品模块随 Admin 产品 profile 发布并注册第二个支付结算 sink，
   「订单已支付」有两个语义源。
5. 后台没有应用作用域：所有管理员看到同一棵菜单树，无法按应用授权。

本设计给出目标模型、规则、数据与契约、运行时流程、破坏性变更与迁移策略。
实现拆为 W1a–W4，见 §12。

## 2. 目标与非目标

### 2.1 目标

1. 每个 Module 标明产品身份：Platform / App / Plugin / Internal。
2. 没有宿主 App 的 Plugin 在启动期 fail-closed；脚本禁止 App→Plugin 编译边。
3. 分销不再被商城编译依赖或同步调用；订单事实经事务性 outbox 发布，分销在自己的
   job 中消费，失败留在分销账上。
4. 管理员可以被授予一个或多个应用；登录后绑定一个应用，菜单与 API 都按应用隔离。
5. 多应用是运行期产品开关；模块启停仍是部署期事实（Cargo feature + Profile +
   Bundle）。
6. 设置面类型化且单一：settings 模块拥有 `forge_settings`，删除旧 `forge_params`
   与旧页面，不保留双表面。
7. 删除 orders、affiliate 和 `distribution_hooks` 槽，不留兼容层。

### 2.2 非目标

- 不做运行时安装/卸载模块或热加载；不改变密封注册表与编译期裁剪。
- 不做「一应用一进程」的部署拆分。
- 不把 `crates/modules/` 拆成 `applications/`、`plugins/` 目录；role 是描述符
  元数据，不是目录。
  **Superseded in part (2026-12-16):** 禁止的是 `applications/`/`plugins/` 第二套包树；
  与 `ModuleKind` 同名的导航子目录
  `crates/modules/{platform,app,hosted,internal}/forge-module-*` 由
  [module-kind-directory-layout-design](2026-12-16-module-kind-directory-layout-design.md)
  允许并门禁化。包名仍为 `forge-module-*`。
- 不做应用售卖/SKU/订阅计费；本设计只做授权作用域。
- 不新增第二事件总线、第二 ORM 或第二设置存储。

## 3. 概念模型

### 3.1 ModuleKind

`ModuleDescriptor` 新增：

```rust
pub enum ModuleKind { Platform, App, Plugin, Internal }

pub module_kind: ModuleKind,   // default Internal
pub hosts: Vec<ModuleId>,      // non-empty only for Plugin
```

- `module_kind` 是从属元数据（同 ADR-022 对 Capability 的处理），不是第六个顶层
  名词；代码与文档仍只用 Module / Bundle / Profile / Seam / Contribution。
- 字段不叫 `role`：kernel 已有 `ProcessRole`（`api|worker|scheduler|all`）。
- 默认 `Internal`，未标注的模块不会被当作产品。

| Kind | 产品语义 | 启用前置 | Admin 界面归属 |
|---|---|---|---|
| Platform | 基础设施/横切能力 | 无 | 内置平台应用 |
| App | 业务主体，可独立启用 | 平台闭包 | 自己的应用根 |
| Plugin | 给宿主补一种做法 | 至少一个已启用宿主 | 宿主应用根内 |
| Internal | 样品/验证/进程角色 | 无（profile 显式启用即可） | 无（不进目录、不可授权） |

`Plugin` 的宿主允许是 `App` 或 `Platform`（例如会员身份上的积分插件），但
plugin→plugin 链必须终止于已启用的非 plugin；禁止环。

### 3.2 规则

| # | 规则 | 失败点 |
|---|---|---|
| R1 | Plugin 有 hosts；其他 kind 为空；host 不是自己 | `ModuleDescriptor::validate` |
| R2 | 已启用 Plugin 至少一个已启用 host | compose `PluginHostDisabled` |
| R3 | host 链终止于已启用非 plugin；环失败 | compose `PluginHostChainBroken` |
| R4 | App→Plugin 只能 optional，且禁止编译边 | 静态检查（W2 全量启用） |
| R5 | Platform 不得依赖 App/Plugin（描述符与 Cargo 边） | 静态检查 |
| R6 | App→Platform/App 可 required；Platform 不是 App/Plugin 的 required 目标 | 描述符检查 |
| R7 | Internal 不进应用目录、不可作为应用授权；profile 显式启用即可 | catalog / AppCatalog（不做 compose 拒绝） |
| R8 | Plugin 菜单必须落在宿主应用根的子树内 | 宿主合并菜单后校验 |

Plugin 激活顺序用 `optionally_depends_on(host)`：只排序，不自动拉起宿主；
宿主缺失由 R2/R3 拒绝，而不是静默补装。

### 3.3 契约归属

宿主交互契约归**应用侧或中立契约包**，插件消费。禁止「插件定义 trait、应用实现」，
否则应用编译期又依赖插件。商城提供扩展点 seam
`commerce.order_settled`、`commerce.order_refunded`，并在事务内发布同名事件；
分销声明 requires 并消费。分销的「分销产品/分销订单」是商城数据的投影：
商城拥有商品与订单，分销拥有规则与佣金账本，以 `product_id/sku_id/order_id`
关联。

### 3.4 应用作用域

| 概念 | 定义 |
|---|---|
| `app_key` | `forge.app.*`。真实应用由模块 id 推导：`forge.module.mall` → `forge.app.mall`；内置平台应用固定 `forge.app.platform` |
| 应用根 | **Superseded** by flat nav ([2026-12-15-app-menu-flat-nav-design](./2026-12-15-app-menu-flat-nav-design.md)): no `forge.app.*` menu seeds; use `ApplicationSurface` + `resolve_menu_app_key` |
| 授权 | `forge_user_apps`：`scope` + 可空 `tenant_id`；解析 = deployment ∪ 绑定租户；`is_platform_admin` 隐式拥有全部已启用应用 |
| 会话绑定 | `SessionRecord.app_key`；登录时自动绑定或用户在应用选择页绑定；每次请求按有效租户重校验 |
| 应用首页 | 应用根声明 `redirect` 或取首个可见叶子路径；登录、选择、切换都跳首页，不默认跳平台专属的 `/dashboard` |
| 应用隔离 | 菜单按应用根过滤；Admin 路由按「所属应用」中间件校验 |

应用清单不落表，启动期由模块目录 + 菜单根推导。

## 4. 数据与状态

### 4.1 Descriptor

`module_kind`、`hosts` 是唯一权威，只存在于 `Module::descriptor`。不在
`modules.toml` 增加 kind/hosts 镜像；脚本通过一个从生成注册表导出的
`export-module-catalog`（JSON：`id/module_kind/hosts`）读取，catalog 由
descriptor 现场生成，不手写、不签入第二份表。

### 4.2 授权表

```sql
forge_user_apps (
  user_id   text not null,
  app_key   text not null,
  scope     text not null check (scope in ('deployment','tenant')),
  tenant_id text,  -- NULL iff deployment; never ''
  created_at_unix_ms bigint not null,
  check (
    (scope = 'deployment' and tenant_id is null) or
    (scope = 'tenant' and tenant_id is not null and tenant_id <> '')
  ),
  unique nulls not distinct (scope, tenant_id, user_id, app_key)
)
```

有效租户来自 ADR-031 会话绑定。解析 = deployment 授权 ∪ 该租户授权。写入时校验
`app_key` 属于 `AppCatalog`；未知键拒绝。切换租户后若绑定应用不在新租户授权内，
返回 `app_selection_required`。禁止用空串哨兵表示全局。

### 4.3 会话

`SessionRecord` 增加 `app_key: Option<String>`；PG 与 Redis 会话实现同步。
登录响应增加 `applications: [{app_key, title, icon}]`。会话结构变化会使存量会话
失效，部署时强制重登。

### 4.4 设置

settings 是全项目唯一的运营期配置面，由 MT2 交付 `forge-module-settings`。表与
CHECK 见 ADR-031（`scope` + 可空 `tenant_id`，禁止空串全局）。MT2 删除
`forge_params` 与旧表面；system 只保留字典修订。

`SettingsKeyContribution` 固定槽：`key`=`{owner}.{area}.{name}`，含 type/scope/
default/group/`title_i18n`。写 ACL、审计、DB revision。W3 只读
`ui.multi_app.enabled`：

| Key | 类型 | 作用域 | group | 默认 | 说明 |
|---|---|---|---|---|---|
| `ui.multi_app.enabled` | bool | deployment | `ui` | `false` | 是否显示应用选择；关闭时按单应用规则绑定 |

未注册键拒绝；deployment 行 `tenant_id IS NULL`；读取「租户覆盖 → deployment」。

### 4.5 菜单根

| Root | Owner | 内容 |
|---|---|---|
| `forge.app.mall` | mall | 商城页面、分销（插件） |
| `forge.app.cms` | cms | 内容页面 |
| `forge.app.crm` | crm | 客户 |
| `forge.app.platform` | system | 系统、监控、运维、会员、消息、助手、设置 |

`business` 目录退役；所有菜单必须落在四个根之一。首页固定为：平台
`/dashboard`、商城 `/biz/mall`、内容 `/content/cms`、CRM
`/biz/crm/workbench`（CRM 工作台页面随 W1c 补建，不做「首个叶子」回退）。

## 5. 契约与事件

### 5.1 Seams

- mall：`provides("commerce.order_settled")`、
  `provides("commerce.order_refunded")`；移除未使用的模块级 `commerce`。
- distribution：`requires` 两个 seam，`optionally_depends_on(mall)`，
  `hosts = [mall]`。
- 版本：`contract_version` 随载荷变化递增；不兼容变更发新版本事件，不改旧字段。

### 5.2 事件载荷（`forge-module-mall-api`）

```json
// commerce.order.settled v1
{
  "order_id": "…", "buyer_id": "…",
  "paid_cents": 1000, "currency": "CNY", "source": "mall",
  "lines": [{"product_id":"…","sku_id":"…","quantity":1,"line_paid_cents":1000}]
}

// commerce.order.refunded v1
{
  "order_id": "…", "buyer_id": "…",
  "refund_cents": 1000, "currency": "CNY", "source": "mall"
}
```

事件在 `mark_paid` / 退款状态写入的**同一事务**内写入 `forge_outbox`。
`EventEnvelope` 携带 name、version 与租户（`TenantScope`）；业务 payload
**不携带 `tenant_id`**，信封是唯一租户权威。Job handler 从 job 上下文取租户。

### 5.3 Job

| Job | Payload | unique_key | 行为 |
|---|---|---|---|
| `distribution.accrue_order` | settled 事件（无租户字段） | `commerce.order.settled:<event_id>` | 幂等入账，租户取自 job 上下文 |
| `distribution.reverse_order` | refunded 事件（无租户字段） | `commerce.order.refunded:<event_id>` | 按账本比例冲回 |

分销用 `JobHandlerContribution` 注册；重复投递由 unique_key 与账本唯一约束
`(tenant_id, source_module, source_id)` 双重防重。失败进入 job retry，最终
dead-letter；不写订单/支付表。

### 5.4 投递链

```
mark_paid tx ──► forge_outbox ──► relay ──► host listener
                                              └─► enqueue distribution job
                                                        └─► distribution ledger
```

relay 只在进程计划包含 workers 时运行；没有 worker 的部署不入账，启动日志必须
显式说明。监听器仅在 `module-distribution` feature 下注册；宿主是组合根，可以
认识两侧，商城不可。

## 6. 运行时流程

### 6.1 启动

1. 生成注册表 → 解析 Profile/Bundle → `preflight_seams`。
2. `preflight_module_kinds`：R2/R3。
3. 构建模块、合并 contributions。
4. 校验菜单：R8 + 应用根完整性（每个已启用 App 恰有一个 `forge.app.<name>` 根，
   根 id 与推导键一致）。
5. 构建 `AppCatalog`，启动 outbox relay 与 jobs。

### 6.2 登录与绑定

```
if session.tenant == Global:  // ADR-031 platform console only
    skip business app flow; no business app_key
else:
  effective_tenant = session.tenant（single 模式为 'default'）
  granted = grants(user, effective_tenant) ∪ global grants ∪ (超管 ? 全部 : ∅)
  if |granted| == 0: reject login (no_app_granted)
  business = granted − {forge.app.platform}
  if multi_app == false:
      if |business| == 1  -> bind business
      elif |business| == 0 -> bind platform（platform 必须在 granted 内）
      else -> 登录失败（配置错误：单应用模式存在多个业务授权）
  elif |granted| == 1:
      bind the only one
  else:
      return applications + home_path; 客户端进入选择页
```

绑定后前端跳到该应用的 `home_path`，不默认跳 `/dashboard`。

选择页调用 `POST /admin/session/app` 绑定（轮换 session token + Origin 校验）；
`Global` 会话拒绝绑定业务应用。切换应用重新绑定并清菜单缓存。
切换租户走 `POST /admin/session/tenant`（ADR-031，同样轮换会话），服务端按新租户
重校验绑定应用；不在授权内则返回 `app_selection_required`，前端重新选择。
未绑定会话访问应用内 API 返回 `403 app_selection_required`。

### 6.3 请求

`auth session → TenantBinding（Global → 仅白名单；Tenant →）→ bound app → route
scope → permission → handler`。有效租户从 MT1 的会话绑定读取；切换租户先重校验
绑定的应用，再进入路由与权限。权限码保持全局；应用是外层门闩。`RouteCatalog`
增加 `METHOD path → owner ModuleId` 元数据 map（不写进 OpenAPI 的 `RouteDoc`），
宿主据此推导作用域：App→自身，Plugin→宿主，Platform→平台应用；启动时拒绝没有
owner 的 admin 路由。资源路由的 owner 必须等于 `AdminResourceSpec.owner`，启动
断言一致；自定义路由显式声明 owner，不设第二个 owner 来源。全局端点（auth、apps、
session app、menus、openapi、health）显式豁免。

### 6.4 支付与佣金

商城：`mark_paid` 事务内写订单、支付、账本、本地事件与 settled 出箱。
支付 job 只负责订单结算结果，不再调用分销。分销 job 失败不影响已支付状态；
重试不重复计佣；退款事件驱动冲回。

## 7. 删除与破坏性变更

- 删除 `forge-module-orders`（第二个支付语义源、样品）。
- 删除 `forge-module-affiliate`（无产品、无用户；运行时只依赖 distribution-api）。
- 删除 `ModuleContributions::distribution_hooks`；分销自装默认 hook。
- 删除 mall 的 `MallDistributionService` 重导出、`with_distribution`、支付路径与成员
  路由中的同步入账/冲回。
- 不保留兼容别名、feature 开关或旧事件主题。

破坏性影响：orders/affiliate 的 Admin 路由与权限消失；分销不再同步入账；
mall 的公开重导出消失；会话结构变化强制重登。全部写入
`CHANGELOG.md` / `docs/UPGRADING.md` / `docs/STABILITY.md`。

## 8. 迁移与默认值

1. 在 MT 基线重建前的老库：存量用户默认只授 `forge.app.platform`，业务应用显式授予。
   MT 重建后的种子按 MT1 成员关系创建，不再有「存量用户」概念。
2. W1b 单独发布时，老库保留 orders/affiliate 表；MT 基线重建后旧库整体重建，表随
   旧库消失。不写自动删表。
3. `business` 菜单行在同步时不再写入；旧行由菜单同步或运维清理，避免复活。
4. `ui.multi_app.enabled` 默认 `false`；多业务应用部署需显式打开并授予。
5. 会话表加列导致旧会话失效；部署说明要求用户重登。
6. 没有任何授权的用户拒绝登录（`no_app_granted`）；运维需授予平台应用或业务应用。
7. MT 重建后按 MT1/MT2 落种子：deployment 授权用 `scope=deployment`；租户授权
   带真实 `tenant_id`。

## 9. 安全与租户

- 授权解析 = deployment ∪ 绑定租户；禁止空串哨兵。平台切换租户后重校验应用。
- 多租户是基础不变量：App 在持久化边界用 `ModuleContext.tenant` / `RecordScope`
  **且** MT3 RLS。`single` 固定 `default`；模式不改变列是否存在。租户 store
  方法接受具体 `TenantId`，不接受 `Option`。
- 设置键声明作用域（deployment / tenant）；`ui.multi_app.enabled` 为 deployment；
  读取按「租户覆盖 → 全局」解析。
- 未知/未编译/未启用应用键拒绝，不落库。
- 超管判定沿用 builtin 角色；不新增超级权限码。
- 应用作用域中间件 fail-closed：无法确定所属应用的管理路由在启动期拒绝挂载，
  不做默认放行。
- 深链 `?app=` 只在已授权时生效；绑定不匹配跳选择页，不静默切换。
- `POST /admin/session/app` 与授权变更沿用现有 cookie 认证，必须补同源/Origin
  校验（与现有管理端写操作一致），并**轮换 session token**，防止跨站绑定、
  会话固定或提权。`TenantBinding::Global` 不得绑定业务应用（ADR-031）。
- 设置只承载运营期开关；数据库、密钥、feature、bundle 不进设置。

## 10. 错误语义

| 场景 | 结果 |
|---|---|
| Plugin 无已启用宿主 | 启动失败 `PluginHostDisabled { plugin, hosts }` |
| 宿主链断裂/成环 | 启动失败 `PluginHostChainBroken { plugin, chain }` |
| seam 缺失 | 启动失败 `MissingSeam` |
| 未绑定会话访问应用 API | `403 app_selection_required` + 应用列表 |
| 跨应用调用 | `403 app_scope_denied` |
| 授予未知应用 | `400 invalid_app` |
| 写入未注册设置键/类型错 | `400 invalid_setting` |
| 单应用模式多业务授权 | 登录失败，提示配置错误 |
| 用户没有任何应用授权 | 登录失败 `no_app_granted` |
| 切换租户后绑定应用不在该租户授权内 | `403 app_selection_required` + 该租户应用列表 |

## 11. 测试策略

- 单元：descriptor R1、app_key 推导、设置类型与默认值。
- compose：R2/R3 正反例；seam 缺失。
- 集成：outbox 事务写入、relay→listener→job、幂等重投、失败隔离；菜单按应用过滤；
  路由作用域；授权变更失效会话。
- 前端 e2e：单应用直达、多应用选择、切换、跨应用拒绝、目录页只读。
- 门禁：`check-standards`、`check-dep-edges`（W2 起含 App→Plugin）、
  `check-registry-matrix`、`check-admin-frontends`、`check-canonical-architecture`。

## 12. 分波实现

| 波次 | 内容 | 计划 |
|---|---|---|
| W1a | kind + hosts + preflight + 门禁起步 | `plans/2026-12-14-module-kind-w1a.md` |
| W1b | 删除 orders / affiliate / hook 槽 | `plans/2026-12-14-module-kind-w1b-deletions.md` |
| W1c | 应用菜单根、退役 business、R8 | `plans/2026-12-14-app-menu-roots-w1c.md` |
| W2 | mall-api + outbox + 分销 job + 删除同步调用 | `plans/2026-12-14-mall-distribution-w2.md` |
| W3 | 授权表、会话、菜单过滤、路由作用域（读 MT2 settings） | `plans/2026-12-14-app-access-scope-w3.md` |
| W4 | 应用目录、e2e、文档收口 | `plans/2026-12-14-app-catalog-w4.md` |

W1a 先行；W1b 可与 W1c 并行（都依赖 W1a 的 kind）；W2 依赖 W1a + MT3（信封租户），
不再使用 payload 租户；W3 依赖 W1c（应用根是作用域单元）以及 ADR-031 的 MT1/MT2
（成员关系、会话租户绑定、租户角色、设置面）；W4 依赖 W2/W3。

## 13. 已决议与开放问题

已决议：

1. 三个产品层 + `Internal`，不为样品/进程角色伪装产品身份。
2. 字段名 `module_kind`，避开 `ProcessRole`。
3. `forge.app.*` 统一键空间，平台应用 `forge.app.platform`。
4. settings 拥有单一 `forge_settings`（`scope`+可空 `tenant_id`）+
   `SettingsKeyContribution`（写 ACL、group、DB revision、审计）；删除
   `forge_params`；禁止空串全局哨兵。
5. orders 立即物理删除（W1b），affiliate 删除，hook 槽删除。
6. 单应用模式按「业务授权数」判定，平台授权不计入。
7. 订单事实在 `mark_paid` 事务内出箱；分销 job 消费；relay 依赖 worker。
8. 应用选择是授权功能，不做运行时模块开关。
9. 多租户是基础：授权与设置带有效租户维度，每个 App 在持久化边界保留
   `RecordScope`；`single` 固定 `default` 并执行同一套 schema/代码路径。
10. CRM 首页固定为工作台 `/biz/crm/workbench`，页面在 W1c 补建。

开放（不在本设计范围）：

- 应用售卖/SKU/租户级订阅。
- 第三方插件通过分销注册入口调整佣金口径（等真实需求再设计）。
- 平台控制台是否对只授业务应用的用户开放：后续细化；当前必须显式授平台应用。
- CRM 工作台的具体指标与卡片：先做最小工作台，后续细化。
- 其他应用独立仪表盘（商城/内容已有页面，后续按需）。
- orders/affiliate 旧表的自动清理策略（当前只文档化）。

## 14. 参考

- `docs/ADR/030-module-kind-and-app-scope.md`
- `docs/ADR/021-module-bundle-profile.md`
- `docs/ADR/022-contribution-contract-metadata.md`
- `docs/ADR/025-rust-native-runtime-boundaries.md`
- `docs/ADR/027-payment-architecture.md`
- `docs/ADR/028-rbac-role-model.md`
- `docs/ADR/029-member-authenticated-route-class.md`
