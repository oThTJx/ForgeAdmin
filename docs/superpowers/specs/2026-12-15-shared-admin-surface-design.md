# 产品壳与共享管理面（SharedAdminSurface）

**Status:** Draft for review  
**Date:** 2026-12-15  
**Owner:** Composition / Admin runtime / system  
**Amends:** [ADR-030](../../ADR/030-module-kind-and-app-scope.md) §4（应用导航与路由门闩）；  
[platform-admin console nav](./2026-12-15-platform-admin-console-nav-design.md)（超管控制台例外保留）  
**Depends on:** ADR-021，平铺菜单，`ApplicationSurface`，`resolve_menu_app_key`  
**Non-goals:** 应用管理里可视化勾选菜单；通用「跨应用菜单投影」；点击静默切 `app_key`；每应用独立账号库（可作为远期产品，不在本设计）。

## 1. 问题

Forge 同时承担两件事：

1. **控制面**：部署/租户/模块治理（今日「平台应用」）。  
2. **产品面**：可独立交付的业务后台（商城、CMS、CRM…）。

现行「一会话一 `app_key` + 侧栏严格按归属过滤 + 路由 `app_scope`」适合套件切换，但使产品壳缺少运营必需的共享能力（管人、本域设置等）。用「把别的应用菜单挂进来」补洞会变成通用跨应用显示，破坏产品边界，也不是最佳实践。

## 2. 产品原则（权威）

1. **`App` = Product（产品壳）**；**`Platform` = Control plane（控制面）**。叙事与实现按此对齐。  
2. 产品壳必须能 **opt-in 嵌入共享管理面**，使垂直产品在壳内自洽（含管人），而不是把用户赶到平台应用。  
3. **禁止**通用「任意应用菜单 → 另一应用侧栏」机制。跨产品协作用：共享面、域内集成、选择器、或切换产品。  
4. 装配是 **代码/模块/Profile 声明**，不是运营可配置菜单树。应用管理页保持只读编目。  
5. 超管控制台（全量侧栏 + scope 豁免）保留；与「产品壳嵌入共享面」正交。

## 3. 决策摘要

引入一等概念 **`SharedAdminSurface`（共享管理面）**：

- 由能力提供方模块（通常 `forge.module.system`）定义。  
- 产品模块（`ModuleKind::App`）在 descriptor / 静态声明中 **opt-in** 一组 surface id。  
- Boot 组装：产品侧栏 = 该产品自有菜单 ∪ opt-in surfaces 的菜单投影；  
  绑定该产品 `app_key` 时，`app_scope` 额外放行这些 surface 登记的路由前缀。  
- 菜单行仍只有一个 **primary 归属**（owner → `resolve_menu_app_key`）；投影是「显示上下文」，不是第二主属。

拒绝：菜单 `app_keys[]`、静默切应用、应用管理勾选、产品↔产品整树互挂。

## 4. SharedAdminSurface 形状

类型放在 `forge_admin_runtime`（与 `ApplicationSurface` 并列）：

```rust
pub struct SharedAdminSurface {
    /// Stable id, e.g. `identity.staff`, `settings.tenant`.
    pub id: String,
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    /// Menu seed ids contributed by the provider that belong to this surface.
    /// Provider remains owner_id; projection does not rewrite owner.
    pub menu_ids: Vec<String>,
    /// Admin HTTP path prefixes allowed when a product shell opts into this surface.
    /// Longest-prefix match; must be minimal (no `/admin` blanket).
    pub route_prefixes: Vec<String>,
}
```

约束：

1. `id` 全局唯一；重复 → boot fail closed。  
2. `menu_ids` 必须存在于提供方贡献的种子集；未知 id → fail closed。  
3. `route_prefixes` 非空；禁止空串、禁止 `/`、禁止与 GLOBAL 豁免列表无谓重复依赖。  
4. Surface **不**改变菜单的 primary `app_key`；控制面侧栏仍靠 platform owner 显示全套控制面菜单。

### 4.1 首期 surface 目录（冻结）

| id | 提供方 | 菜单（首期） | 路由前缀（首期，可随实现微调但须单点列出） |
|---|---|---|---|
| `identity.staff` | system | 菜单 id：`system.users`、`system.roles`、`system.depts`（及投影所需祖先 dir `system`）；**不含** tenants/menus/apps/monitor | 路由前缀在 W0 从 `protected` 路由表对上述页面的实际 mount 做一次清单锁定，组装时 `assert` 前缀非空且存在；预期形如用户/角色/部门 Admin API 根路径 |
| `dict.shared` | system | 菜单 id：`system.dicts`（及祖先 `system` 若尚未因 staff 带入） | 同上，锁定字典 Admin API 根路径 |

首期 **不**纳入：`system.menus`、`system.tenants`、`system.apps`、监控、审计全集、个人中心（个人中心可后续 `account.self`）。

首期产品 opt-in：

| 产品 | includes |
|---|---|
| mall | `identity.staff`, `dict.shared` |
| cms | `identity.staff`, `dict.shared` |
| crm | `identity.staff`, `dict.shared` |

平台应用 **不**通过 includes 表达控制面（它已是提供方 + 全量控制面菜单）。

## 5. 产品 opt-in 声明

在 App 模块侧增加 **副作用无关** 的静态声明（与 `application_surface()` / `contributed_menu_seeds()` 同级），例如：

```rust
pub fn shared_admin_surfaces() -> &'static [&'static str] {
    &["identity.staff", "dict.shared"]
}
```

Host 在构建 `AppCatalog` / 路由表时收集：

1. 所有已启用模块贡献的 `SharedAdminSurface` 定义（system 等）。  
2. 每个已启用 App 的 includes；未知 surface id → fail closed。  
3. 产出 `ProductShellIndex`：`app_key → { owned menu filter, projected menu ids, allowed route prefixes }`。

Profile 仅决定模块是否启用；**不**在 profile.toml 里散落勾选菜单。若某产品暂时不要共享面，改该模块的 `shared_admin_surfaces()` 并发版。

## 6. 运行时行为

### 6.1 侧栏 `menus_tree`

```text
if is_platform_admin:
  # existing console exception: all menus ∩ RBAC
else:
  bound = session.app_key
  shell = ProductShellIndex[bound]
  menus = list_menus()
  keep m where:
    resolve_menu_app_key(m) == bound
    OR m.id ∈ shell.projected_menu_ids
  then authorized_menu_tree(...)
```

投影菜单的父目录：若父不在 keep 集，组装时 **物化投影所需的祖先目录副本策略** 二选一（本设计选定）：

- **选定：携带提供方目录祖先**——若 `identity.staff` 菜单挂在 `system` 目录下，投影时把该目录（及路径上的 dir）一并纳入 keep（仅 dir 节点），避免侧栏出现无父孤儿。  
- 不在产品壳内重写 `parent_id` 持久化数据。

### 6.2 路由 `app_scope`

```text
if is_platform_admin: Allow  # existing
else if unbound: SelectionRequired
else if bound == route_app_key: Allow
else if route_prefix ∈ ProductShellIndex[bound].allowed_prefixes: Allow
else: Denied
```

`route_app_key` 仍由贡献路由的 owner 推导（system → platform）。共享面靠 **前缀白名单** 放行，不把 system 路由改挂成 mall owner（避免伪造归属）。

### 6.3 菜单写路径

`validate_menu_app_domain` **不变**（主归属同域）。  
菜单管理 UI 后续可只读标注「亦嵌入于：mall, cms」；首期可不做 UI，仅 API/文档。

### 6.4 登录与授权

- 用户仍须被授予产品 `app_key` 才能绑定该壳。  
- 嵌入的用户/角色页继续使用现有权限码（`system.user.*` 等）；无授权则菜单 RBAC 与 API 双拒。  
- **不**因 opt-in 自动授予平台应用。

## 7. 与超管控制台的关系

| 角色 | 侧栏 | app_scope |
|---|---|---|
| 超管 | 全量（已实现） | 豁免（已实现） |
| 普通用户 · 绑 mall | mall 自有 ∪ mall includes 投影 | mall 前缀 ∪ includes 前缀 |
| 普通用户 · 绑 platform | 仅 platform 主属菜单 | platform 前缀 |

## 8. 重构与文档

1. ADR-030 §4 增加「Product shell / SharedAdminSurface」；删除或降级任何「应用仅业务菜单片」的暗示。  
2. UPGRADING：无 DB 迁移；行为变化为产品壳侧栏变长且可点开共享面 API。  
3. 应用管理文案可改为「产品与宿主编目（只读）」，避免「管理」暗示可装配。  
4. 明确拒绝登记：跨应用菜单投影框架不作为后续 ticket 默认方向。

## 9. 测试

1. Boot：未知 surface id / 未知 menu_ids / 空 route_prefixes → fail.  
2. 绑 mall 的非超管：`menus_tree` 含用户/角色/部门（及必要 dir），不含租户/菜单管理。  
3. 同会话请求 `/admin/users` → 非 `app_scope_denied`；无 `system.user.access` → 仍 403。  
4. 绑 mall 请求未 includes 的 `/admin/tenants`（若仅 platform）→ `app_scope_denied`。  
5. 绑 platform：行为与今日控制面一致（无「缺共享面」回归）。  
6. 超管：既有控制台测试仍过。

## 10. 分期

| 期 | 内容 |
|---|---|
| W0 | 类型 + `ProductShellIndex` 组装 + `menus_tree` / `evaluate_app_scope`（或等价）接线 + system 定义 `identity.staff` / `dict.shared` + mall/cms/crm opt-in |
| W1 | 菜单管理只读「嵌入于」标注；文案/ADR/UPGRADING |
| W2+ | 更多 surface（`settings.tenant`、审计子集）；**不做**产品↔产品菜单互挂 |

## 11. 决策记录（相对曾讨论的弯路）

- 不采用通用跨应用菜单显示。  
- 不采用应用管理可配置引入。  
- 不采用静默切应用。  
- 采用 **共享管理面 + 产品壳 opt-in + 路由前缀白名单**；必要时重构 ADR 与组装路径，拒绝菜单技巧凑合。
