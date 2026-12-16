# 管理产品 × 应用壳 × 插件（四轴模型）

**Status:** Approved for implementation（2026-12-15 评审 + review fixes applied）  
**Date:** 2026-12-15  
**Owner:** Composition / Admin runtime  
**Amends:** [ADR-030](../../ADR/030-module-kind-and-app-scope.md) §1 / §4；ADR-022 仅补一条命名澄清  
**Does not amend:** ADR-021 五名词（Module / Bundle / Profile / Seam / Contribution）；不迁移 `forge.app.*`；不改 `ModuleKind`  
**Supersedes:** 本文 v1 的两个判断——①「不做产品层」；②「`CapabilityPack` 命名 + host 手写 surface 表 + allowlist 仅扩展判定」  
**Depends on:** 平铺菜单、`ApplicationSurface`、`resolve_menu_app_key`、Hosted、platform-admin console nav、ADR-031 租户模式  
**文件名说明:** 文件名沿用历史名，以正文为准。

---

## 0. 评审结论（v1 → v2）

v1 的机制方向成立，但在当前代码上不可直接实施：

| # | v1 问题 | 证据 | v2 处理 |
|---|---|---|---|
| P0-1 | allowlist 建在几乎为空的「路由→应用」表上；未命中路径直接放行 | 表仅来自 `AdminResourceSpec` 前缀（`/admin/{id}`），业务路由全是手写 `/admin/mall/*`、`/admin/cms/content`、`/admin/users` 等 | 新增 **Admin 路由作用域** 贡献 + **默认拒绝** 层 + 启动期完整性校验 |
| P0-2 | 前缀推导结果错误；跨模块 `pack_route_overrides` 在 system 里写 cms 知识 | 菜单 path 是前端路径 `/system/users`，API 是 `/admin/users` | pack **声明必填** API 前缀；删除跨模块 override 表 |
| P0-3 | `CapabilityPack` 与 ADR-022 `Capability` 词义冲突 | `CapabilityContribution` / `CapabilityDescriptor` 已占用该词 | 改名 **`ShellPack`** |
| P1-1 | surface 走 host 手写表、pack 走 Contribution，双通道 | `wiring/app_surfaces.rs` vs `ModuleContributions` | `ApplicationSurface` 迁入 Contribution，删除 host 表 |
| P1-2 | 仅校验 menu_id 存在 | v1 Task 2 | 增加 owner 归属、provider kind、prefix 归属、排序、命名空间校验 |
| P2 | 「产品层」缺失 | 用户 2026-12-15 决策 | 新增 **Product（租户级 entitlement）** |

**用户决策（2026-12-15）：**

1. 路由作用域地基本次一并重构。
2. 命名以最佳实践为准（采用 `ShellPack`，避免与能力契约词冲突）。
3. 产品层本次落地：产品是预定义清单，租户对应一个产品。
4. `ApplicationSurface` 走最佳实践（迁入 Contribution）。
5. 产品定义用声明式 `products.toml`。
6. 单租户模式视为全量 entitlement。
7. 产品与壳 includes 解耦：includes 保持编译期静态。

---

## 1. 目标与非目标

### 1.1 目标

1. **产品轴**：预定义 Product（app 集合）+ 租户绑定；登录/授权是「用户授权 ∩ 租户产品」。
2. **壳轴**：`ApplicationSurface` 升级为壳定义（含 `ShellIncludes`）；`ShellPack` 由 provider 导出、被壳 include。
3. **安全地基**：所有受保护 `/admin/*` 路由有明确 owner；作用域层默认拒绝；allowlist 只放行显式前缀。
4. **导航投影**：`menus_tree` = 主属菜单 ∪ 投影 packs（合成目录，不写 DB）。
5. **插件轴不变**：Hosted 菜单继续归宿主 app。
6. **单一收集路径**：surface / pack / route scope 全部走 Contribution；无 host 手写表。

### 1.2 非目标

- ADR-021 第六名词；`ModuleKind::App` → Domain；`forge.app.*` 服务键迁移。
- 产品 CRUD 可视化；按产品开关 includes（`ProductShellOverride` 延期）。
- 一个租户多个产品（add-on）。首期 **租户 ↔ 一个产品**；将来有证据再加关联表。
- Hosted 与 Pack 合并。
- 整树互挂、静默切换 app_key、每应用独立账号库、一模多壳。

---

## 2. 四轴模型

```text
部署轴   Bundle / Profile            编译并启用哪些 Module            （既有，不变）
产品轴   Product（租户级）            租户买哪个产品 → 允许哪些 app_key  （新增）
壳轴     app_key + ApplicationSurface 操作员壳：导航 + 路由 allowlist   （升级）
插件轴   Hosted                       挂宿主，菜单归宿主 app_key         （既有，不变）
```

| 概念 | 层级 | 含义 |
|---|---|---|
| Bundle / Profile | 部署 | 决定模块是否编译/启用 |
| `Product` | 租户授权 | 预定义商业产品，含一组 `app_key` |
| `ModuleKind::App` | descriptor | 拥有一个 `forge.app.*` 壳 |
| `ModuleKind::Hosted` | descriptor | 挂宿主；菜单归宿主；**不是 pack** |
| `ApplicationSurface` | 壳定义 | picker 元数据 + `includes` |
| `ShellPack` | Contribution | 可被壳 include 的菜单子集 + API 前缀 |
| `app_key` | 会话/授权 | 操作员绑定的应用壳 |

用户例子映射：

```text
商城产品 commerce.suite
  = Product(commerce.suite) 授权 forge.app.mall
  + mall 壳 includes: identity.staff(required), dict.shared(required), content.editorial(optional)
  + distribution 作为 Hosted 插件（菜单/路由 owner 解析到 forge.app.mall）
```

CMS 仍可独立售卖（`content.suite` 授权 `forge.app.cms`）；同一 CMS 模块在商城产品里只以切片出现，**授权与投影解耦**。

## 3. 类型与数据

### 3.1 壳与 pack（`forge-admin-runtime`）

```rust
pub struct ShellIncludes {
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
}
impl Default for ShellIncludes { /* empty */ }

pub struct ApplicationSurface {
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub icon: Option<String>,
    pub sort: i32,
    pub home_path: String,      // 非空
    pub includes: ShellIncludes,
}

pub struct ShellPack {
    pub id: String,             // identity.staff | content.editorial | …
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub provider_id: String,    // forge.module.*，必须是 Platform/App
    pub menu_ids: Vec<String>,  // provider 自己拥有的 seed ids
    pub route_prefixes: Vec<String>, // 声明处必填，API 前缀，如 /admin/users
    pub sort: i32,              // 合成目录排序
}
```

### 3.2 Contribution 槽（`forge-assembly`）

```rust
pub struct ApplicationSurfaceContribution { pub surfaces: Vec<(String, ApplicationSurface)> } // owner_id, surface
pub struct ShellPackContribution        { pub packs: Vec<ShellPack> }
pub struct AdminRouteScope {
    pub owner_id: String,       // forge.module.* / forge.host.*
    pub prefixes: Vec<String>,  // "/admin/mall", "/admin/users", …
}
pub struct AdminRouteScopeContribution  { pub scopes: Vec<AdminRouteScope> }

// ModuleContributions 新增字段
pub application_surfaces: ApplicationSurfaceContribution,
pub shell_packs: ShellPackContribution,
pub admin_route_scopes: AdminRouteScopeContribution,
```

合并规则：surface owner 唯一；pack id 唯一；scope prefix 全局唯一（重复即失败）。

### 3.3 索引（`forge-module-system`）

```rust
pub struct ShellPackProjection {
    pub pack_id: String,
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub sort: i32,
    pub menu_ids: Vec<String>,
    pub route_prefixes: Vec<String>, // copied from ShellPack; used when unioning allowlists
}

pub struct AppShellView {
    pub app_key: String,
    pub packs: Vec<ShellPackProjection>,      // sort 稳定排序
    pub projected_menu_ids: Vec<String>,      // dedupe，保持 pack/menu 顺序
    pub allowed_route_prefixes: Vec<String>,  // 自有前缀（own + hosted）∪ packs 前缀
}

pub struct AppShellIndex { /* BTreeMap<app_key, AppShellView> */ }

impl AppShellIndex {
    pub fn build(
        catalog: &AppCatalog,
        descriptors: &[ModuleDescriptor],
        surfaces: &[(String, ApplicationSurface)],
        packs: &[ShellPack],
        scopes: &[AdminRouteScope],
        menu_seeds: &[MenuSeed],
    ) -> Result<Self, String>;
    pub fn get(&self, app_key: &str) -> Option<&AppShellView>;
}
```

**构建期硬校验（失败即 boot fail）：**

1. pack id 唯一；`provider_id` 已启用且 `ModuleKind ∈ {Platform, App}`。
2. 每个 `menu_id` 存在且 `resolve_menu_app_key(menu) == app_key_for_owner(pack.provider_id)`（owner 链，含 Hosted）。
3. `route_prefixes` 非空；每段以 `/` 开头、无 `{`、无尾 `/`；必须落在该 provider 应用已声明的 Admin 路由作用域内。
4. surface.includes 的 required pack 必须存在；optional 缺失跳过。
5. 应用自有前缀 = 归属该 app 的所有 scope（App 模块 + 其 Hosted 子模块）∪ pack 前缀；platform 应用包含 system 前缀。
6. 合成目录 id 命名空间 `shell.embed.<pack_id>`，不得与真实 menu id 冲突。

### 3.4 产品（`forge-module-system`）

```rust
pub struct Product {
    pub id: String,          // commerce.suite
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub apps: Vec<String>,   // 仅业务 App；不得含 platform
    #[serde(default)]
    pub includes: Vec<ProductInclude>, // 产品级壳组成覆盖
    #[serde(default)]
    pub features: Vec<String>, // Hosted 插件；宿主 app 必须在 apps 内
}
pub struct ProductInclude {
    pub app_key: String,     // 必须是本产品的 app
    #[serde(default)]
    pub disabled: Vec<String>, // 禁用的 optional pack；required 不可禁用
}
pub struct ProductCatalog { /* by_id；entries 稳定排序 */ }

impl ProductCatalog {
    pub fn build(products: Vec<Product>, apps: &AppCatalog) -> Result<Self, String>;
    pub fn get(&self, id: &str) -> Option<&Product>;
    pub fn entries(&self) -> &[Product];
}
```

**声明清单** `apps/forge-admin/products.toml`（路径解析与 `profile.toml` 同源）：

```toml
version = 1

[[product]]
id = "commerce.suite"
title = "商城"
title_i18n = { zh-CN = "商城", en-US = "Commerce" }
apps = ["forge.app.mall"]

[[product]]
id = "content.suite"
title = "内容"
title_i18n = { zh-CN = "内容", en-US = "Content" }
apps = ["forge.app.cms"]

[[product]]
id = "crm.suite"
title = "客户"
title_i18n = { zh-CN = "客户", en-US = "CRM" }
apps = ["forge.app.crm"]
```

校验：product id 唯一；`apps` 非空；每个 app 存在于 AppCatalog 且不是 platform；multi 模式下清单为空 → boot error。

**运行时权威**：`products.toml` 只用于**首次种子**（store 为空时写入）；之后 `forge_products` / `forge_product_apps` / `forge_product_includes` 是唯一权威，平台管理员通过 `/admin/product-catalog` CRUD 维护。`ProductRegistry` 持有 `RwLock<ProductCatalog>` 快照，写入后重载并清空壳缓存；另维护单调 catalog 版本，并在写入时 `NOTIFY forge_product_catalog`；各实例 LISTEN 后立即重载快照并丢弃派生壳/feature 缓存（多实例无需重启），5s 版本轮询仅作断线兜底。删除仍被租户引用的产品 fail closed。

### 3.5 租户绑定（DB）

`forge_tenant_products(tenant_id, product_id, assigned_at)` 承载租户 ↔ 产品（多对多：加购/套餐叠加）。系统模块 `0002_tenant_product.sql` 曾引入单值列，`0003_tenant_products.sql` 建关联表、从旧列回填并删除旧列（`-- contract`，pre-release）；同步 `SCHEMA_SQL` 供 bootstrap。无外键：产品删除由应用层 `product_in_use` 校验；越界引用按空 entitlement fail closed。单租户模式下不得有分配行。

---

## 4. 路由作用域（安全地基）

### 4.1 覆盖与校验

- 每个模块（含 host）贡献自己挂载的全部 `/admin/*` 前缀。示例：mall `/admin/mall`；cms `/admin/cms`；system `/admin/users`、`/admin/roles`、`/admin/depts`、`/admin/dict-types`、`/admin/dict-items`、`/admin/tenants`、`/admin/product-catalog`、`/admin/menus`、`/admin/sessions`、`/admin/login-logs`、`/admin/role-templates`、`/admin/permission-codes`、`/admin/permission-tree`；crm、distribution、messaging 同理。
- **启动期完整性校验**：`protected_catalog` 中每个 `/admin/*` 路由必须被且仅被一个作用域前缀覆盖（最长前缀匹配），否则 boot fail。
- `GLOBAL` 显式白名单（`/auth`、`/admin/apps`、`/admin/session/*`、`/admin/menus`、`/admin/meta`、`/admin/access`、`/openapi`、`/health`、`/realtime`）必须是 catalog 中的真实前缀；漂移测试。`/admin/app-catalog` **不在** GLOBAL：它暴露编译/profile 事实，必须继续归 platform 作用域（host `AdminRouteScope`）。
- 非 `/admin/*` 的 protected 路由（如 runs/mcp）同样要求 owner 前缀或显式 GLOBAL；实现时逐条落表。

### 4.2 判定（默认拒绝）

```rust
pub enum AppScopeDecision { Allow, SelectionRequired, Denied }

pub fn evaluate_app_scope(
    user: &CurrentUser,
    path: &str,
    allowed_prefixes: &[String], // AppShellIndex[bound]；未绑定传空
) -> AppScopeDecision;

// semantics
// platform_admin                          -> Allow
// app_key == None                         -> SelectionRequired
// path 按段边界命中 allowed_prefixes       -> Allow
// else                                    -> Denied
```

- 层内：GLOBAL → 放行；其余 `/admin/*` 一律 `evaluate_app_scope`，不再依赖请求期「路由→app」查表。
- 段边界匹配：`path == prefix || path.starts_with(prefix + "/")`。
- 安全性质：include 只扩大**已授权**应用的最小 API 前缀；不授予权限码；未 include 的 platform 前缀在业务壳下必须 deny（如 mall 不能打 `/admin/tenants`、`/admin/sessions`）。

---

## 5. 菜单投影

```text
if platform_admin: 全部定义 ∩ RBAC（不投影，避免重复）
else:
  primary  = filter_by_app(bound)（含 Hosted→host）
  embedded = 有效壳（product includes 过滤后的 packs）的 menu_ids，重挂到合成目录
  tree     = authorized(primary ∪ embedded) ∩ RBAC
```

- 合成目录：`MenuRecord { id: "shell.embed.<pack_id>", parent_id: None, title/title_i18n 取 pack, menu_type: dir, sort: pack.sort, visible/enabled/always_show: true }`。
- included 菜单**重挂**到合成目录，保留原 sort/权限；不得挂到平台「身份与权限」dir 下。
- RBAC 之后为空（或目录不可见）的合成目录丢弃；单子节点不提升（`always_show=true`）。
- 不写 `forge_menus`；`/admin/menus` 管理列表与 `permission-tree` 不出现合成节点。
- 前端 `buildMenuTree` / `toNavTree` 无需改逻辑；补契约测试（dir 无 component、空目录丢弃、active 路径仍由真实叶子决定）。

---

## 6. 产品层

### 6.1 有效访问

```text
entitled(tenant) = single ? all AppCatalog apps
                   : ⋃ ProductCatalog[tenant.product_ids].apps（未知忽略 → 空）
effective(user, tenant) = grants(user, tenant: deployment ∪ tenant rows) ∩ entitled(tenant)
effective_shell(tenant, app) = AppShellIndex[app].effective(disabled_packs(tenant.products, app))
platform_admin → 全部（运维台豁免；壳用 base）
```

- 登录绑定、`GET /admin/apps`、picker、`POST /admin/session/app` 全部走 `effective`。
- 租户授权写入（scope=tenant）：app 必须 ∈ `entitled(tenant)`，否则 `400 app_not_in_product`。
- deployment 授权可含任意 app；运行时仍与租户 entitlement 求交（「可用」不等于「已购买」）。
- API Key / 其它 principal 若携带租户上下文，必须走同一求交。**本迭代（Plan B）显式延期**：会话路径必须求交；API Key 旁路核对列为 Plan B「Deliberately deferred」债项，另开任务，不得静默当成已完成。

### 6.2 租户与产品

- multi 模式：创建租户必须带 `product_ids`（≥1，`400 product_required`）；`PUT /admin/tenants/{id}` 可带 `product_ids`（缺省保持不变）平台管理员可改。
- single 模式：`product_ids` 必须为空（`400 product_mode_single`），entitlement 全量；与「single 隐藏租户维度」一致。
- `GET /admin/product-catalog`（平台管理员）：产品目录；`GET /admin/product-catalog/options`：应用与可选切片选项（避免与 CRM `/admin/products` 冲突）。
- `POST /admin/product-catalog`、`PUT /admin/product-catalog/{id}`、`DELETE /admin/product-catalog/{id}`：平台管理员维护产品；删除仍被租户引用 → 409。读权限 `system.product.access`（租户分配页允许 `system.tenant.access` 兜底），写权限 `system.product.update`。
- 授权变化传播只有一条路径（`EntitlementSync`）：清理越界授权 → 提交后撤销会话 → 失效壳缓存；租户产品变更与产品编辑共用。
- 产品 `apps` 变更会使已租户丢失应用：清理越界 tenant 授权、撤销成员会话；仅 includes/title 变更只清壳缓存。
- `GET /admin/tenants` 返回 `product_ids`。

### 6.3 撤销

产品变更：

1. 租户行与「越界 tenant-scope 授权」的删除在**同一个 catalog 事务**内提交（内存/PG 各自原子实现）。
2. 提交后对受影响用户（被删授权持有人 + 全体租户成员）bump `perm_version` 并撤销会话（`forge-auth` 比对 `perm_version`），确保仅有 deployment 授权的用户也不会留下陈旧绑定。
3. 写审计。

未知产品 id（清单被删）→ entitlement 为空，登录 fail closed（`no_app_granted`），并打 warn 日志。

## 7. Hosted / Pack / Product 对照

| | Hosted | ShellPack | Product |
|---|---|---|---|
| 解决 | 能否独立启用 / 归属 | 壳是否嵌入切面 | 租户能否进入某 app |
| 菜单 | 归宿主 app_key | 归 provider；仅投影可见 | 不直接管菜单 |
| 路由 | owner 解析到宿主 | 声明 API 前缀，随 include 放行 | 不直接管路由 |
| 例 | distribution → mall | identity → mall 壳 | commerce.suite → mall |

**Hosted 模块不得作为 pack provider**；pack 只做投影，不转移菜品/路由 owner。Hosted 同时是**产品可安装 feature**：`Product.features` 安装/卸载，宿主 App 必须在同一产品内；一个 feature 源同时门禁 admin 菜单/路由（hosted prefixes）、member 路由层与 job（分销入账/冲正 disabled 时 no-op）。Hosted 仍需 Profile/Bundle 启用；软卸载保留数据。

## 8. 首期目录

| pack id | provider | menu_ids | route_prefixes |
|---|---|---|---|
| `identity.staff` | system | `system.users`, `system.roles`, `system.depts` | `/admin/users`, `/admin/roles`, `/admin/depts` |
| `dict.shared` | system | `system.dicts` | `/admin/dict-types`, `/admin/dict-items` |
| `content.editorial` | cms | `content.cms` | `/admin/cms` |

| app_key | required | optional |
|---|---|---|
| `forge.app.platform` | — | — |
| `forge.app.mall` | identity.staff, dict.shared | content.editorial |
| `forge.app.cms` | identity.staff, dict.shared | — |
| `forge.app.crm` | identity.staff, dict.shared | — |

产品（`products.toml`）：`commerce.suite` → mall；`content.suite` → cms；`crm.suite` → crm。

## 9. 关键流程

**Boot**：贡献合并 → 校验 surface/pack/scope → AppCatalog → ProductCatalog → AppShellIndex → 路由完整性校验 → 挂载，全部 fail closed。

**Login**：tenant binding → entitlement → grants ∩ entitlement → 单/多应用绑定或 picker；空集拒绝。

**Request**：认证 → GLOBAL 放行 → `evaluate_app_scope(bound, path, allowed_prefixes)` → handler → 权限码校验（不变）。

**menus_tree**：按 §5 组装；`pack.project` 只读索引，不查 DB 菜单定义以外的东西。

**Grant write**：tenant scope 校验 entitlement；deployment scope 仅平台管理员。

**Product change**：§6.3 事务 + 会话失效。

## 10. 测试矩阵

1. 路由覆盖：任一 `/admin/*` 路由无 owner → boot fail；GLOBAL 漂移 → fail。
2. mall → `/admin/users|roles|depts` allow（identity include）；mall → `/admin/cms` 仅当 content pack 解析；mall → `/admin/tenants|sessions|login-logs` deny；cms-only → cms allow；platform admin 全放行；unbound → selection required。
3. pack：required 缺失 boot fail；optional 缺失跳过；重复 id fail；provider Hosted fail；菜单归属不符 fail；空前缀 fail；空授权目录丢弃。
4. 菜单：合成目录标题来自 pack；不出现平台「身份与权限」顶层；platform-admin 无重复节点；非 builtin 角色无授权时目录为空。
5. 产品：multi 无产品 → login `no_app_granted`；`commerce.suite` → mall 可见、cms 不可独立见；租户授 cms → 400；deployment 授权 cms 被过滤；改产品撤销会话；single 全量；platform admin 豁免。
6. 回归：无 includes 的 surface ≡ 今日行为；Hosted 菜单仍挂 host；`cargo check --workspace --all-targets`、前端 `tsc`/层检/`check-admin-frontends`、`scripts/check-standards.ps1`、`scripts/check-dep-edges.ps1`。

## 11. 分期

| Wave | 内容 | 计划 |
|---|---|---|
| W0 | 路由作用域贡献 + 默认拒绝 + 完整性校验 | Plan A |
| W1 | `ShellPack`/includes + surface 收口 + 索引 + 投影 + allowlist | Plan A |
| W2 | ProductCatalog + 租户多产品（add-on）+ 求交/撤销 + 入口 | Plan B |
| W3 | ADR-030 / ADR-022 / UPGRADING / README 收口 | Plan B |

## 12. 决策记录

- 2026-12-15：补机制而非换词表；App 仍叫 App；Product 是 ADR-030 的租户授权概念，不升格为 ADR-021 第六名词。
- 2026-12-15：`CapabilityPack` → `ShellPack`（避免与 ADR-022 能力契约冲突）。
- 2026-12-15：路由作用域默认拒绝；allowlist 只基于壳声明，不在请求期查路由 owner。
- 2026-12-15：产品为声明式清单；租户对应一个产品；单租户全量；includes 编译期静态。
- 2026-12-15：Hosted ≠ Pack ≠ Product；三条轴不合并。
- **延期**：按产品开关 includes、多产品/add-on、产品 CRUD UI、一模多壳。
