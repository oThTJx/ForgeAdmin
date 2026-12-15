# 产品壳与可嵌入管理面（SharedAdminSurface）

**Status:** Draft for review  
**Date:** 2026-12-15  
**Owner:** Composition / Admin runtime / system + product modules  
**Amends:** [ADR-030](../../ADR/030-module-kind-and-app-scope.md) §4（应用导航与路由门闩）；  
[platform-admin console nav](./2026-12-15-platform-admin-console-nav-design.md)（超管控制台例外保留）  
**Depends on:** ADR-021，平铺菜单，`ApplicationSurface`，`resolve_menu_app_key`，Hosted（分销等）  
**Non-goals:** 应用管理里可视化勾选菜单；通用「跨应用菜单整树投影」；点击静默切 `app_key`；每应用独立账号库（远期可选）；把 Hosted 插件改造成第二套 App。

## 1. 问题

Forge 同时承担：

1. **控制面**：部署/租户/模块治理（平台应用）。  
2. **产品面**：可独立交付的业务后台（商城、内容平台、CRM…）。

真实交付里还有第三种常见组合：

3. **套件内嵌域**：商城后台要用内容能力，同时内容又可作为独立「内容平台」产品售卖/启用。

现行「一会话一 `app_key` + 侧栏按主归属过滤 + 路由 `app_scope`」适合套件切换，但使产品壳缺共享运营能力；若用「把别的应用整棵菜单挂进来」补洞，会毁掉产品边界。

## 2. 产品原则（权威）

1. **`App` = Product（产品壳）**；**`Platform` = Control plane（控制面）**。  
2. 产品壳通过 **声明式 opt-in** 嵌入 **可嵌入管理面（Shell surface）**，在壳内自洽（含管人、含所需域能力）。  
3. **同一业务模块可以有两面**：完整产品壳（自己的 `app_key`）+ 可被其他产品嵌入的 surface——**同一套领域代码与菜单种子主归属，不同的壳装配**。  
4. **禁止**通用「任意应用菜单 → 另一应用侧栏」。跨产品整树协作：切产品、选择器、或显式 surface——不是互挂。  
5. **Hosted**（如分销挂商城）仍表示「插件只能挂在宿主、无独立产品壳」；可独立成产品的域（CMS）用 **App + embeddable surface**，不要硬改成 Hosted。  
6. 装配是 **代码/模块/Profile（启模块）声明**；应用管理页只读编目。  
7. 超管控制台（全量侧栏 + scope 豁免）保留；与产品壳嵌入正交。

## 3. 决策摘要

一等类型 **`SharedAdminSurface`**（实现名保留；语义 = 可嵌入壳面，提供方不限于 system）：

- **任何**已启用模块可贡献 surface 定义（system、cms、…）。  
- **`ModuleKind::App` 产品**声明 `includes: surface id[]`。  
- Boot：`ProductShellIndex`：侧栏 = 主属菜单 ∪ 投影菜单；`app_scope` = 本产品前缀 ∪ includes 的 `route_prefixes`。  
- 菜单仍只有一个 **primary 归属**（owner → `resolve_menu_app_key`）；投影是显示/放行上下文。

拒绝：菜单 `app_keys[]`、静默切应用、应用管理勾选、产品↔产品整树互挂。

## 4. 模块双面（关键场景）

```text
                    ┌─────────────────────────────┐
                    │  forge.module.cms           │
                    │  领域：内容/Banner/文章…      │
                    └────────────┬────────────────┘
              ┌──────────────────┼──────────────────┐
              ▼                                     ▼
   ApplicationSurface                    SharedAdminSurface
   app_key = forge.app.cms               id = content.editorial
   完整内容平台壳                          menu_ids / route_prefixes
   （独立登录选「内容」）                    供 mall 等产品 opt-in
```

| 用户场景 | 绑定 | 侧栏 |
|---|---|---|
| 只做内容平台 | `forge.app.cms` | CMS 主属全量菜单 |
| 商城运营改 Banner/文章 | `forge.app.mall` | 商城菜单 ∪ `content.editorial` 投影 ∪ 平台共享面 |
| 只要商城、未启 CMS 模块 | `forge.app.mall` | 不得出现 content surface（host 收集时 feature 门控；不得引用未贡献的 id） |

分销等 **不能**独立成产品的能力：继续 `ModuleKind::Hosted` + hosts，菜单主属解析到宿主 `app_key`——与 surface 机制并存、勿混淆。

## 5. SharedAdminSurface 形状

类型在 `forge_admin_runtime`（与 `ApplicationSurface` 并列）：

```rust
pub struct SharedAdminSurface {
    /// Stable id, e.g. `identity.staff`, `content.editorial`.
    pub id: String,
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    /// Providing module id (documentation / validation), e.g. forge.module.cms.
    pub provider_id: String,
    /// Menu seed ids owned by the provider; projection does not rewrite owner_id.
    pub menu_ids: Vec<String>,
    /// Admin HTTP path prefixes allowed when a product shell opts in.
    /// Longest-prefix match; minimal; never `/` or `/admin` alone.
    pub route_prefixes: Vec<String>,
}
```

约束：

1. `id` 全局唯一；重复 → fail closed。  
2. `menu_ids` ⊆ 提供方贡献种子；未知 → fail closed。  
3. `route_prefixes` 非空；非法前缀 → fail closed。  
4. 不改变菜单 primary `app_key`。  
5. 产品 `includes` 引用未收集到的 surface（模块未编译/未启用）→ fail closed；因此 **host 必须按 feature 组装 includes**，不可写死「mall 永远 includes content.editorial」而不管 cms 是否在二进制中。

### 5.1 首期 surface 目录

#### 控制面提供（system）

| id | 菜单（首期） | 路由前缀（锁定） |
|---|---|---|
| `identity.staff` | `system.users`、`system.roles`、`system.depts`（+ 祖先 dir `system`） | `/admin/users`、`/admin/roles`、`/admin/depts`；及 CRUD `/admin/system.users`、`/admin/system.roles`、`/admin/system.depts`（若挂载） |
| `dict.shared` | `system.dicts`（+ 祖先） | `/admin/dict-types`、`/admin/dict-items`；及 `/admin/system.dict_types`、`/admin/system.dict_items`（若挂载） |

不含：tenants、menus、apps、monitor、全站审计、个人中心（可后续另 surface）。

#### 域嵌入提供（cms，模块启用时）

| id | 菜单（首期） | 路由前缀（锁定） |
|---|---|---|
| `content.editorial` | `content.cms`（CMS 现有顶级内容管理入口；后续可拆分子页再收紧 menu_ids） | `/admin/cms/content`；及该资源 `admin_route_prefix()`（若与手写路由并存则一并列入） |

CMS 作为 **独立产品** 时：不依赖 includes；绑定 `forge.app.cms` 即主属全量。  
`content.editorial` 只服务「被其他产品嵌入」；勿把内容平台整棵控制面菜单塞进该 surface。

### 5.2 首期产品 opt-in

| 产品 | includes（host 按 feature 组装） |
|---|---|
| mall | `identity.staff`, `dict.shared`；**若** `module-cms` 启用则再加 `content.editorial` |
| cms | `identity.staff`, `dict.shared`（自身内容靠主属，不必 include `content.editorial`） |
| crm | `identity.staff`, `dict.shared` |

平台应用不通过 includes 表达控制面。

## 6. 产品 opt-in 与收集

```rust
// 每个 App 模块
pub fn shared_admin_surfaces() -> &'static [&'static str] { /* … */ }

// 提供方模块
pub fn contributed_shared_admin_surfaces() -> Vec<SharedAdminSurface> { /* … */ }
```

Host（`shared_surfaces.rs`，对齐 `app_surfaces.rs`）：

1. 收集所有已编译提供方的 surface 定义。  
2. 收集已启用 App 的 includes；**按 feature 裁剪**（无 cms 则 mall 的 includes 不含 `content.editorial`）。  
3. `ProductShellIndex::build`；未知 id / 校验失败 → boot fail closed。

Profile 只决定模块是否启用，不散落勾选菜单。

## 7. 运行时行为

### 7.1 侧栏 `menus_tree`

```text
if is_platform_admin:
  all menus ∩ RBAC   # existing console
else:
  bound = session.app_key
  shell = ProductShellIndex[bound]
  keep where resolve_menu_app_key(m) == bound
        OR m.id ∈ with_ancestor_dirs(shell.projected_menu_ids)
  → authorized_menu_tree
```

祖先策略：投影叶子时带上提供方目录祖先（不写回 DB）。

### 7.2 路由 `app_scope`

```text
if is_platform_admin: Allow
else if unbound: SelectionRequired
else if bound == route_app_key: Allow
else if request_path matches ProductShellIndex[bound].allowed_prefixes: Allow
else: Denied
```

`route_app_key` 仍由贡献方 owner 推导（cms 路由 → `forge.app.cms`；system → platform）。  
嵌入靠前缀白名单，**不**伪造 owner。  

手写身份路由今日可能未进 scope 表：W0 **先登记为 platform 前缀再按壳放行**（堵「未绑平台也能打 /admin/users」的漏洞）。CMS 手写前缀登记为 `forge.app.cms`，mall 壳用 allowlist 放行。

### 7.3 写路径 / 授权

- `validate_menu_app_domain` 不变。  
- 嵌入页仍用原权限码（`system.user.*`、`cms.*`）；无码则双拒。  
- opt-in **不**自动授予其他 `app_key`。

## 8. 与 Hosted / 超管

| 机制 | 何时用 |
|---|---|
| Hosted | 无独立产品壳（分销） |
| App + surface | 可独立也可嵌入（CMS） |
| Platform surface | 控制面能力嵌进产品（管人/字典） |
| 超管控制台 | 运维看全集；不走 includes |

绑 mall 且 includes content：侧栏有内容入口，**会话仍是 mall**；不必切到内容平台。  
用户若要「纯内容平台」工作台：授予并绑定 `forge.app.cms`。

## 9. 文档

1. ADR-030 §4：Product shell、SharedAdminSurface、双面 App、与 Hosted 分界。  
2. UPGRADING：无 DB 迁移；产品壳侧栏变长；身份 API 纳入 scope 后须壳放行。  
3. 应用管理文案：产品与宿主编目（只读）。  
4. 拒绝登记：通用跨应用整树投影。

## 10. 测试

1. Boot：未知 surface / 坏前缀 / 重复 id → fail。  
2. 无 cms feature：mall index **不含** `content.editorial`；有 cms：含，且 `menus_tree`（绑 mall）含 `content.cms`。  
3. 绑 mall：含 `system.users`，不含 `system.tenants`；`/admin/users` 非 scope deny；无权限码仍 403。  
4. 绑 mall：`/admin/cms/content` 在 includes 时放行；未 includes 时 deny。  
5. 绑 `forge.app.cms`：主属 CMS 菜单完整；不依赖 mall。  
6. 超管 / 绑 platform：既有行为不回归。

## 11. 分期

| 期 | 内容 |
|---|---|
| W0 | 类型 + `ProductShellIndex` + menus/`app_scope` + system `identity.staff`/`dict.shared` + cms `content.editorial` + mall/cms/crm opt-in（feature 门控） |
| W1 | ADR/UPGRADING/文案；菜单管理只读「嵌入于」可选 |
| W2+ | 更细 content 子面、`settings.tenant` 等；**不做**整树互挂 |

## 12. 决策记录

- 不采用通用跨应用菜单显示。  
- 不采用应用管理可配置引入。  
- 不采用静默切应用。  
- 商城⊃内容：用 **CMS 双面（独立 App + embeddable surface）**，不用 Hosted 冒充、不用整树投影。  
- 采用 **SharedAdminSurface + 产品壳 opt-in + 路由前缀白名单**；可重构 ADR 与组装。
