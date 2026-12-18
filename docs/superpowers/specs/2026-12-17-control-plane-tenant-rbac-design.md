# 控制面 / 双作用域底座 / 部署+租户 RBAC

**Status:** Ready for implement  
**Date:** 2026-12-17  
**Owner:** Admin runtime / Authz / Console  
**Amends:** ADR-028 / 030 / 031  
**Amended by:** [2026-12-18 TenantProduct 实例作用域与分层配置](./2026-12-18-tenant-product-scoping-design.md)（§3 / §4.2 / §5.4）  
**Depends on:** 产品作用域与身份域、产品发行版  
**Partially supersedes:** 角色产品化（产品归属角色、假产品、每产品系统角色）

## 0. 摘要

- 三壳：`control` / `tenant_base` / `product(P)`。
- `surface=base` 是**双作用域共用能力**（platform 自己有管理员/角色/部门/字典/文件/收件箱/会话/登录/审计；租户各有一份），按身份域隔离数据。
- 双域 RBAC：部署域（平台管理员/部署角色）+ 租户域（租户角色 + Owner）；成员互斥；超管通配。
- 产品只存 `features`（Hosted 模块）+ `capability_menu_ids`；`expand` 只作用于上限，**禁止**对角色授予做后代 expand；不使用独立的 capability pack 概念。
- Owner / 平台管理员开通统一走 email + outbox 激活；租户壳常规成员管理保留现有创建路径。系统事务通道仅 control；业务能力连接为 deployment（平台自用，control 配置）+ tenant（租户业务，Hosted feature 配置）双作用域，跨域无 fallback，本阶段不加 `product_id` 覆盖列。
- **pre-release 基线重置：不做旧数据迁移、不保留兼容列/旧表/旧接口；fresh database 重建，种子数据一次做对。**
- **本阶段（W0–W5）非目标：** impersonation、跨租户只读审计视图、字典继承、控制面独立 cookie（上述运营/企业化能力见 §13 / W6+）；不做旧数据迁移/兼容/历史补丁。

## 1–2. 决策

```text
Identity（全局 User，无 data_scope）
  ├─ forge_user_tenants.scope=deployment + forge_roles.scope=deployment
  └─ forge_user_tenants.scope=tenant      + forge_roles.scope=tenant

壳 control      菜单 expand(base)∪expand(control) ∩ role_grants_raw（超管通配）；
                数据 = deployment；用户目录 = deployment membership
   tenant_base  菜单 role_grants_raw ∩ expand(base)；数据 = 当前 tenant
   product+P    菜单 role_grants_raw ∩ (expand(base) ∪ expand(capability_menu_ids(P)))
                数据 = 当前 tenant
```

- Membership 存储：**复用现有 `forge_user_tenants`** + `list_platform_memberships` / `get_platform_membership`；不新建部署成员表。
- 部署成员 ↔ 租户成员互斥（写入双方拒绝）。
- `is_super_admin`：deployment 通配，至少一名；最后一名保护覆盖所有入口。
- 禁止假租户行表示平台；平台默认不读租户私有文件/收件箱/跨租户数据。

## 3. 菜单 surface 与双作用域数据

- `forge_menus.surface ∈ {control, base, capability}` NOT NULL；读缺省/未知 → `control`；写缺省/非法 → 拒绝。
- 按钮继承父页面 surface，可显式覆盖；**control-only 按钮可挂在 base 页面下**（如 `system.users` 下的 `button:platform.users.invite`），角色/产品树按 surface 在对应域过滤：租户树不出现 control 子节点，控制面树不出现 capability。
- 权威为 `MenuRecord.surface`；禁止并行纯 id 黑名单；coverage CI 覆盖全部种子与按钮。
- 未完成隔离测试的菜单保持 `control` 或不挂载到租户壳。
- Role：**复用** `forge_roles.scope`，不新增 `data_scope`。
- Dept / Dict / File meta / Inbox / LoginLog / Audit：`data_scope ∈ {deployment, tenant}` + `tenant_id`（仅 tenant 非空）。
- Session：不使用独立 `data_scope` 列，由 `identity_domain` / `tenant_binding` 推导（见 §4.3）。
- 租户永远读不到 deployment 行（RLS + 应用谓词）；control 默认只见 deployment 行。
- 唯一索引按作用域区分：tenant 行用 `(tenant_id, ...)` 唯一；deployment 行用 `WHERE data_scope='deployment'` 的 partial unique index（不用可空列默认唯一语义）；契约测试固定。
- 字典首版物理隔离，无继承。

### 3.4 用户目录（双壳同一菜单）

- 菜单仍为 `system.users`（`surface=base`）。
- **控制面壳**：列表/详情/邀请/停用/重置 MFA/角色分配仅针对 **deployment membership 用户**；不得列出纯租户用户。邀请按钮 `button:platform.users.invite` 为 `surface=control` 子节点，权限码 `platform.users.invite`，只在控制面角色树可见/可授；租户树/产品树永远不出现。
- **租户壳**：列表/管理仅本租户 membership 用户；沿用现有租户用户创建/角色分配能力（按租户域），不展示/不授予 `platform.users.invite`。
- Profile/改密/语言：作用于当前登录 Identity，两壳共用，不按目录作用域复制用户行。
- 部署成员 ↔ 租户成员互斥；对超管的编辑/停用/删除/降级仅超管可做。
- Seed：seeded admin 直接以 deployment membership + super_admin 创建（不需要部署角色）；单租户额外 seed Owner B（§4.4）；无旧数据补齐逻辑。

### 3.5 开通租户附件（平台文件）

- `CreateTenantBody.attachment_file_ids?: string[]`（可选）。
- 文件必须已是 `data_scope=deployment` 且上传者有权；关联写入租户开通审计（file id + tenant id）。
- 不把文件改成 tenant scope；租户壳不可下载；控制面可见；留存/删除策略随审计保留。
- UI：创建租户表单可选上传 → 先上传到 deployment storage → 再提交 ids。

### 3.6 基线重建与种子数据（钉死）

- **原则：** pre-release 基线重置 / fresh database 重建；**不写**数据迁移、兼容读、旧表/旧列保留、别名或补丁；直接改 owner 基线/`ensure_schema` 并刷新 migration lock。UPGRADING 只写「删除旧库 → 重建 → 启动 seed」步骤。
- **物理删除旧模型对象：** `forge_roles.product_id`、`forge_products.menu_mode`、`forge_product_menu_scope`，以及产品系统角色派生代码/接口；不保留只读废弃列/旧角色兼容。
- **种子数据修复清单（一次性做对）：**
  - 菜单：全部种子菜单+按钮显式 `surface`；base/control/capability 分组正确；messaging 三分；未隔离完成前 monitor.* 保持 control；coverage 测试通过。
  - 产品：`products.toml` / `products.commerce.toml` 使用 `apps` + `features`（Hosted 模块）+ `capability_menu_ids`；无 `platform.console` / `tenant.admin` 假产品；`features` 均为已编译多宿主 Hosted 模块且宿主应用与产品范围匹配。
  - 账号/角色：仅 `single` 模式 seed 账号 A（deployment membership + `is_super_admin` + email）与账号 B（default 租户 membership + Owner 角色）；`multi` 模式仅 seed A；A≠B、互斥、初始密码按 §4.4 并强制改密；default 租户 Owner 角色/角色定义随 seed 创建。
  - 系统事务通道配置不 seed 密钥（env/控制面配置）；Hosted 模块/菜单/角色/用户种子一致性测试全绿。
- **切换壳/切租户/切产品**：轮换 session id；无旧格式会话兼容分支。

## 4. 产品、expand、会话

### 4.1 expand 安全语义（钉死）

```text
expand(ids) = ids ∪ 后代按钮/子菜单 ∪ 导航祖先   // 仅用于上限与展示补祖先

ceiling(control)     = expand(base) ∪ expand(control)
ceiling(tenant_base) = expand(base)
ceiling(product P)   = expand(base) ∪ expand(capability_menu_ids(P))

role_grants_raw = 角色 menu_ids 原样（允许只勾页面、不含部分按钮）
effective_menus = if is_owner { ceiling(scope) }
                  else { role_grants_raw ∩ ceiling(scope) }
# Owner 只拥有当前壳 ceiling 内菜单/按钮，不跨产品合并
can_enter(P) = is_owner OR (role_grants_raw ∩ expand(capability_menu_ids(P))) 非空
```

- **禁止**对角色授予做后代 expand；测例：角色只授页面 id、不含按钮 → 按钮 API 403；ceiling 含按钮时角色可被授予按钮。
- Owner 在 `tenant_base` = `expand(base)`，在 `product(P)` = `expand(base) ∪ expand(capability_menu_ids(P))`；不得看到其他产品菜单。

### 4.2 Hosted 多宿主能力模块（替代 capability pack）

- **Hosted 语义钉死：** Hosted 不是“应用专属”，而是**不能独立运营、必须有宿主应用/平台接入才能启用**；`ModuleDescriptor.hosts: Vec<ModuleId>` 允许 **1..N** 个宿主（App 或 Platform；禁止自宿、禁止 Hosted→Hosted 链）；组合期要求至少一个声明宿主存在/启用。
- **产品字段：** `apps: string[]`（app key，如 `forge.app.mall`）、`features: string[]`（Hosted 模块 id，如 `forge.module.payment`）、`capability_menu_ids: string[]`；**移除 `capability_packs` 与独立 registry**。保存校验：`features ⊆ HostedFeatures.enabled`（已编译/启用）；Hosted 模块的宿主 ModuleId（如 `forge.module.mall`/`forge.module.system`）经 `app_key_for_owner` 映射为 app key 后，其宿主 app key 集合 ∩（`{PLATFORM_APP_KEY = "forge.app.platform"} ∪ product.apps`）非空（平台应用是隐式底座应用；业务 Hosted 需至少一个被接入宿主应用）；`capability_menu_ids` ⊆ 可用 capability 页面（`surface=capability`，来自已选业务应用菜单 + 已选 Hosted 模块菜单），拒绝 base/control/未知。
- **多宿主菜单/路由归属：** Hosted 模块菜单由 Hosted owner 持有，按菜单自身 surface 归类（`control`=平台自用部署配置，`capability`=租户业务），**不再归属“第一个宿主 app”**；Hosted 菜单 `owner_id`=Hosted 模块 id，不解析为单一 `app_key`（capability-owned / `app_key=None`）：菜单域校验按 Hosted 模块声明的菜单集合与 surface，路由前缀取 Hosted 模块 `AdminRouteScope`，仅在对应 feature 已选（租户产品）或模块已编译且平台宿主启用（控制面）时放行；前端导航不依赖 app_key 分组 Hosted 菜单。`resolve_menu_app_key`/`HostedFeatures`/`app_shell_index` 去掉单宿主假设。产品壳路由范围 = 平台应用前缀 ∪ 业务应用前缀 ∪ 已选 Hosted 模块声明的 route prefixes；未选 feature 的 Hosted 路由/API 在租户产品壳 403。
- 勾选 Hosted 模块 → 其 capability 菜单进入产品可用树（默认勾选、可再取消单页）；运行时 ceiling 只 `expand(capability_menu_ids)`。
- `menu_mode` 新写入 `all` → 400。
- **现有基础设施模块归类（钉死）：**

| 现有能力 | ModuleKind / 归属 | 说明 |
|---|---|---|
| 文件存储（租户/平台文件元数据与下载） | `Platform` + `base` 双作用域；部署存储驱动 `control` | 核心底座，不是 Hosted（tenant_base 无宿主应用也要用文件）；外部存储驱动为内部 adapter |
| 站内信 / 收件箱 | `Platform` + `base` 双作用域 | 租户/平台各一份；业务外发不写收件箱 |
| 系统事务邮件 / 短信（激活、找回、安全通知） | `Platform` + `control`（`system_channel.*` / strip env） | 平台服务租户，不需要应用接入、不是 Hosted/产品能力 |
| 业务短信 / 业务邮件（租户触达客户） | **`Hosted` 多宿主**（如 `forge.module.messaging_business`，hosts=平台+消费 App） | 租户配置；provider adapter 内部实现端口 |
| 支付 | **`Hosted` 多宿主**（hosts=平台/计费 + 消费 App） | 租户配置；微信/支付宝等为模块内驱动 adapter |
| 大模型 / AI | **`Hosted` 多宿主**（hosts=平台 + 消费 App） | 租户配置；平台 bootstrap/default 与业务连接分开、不互为 fallback |
| 渠道 / 第三方集成 | **`Hosted` 多宿主**（hosts=平台 + 消费 App） | 租户配置 |

- **Messaging 拆分（必须）：** core 站内信/收件箱 + 系统事务通道保持 `Platform` 模块；业务发送（营销短信/邮件连接）拆为 Hosted 模块（如 `forge.module.messaging_business`），不得整模块改 Hosted。
- 供应商驱动（SMTP/SMS/微信/支付宝/OpenAI 等 provider adapter）是 Hosted 模块内部适配器，由能力契约/端口调用；**不**单独做菜单/独立 Hosted/独立 ModuleKind，除非 SKU 明确按 provider 单独售卖。
- `distribution` 保持单宿主 Hosted（hosts=[mall]）；单宿主是 Hosted 多宿主的特例。不新增 ModuleKind（仍为 Platform/App/Hosted/Internal）。
- **平台自用 + 租户业务双作用域（钉死）：**
  - **deployment 作用域**（平台自用）：平台自身功能（平台 AI 助手、平台通知、平台运维/计费支付、集成等）经 Hosted 模块的 deployment 连接配置消费；控制面配置页/路由 `surface=control`，仅控制面可配、审计，租户不可见；Hosted 模块把平台模块列入 hosts 时编译进平台并可在控制壳使用。
  - **tenant 作用域**（租户业务）：产品选中 Hosted feature 且宿主应用满足后开放；配置页 `surface=capability`，租户级配置（本阶段无 `product_id` 覆盖列），应用经 `-api`/Seam 消费。
  - 配置/数据模型按 `data_scope ∈ {deployment, tenant}` + `tenant_id`（deployment NULL）隔离；**按显式作用域解析，禁止跨作用域 fallback**（tenant 不回落 deployment，deployment 不读 tenant）；两种页面/权限/审计分离。
  - 系统事务通道（激活/找回/安全通知）仍是独立的 `control` 通道 `system_channel.*`，与上述能力连接配置分开。
- 不引入运行时安装/卸载插件机制：仍为 Module/Bundle/Profile 编译期组合 + 产品 features entitlement + 租户配置。

### 4.3 Session

```text
字段: scope, product_id?, identity_domain(deployment|tenant), tenant_binding, perm_version
// 不存权限快照；无独立 data_scope 列
```

| scope | identity_domain | tenant_binding | product_id |
|---|---|---|---|
| control | deployment | Global | None |
| tenant_base | tenant | Tenant(id) | None |
| product | tenant | Tenant(id) | Some(P) |

- 非法组合拒绝；Session 构造/持久化校验非法组合，不保留旧格式会话兼容分支。
- 切壳 / 切租户 / 切产品：**轮换 session id**；切租户后 `scope=tenant_base`、`product_id=None`。
- 登录 / MFA 完成响应携带 `scope / product_id / tenant_id? / identity_domain / must_change_password?`。
- 部署身份 → control；租户 → 默认 tenant_base；多 membership 先选租户。
- strip SKU（无 `platform-console`）：无 control 壳；部署身份登录进 control 被拒绝；系统通道走 env。
- `must_change_password=true` 时除 `/auth/me`、`/auth/change-password`、`/auth/logout` 外管理 API 返回 403 `password_change_required`。

### 4.4 单租户双账号 seed（钉死）

| | 账号 A（部署超管） | 账号 B（default 租户 Owner） |
|---|---|---|
| username | `FORGE_BOOTSTRAP_ADMIN_USER` 默认 `admin` | `FORGE_BOOTSTRAP_OWNER_USER` 默认 `owner` |
| email | `FORGE_BOOTSTRAP_ADMIN_EMAIL` 默认 `admin@forge.local` | `FORGE_BOOTSTRAP_OWNER_EMAIL` 默认 `owner@forge.local` |
| password | 既有 `FORGE_ADMIN_PASSWORD`（必填） | `FORGE_BOOTSTRAP_OWNER_PASSWORD`，未设则回退 `FORGE_ADMIN_PASSWORD` |
| membership | deployment + `is_super_admin=true` | tenant `default` + Owner 角色 |
| 强制改密 | `FORGE_BOOTSTRAP_FORCE_PASSWORD_CHANGE` 默认 true | 同左 |

- A≠B；禁止双域；仅 `single` 模式 seed B；`multi` 仅 seed A。
- 测试环境可设 `FORGE_BOOTSTRAP_FORCE_PASSWORD_CHANGE=false`。
- 既有环境：直接删除旧数据库 → 重建 → 启动 seed；不提供数据迁移/兼容路径。

## 5. RBAC 与鉴权

### 5.1 部署域防提权

- 部署角色授予 ⊆ `expand(base) ∪ expand(control)`；**不可授 capability**；非超管创建/编辑角色授予 ⊆ 自己 `effective_menus`（复用/对齐 `actor_covers`）。
- 非超管不可编辑/停用/删除/降级超管，不可设 `is_super_admin`。
- 邀请复用 platform membership API：已有活跃用户且非租户成员 → 追加/替换部署角色（不建第二用户）；已是 deployment 成员 → 只调整角色；超管 → 仅超管可改；disabled/deleted → 拒绝；租户成员 → 拒绝；非超管选择的角色授予须 ⊆ 自己 effective。
- 最后一名超管：降级/停用/删除/移除 deployment membership 全入口拒绝。
- 部署角色永久禁止 capability/产品菜单（校验 + 测试）；基线重建无旧角色兼容/裁剪代码。

### 5.2 有效权限（API 强制）

```text
计算位置: 鉴权中间件/提取器；按请求内缓存键 (user_id, scope, product_id, perm_version)
存储: 不持久化权限快照；Session 只存 perm_version；共享 session 后端（DB/Redis）
若 is_super_admin && scope=control:
  effective_permissions = {"*"}
否则:
  effective_menus = 按 §4.1
  effective_permissions = permissions_implied_by(effective_menus)  // 含按钮权限码
```

- **所有管理 API 权限检查必须读取 effective_permissions**（`CurrentUser` / authz 中间件 / `require_perm` 全量切换）；不得继续信任 `UserAccount.permissions` 或 session 快照放行。
- `forge-auth` 提取器负责把 effective 权限注入 principal；API Key 路径**豁免**本模型保持既有行为（快照测试）。
- `perm_version` bump 点：部署/租户角色 CRUD、membership 增删/停用、产品 `features`/`capability_menu_ids` 变更、菜单 surface/权限/删除、Owner 变更、取消产品分配、用户禁用。多副本按共享 session/DB version 重算。
- 无显式非菜单权限来源（`RoleRecord` 仅 `menu_ids`）；未来新增必须显式纳入 ceiling 映射。

### 5.3 租户域

- 角色 `scope=tenant`；不再有 `product_id` 字段（基线删除）。
- 授予 ⊆ `expand(base) ∪ ⋃ expand(capability_menu_ids(已分配产品))`。
- Owner：内置 stable id，不可删/不可编辑授予，至少一名；effective 按 §4.1 (Owner = ceiling(scope))；不物化巨型菜单行。
- 取消产品 P 的 strip 相对差：
  `capability_menus(P) − ⋃ capability_menus(remaining assigned products)`；同时吊销/轮换绑定 P 的会话。
- 产品编辑缩权、产品删除、菜单 surface→control/删除：同一相对差逻辑接到写路径，并 bump 受影响会话。
- 彻底删除每产品系统角色派生机制与 `forge_roles.product_id` 归属字段（基线重置，不保留兼容列/旧角色）。

### 5.4 通道与配置

- 系统事务通道：deployment settings 键 `system_channel.*`（SMTP/SMS）；strip SKU 读 env（`FORGE_SYSTEM_SMTP_HOST/PORT/USERNAME/PASSWORD/FROM`、`FORGE_SYSTEM_SMS_PROVIDER/ACCESS_KEY/SECRET_KEY/SIGN_NAME`，完整清单写入 CONFIGURATION）；仅 control 可见/可配/可授，密钥加密脱敏审计；租户侧 403/不可见。
- settings：部署密钥/系统通道页 control；租户偏好页 base（tenant 数据）。
- 业务能力连接（支付/AI/业务消息/集成）：由多宿主 Hosted 模块提供，feature 随产品 `features` 开通；`data_scope ∈ {deployment, tenant}` + `tenant_id`（deployment NULL）；deployment 行=平台自用（control 配置），tenant 行=租户产品（Hosted feature 的 capability 配置）；按显式作用域解析、无跨域 fallback；本阶段不加 `product_id` 列；Hosted feature 门控菜单/路由/API；应用经 `-api`/Seam 消费。
- 跨租户只读审计视图：非目标。

### 5.5 数据兼容性

本设计为 pre-release **基线重置**：不写旧数据迁移/兼容读/兼容列，不保留旧接口别名或补丁；fresh database 重建（见 §3.6）。

## 12. 验收（自包含）

1. `expand` 仅用于 ceiling；角色仅页面授予时按钮 API 403；Owner 只拥有当前壳 ceiling（产品壳不含其他产品菜单）。
2. surface 读写 fail-closed；coverage 覆盖全部种子/按钮；control-only 按钮不出现在租户/产品树。
3. control `system.users` 仅 deployment 成员；tenant 壳仅本租户成员；`system.users` 双壳 CRUD/邀请/改密路径符合 §3.4；无第二套平台用户菜单。
4. 复用 `forge_user_tenants` deployment；无第二成员表；seed A 直接以 deployment membership 创建；单租户 A/B seed 按 §4.4 且强制改密生效。
5. 部署防提权：非超管授予 ⊈ self / 授 capability → 拒绝；不可动超管；邀请互斥/disabled/已有 deployment 成员规则；最后超管全入口保护。
6. `tenant_rbac` 有效菜单/权限随壳/产品求交；API 守卫全部读 effective_permissions；API Key 行为与改前快照一致；跨产品越权 403；perm_version 缓存键含 scope/product_id。
7. Session 合法组合校验；切壳/切租户/切产品轮换 session id；无旧格式兼容分支；MFA 完成响应带壳字段且不误跳产品选择；strip SKU 部署身份拒 control。
8. 双作用域底座：users 目录、dept、dict、file、inbox、login_log、audit、session 隔离测试全绿；平台默认不见租户私有文件/收件箱；平台文件（含开通附件）仅 deployment，租户不可下载。
9. 假产品退出；租户 ≥1 真实产品；租户开通/平台管理员邀请 email+outbox/设密/重发/最后 Owner 保护；基线 schema 不含旧列/旧表/旧系统角色派生代码，fresh DB seed 数据（菜单 surface/产品 `features`+`capability_menu_ids`/单租户 A/B/账户角色）验收通过。
10. Hosted 多宿主：`hosts` 允许 1..N 个 App/Platform 宿主（拒绝空/自宿/链），`HostedFeatures`/菜单/路由无单宿主假设；产品 `features` 保存校验编译启用 + 宿主应用与产品范围交集非空；产品无 `capability_packs` 字段/registry；文件/收件箱/系统事务通道保持 Platform(base/control)，支付/AI/业务消息/集成沉淀为多宿主 Hosted 模块且 provider adapter 不独立成模块/菜单；平台自用 deployment 与租户 tenant 双作用域配置隔离、无跨域 fallback。
11. 系统通道租户不可见/不可配；业务通道无全局 fallback（payment/ai/integrations/messaging 业务，不含 AI bootstrap/default）；不加 `product_id` 列。
12. monitor 等菜单隔离测试通过后改 base，两壳均可见且数据隔离；OpenAPI/admin-schema/generated.ts/active-keys 漂移绿；SKU strip、RLS、migrations 锁、docs 检查通过。

## 13. 演进设计约束与后续分期（W6+）

后续阶段必须沿用以下方向，不得推翻当前三壳/双作用域/壳上限求交语义（三壳、双作用域数据隔离、`effective = 角色授予 ∩ 壳上限` 的运行期求交语义不变；授权载体可按阶段从 `menu_ids`/`capability_menu_ids` 演进为 permission grants/feature entitlement，菜单与按钮退化为投影）：

- **权限/能力/菜单分层收敛**：当前 `menu_ids → permissions` 是过渡实现；后续引入独立 **Permission Catalog**（稳定 `resource.action` + data scope）与 **Feature/Entitlement** 稳定能力 ID；产品/套餐绑定 feature/entitlement（含 quota/limits），角色绑定 permission/action + data scope，菜单与按钮只是投影。菜单改版不得等价于权限变化；产品/套餐变更不直接改菜单/角色行。
- **Entitlement snapshot**：产品目录 SKU 与租户订阅/授权快照分离；试用、到期、降级、续费只改快照；产品/套餐变更提供 dry-run diff、影响预览与回滚。
- **产品粒度与工作区体验**：商业化前明确 `Product = 独立售卖工作区` 还是 `租户内 feature 模块组合`（作为 W7 前置决策门）；若以模块组合为主，收敛为租户单 workspace + entitlement feature gate，避免多壳割裂/跨产品工作流受限；多产品/多租户切换始终保留显式上下文指示与标签页隔离。
- **Support / Impersonation / Break-glass（上线后第一批）**：限时（默认 ≤60 分钟）、必须 reason/工单；默认只读，写入需 step-up MFA/二次批准；全程不可篡改审计（谁/何时/以谁身份/读写）；界面持续显示 impersonation banner；不创建持久 membership；结束即失效并轮换 session。控制面独立 hostname/cookie/策略，平台管理员强制 MFA + IP allowlist。
- **平台角色分权模板**：至少预置租户开通员、只读支持、通道运维、只读审计/计费角色；避免全员超管；高风险动作（超管变更、密钥/通道配置）审计与双重确认。
- **API Key 收口**：后续 API Key 必须绑定 tenant（+可选 product/feature）、permission scope、到期/轮换/限流/审计，并纳入 effective 权限求交；废除当前豁免。
- **Enterprise Identity**：OIDC/SAML SSO、SCIM、租户 IdP 配置、域名验证、强制 MFA/会话策略；平台管理员独立登录/SSO。
- **租户生命周期与治理**：suspend/resume/delete/export/retention、Owner 转移、成员离职回收、租户域名/workspace 标识、数据驻留与合规导出。
- **Billing / Metering / Quota**：用量事件、配额、限流、套餐/席位/feature flag；短信/AI/存储/AI token 等按租户计量；禁止把菜单作为商业事实。
- **可观测与密钥运维**：跨租户只读分析走独立 read model/数仓投影（不直查业务表）；审计不可篡改/导出；KMS 信封加密与轮换；Webhook 签名/重试/DLQ；多副本一致性监控。
- **数据授权深化**：`resource × action × scope`（all/dept/self/custom）、字段脱敏、记录级过滤集中化。
- **Post-GA 迁移纪律**：基线冻结、forward-only migration、seed 幂等、无默认口令、升级/回滚/演练；不得继续依赖 pre-release 删库重建。
- **对外词汇与信息架构**：对外叙事用「能力 / 集成」（内部 `Hosted` 仅作 ModuleKind 技术术语），不称插件；平台自用 deployment 配置与租户业务 capability 配置在 UI/信息架构上物理分区、显式标签，避免运营配错作用域。
