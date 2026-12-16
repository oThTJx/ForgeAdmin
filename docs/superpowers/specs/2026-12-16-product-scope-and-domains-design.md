# 产品作用域与身份域设计

**Status:** Approved (2026-12-16)
**Date:** 2026-12-16
**Owner:** Composition / Admin runtime / Authz
**Amends:** [ADR-030](../../ADR/030-module-kind-and-app-scope.md)（会话作用域、平台例外）、
[ADR-031](../../ADR/031-foundational-multi-tenancy.md)（租户切换、平台域）
**Supersedes:** [2026-12-15-platform-admin-console-nav-design](./2026-12-15-platform-admin-console-nav-design.md)（超管全量侧栏）
**Partially superseded by:** [2026-12-16-role-productization-design](./2026-12-16-role-productization-design.md)
（授权入口与角色绑定：产品入口改由角色 `product_id` 推导；角色必属产品；`user_apps` 不再作登录/菜单开通范围。会话作用域、身份域互斥、平台域只筛选、产品菜单上限与 Hosted/`features` 仍以本文为准。）
**Depends on:** ADR-021、ADR-029（Member 路由）、[2026-12-15-app-menu-flat-nav-design](./2026-12-15-app-menu-flat-nav-design.md)

## 1. 问题

当前后台导航与授权模型有四组混用，导致超管侧栏把平台、商城、内容、客户菜单堆在一起（含两个「工作台」）：

1. **会话作用域是应用**：一次会话只能绑一个 `app_key`，而客户购买的「系统」通常包含多个应用（如商城系统 = 商城应用 + CMS 应用），客户不该分两次进门。
2. **`is_platform_admin` 一字段三义**：根权限（通配）、平台域成员（无租户、Global 会话）、平台级库操作（租户/产品/应用管理）混在一起，平台普通管理员不存在。
3. **产品只是租户授权包**：产品→应用组合已存在，但产品不能作为登录/会话入口；平台应用不能进入产品目录。
4. **租户维度不清**：平台管理员进入某个租户靠「切租户」，与「在平台页面按租户筛选」两种语义混用。

## 2. 决策摘要

**四个概念、一个根、一套 RBAC：**

| 概念 | 职责 |
|---|---|
| **身份域（Domain）** | `tenant`（有租户成员关系）或 `platform`（无），登录时确定，会话内不变 |
| **产品（Product）** | 售卖的「系统」，登录与会话作用域；包含多个应用，定义**功能上限**（每应用允许的菜单子集 + Hosted features） |
| **应用（App）** | 产品内的组成单元：菜单归属、路由 pack、壳；`resolve_menu_app_key` 不变 |
| **Hosted** | 挂在宿主应用上的功能模块，由产品 `features` 开通 |

授权是两级的：**产品创建时决定功能上限；用户分配时用角色在产品上限内授予菜单子集**。不新增第三套授权表。

- 根权限只有一个：`is_super_admin`（通配、最后不可删）。删除 `is_platform_admin`。
- RBAC 只有一套，身份域是参数（`scope = deployment | tenant`），照抄 `forge_user_apps` 的既有形态。
- 产品绑定**只收窄视图，不授予任何权利**；授权仍由「用户-应用（开通范围）」与「角色-菜单（功能子集）」决定。
  > **修订（角色产品化）：** 上句关于「用户-应用开通范围」与「绑定不授权利」的入口语义，由
  > [role-productization](./2026-12-16-role-productization-design.md) 取代——产品入口改由角色
  > `product_id` 推导（超管=全目录）；角色必属产品并在保存期校验菜单上限。
- 平台应用是**可选分发的基础应用**，可被组合进产品，但不强制进入所有产品。
- 平台域不「切进租户」，只用 `tenant_id` 做数据筛选；租户域多成员用户可在自己的租户间切换。

## 3. 身份域与登录

### 3.1 域判定

```text
has_tenant_membership(user) ? domain = tenant : domain = platform
```

- 两域互斥：有租户成员关系即为租户用户，否则为平台用户。
- **分配不变量**：部署域角色/成员关系只能授予「无租户成员关系」的用户；
  违反时拒绝写入（`platform_role_requires_platform_user`），避免域判定歧义。
- 单租户部署（`FORGE_TENANT_MODE=single`）：所有人绑默认租户，平台域不启用；`is_super_admin` 仍生效。

### 3.2 登录流程

```text
1. 认证通过
2. 域判定
   ├─ tenant:  成员关系 1 个 → 直接绑定；>1 个 → 登录时选择（一次性）
   └─ platform: Global 会话（无租户上下文）
3. 解析可选产品：租户域 = 租户已购产品 ∩ 用户授权；
              平台域 = 用户被授权的产品（超管 = 全部）
4. 1 个产品直接进入；>1 → 产品选择页；0 → 无权限引导（tenant 无产品 = no_app_granted 同类）
```

「登录时记住上次选择」是可选的客户端便利，不做服务端状态。

### 3.3 租户切换（仅租户域）

- 仅在「租户域且成员关系 > 1」时提供切换器；平台域不显示、接口拒绝。
- 切换 = 重新解析该租户的成员角色/权限，**清空产品绑定**并按 3.2 第 3 步重选（同一租户单产品可直进）。
- 切换轮换会话；其他标签页沿用旧会话会被拒绝，重新加载即可。这是单会话单作用域的既有约束。

## 4. 租户维度：切换 vs 筛选

| 身份域 | 租户的表现 | 数据可见性 |
|---|---|---|
| tenant | 会话上下文（可切换自己所属租户） | 强制本租户 |
| platform | 数据维度（列表筛选/钻取） | 部署级全量，按页面权限码控制入口 |

- 平台域页面在含租户数据的列表上提供统一的 `tenant_id` 筛选（列表查询契约 + 统一控件 + 服务端谓词 + 索引）。
  **首批**覆盖用户、在线会话、操作审计三个列表；其余租户隶属列表按同一契约在后续批次接入，不逐页另造参数。
- 租户域用户不接受外部 `tenant_id` 参数，服务端强制本租户谓词。
- 平台域进入业务产品时，数据仍是部署级（可筛选），**不表示以某个租户的身份操作**。
- Global 会话不读取账号 `attrs.tenant` 作为数据上下文；平台域的数据范围恒为部署级，租户只能通过筛选进入谓词。
- **跨租户读取审计**：平台域请求带 `tenant_id` 筛选（或列举多租户数据）时，写一条审计事件
  （谁、何时、读了哪个租户、哪个资源列表）；普通未筛选的平台列表也按资源写审计。
- **不引入「可见租户 allowlist」**：平台普通管理员的数据可见性由权限码（能看哪些页面）决定，筛选只收窄视图。

## 5. 会话作用域：产品 ⊃ 应用 ⊃ Hosted

会话绑定 `product_id`（替代 `app_key`，expand-contract 过渡）：

- **菜单**：`resolve_menu_app_key(menu) ∈ 产品应用 ∩ 用户已授权应用`，且满足产品菜单模式
  （`all` 直通 / `explicit` 必须列出），再过 RBAC 菜单/权限码。
- **路由作用域**：允许前缀 = 产品内各应用 shell pack 前缀的并集；`includes[].disabled` 仍按应用收窄。
- **壳解析**：按应用逐个解析（每个应用有自己的 pack 视图），Hosted features 限定在本产品范围内。
- **Shell pack 投影**（如 `content.editorial`）在所属应用的视图下照常投影；产品可通过 `includes` 禁用可选 pack。
- **产品元数据**：产品新增 `icon`、`sort`、`home_path`（首个业务应用的首页），作为选择页与控制台落地页来源。

## 6. RBAC：一套实现，域是参数

- `forge_roles` / 成员关系增加 `scope = deployment | tenant`，`tenant_id` 平台行可空；
  唯一键 `(scope, tenant_id, name)`。
- **这两张表当前在 RLS 豁免清单内**（`rls/0001_policies.sql` 的 `exempt`，无行级策略），
  域化后保持豁免：隔离由「按会话域过滤的查询」+ handler 校验保证，不新增 RLS 策略。
- 查询与写入按会话域过滤：租户域取本租户行，平台域取 deployment 行；同一仓储、同一 handler。
- 权限物化（`forge_users.permissions`）同时汇总所属域的角色。
- **builtin 通配仅限租户域**（租户管理员=本租户通配）；**禁止 deployment builtin 角色**，
  平台域的根权限只能来自 `is_super_admin`，避免出现第二个根。
- 越权防护完全复用现有守卫：`actor_covers`、`validate_scope_escalation`、`validate_user_mutation`、
  `would_remove_last_super_admin`；平台域与租户域一致，不新增规则。
- `is_super_admin` 是唯一根：通配权限的唯一来源（取代 `is_platform_admin` 的通配语义），
  保留「最后一个超管不可删」。
- 菜单子集授权继续走角色 `menu_ids`，**不新增 user-product-menu 授权表**；
  产品分配向导中的「按应用勾菜单」落库为角色授权（新建/更新角色），保持单一事实源。

### 6.1 产品功能上限与 RBAC 的合成

「产品功能分配」与「角色授权」是**上限与授予**的关系，不构成第二套授权：

| 层 | 配置者 | 载体 | 作用 |
|---|---|---|---|
| 售卖/开通层 | 平台运营 | `apps`、`includes[].disabled`、`features` | 应用组合、shell pack 裁剪、Hosted 模块开关 |
| 产品功能上限层 | 平台运营 | `menu_mode` + `forge_product_menu_scope` | 菜单天花板 |
| 用户授予层 | 平台/租户管理员 | 角色 `menu_ids` | 天花板以下的菜单子集 |
| 权限物化 | 系统 | `forge_users.permissions` | 路由守卫权限码 |

- 运行期：可见菜单 = 菜单定义 ∩ 产品应用集 ∩ 产品菜单模式（explicit）∩ 角色 `menu_ids`；
  路由作用域按产品各应用壳前缀并集；Hosted 面按 `features` 收窄。
- 产品**不产生权限码**；角色**不突破产品上限**。交集为空是正常态：菜单静默隐藏、
  越界路由 `app_scope` 403，不报错、不建诊断表。
- **保存期不做交叉校验**：产品保存不校验角色引用，角色保存不校验产品上限
  （角色不绑产品、一个租户可挂多个产品）；上限只在运行期求交。
  > **修订（角色产品化）：** 角色绑定 `product_id` 后，角色保存须校验菜单 ⊆ 该产品上限；
  > 产品保存级联重算系统角色并裁剪越界业务角色（见 role-productization §6/§8）。
- `features` 与 `menu_scope` 不合并、不互相推导：`features` 管模块面（含 Member 路由等
  非菜单面），`menu_scope` 只管网菜单；`features` 未开时其 Hosted 菜单无条件消失。
- `forge_users.permissions` 仍按「部署角色 ∪ 当前租户角色」物化，**不按产品裁剪**：
  权限码是路由守卫语义，产品是会话作用域语义，混在一起会让权限缓存随产品切换失效。
- 产品配置页与角色授权树分属不同受众：角色授权树**不**按产品上限置灰，
  避免把运营的售卖配置暴露给租户管理员。

## 7. `is_platform_admin` 拆分为三

全项目约 161 处使用，按语义拆分：

| 语义 | 典型位置 | 归属 |
|---|---|---|
| 根权限（通配） | 菜单全量、角色 wildcard、最后超管保护 | `is_super_admin` |
| 平台域成员（无租户、Global 会话、可切租户） | 登录绑定、`actor_access`、前端租户切换器 | 身份域判定（有/无租户成员） |
| 平台级库操作权限 | `require_console_admin`（租户/产品/应用管理） | 权限码（`system.tenant.*`、`system.product.*` 等），超管靠通配 |

平台级路由的守卫改为权限码判定；`is_super_admin` 不再作为这些路由的放行依据。

## 8. 产品模型与平台应用分发

- 产品目录（`system.products`）允许选择平台应用。当前有两处显式排除，需同时放开并改测试：
  `product_options` 跳过 platform（[products.rs](../../../crates/modules/platform/forge-module-system/src/routes/products.rs)），
  `Product::validate` 直接拒绝（"platform app is implicit"，含 `platform_app_fails` 测试）。
- **产品级功能上限 = 每应用菜单集**：产品显式声明模式——
  `menu_mode = all`（该产品所有应用的当前菜单，内部平台控制台用）或
  `menu_mode = explicit`（`forge_product_menu_scope` 中列出的菜单，且每个应用至少一条）。
  **不存在"空集=全部"的隐式语义**；explicit 模式为空时保存失败。
  保存时每条菜单必须经 `resolve_menu_app_key` 归属到其 `app_key`，禁止跨应用授菜单。
- 产品编辑交互：选择应用时**默认勾选该应用全部菜单**；取消勾选即切到 explicit 并保存明确集合。
- `includes[].disabled`（可选 pack 禁用）继续表达粗粒度裁剪；菜单级裁剪一律以产品菜单集为准。
- 菜单漂移处理：保存时校验菜单 id 存在；运行期按现存菜单求交集，已删除 id 忽略并告警，
  不让菜单下线导致启动失败。
- 种子新增：
  - 「平台管理」产品（`apps = [forge.app.platform]`，`menu_mode = all`，内部运营用）；
  - 「租户管理」产品（`apps = [forge.app.platform]`，`menu_mode = explicit` + 用户/角色/部门/设置四条），
    **默认分配给每个租户**，让租户管理员总有账号管理入口；运营可为使用外部身份源的部署停用。
- 平台模块本身仍在基础 bundle 编译进所有部署；「分发」指控制台入口与菜单授权，不是代码模块。
- 产品组合可按售卖形态配置（如商城系统 `apps = [mall, cms]`）；`products.toml` 只是示例种子，以目录为准。
- **可授性分类**：平台应用中的租户管理/应用管理/监控/运维等菜单标记为「仅平台」，不得授权给租户角色；
  产品/角色分配 UI 过滤该集合，路由侧保留权限码守卫作为第二道闸。分类以代码单一事实源 + 测试固定。
- Hosted 约束不变：单宿主、宿主应用必须在该产品的 `apps` 内（现有 `Product::validate`）。

## 9. 数据模型与迁移

| 变更 | 形态 | 迁移 |
|---|---|---|
| `forge_users.is_platform_admin` → `is_super_admin` | 重命名，语义收窄为根 | 是（列重命名 + 种子） |
| `forge_roles` 增加 `scope`，`tenant_id` 可空 | `(scope, tenant_id, name)` 唯一 | 是 |
| 成员关系增加 `scope`（平台域成员） | 平台行无租户；主键改为 `(user_id, scope, tenant_id)` 域唯一（NULLS NOT DISTINCT） | 是 |
| 会话增加 `product_id`（与 `app_key` 并存过渡） | expand-contract | 是 |
| 产品增加 `icon` / `sort` / `home_path` | 产品目录表单 + `products.toml` | 是 |
| 新增 `forge_products.menu_mode`（`all` / `explicit`） | 产品菜单模式 | 是 |
| 新增 `forge_product_menu_scope`（product_id, app_key, menu_id） | explicit 模式的菜单集合；每个应用至少一条 | 是 |
| 列表查询契约增加 `tenant_id` 过滤（租户隶属资源） | 服务端谓词 + 索引 | 否（代码） |

会话 `app_key` 在过渡期保留但不再作为作用域依据，稳定后单独迁移删除。

## 10. 前端形态

- 登录后：产品选择页（产品卡：图标/名称/描述）；单产品直进。
- 侧栏：产品内菜单；单产品多应用时按应用做**轻量分组头**（商城 / 内容），避免后续再乱。
- 菜单缓存键：`user + product`。
- 顶栏：**产品切换器**（多产品时显示），切换后重新加载菜单并**恢复该产品上次的标签页**；
  同一会话同一时刻只绑定一个产品，切换轮换会话，其他标签页需刷新（按产品恢复现场）。
- 顶栏：租户切换器仅在「租户域且 >1 成员」显示；平台域不显示。
- 身份 payload：`domain`、`tenant`（可空）、`product_id`、`products`、`is_super_admin`。

## 11. 单租户模式

- 所有人绑定默认租户（现状不变），平台域不启用；多租户切换器不出现。
- 产品选择仍生效（产品来自目录，单租户模式授权全量应用）。
- 产品目录为空时回退应用作用域（`session.product_id` 为空，菜单/路由按绑定的应用走），保证极简单租户部署可用。
- `is_super_admin` 与租户内置角色并存时，根权限仍按 `is_super_admin` 判定。

## 12. 保持不变的约束

- ModuleKind / Hosted 宿主 / compose preflight 不变；
- 菜单归属 `resolve_menu_app_key`（owner → app_key，祖先回退）不变；
- RLS 与租户数据隔离不变（平台域走 `app.platform` 上下文）；
- API Key 保持**应用级**（集成方按应用授权，不升级产品级）；
- Member 路由（ADR-029）按 Hosted feature 门控不变。

## 13. 验收

1. 超管登录进产品选择页（含「平台管理」）；进入后侧栏只有平台菜单，无业务菜单混排、无两个「工作台」。
2. 平台普通管理员（无租户）按平台角色看到对应菜单；访问平台级库路由按权限码放行/拒绝，与超管无关。
3. 租户管理员拿到「平台应用 + 用户/角色/部门菜单」的产品，只能看到被授菜单；租户管理/应用管理路由 403。
4. 商城系统产品（mall + cms）进入一次，侧栏按应用分组显示商城与内容菜单；`content.editorial` 被产品禁用时内容入口消失。
5. 平台域列表可按 `tenant_id` 筛选且服务端生效；租户域传入外部 `tenant_id` 被拒或忽略。
6. 多租户成员登录可选租户、登录后可切换；切换后产品重选、会话轮换；平台域用户切换被拒。
7. 全仓不再有 `is_platform_admin`；`cargo test`、`check-standards.ps1`、`check-dep-edges.ps1`、前端分层检查通过。
8. 存量库升级可启动（seeder / 迁移版本化），`FORGE_RUN_SEEDS=false` 的部署有明确手工步骤。
9. 顶栏产品切换器可用：切换后恢复该产品上次标签页；同一会话只绑一个产品，其他标签页按产品恢复。
10. 新租户默认获得「租户管理」产品，租户管理员可见用户/角色/部门/设置菜单；平台专用菜单不可见、不可授。
11. 平台域按租户筛选的读取写入审计事件（主体、租户、资源列表、时间）。

## 14. 实施波次（详细计划另行生成）

| 波次 | 内容 |
|---|---|
| W0 | 语义拆分与迁移：`is_super_admin` 重命名与 161 处替换、角色/成员域化、产品 surface、会话 `product_id`、种子与文档 |
| W1 | 服务端作用域：按产品登录绑定、菜单/路由并集、壳按产品解析、平台守卫改权限码、租户切换收敛 |
| W2 | 前端：产品选择页、应用分组、缓存键、身份域、租户切换器收敛、租户筛选控件、平台角色管理页 |
| W3 | 安全与回归：可授性分类、跨域/跨租户越权测试、最后超管保护、种子/升级文档、`check-*` 门禁 |

## 15. 非目标

- 不做「一个会话多产品并行」；不引入产品级菜单授权表；
- 不保留 `forge.app.*` 菜单外壳，不按应用做全量分组合并（已被本方案取代）；
- 不做平台域「可见租户 allowlist」；
- 不把 API Key 升级为产品级；
- 不做运行时模块/插件管理界面。

## 16. 风险与替代方案

- **回归面大**：`is_platform_admin` 语义拆分 + 会话作用域升级触及五条链路（会话、菜单、路由、壳、前端），必须按波次推进并以测试锁定。
- **平台应用进产品是新的越权面**：必须完成「仅平台菜单」分类与双闸守卫，否则租户管理员可能获得平台级入口。
- **打破现有 spec**：12-15 的「超管全量侧栏」被本方案取代，需要在 ADR 与 UPGRADING 中写明。
- 备选「全量侧栏按应用分组」被否决：会以另一种形式恢复应用外壳，与平铺菜单决策冲突，且不解决「客户买系统」的语义。

## 17. ADR 修订要点

- ADR-030：会话作用域由 App 升级为 Product；App 仍是菜单归属/路由 pack/壳的单元；平台应用可进产品；删除「超管全量侧栏」例外。
- ADR-031：身份域定义（tenant / platform）与互斥规则；租户切换仅限租户域多成员；平台域以 `tenant_id` 筛选；删除 `is_platform_admin`，引入 `is_super_admin`；RBAC 域化（deployment / tenant）。
