# 产品壳装配（ProductShellSurface）

**Status:** Draft for review（经最佳实践审查修订）  
**Date:** 2026-12-15  
**Owner:** Composition / Admin runtime  
**Amends:** [ADR-030](../../ADR/030-module-kind-and-app-scope.md) §4；  
[platform-admin console nav](./2026-12-15-platform-admin-console-nav-design.md)  
**Depends on:** ADR-021，平铺菜单，`ApplicationSurface`，`resolve_menu_app_key`，Hosted  
**Renames:** 原工作名 `SharedAdminSurface` → 类型正式名 **`ProductShellSurface`**（一种机制；提供方可以是 platform 或任一 App 模块）。保留文件/历史链接可用旧名作别名一个发布周期。

**Non-goals:** 应用管理可配置勾选；任意整树互挂；静默切 `app_key`；W0 合并 Hosted 与 shell 为单一拓扑（记为后续）；每应用独立账号库。

## 0. 审查结论（为何改）

| 问题 | 裁决 |
|---|---|
| 「平台菜单进应用」vs「应用菜单进应用」 | **同一机制**；禁止在设计里装成两套路 |
| 手写 `menu_ids` + `route_prefixes` 双清单 | **懒**；前缀须从路由/资源贡献 **推导或单点登记**，组装时校验覆盖，禁止长期漂移 |
| 投影时把 `system` 目录原样塞进商城侧栏 | **差 UX**；投影树在响应中挂到壳内 **合成目录**（不写 DB） |
| mall 写死 includes 而 cms 可能未编译 | 用 **required / optional** includes，optional 仅在 surface 存在时生效 |
| 嵌入后 mall 会话可打 cms/platform API | **有意放大能力面**；前缀必须最小 + 权限码仍拦；写入安全节 |
| Hosted vs Surface | W0 并存；不在本迭代强行合一 |

## 1. 问题

需要同时支撑：

1. 控制面（平台）与多个产品壳（商城 / 内容 / CRM）。  
2. 产品壳内嵌 **跨模块能力**（管人、字典、内容编辑…），且部分模块自身仍是独立产品。  
3. 会话仍一绑一 `app_key`（超管控制台例外已另案）。

正确抽象是 **壳装配（shell composition）**，不是「跨应用抄菜单」。

## 2. 原则

1. **一种** `ProductShellSurface` + 产品 **required/optional includes**。  
2. 菜单仍有唯一 primary 归属；壳只决定 **谁看见 / 谁可调用**。  
3. 提供方显式切面；消费方显式 opt-in——禁止隐式并集。  
4. Hosted = 无独立产品壳的插件；可独立成产品的域 = App +（可选）Surface。  
5. 代码声明装配；应用管理只读。  
6. 超管控制台正交保留。

## 3. 类型

```rust
pub struct ProductShellSurface {
    pub id: String,                    // identity.staff | content.editorial | …
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub provider_id: String,           // forge.module.*
    pub menu_ids: Vec<String>,         // provider-owned seed ids (explicit subset)
    /// If empty at definition site, host MUST fill by deriving from route/resource
    /// metadata for menu_ids / provider; build fails if still empty.
    pub route_prefixes: Vec<String>,
}

pub struct ProductShellIncludes {
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
}
```

`ProductShellIndex::build`：

1. Index surfaces by id（重复失败）。  
2. 校验 `menu_ids` ∈ known seeds；`route_prefixes` 合法且非空（推导后）。  
3. 对每个产品：required 必须全部存在；optional 有则并入、无则跳过。  
4. 产出 `projected_menu_ids`、`allowed_route_prefixes`。

### 3.1 前缀单一来源（反懒）

定义 surface 时允许只写 `menu_ids`。Host 组装步骤：

1. 对每个 `menu_id` 解析种子的 `path` / `component_key` 与模块 Admin 路由表、`AdminResourceSpec::admin_route_prefix()`。  
2. 并入手写 API 前缀表（仅 system 身份/字典等与菜单 path 不一致的历史路由）——**一张** `shell_route_overrides: menu_id | surface_id → prefixes[]`，放在 system/cms 模块旁，禁止在 `route_mount` 里散落魔法字符串。  
3. 合并进 `route_prefixes`；仍空则 fail closed。

计划与实现不得长期维护「菜单一份、前缀一份互不校验」的双列表。

### 3.2 侧栏合成目录（反懒 UX）

投影进产品壳时：

- **不要**把提供方的 `system` / 其它产品顶级 dir 原样露给商城用户当「系统管理」。  
- `menus_tree` 对投影节点做 **响应期重挂**：置于壳合成 dir（例如 id `shell.embed.identity`，title「组织与权限」；`shell.embed.content` title「内容」），`parent_id` 仅存于树 DTO，不写 `forge_menus`。  
- 合成 dir 的 sort 由壳约定（如 80+）。

## 4. 首期目录

| id | provider | menu_ids | 备注 |
|---|---|---|---|
| `identity.staff` | system | `system.users`, `system.roles`, `system.depts` | 同一身份平面；不是店员独立账号模型 |
| `dict.shared` | system | `system.dicts` | |
| `content.editorial` | cms | `content.cms` | CMS 双面：独立 App 全量主属；嵌入仅此入口（日后可再拆） |

**Includes：**

| 产品 | required | optional |
|---|---|---|
| mall | `identity.staff`, `dict.shared` | `content.editorial` |
| cms | `identity.staff`, `dict.shared` | （无；内容靠主属） |
| crm | `identity.staff`, `dict.shared` | （无） |

## 5. 运行时

### 5.1 `menus_tree`

```text
if platform_admin: all ∩ RBAC
else:
  primary = filter_by_app(bound)
  embedded = project(shell.projected_menu_ids) with synthetic dirs
  tree = authorized(primary ∪ embedded)
```

### 5.2 `app_scope`

```text
platform_admin → Allow
unbound → SelectionRequired
bound == route_owner_app → Allow
path ∈ shell.allowed_prefixes → Allow
else Denied
```

W0：把今日未入表的 `/admin/users|roles|depts|dict-*` **登记为 platform 前缀**，再靠壳放行（堵未授权作用域漏洞）。`/admin/cms/content` 登记为 `forge.app.cms`。

### 5.3 安全

- 嵌入 = 扩大该产品会话的可达路由集合；只扩 surface 声明的最小前缀。  
- 权限码不变；无码 403。  
- opt-in 不自动授予其它 `app_key`。  
- 审查回归：未 includes 的前缀必须 deny。

## 6. Hosted

分销等保持 Hosted。W0 **不**把 Hosted 菜单改走 Surface。后续若统一「凡嵌入皆 Surface」，另开 ADR，不在本计划偷做。

## 7. 测试

1. build：缺 required / 坏前缀 / 重复 id 失败；optional 缺失不失败。  
2. 推导后 prefixes 覆盖 users 与 cms content。  
3. 绑 mall：树含合成「组织与权限」下的 users；**不**出现平台「身份与权限」原 dir 文案作为顶级（合成 title）。  
4. 绑 mall + cms：含合成「内容」→ `content.cms`；`/admin/cms/content` allow。  
5. 无 cms：mall 无 content 投影。  
6. 绑 cms：主属内容菜单在；不依赖 mall includes。  
7. 超管 / platform 不回归。

## 8. 分期

| 期 | 内容 |
|---|---|
| W0 | 类型改名、Index、前缀推导+overrides、合成 dir 投影、scope、system+cms surfaces、includes |
| W1 | ADR/UPGRADING/文案；菜单管理只读「嵌入于」可选 |
| 后续 | 更细 surface；评估 Hosted 与 Surface 合一 |

## 9. 决策记录

- 机制一种；平台/应用提供方无别。  
- 不整树互挂；要显式 surface。  
- 不懒：前缀可追溯、侧栏合成目录、optional includes。  
- 管人 = 嵌入同一身份平面 UI；店员独立模型另案。
