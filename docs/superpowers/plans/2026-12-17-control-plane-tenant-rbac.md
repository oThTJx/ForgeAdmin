# 控制面 / 双作用域底座 / 部署+租户 RBAC 实施计划

> **Status (2026-12-18):** W0–W5 已实施（本文件全部 `[x]`）。W6+ 仍是未拆解的路线级条目，
> 已迁出为可执行计划 [2026-12-18 W6 控制面加固](./2026-12-18-w6-control-plane-hardening.md)。
> 另：本计划 §Global Constraints 中「业务通道不加 `product_id` 列」已被
> [2026-12-18 TenantProduct 设计](../specs/2026-12-18-tenant-product-scoping-design.md) 取代；
> W7（Task 53–57）与 W8（Task 58–60）尚未立项，进入前需各自拆成独立计划。

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans. Checkbox steps.

**Goal:** 落地 Ready spec（三壳、surface fail-closed、双作用域底座、部署+租户 RBAC、expand 安全语义、Hosted 多宿主、email/outbox、系统通道 control、业务通道无全局 fallback、pre-release 基线重置与种子数据）。  
**Spec:** [../specs/2026-12-17-control-plane-tenant-rbac-design.md](../specs/2026-12-17-control-plane-tenant-rbac-design.md)

## Global Constraints

- 禁止空壳步骤；每步含文件与断言（不写「Step 2–3 实现通过」）。
- **`expand` 只用于 ceiling**；禁止 `expand(role_grants)` 补后代按钮。
- Membership：**复用** `forge_user_tenants` + `list_platform_memberships` / `get_platform_membership`；禁止新建第二张部署成员表。
- 用户表不加 `data_scope`；Role 复用 `forge_roles.scope`；Session 不加 `data_scope` 列。
- 业务通道不加 `product_id` 列；跨租户只读视图非目标。
- 切壳 / 切租户 / 切产品轮换 session id；缓存键 `(user_id, scope, product_id, perm_version)`。
- 未完成隔离测试的菜单保持 `control`，不得挂 base。
- **pre-release 基线重置 / fresh DB**：不做旧数据迁移/兼容/回填代码，不保留旧列/旧表/旧接口/别名/补丁；直接改 owner 基线/ensure_schema 并刷新 migration lock，种子数据一次做对。
- 门禁：check-standards、check-dep-edges、check-admin-frontends、docs-links/meta/claims、migrations 锁。
- TDD；仅用户要求时 commit；提交信息中文。

## File map

| 区域 | 路径 |
|------|------|
| surface | 基线/schema（system）、`MenuRecord`、各模块菜单种子、`platform_only_menus.rs` 调用点、`routes/system/menus.rs` |
| RBAC 纯函数 | 新建 `tenant_rbac.rs`（system） |
| 角色/成员 | `routes/system/roles.rs`、`pg_roles.rs`、`catalog/membership.rs`、`pg_memberships.rs`、`routes/users/mod.rs`、`routes/users/crud.rs` |
| 部署成员 | 复用 `forge_user_tenants.scope=deployment`（无新表） |
| 产品/Hosted | `product_catalog.rs`、`routes/products.rs`、Hosted descriptor/HostedFeatures/app_catalog/app_shell_index、`products.toml`、`products.commerce.toml`、ProductSeeder |
| 会话 | `crates/runtime/forge-auth/src/session.rs`、session stores、`routes/auth.rs`（含 MFA） |
| 双作用域底座 | 部门/字典（system）、文件（`forge-module-storage`）、收件箱（`forge-module-messaging`）、登录日志/会话（system/auth）、审计 |
| 开通/邀请 | `routes/tenants.rs`、`tenant_provision.rs`、平台用户邀请路由、outbox/token 表、web 设密页/创建租户页 |
| 系统通道 | deployment settings 键 `system_channel.*`、`settings` 路由/页面、strip env 读取 |
| 业务通道 | `forge-module-payment`、`forge-module-ai`、`forge-module-integrations`、`forge-module-messaging` 业务配置 |
| 生成物 | OpenAPI shard、`admin-schema.json`、`spec/generated.ts`、`active-keys.ts` |

---

## W0：surface / expand / Hosted 多宿主 / 产品

### Task 1: `surface` 列与菜单读写

**Files:** `crates/modules/platform/forge-module-system/src/catalog/mod.rs`（`MenuRecord`）、`pg_catalog/mod.rs`/`pg_catalog/pg_menus.rs`（基线/schema 与存储）、`routes/system/menus.rs`（写 API）

- [x] **Step 1: 失败测试** — `POST/PUT /admin/menus` 缺 `surface` 或 `surface=foo` → 400；读缺省/非法行值按 `Control` 解析；种子菜单含 `surface` 字段序列化一致。
- [x] **Step 2: 跑测失败** — `cargo test -p forge-module-system --features platform-console menu_surface`。
- [x] **Step 3: 实现类型与存储** — `MenuRecord.surface: MenuSurface`；直接改基线/`ensure_schema` 定义 `surface TEXT NOT NULL CHECK`，种子全部显式声明 surface；菜单写 API 强制显式合法值；读路径缺省/未知回落 `Control`。
- [x] **Step 4: 测试通过** — 刷新基线锁（`node scripts/check-migrations.mjs --update-lock`）；UPGRADING 只写「删除旧库 → 重建 → seed」，无回填/迁移代码。

### Task 2: 调用点迁 `MenuRecord.surface` + coverage

**Files:** `platform_only_menus.rs` 及全部 `is_platform_only_menu(` 调用点（`role_product.rs`、`routes/system/menus.rs` 等）；全部模块菜单/按钮种子；新增 `crates/modules/platform/forge-module-system/tests/menu_coverage.rs`

- [x] **Step 1: 失败测试** — coverage 测试扫描全部种子菜单+按钮，任何缺 `surface` 即失败；断言 inbox=base、业务发送=capability、系统 SMTP=control；monitor.sessions/login_logs/audit 暂为 control。
- [x] **Step 2: 改调用点** — 所有 `is_platform_only_menu(id)` 改为读取 `MenuRecord.surface == Control`（删除纯 id 静态黑名单，不保留并行兼容表）；按钮继承父级 surface，显式覆盖的按钮按自身值。
- [x] **Step 3: coverage 全绿** — `cargo test -p forge-module-system --features platform-console --test menu_coverage --test menu_surface`。

### Task 3: `expand` / ceiling / effective 安全公式

**Files:** 新建 `crates/modules/platform/forge-module-system/src/tenant_rbac.rs`，在 `lib.rs` 注册

- [x] **Step 1: 失败测试** — `expand(page_id)` 包含后代按钮+子菜单+祖先目录；`effective_menus = role_grants_raw ∩ ceiling(scope)`；角色仅授页面不含按钮 → 按钮不在 `effective_menus`；Owner `effective_menus = ceiling(scope)`，产品壳不含其他产品菜单；`can_enter` 用 `role_grants_raw` 交集。
- [x] **Step 2: 实现** — `expand`、`ceiling(scope)`、`effective_menus`、`effective_permissions`、`can_enter` 纯函数；显式注释并测试不得对 grants 做后代 expand。
- [x] **Step 3: 测试通过** — `cargo test -p forge-module-system --features platform-console tenant_rbac`。

### Task 4: Hosted 多宿主模型与产品 features/capability_menu_ids

**Files:** `crates/kernel/forge-kernel/src/module/descriptor.rs`、`crates/modules/platform/forge-module-system/src/product_catalog.rs`（`HostedFeatures` / `Product::validate_features`）、`crates/modules/platform/forge-module-system/src/menu_validate.rs`、`app_catalog.rs`、`app_shell_index.rs`、`crates/compose/forge-compose` 宿主校验、`pg_catalog/pg_products.rs` 与基线、`apps/forge-admin/products.toml`、`apps/forge-admin/products.commerce.toml`

- [x] **Step 1: 失败测试** — `ModuleDescriptor` Hosted 接受 1..N 个 App/Platform 宿主、拒绝 0 宿主/自宿/Hosted→Hosted；`HostedFeatures` 保存每个 Hosted 模块的宿主 app 集合（Vec）而非单值；`distribution` 单宿主 mall 仍成立；产品 `validate_features` 要求 `features ⊆ enabled` 且宿主 ModuleId 经 `app_key_for_owner` 映射后的 app key 集合与 `{PLATFORM_APP_KEY("forge.app.platform")} ∪ product.apps` 交集非空（控制面平台宿主模块为 `forge.module.system`）；产品 schema/API 不存在 `capability_packs` 字段。
- [x] **Step 2: 实现 Hosted 模型** — descriptor 校验改为非空 hosts；compose preflight 允许至少一个宿主启用；`HostedFeatures` 保存 `host_module_ids → host_app_keys` 多值映射；`app_key_for_owner`/`app_shell_index` 去除“第一个宿主 app”/单宿主假设，Hosted owner 菜单走 capability 归属（`app_key=None`）；`menu_validate` 按 Hosted 模块声明的菜单集合与 surface 校验；复用现有 `PLATFORM_APP_KEY` 常量。
- [x] **Step 3: 实现产品 schema/基线/seed** — 直接改基线/`ensure_schema`：删旧 `menu_mode`/`forge_product_menu_scope`，产品字段 `apps` + `features: Vec<String>`（Hosted）+ `capability_menu_ids: Vec<String>`；`products.toml`/`products.commerce.toml` 用新格式并填写对应 Hosted features，**同时移除 `platform.console`/`tenant.admin` 假产品种子**；ProductSeeder 更新；无兼容列。
- [x] **Step 4: 测试通过** — Hosted/compose/product_catalog/ProductSeeder 测试全绿。

### Task 5: 产品保存校验与 feature 菜单注入

**Files:** `routes/products.rs`、`product_catalog.rs`

- [x] **Step 1: 失败测试** — 保存产品 body 含 `system.users`（base）/`system.tenants`（control）/未知 menu id → 400；`Product`/OpenAPI/JSON 不含 `menu_mode`/`menu_scope`/`capability_packs`；`features` 含未编译/未启用 Hosted → 400；Hosted 宿主 app 与产品范围无交集 → 400；选 Hosted feature 后其 capability 菜单进入可用树并可取消单页，`capability_menu_ids` 保存仅勾选页面；取消后 ceiling 随之变化；运行时 ceiling 不另并 feature 菜单外内容；删除旧 all/explicit 代码路径。
- [x] **Step 2: 实现** — 保存校验 `features` 与宿主交集、`capability_menu_ids` ⊆ 已选业务应用菜单 + 已选 Hosted 模块菜单且仅 `surface=capability` 页面；拒绝 base/control/未知；无 pack 逻辑。
- [x] **Step 3: 测试通过** — `cargo test -p forge-module-system --features platform-console products`。

### Task 6: 产品编辑器与 options API

**Files:** `routes/products.rs`（`product_options`）；`apps/forge-admin/web/src/modules/console/products/page.tsx`、`editor.ts`；对应 vitest

- [x] **Step 1: 失败测试（后端）** — `/admin/product-catalog/options` 返回 `{ base_menus, capability_menus, hosted_features: [{ id, title, host_apps, menus }] }`，无 capability_packs；前端 payload 不含 base/control id、包含 `features` 与 `capability_menu_ids`。
- [x] **Step 2: 实现后端 options** — 返回平台基础菜单（只读）、可选 capability 页面（按应用 + Hosted 模块来源）、hosted features（含宿主 app 与菜单）。
- [x] **Step 3: 实现前端** — 应用 + Hosted 模块多选；底座只读区 disabled checked 不提交；能力树按来源分组可取消；勾选 Hosted 模块注入其菜单默认勾选并可单页取消；无 `menu_mode`/`capability_packs` 控件；未勾选新能力提示。
- [x] **Step 4: vitest 通过** — 目标文件测试 + `npm run build` 类型检查。

### Task 7: 菜单 `surface` 变更级联

**Files:** `routes/system/menus.rs`、调用 `tenant_rbac`/角色与产品写路径

- [x] **Step 1: 失败测试** — 非控制面操作者改 surface → 403；surface→control 后：产品 `capability_menu_ids` 去掉该 id 及子树、部署/租户角色 `menu_ids` 去掉该子树、受影响会话 `perm_version` bump/失效。
- [x] **Step 2: 实现级联** — 复用相对差裁剪函数；事务内更新产品/角色并 bump；审计记录。
- [x] **Step 3: 测试通过** — menus + products + roles 回归。

### Task 8: 基线重建与种子数据验收

**Files:** owner 基线（`crates/modules/platform/forge-module-system/src/migrations/0001_baseline.sql`、host 基线、RLS 基线）、`pg_catalog/mod.rs` ensure_schema、`apps/forge-admin/server/src/seed/*`、`products.toml`、`products.commerce.toml`、`docs/UPGRADING.md`

- [x] **Step 1: 失败测试（fresh DB 断言）** — schema 中不存在 `forge_products.menu_mode`、`forge_product_menu_scope`；产品种子无 `platform.console`/`tenant.admin`、使用 `features/capability_menu_ids`；全部菜单/按钮有 surface。（`forge_roles.product_id` / 系统角色派生删除见 Task 29/31；A/B bootstrap 见 Task 24。）
- [x] **Step 2: 实现基线重建与 seed** — 直接改 owner 基线与 `ensure_schema`/seed 代码；产品/菜单 seed 用新格式；`ProductSeeder` 只按新格式 seed 缺失产品。
- [x] **Step 3: 测试通过** — schema/seed 断言、migration lock 刷新；UPGRADING 写「删除旧库 → 重建 → 启动 seed」，无数据迁移步骤。

---

## W0b：双作用域逐表 + 用户目录

### Task 9: 复用 platform membership

**Files:** `catalog/membership.rs`、`pg_catalog/pg_memberships.rs`、`ensure_platform_assignment_allowed`、users/tenants 服务调用点

- [x] **Step 1: 失败测试** — 已有 tenant membership 加 deployment membership → 400；已有 deployment membership 加 tenant membership → 400；`get/list_platform_membership(s)` 读写仍走 `forge_user_tenants`。
- [x] **Step 2: 实现** — 修复/加固互斥与查询谓词；确认无第二成员表；删除任何草案新表。
- [x] **Step 3: 测试通过** — membership/roles/users 回归。

### Task 10: 用户目录双壳 CRUD

**Files:** `routes/users/mod.rs`、`routes/users/crud.rs`、`catalog/membership.rs`、前端 users 查询/页面

- [x] **Step 1: 失败测试** — control 壳列表仅 deployment membership 用户且不含纯租户用户；tenant 壳仅本租户成员；租户 A 不见 B；profile/改密走 `/auth/*` 不受目录过滤；control 壳对部署成员停用/改角色生效；tenant 壳创建/改角色仅本租户；跨域写入拒绝；control 不得创建租户成员。
- [x] **Step 2: 实现用户读路径** — 列表按壳：control → `list_platform_memberships`，tenant/context → 本租户 membership；详情/product_access/`user_visible_in_access` 按域。
- [x] **Step 3: 实现用户写路径** — control 壳编辑/停用/改部署角色并 upsert deployment membership；不得创建租户成员（`control_shell_tenant_create_forbidden`）；超管与 tenant membership 互斥；tenant 壳沿用租户 CRUD。
- [x] **Step 4: 测试通过** — `routes::users::` 42 测全绿（含 control 列表/创建拒绝与 deployment membership 保留）。

### Task 11: 部门 `data_scope`

**Files:** system 部门基线/`pg_catalog/pg_depts.rs`、`catalog` dept 接口、`routes/system/depts.rs`、测试

- [x] **Step 1: 失败测试** — control 仅 deployment；tenant 不见 deployment；跨域写 NotFound；同名跨 scope 可共存、同 scope `dept.name_conflict`；control create 戳 `deployment`+`tenant_id=null`。
- [x] **Step 2: 基线与实现** — `DeptRecord.data_scope: RoleScope`；list/save/delete 按壳过滤；基线/`ensure_schema` 加列+约束+partial unique；无回填。
- [x] **Step 3: 测试通过** — dept 隔离测全绿；migration lock 已刷新。

### Task 12: 字典 `data_scope`

**Files:** system 字典基线/`pg_catalog/pg_dicts.rs`、`routes/system/dicts.rs`、测试

- [x] **Step 1: 失败测试** — control/tenant 列表隔离；跨域删除 NotFound；同 code/value 跨 scope 可共存、同 scope conflict。
- [x] **Step 2: 实现** — `DictTypeRecord`/`DictItemRecord` 加 `data_scope`+`tenant_id`；路由按壳过滤/戳记；基线/`ensure_schema` 加列+约束+partial unique；无回填。
- [x] **Step 3: 测试通过** — dict 隔离测全绿；migration lock 已刷新。

### Task 13: 文件元数据 `data_scope`

**Files:** `crates/modules/platform/forge-module-storage` 元数据基线/仓库/上传下载列表路由、测试

- [x] **Step 1: 失败测试** — 租户 token 下载/列举 deployment 文件 → 403/空；control 默认下载/列举他租户文件 → 403；deployment 上传仅 platform 成员可写；租户上传仅 tenant 作用域；对象键/前缀按 scope 区分。
- [x] **Step 2: 实现** — 基线/`ensure_schema` 定义 `data_scope NOT NULL`/tenant_id；元数据读写与 blob 存取鉴权；上传接口按当前壳写作用域；下载/删除按作用域谓词。
- [x] **Step 3: 测试通过** — storage 单元/集成测。

### Task 14: 收件箱 `data_scope`

**Files:** `crates/modules/platform/forge-module-messaging` inbox 基线/仓库/列表路由、测试

- [x] **Step 1: 失败测试** — 多租户用户只看到当前 tenant binding 下信件；deployment 收件箱仅 platform membership 可见；控制面默认不见租户 inbox；业务外发不写平台 inbox。
- [x] **Step 2: 实现** — 基线/`ensure_schema` 增加 `data_scope NOT NULL`/tenant_id；收件地址/列表查询按 domain/tenant 过滤；worker 写入带正确 scope。
- [x] **Step 3: 测试通过** — messaging inbox 回归。

### Task 15: 登录日志与查询（Session 不新增 data_scope）

**Files:** `crates/modules/platform/forge-module-system` 登录日志写入/`monitor/sessions`、`monitor/login_logs` 路由；`pg_catalog` 对应表；测试

- [x] **Step 1: 失败测试** — 平台管理员登录日志写 `data_scope=deployment`，租户用户写 `data_scope=tenant + tenant_id`；两壳列表互不可见；会话列表按 Session 的 `identity_domain/tenant_binding` 过滤（sessions 不加 `data_scope` 列）。
- [x] **Step 2: 实现** — 基线/`ensure_schema` 给登录日志加 `data_scope NOT NULL/tenant_id`；写入点传身份域；列表路由按当前壳加谓词；会话列表按 Session 域过滤；无旧数据回填。
- [x] **Step 3: 测试通过** — login log/session monitor 回归。

### Task 16: 审计 `data_scope`

**Files:** audit 写入/存储/列表（`forge_admin_runtime`/system `append_audit` 调用点与 admin resource）、基线、测试

- [x] **Step 1: 失败测试** — 平台操作写 deployment 审计，租户操作写 tenant 审计；两壳审计列表互不可见；control 默认不见租户审计。
- [x] **Step 2: 实现** — 基线/`ensure_schema` 加 `data_scope NOT NULL/tenant_id`；写入点按身份域；列表权限与谓词按壳。
- [x] **Step 3: 测试通过** — 审计与 system 回归。

### Task 17: W0b 隔离总闸 + RLS

**Files:** RLS 基线/post-migration SQL（host/模块对应 owner）、各模块 RLS policy 测试、`docs/UPGRADING.md`

- [x] **Step 1: 集成测试** — 对 Task 11–16 每张表/每个资源写「租户角色读 deployment 行 → 0/403」「control 默认读他租户行 → 0/403」「写越域 → 拒绝」。
- [x] **Step 2: 补 RLS/谓词** — 在基线/新版本 RLS 中为带 `data_scope` 的租户表定义 deployment policy/限制（tenant 行保持既有 RLS）；直接改基线并刷新锁（pre-release 可重建折叠），不写数据回填。
- [x] **Step 3: 全绿** — `cargo test` 隔离套件通过；未绿前任何对应菜单不得改 base。

---

## W1：假产品、会话、MFA、壳、seed

### Task 18: 去掉假产品与自动分配

**Files:** `products.toml`、`products.commerce.toml`、`ProductSeeder`、`routes/tenants.rs`、相关夹具；UPGRADING

- [x] **Step 1: 失败测试** — 可售目录/`products/mine` 不再出现 `platform.console`/`tenant.admin`（种子已在 Task 4 移除）；开通租户 `product_ids=[]` → 400；不再写 `tenant.admin` 分配；single 默认租户 seed 真实产品；`TENANT_ADMIN_PRODUCT` 常量/自动分配代码移除。
- [x] **Step 2: 实现** — 确认种子无假产品（Task 4 已移除）；删除 `TENANT_ADMIN_PRODUCT` 自动添加与假产品相关代码；夹具换真实产品。
- [x] **Step 3: 测试通过** — tenants/products/auth 回归。

### Task 19: Session 合法组合与 schema

**Files:** `crates/runtime/forge-auth/src/session.rs`、Redis/Postgres/Memory session store、`pg_catalog`/host session 基线、测试

- [x] **Step 1: 失败测试** — 非法组合（control+Tenant(id)、product 无 product_id、tenant_base+deployment 等）拒绝构造/写入；Redis/JSON 序列化 round-trip 通过。
- [x] **Step 2: 实现字段** — `SessionRecord` 加 `scope`、`identity_domain`、`product_id: Option`、`perm_version`；直接改基线/`ensure_schema` 定义新列与约束；构造校验函数；不保留旧格式会话兼容分支。
- [x] **Step 3: 测试通过** — session/auth 全部回归。

### Task 20: 登录 / MFA / me 落点

**Files:** `routes/auth.rs`（login、MFA TOTP/Passkey 完成、`/auth/me`）、`routes/apps.rs`；web `post-login-nav.ts`、`AuthProvider`、MFA 完成处理、登录页

- [x] **Step 1: 失败测试** — 部署身份（超管/部署成员）→ `scope=control`，无产品选择；租户→默认 `tenant_base`；底座-only 非 Owner `can_enter` 空；MFA 完成响应带 `scope/product_id/tenant_id/identity_domain/must_change_password`，前端不误跳产品选择；`/auth/me` 返回同壳字段；非部署访问 control API 403。
- [x] **Step 2: 实现后端** — login/MFA/me 统一构建壳 payload；MFA pending 保留身份域；签发会话按 §4.3 组合。
- [x] **Step 3: 实现前端** — 登录/MFA 完成走统一导航（control→`/console`，tenant_base→`/tenant`，product→`home_path`）；修复 AuthProvider 会话激活；强制改密路由拦截。
- [x] **Step 4: 测试通过** — auth 单测 + 前端相关 vitest。

### Task 21: 切壳 / 切产品 / 切租户轮换 session + 当前上下文提示

**Files:** 选产品/回底座/选租户 API（`routes/auth.rs`、`routes/apps.rs`）、web 顶栏租户/产品切换器/当前上下文指示

- [x] **Step 1: 失败测试** — 切租户后旧 session id 401，新会话 `scope=tenant_base`、`product_id=None`、`tenant_binding` 更新；切产品/回底座同样轮换 id 并更新 scope；无 `can_enter` 返回 403；多 membership 选择器 + MFA 完成路径正确；顶栏始终显示当前租户（及当前产品/壳）指示，切换后旧标签页状态隔离/提示重新加载。
- [x] **Step 2: 实现后端** — 各切换端点按规则构造新 SessionRecord、删除旧会话、Cookie 轮换。
- [x] **Step 3: 实现前端** — 顶栏产品切换/回底座/租户切换调用新端点并处理跳转；加当前租户/产品/壳显式指示器与跨标签页上下文隔离（切换 token/提示刷新）。
- [x] **Step 4: 测试通过** — 切换 API 集成测 + 前端 vitest。

### Task 22: menus_tree / shell_resolver / Hosted 路由前缀

**Files:** `routes/system/menus.rs`（menus_tree）、`shell_resolver.rs`、`apps/forge-admin/server/src/wiring/product_scope.rs`、`HostedFeatures`/模块描述符

- [x] **Step 1: 失败测试** — control 树返回 `(expand(base)∪expand(control)) ∩ raw`（超管全量），且 Hosted 模块的 control 配置页在模块编译+平台宿主启用时无需产品 feature 即可见；tenant_base 仅 `expand(base) ∩ raw`；product 树含 `expand(base)∪expand(caps(P))` 且路由前缀含平台应用；未选 Hosted feature 的路由 → 403；purpose=role 树按域（control 无 capability，tenant 无 control）；多宿主 Hosted 菜单 owner 归属 Hosted 模块（不解析单一宿主 app_key），前端导航不依赖 app_key 分组。
- [x] **Step 2: 实现** — menus_tree 按 Session scope/identity_domain/ceiling 分支，Hosted owner 菜单按自身 surface 与 feature/平台宿主门控；shell_resolver 产品作用域并入平台应用前缀 + 已选 Hosted 模块路由前缀（来自模块 route scopes，去掉单宿主假设）；product_scope_layer 按 feature 门控校验并保持 tenant 数据谓词；Hosted 菜单域校验按 Hosted 模块菜单集合与 surface 处理（无单一 app_key）；前端菜单注解/导航容忍 Hosted 菜单 `app_key=None`（不按 app_key 分组）。
- [x] **Step 3: 测试通过** — menus/shell/scope 回归。

### Task 23: strip SKU 部署身份

**Files:** profile/feature gate 相关（`apps/forge-admin/server`、forge-module-system cfg）、auth 登录路由；测试

- [x] **Step 1: 失败测试** — 无 `platform-console` 构建下部署身份登录不能进入 control（403/拒绝），无 control 菜单/路由；tenant 壳与产品壳正常。
- [x] **Step 2: 实现/门禁** — 登录分支与路由可用性按 feature 门控；strip matrix 测试断言。
- [x] **Step 3: 测试通过** — `cut strip` 相关测试全绿。

### Task 24: 单租户 bootstrap A/B + 强制改密

**Files:** seed/bootstrap（`apps/forge-admin/server/src/seed`）、config、`config.rs`/CONFIGURATION、UPGRADING、auth 强制改密中间件/前端

- [x] **Step 1: 失败测试** — single 模式 seed 后存在 A（deployment membership + is_super_admin）与 B（default tenant membership + Owner），A≠B，email/password/username 按 §4.4；multi 模式不 seed B；`FORGE_BOOTSTRAP_FORCE_PASSWORD_CHANGE=true` 时管理 API 403 `password_change_required`、改密后放行；测试可设 false。
- [x] **Step 2: 实现 seed/配置** — admin seed 直接以 deployment membership + email + super_admin 创建；新增 B seed（default membership + Owner）与 env 读取；Owner 角色 seed/ensure；无旧数据补齐逻辑。
- [x] **Step 3: 实现强制改密** — 登录/me 返回 `must_change_password`；中间件拦截；前端强制改密页；文档写全 env。
- [x] **Step 4: 测试通过** — seed/config/auth 回归。

---

## W2：部署 RBAC → 租户 RBAC → 鉴权 → 级联

### Task 25: 部署角色 CRUD + 防提权

**Files:** `routes/system/roles.rs`（deployment 分支）、`pg_roles.rs`、角色测试

- [x] **Step 1: 失败测试** — 部署角色授 capability → 400；授菜单 ⊈ `expand(base)∪expand(control)` → 400；非超管创建/编辑授予 ⊈ 自己 effective → 400；非超管修改超管账号角色 → 403；control 壳列表仅返回 deployment 角色；`menus_tree?purpose=role` 部署上限含 base+control 不含 capability。
- [x] **Step 2: 实现** — 部署角色 CRUD 走 scope=deployment、无 product_id；`actor_covers` 子集校验；列表按壳过滤；超管账号特殊保护。
- [x] **Step 3: 测试通过** — roles 回归。

### Task 25b: 预置部署角色模板（含只读类）

**Files:** 部署角色 seed（system）、角色管理 UI 模板入口/测试

- [x] **Step 1: 失败测试** — W2 只 seed 当前已有菜单可表达的模板：租户开通员（control 租户写 + 必要 base）、只读支持（control/base 只读 + 审计）、只读审计（audit/settings 只读）；模板授予 ⊆ `base ∪ control`、不含 capability、非自动绑定任何用户；UI 可在邀请/建角时选模板；通道运维模板随 Task 37 后追加、计费只读模板随 Task 55 后追加（不在此阶段引用未来菜单）。
- [x] **Step 2: 实现** — 模板常量/seed + 权限边界测试；超管仍唯一通配，模板均非超管。
- [x] **Step 3: 测试通过** — roles/users 回归。

### Task 26: 平台用户邀请 + `platform.users.invite`

**Files:** `routes/users/mod.rs`（部署域分支/邀请）、菜单/权限种子（control-only 按钮）、`routes/roles` 关联、测试

- [x] **Step 1: 失败测试** — 无 `platform.users.invite` → 403；缺 email/非法 email → 400；disabled/deleted → 400；租户成员 → 400；已有活跃非租户/非超管用户 → 加/替换 deployment 角色（不建第二用户）；已有 deployment 成员 → 仅角色调整；目标超管 → 仅超管可改；非超管设 `is_super_admin` → 403；非超管选择的部署角色授予 ⊈ 自己 effective → 400；按钮 `button:platform.users.invite` surface=control，不出现在租户/产品树。
- [x] **Step 2: 实现** — 权限码/按钮种子（挂 `system.users` 子节点 surface=control）；邀请 API 复用 `get_platform_membership`/写入 `forge_user_tenants`；角色子集/防提权校验；写 outbox 激活票据（Task 36 管道）。
- [x] **Step 3: 测试通过** — users/roles/auth 回归。

### Task 27: 最后一名超管全入口保护

**Files:** `routes/users/crud.rs`、users 停用/删除/降级、platform membership 删除路径、测试

- [x] **Step 1: 失败测试** — 对唯一超管执行停用/删除/降级/删 deployment membership 各自 → 400/403 且账号/成员保持不变；提升/降级超管仅超管可做；存在第二名超管时允许。
- [x] **Step 2: 实现** — 汇总扫描超管（含 deployment membership），所有入口统一守卫；审计。
- [x] **Step 3: 测试通过** — user guards/roles 回归。

### Task 28: API 鉴权接入 effective_permissions

**Files:** `crates/runtime/forge-auth`（CurrentUser/extractor/middleware）、`crates/adapters/forge-web-axum`/`forge-admin-runtime` 权限检查（`require_perm`、`has_permission`、`permissions_grant` 调用点）、`routes` 守卫、`tenant_rbac.rs`、API Key 路径；测试

- [x] **Step 1: 失败测试（矩阵）** — 超管 control `*` 放行；部署管理员缺菜单 API → 403；Owner 产品壳只含当前产品权限；底座-only 仅 base API；角色仅授予页面时按钮 API → 403；跨产品 A/B 越权 → 403；API Key 路径与改前快照完全一致；切壳后缓存不串。
- [x] **Step 2: 实现** — 鉴权中间件/提取器按 `(user_id, scope, product_id, perm_version)` 现算 effective 权限并注入 principal；所有权限守卫改读 effective；移除 session 权限快照信任；API Key 分支显式绕过新求交。
- [x] **Step 3: 实现失效** — 列全 `perm_version` bump 点（部署/租户角色 CRUD、membership 增删/停用、产品 `features`/`capability_menu_ids`、菜单 surface/权限/删除、Owner、取消产品、用户禁用）；bump 后旧缓存失效；多副本从共享 session/DB 读 version。
- [x] **Step 4: 测试通过** — 权限矩阵测试 + 既有 HTTP/权限套件全绿。

### Task 29: 租户角色 CRUD 去 `product_id` 强制

**Files:** `routes/system/roles.rs`（tenant 分支）、`pg_roles.rs`、测试

- [x] **Step 1: 失败测试** — 创建/编辑租户角色不要求 `product_id`；授予超出 `expand(base) ∪ ⋃ expand(caps(已分配产品))` → 400；跨租户访问 → 404/403；control 壳不列出租户角色（反之亦然）；Role schema/API 不含 `product_id` 字段。
- [x] **Step 2: 实现** — 基线删除 `forge_roles.product_id`，Role 模型/OpenAPI 去掉字段；租户角色 scope=tenant、tenant_id 必填；授予上限按租户已分配产品并集校验；列表按壳/租户过滤。
- [x] **Step 3: 测试通过** — roles 回归。

### Task 30: Owner ensure + 最后一名 + effective

**Files:** `role_product.rs`/新 `owner.rs`、`routes/tenants.rs`、`routes/users`、测试

- [x] **Step 1: 失败测试** — 开通/修复 ensure 内置 Owner（stable id）；移除最后一名 Owner → 400；Owner 不可删/不可改 menu_ids；Owner 在 tenant_base 见 expand(base)、在 product(P) 仅见当前产品 base+caps（含按钮），不物化巨型 menu 行；分配/取消产品后有效菜单变化无需改 Owner 行。
- [x] **Step 2: 实现** — Owner 角色运行期计算；保护校验与入口统一；缓存/权限重算。
- [x] **Step 3: 测试通过** — tenants/roles/auth 回归。

### Task 31: 删除产品系统角色派生与 `product_id` 残留（直接删代码）

**Files:** `role_product.rs`、products/tenants 保存路径、`authz_sync.rs`、`crates/modules/platform/forge-module-system/src/migrations/0001_baseline.sql`、OpenAPI/生成物、测试

- [x] **Step 1: 失败测试** — 代码仓库中不再存在 `sys:{product}`/`{tenant}:sys:{product}` 派生逻辑与调用点；保存产品/开通租户不在角色表写系统角色；`forge_roles` 基线无 `product_id` 列；引用该列/派生函数的测试夹具删除或改为新口径。
- [x] **Step 2: 实现** — 直接删除派生函数/产品保存级联调用/角色 product_id 读写与旧接口；基线重建删除列；如派生删除后遗留无用模块/常量一并删除（无 deprecated 包装）。
- [x] **Step 3: 测试通过** — `cargo test` 相关套件全绿；UPGRADING 写明 fresh DB 重建，无数据清理步骤。

### Task 32: 级联写路径

**Files:** `routes/tenants.rs`、`routes/products.rs`、`routes/system/menus.rs`、`tenant_rbac.rs`、测试

- [x] **Step 1: 失败测试** — 取消租户产品 P：角色授予按相对差 strip、绑定 P 的 product 会话失效并回/轮换到 tenant_base；产品编辑缩 capability：同上裁剪+会话失效；菜单 surface→control/删除：两侧角色与产品裁剪+perm_version bump；共享 capability 在仍由其他产品提供时不误删。
- [x] **Step 2: 实现** — 各写路径接 `tenant_rbac` strip 函数、会话轮换/失效、审计。
- [x] **Step 3: 测试通过** — 级联集成测。

### Task 33: 角色/权限 UI（部署+租户）与报表

**Files:** `apps/forge-admin/web/src/modules/system/roles/*`、`modules/system/users/*`、`ProductAccess.tsx`；后端 ProductAccess 路由；vitest

- [x] **Step 1: 失败测试** — 部署角色编辑器树含 base∪control、不含 capability、含 `platform.users.invite` 按钮（控制面）；租户角色编辑器不含 control、不强制 product_id；用户页控制面显示邀请按钮/租户页不显示；ProductAccess 报表改为 `can_enter` 推导。
- [x] **Step 2: 实现** — 前端按身份域/壳获取菜单树与提交；后端报表输出按 can_enter。
- [x] **Step 3: vitest 通过** — roles/users 测例。

---

## W3：email、开通、附件、激活、系统通道

### Task 34: User.email

**Files:** users 基线/存储、`routes/users`、`routes/auth.rs` 登录查找、OpenAPI、测试

- [x] **Step 1: 失败测试** — `email` 归一化（lower/trim）后唯一冲突 → 400；忽略大小写/空格后重复拒绝；`username` 或 `email` 均可登录；无 email 的账号仅 username 登录可用。
- [x] **Step 2: 实现** — 基线/`ensure_schema` 增加 nullable `email` 列；唯一 index（按归一化存储值 `WHERE email IS NOT NULL`）；用户 CRUD/登录查找支持 email（匹配顺序钉死：username 精确优先，其次归一化 email；同时命中不同用户时拒绝登录并返回 `identifier_ambiguous`，测例固定）；不写回填迁移。
- [x] **Step 3: 测试通过** — auth/users 回归。

### Task 35: 开通租户 API + attachment_file_ids

**Files:** `routes/tenants.rs`、`tenant_provision.rs`、`routes/users`、OpenAPI、测试

- [x] **Step 1: 失败测试** — `product_ids=[]`/含假 id → 400；缺/非法 `owner_email` → 400；disabled/deleted → 400；已是 deployment 成员（含超管）→ 400；已有活跃租户/非成员用户 → 追加 membership + Owner 成功；附件含非 deployment 文件/无权文件 → 400；成功时事务内不写 outbox 以外外呼、写 outbox 1 条、审计记录 file id+tenant id、租户下载附件 403。
- [x] **Step 2: 实现** — `CreateTenantBody { name, product_ids, owner_email, owner_name?, initial_password?, attachment_file_ids? }`；事务内租户/根部门/Owner 角色/用户解析/成员/Owner 绑定；附件校验与审计关联；提交后写 outbox（Task 36 管道），回滚不残留。
- [x] **Step 3: 测试通过** — tenants/auth/storage 回归。

### Task 36: outbox + 激活票据 + 设密页 + 重发

**Files:** outbox/token 基线（system/host）、激活/设密/重发路由、worker（读 `system_channel.*`）、前端设密/激活页、测试

- [x] **Step 1: 失败测试** — 事务提交后才产生外发任务；票据只存哈希、TTL、一次性消费、重发使旧票失效、过期 400；未激活账号管理 API 403；设密后激活成功/`must_change_password` 流程按场景生效；worker 仅读系统通道配置；系统/业务配置源隔离。
- [x] **Step 2: 实现** — outbox 表/worker、token 表、激活/设密/重发 API、前端设密页与路由；失败重试但不回滚租户/账号；审计。
- [x] **Step 3: 测试通过** — 开通/激活/重发集成测。

### Task 37: 系统事务通道配置

**Files:** deployment settings 键 `system_channel.*`（`settings` 模块键注册）、control 菜单/路由/权限码、strip env 读取、密钥加密/脱敏/审计、测试

- [x] **Step 1: 失败测试** — 租户读写 `system_channel.*` → 403；控制面需 control 菜单/权限可读写；响应密钥脱敏且加密存储；strip SKU 从 env 读取（变量名文档化）且不读 tenant settings；审计记录配置变更。
- [x] **Step 2: 实现** — 键注册（smtp/sms 供应商配置）、读写路由与权限、加密/脱敏、env fallback、审计。
- [x] **Step 3: 测试通过** — settings/system channel 回归。
- [x] **Step 4: 追加通道运维模板** — seed「通道运维」部署角色模板（仅 `system_channel.*` control 菜单、非自动绑定、非超管）并补测试；UI 模板列表可见。

### Task 38: settings 页面拆分

**Files:** `forge-module-settings` 基线/路由/菜单/页面、settings 菜单种子、测试

- [x] **Step 1: 失败测试** — 部署密钥/系统通道页仅 control 壳可见，租户壳不显示/调用 403；租户设置页 base 壳可见且不能读写 `system_channel.*`/部署密钥；key 静态注册按 scope 分组正确。
- [x] **Step 2: 实现** — 拆分菜单/路由/页面组件与权限；key 注册直接按 scope 定义（无旧 key 迁移代码）。
- [x] **Step 3: 测试通过** — settings 回归。

### Task 39: 租户创建 UI（含上传）+ 平台邀请 UI

**Files:** `apps/forge-admin/web/src/modules/console/tenants/page.tsx`、`payload.ts`、users 控制面页面、上传组件；vitest

- [x] **Step 1: 失败测试** — 创建租户表单可选择上传文件→先上传 deployment storage→payload 含 `attachment_file_ids`；必选 ≥1 真实产品 + owner_email；平台邀请表单调用 users 邀请 API 并传部署角色。
- [x] **Step 2: 实现前端** — 租户表单上传/错误提示/提交流程；平台邀请入口/角色选择（不含 capability/超管位）；无权限隐藏按钮。
- [x] **Step 3: vitest 通过** — 租户/用户页测试。

---

## W4：业务通道 + monitor 改 base

> 本阶段统一约定：能力连接表统一 `data_scope ∈ {deployment, tenant}` + `tenant_id`（deployment NULL）；deployment 行=平台自用（control 配置/权限/审计），tenant 行=租户业务（Hosted feature + 租户配置）；读取按显式作用域解析、**禁止跨作用域 fallback**；不保留旧全局无作用域行/兼容分支；本阶段不加 `product_id` 列。
> 迁移/兼容禁止：直接改基线/`ensure_schema`，无回填/旧行处理。

### Task 40: payment 业务配置双作用域

**Files:** `crates/modules/platform/forge-module-payment` 连接写/读路由与解析器、基线/测试

- [x] **Step 1: 失败测试** — 缺作用域/非法作用域新建更新 → 4xx；deployment 配置仅 control 壳可读写且租户 403；tenant 配置仅租户域可读写；租户读不到 deployment 行、platform 读不到 tenant 行；解析按显式作用域且无跨域 fallback；tenancy A/B 互不影响。
- [x] **Step 2: 实现** — 基线/`ensure_schema` 为连接表定义 `data_scope NOT NULL` + `tenant_id` 约束与唯一索引；控制面 platform 配置路由（surface=control）与租户配置路由（capability 页面）分离；端口解析必须显式传作用域；删除无作用域/全局 fallback 代码。
- [x] **Step 3: 测试通过** — payment 回归。

### Task 41: AI 业务连接租户化

**Files:** `crates/modules/platform/forge-module-ai` 连接路由/解析器、部署级平台 AI 配置、基线/测试

- [x] **Step 1: 失败测试** — 双作用域隔离同 Task 40；平台 AI 配置（deployment/control）供平台自身服务使用、租户不可见；tenant 连接（Hosted feature）供租户产品使用；AI bootstrap/default 与业务连接配置分离且不互为 fallback；租户连接 A/B 隔离。
- [x] **Step 2: 实现** — 基线/`ensure_schema` 双作用域 schema；控制面平台 AI 配置页（surface=control）与 capability 页分离；解析接口显式 scope；删除全局 fallback。
- [x] **Step 3: 测试通过** — ai admin/http 回归。

### Task 42: integrations 连接租户化

**Files:** `crates/modules/platform/forge-module-integrations` 连接路由/解析器、基线/测试

- [x] **Step 1: 失败测试** — 双作用域隔离同 Task 40（deployment 平台自用 vs tenant 租户产品；互不可见、无跨域 fallback；tenancy A/B 隔离）。
- [x] **Step 2: 实现** — 双作用域 schema 与显式 scope 解析；控制面/租户配置页分离；删除全局 fallback。
- [x] **Step 3: 测试通过** — integrations 回归。

### Task 43: messaging 核心/业务拆分 + 业务发送双作用域

**Files:** `crates/modules/platform/forge-module-messaging`（core inbox + system channel）、新建 Hosted 业务消息模块 `crates/modules/hosted/forge-module-messaging-business`（hosts=平台+消费 App）、业务发送配置表/路由/解析器、`modules.toml`/module registry 生成物、profile/bundle feature 注册、基线/测试

- [x] **Step 1: 失败测试** — core inbox/系统事务通道保持 `ModuleKind::Platform` 且不受产品 feature 影响；业务发送模块位于 `crates/modules/hosted/`、为 `Hosted` 多宿主、已注册进 modules.toml/生成 module registry/profile feature；业务发送配置源 ≠ `system_channel.*`；deployment 业务配置（平台自用）与 tenant 业务配置（Hosted feature）互不可见、无跨域 fallback；系统通道发送不读业务配置，业务发送不读系统通道配置。
- [x] **Step 2: 实现** — 拆分 core 与 Hosted 业务模块（新 crate/workspace Cargo/feature/modules.toml/registry/profile `[compile]`）；基线/`ensure_schema` 双作用域 schema；业务配置读写/解析按显式 scope；与 `system_channel.*` 隔离；删除全局 fallback 代码；模块描述符/feature/route 注册。
- [x] **Step 3: 测试通过** — messaging 回归 + check-module-layout/module-registry 门禁。

### Task 44: 现有基础设施转 Hosted 多宿主 + 菜单 surface 归类

**Files:** 模块 crate 迁移（`crates/modules/platform/forge-module-{payment,ai,integrations}` → `crates/modules/hosted/`，更新 workspace `Cargo.toml`/`modules.toml`/生成 module registry/profile/bundle feature）、`forge-module-messaging-business`（Hosted）、`storage`/`messaging` core 保持 Platform、模块描述符转 `Hosted` 多宿主、`products.toml`/`products.commerce.toml` 种子补业务 Hosted features、模块菜单种子、`HostedFeatures`/route 前缀、前端导航；测试

- [x] **Step 1: 失败测试** — 描述符断言：`payment/ai/integrations/messaging_business` 位于 `crates/modules/hosted/` 并为 `ModuleKind::Hosted` 且 `hosts` 含平台模块 + 对应消费 App（如 mall/crm/cms），禁止 0 宿主/自宿/链；`distribution` 保持单宿主 Hosted；文件存储/收件箱/系统事务通道保持 `Platform` 且文件/收件箱=`base`、系统通道=`control`；业务能力连接页面分为 control（deployment 平台自用）与 capability（tenant 业务）双作用域；provider 驱动不生成独立菜单/独立 Hosted/独立 ModuleKind；无 `capability_packs`/registry；产品选择 Hosted feature 后菜单注入产品树；控制面树不出现 capability；无运行时插件安装 API；`check-module-layout`/`check-module-registry` 断言目录与注册一致。
- [x] **Step 2: 实现** — crate 迁移到 `crates/modules/hosted/`（workspace、modules.toml、registry、profile/bundle features）；模块 `module_kind`/`hosted_by` 改多宿主、`HostedFeatures` 多宿主映射与 Hosted 菜单 owner 归属契约；`products.toml`/`products.commerce.toml` 补对应 Hosted features；seed surface/owner 与 Hosted 菜单对齐；导航挂载；平台自用 deployment 配置页与租户业务 capability 配置页信息架构分组/显式标签（防配错作用域）；删除供应商菜单与产品 capability 的混用。
- [x] **Step 3: 测试通过** — module_kind/compose/menu_coverage/Hosted 归类/模块布局与注册门禁回归。

### Task 45: monitor 改 base

**Files:** system monitor 菜单种子（`monitor.sessions`/`login_logs`/`audit`）、相关测试

- [x] **Step 1: 确认前置** — Task 15–17 隔离套件全绿（deps 校验写在测试/PR）。
- [x] **Step 2: 改 surface** — 种子 control → base；coverage 测试更新。
- [x] **Step 3: 两壳测试** — control 与 tenant 壳均可见且数据隔离；无 base 菜单提前开放。

---

## W5：生成物与文档

### Task 46: OpenAPI / admin-schema / generated.ts / active-keys

**Files:** `apps/forge-admin/server/src/openapi/*`、`web/src/spec/admin-schema.json`、`spec/generated.ts`、`active-keys.ts`

- [x] **Step 1: 同步字段/权限** — `MenuRecord.surface`、Session scope/identity_domain/product_id、产品 `features`（Hosted multi-host）/`capability_menu_ids`、Hosted hosts 描述符、`CreateTenantBody.attachment_file_ids`、`platform.users.invite`、`User.email`、`data_scope` 字段、角色字段变更。
- [x] **Step 2: 重新生成并漂移检查绿** — export schema → generate spec → `node scripts/check-admin-frontends.mjs`。

### Task 47: ADR + UPGRADING + seed 文档

**Files:** `docs/ADR/028|030|031`、`docs/ADR/README.md`、`docs/UPGRADING.md`、`docs/CONFIGURATION.md`

- [x] **Step 1: 撰写变更** — 三壳、双作用域、expand 安全、部署成员复用、A/B seed env、假产品退出、pre-release 基线重置/fresh DB 重建与种子数据、system_channel env、业务通道双作用域无跨域 fallback、Hosted 多宿主语义（hosts 1..N、菜单/路由归属、平台自用 deployment vs 租户 tenant 双作用域）（无迁移章节）。
- [x] **Step 2: 文档检查绿** — `node scripts/check-docs-links.mjs && node scripts/check-docs-meta.mjs && node scripts/check-docs-claims.mjs`。
- [x] **Step 3: 状态门** — 保持 spec Status = `Ready for implement`；若实施中产生设计变更需先更新 spec/plan 并同步状态。

### Task 48: 门禁扫尾

- [x] **Step 1:** `powershell -File scripts/check-standards.ps1`。
- [x] **Step 2:** `powershell -File scripts/check-dep-edges.ps1`。
- [x] **Step 3:** `node scripts/check-admin-frontends.mjs`。
- [x] **Step 4:** check-module-layout / check-module-registry / migrations 锁检查 + SKU strip 测试全绿。

---

## W6+：上线后运营与企业化路线（W0–W5 之后，按优先级）

> 设计约束见 spec §13；以下任务为**路线级任务**，不在本次 W0–W5 实施范围；进入对应阶段前需按 W0–W5 粒度拆成具体文件/迁移/断言后方可执行。商业化前先完成「Product = 独立工作区 vs 租户内 feature 模块」产品粒度评估（W7 前置决策门），据此收敛壳/切换器与 plan/计费模型。

### Task 49: 控制面隔离 host/cookie + 平台管理员强制 MFA/IP allowlist

**Files:** 控制面 host/路由策略、auth cookie 域/策略、平台账号 MFA 强制中间件、部署配置、控制面独立域名/证书/Cookie Domain/CORS/代理拓扑说明、测试

- [ ] **Step 0: 拓扑前置** — 先产出控制面独立 hostname/证书/Cookie Domain/CORS/反代部署拓扑说明（含 strip SKU 无控制面场景）。
- [ ] **Step 1: 失败测试** — 控制面与租户面 cookie 不可互用；未完成 MFA 的平台管理员不能执行 control 写操作；IP 不在 allowlist 拒绝；审计记录。
- [ ] **Step 2: 实现** — 独立 host/session/cookie 策略；平台管理员 MFA 强制与 step-up；IP allowlist 配置。
- [ ] **Step 3: 测试通过** — 控制面安全矩阵回归。

### Task 50: Support Impersonation / Break-glass + 最小不可篡改审计

**Files:** impersonation 会话模型/路由/审计、控制面 UI banner、step-up MFA、会话轮换、append-only/WORM 审计链与导出、测试

- [ ] **Step 1: 失败测试** — 没有 reason/工单不可发起；默认只读，写入需 step-up MFA/审批；会话限时到期自动失效；不写持久 membership；审计记录操作者/被模拟租户/读写动作且不可篡改/可导出；UI 持续 banner；结束轮换 session。
- [ ] **Step 2: 实现** — 独立的 impersonation session（带 actor + subject 双身份与 scope），append-only/WORM 审计链与最小导出，审计 sink，控制面 UI 与强制 banner。
- [ ] **Step 3: 测试通过** — 越权/过期/审计篡改与导出回归。

### Task 51: 平台分权角色完善与四眼确认

**Files:** 部署角色管理审批流、超管变更与密钥/通道配置操作审批、测试

- [ ] **Step 1: 失败测试** — 高风险动作（超管升降级、system_channel 密钥写入、部署角色高权限授予）要求二次确认/审批；在 Task 25b / Task 37 / Task 55 既有部署角色模板之上做审批/绑定验证（不重复 seed 模板）；非超管不能越权。
- [ ] **Step 2: 实现** — 审批/确认流、审计事件、模板绑定 UI（模板本体沿用既有 seed）；不重复创建模板。
- [ ] **Step 3: 测试通过** — 权限与审计回归。

### Task 52: API Key 作用域收口（移除豁免）

**Files:** API Key 模型/签发/校验、tenant/product/feature 约束、权限中间件、测试

- [ ] **Step 1: 失败测试** — API Key 必须绑定 tenant（+可选 product/feature）与 permission scope/到期；按当前租户/产品上限求交；越界 403；限流/审计/轮换/吊销生效；旧豁免快照测试替换为约束测试。
- [ ] **Step 2: 实现** — Key 作用域字段与校验路径，移除三壳豁免分支。
- [ ] **Step 3: 测试通过** — API Key 全量回归。

### Task 53: Permission Catalog 与菜单投影解耦

**Files:** 权限目录（稳定 `resource.action` + scope）、菜单/按钮投影映射、角色授权校验、API 守卫迁移、数据迁移/seed、测试

- [ ] **Step 1: 失败测试** — 角色授权字段/集合绑定稳定 permission/action；菜单改 id/层级不改变 API 权限；API 权限独立于菜单存在（报表/导出/批量操作等无菜单权限可用）；effective_permissions 由 feature/权限作用域与角色权限求交。
- [ ] **Step 2: 实现** — permission catalog 作为单一事实源；菜单 permission 只引用 catalog code；通过 versioned migration/幂等 backfill + 切换（含 N-1 升级测试）把现有 menu_ids 授权迁到权限集合，不使用 pre-release 删库重建。
- [ ] **Step 3: 测试通过** — 菜单改版与权限稳定性回归。
### Task 54: Feature / Entitlement / Plan 快照与产品变更预演

**Files:** 稳定 feature/entitlement ID 注册表、产品/套餐到 feature+quota 映射、租户 entitlement 快照、菜单投影、dry-run diff、测试

- [ ] **Step 1: 失败测试** — 产品/套餐绑定 feature ids + quota 而非菜单 id 作为合同事实；租户 entitlement 快照支持 trial/expiry/downgrade/续费；产品/套餐变更 dry-run diff/影响预览/回滚；菜单仅为 feature/permission 投影。
- [ ] **Step 2: 实现** — catalog/snapshot 模型、投影计算、变更预演 API/UI。
- [ ] **Step 3: 测试通过** — 商业投影/降级回归。

### Task 55: Billing / Metering / Quota / Rate limit

**Files:** 用量事件/计量表、租户×product 配额检查、速率限制、短信/AI/存储/文件等计量接入、账单边界、测试

- [ ] **Step 1: 失败测试** — 超配额/超限流返回明确错误；用量事件幂等；套餐限额随 entitlement 快照生效；跨租户计量隔离。
- [ ] **Step 2: 实现** — usage event → 聚合 → quota/rate limit 检查；外部账单系统 webhook/适配边界。
- [ ] **Step 3: 测试通过** — 计量/限流回归。
- [ ] **Step 4: 追加计费只读模板** — seed「计费只读」部署角色模板（计费/账单只读菜单）并补测试；不绑定任何用户。

### Task 56: 租户生命周期与数据治理

**Files:** 租户 suspend/resume/delete/export、Owner 转移、成员离职回收、retention/export job、workspace/domain 标识、审计、测试

- [ ] **Step 1: 失败测试** — 暂停租户后登录/API 拒绝但数据保留；删除进入保留期/可恢复；导出完成可下载且租户隔离；Owner 转移安全且审计；成员离职回收角色/会话。
- [ ] **Step 2: 实现** — 生命周期状态机、保留期/清理 job、导出/转移 API/UI。
- [ ] **Step 3: 测试通过** — 生命周期回归。

### Task 57: 企业身份 SSO / SCIM / 强制 MFA

**Files:** OIDC/SAML 接入、租户 IdP 配置/域名验证、SCIM 2.0 user/group provisioning、会话策略、平台管理员 SSO/MFA、测试

- [ ] **Step 1: 失败测试** — 租户绑定 IdP 后域名/SSO 登录与 JIT provisioning/停用映射；SCIM 创建/停用/组同步幂等；强制 MFA/会话策略生效；平台管理员独立 SSO/MFA。
- [ ] **Step 2: 实现** — IDP 配置/协议适配/SCIM 端点与审计。
- [ ] **Step 3: 测试通过** — SSO/SCIM 合约与安全回归。

### Task 58: 可观测、Secret Ops 与跨租户 Read Model（审计归档增强）

**Files:** 跨租户 read model/warehouse 投影、审计长期归档/导出增强、KMS 信封加密/轮换、Webhook 签名/重试/DLQ、metrics/alert、测试

- [ ] **Step 1: 失败测试** — 跨租户分析只走独立 read model/数仓投影、不直接跨租户查业务表（租户自身业务查询不变）；审计长期归档/导出增强；密钥加密存储/轮换/脱敏；Webhook 签名校验/重试/DLQ；关键指标告警。
- [ ] **Step 2: 实现** — 投影任务/审计归档增强、KMS/adapter、webhook/outbox/DLQ、监控看板。
- [ ] **Step 3: 测试通过** — 运维/安全回归。

### Task 59: 数据授权深化（resource-action-scope / 字段脱敏）

**Files:** 统一数据授权层、scope（all/dept/self/custom）、字段级脱敏、记录级过滤、测试

- [ ] **Step 1: 失败测试** — 同角色不同 scope 的行可见性正确；字段脱敏按权限/作用域；越权查询拒绝且不泄露存在性。
- [ ] **Step 2: 实现** — 统一策略评估/查询谓词注入；移除散落业务判断。
- [ ] **Step 3: 测试通过** — 数据授权矩阵回归。

### Task 60: Post-GA 迁移/发布纪律

**Files:** 基线冻结、forward-only migrations、seed 幂等/无默认口令、升级/回滚/演练脚本、CI 门禁

- [ ] **Step 1: 失败测试** — 基线冻结校验；连续版本迁移从 N-1 升级幂等；生产 seed 无默认密码/强制注入；回滚/演练脚本通过。
- [ ] **Step 2: 实现** — 迁移门禁、发布 checklist、备份/恢复演练。
- [ ] **Step 3: 测试通过** — release pipeline 全绿。

## 执行顺序

**当前实施：W0 → W0b（Task 9–17 全绿）→ W1 → W2 → W3 → W4 → W5。**  
W0b / W2 / Hosted 多宿主专项已在终审全面审查通过，不再单设外部独立评审门；合入前必须以对应隔离/安全/权限矩阵测试全绿为准；未通过不得把菜单挂到 base 或降级状态。

**上线后路线（按优先级）：W6（Task 49–52 控制面安全/impersonation/角色分权/API Key 收口）→ W7（Task 53–57 权限目录、feature/plan 快照、计费配额、生命周期、企业身份）→ W8（Task 58–60 可观测/密钥/数据授权/迁移纪律）。**
