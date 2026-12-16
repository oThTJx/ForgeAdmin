# 超管运维控制台导航设计

**Status:** Superseded by [2026-12-16 product scope and domains](./2026-12-16-product-scope-and-domains-design.md)  

**Date:** 2026-12-15  
**Owner:** Admin runtime / system authz  
**Amends:** [ADR-030](../../ADR/030-module-kind-and-app-scope.md) §4（应用作用域对超管的适用边界）  
**Depends on:** 平铺菜单（[2026-12-15-app-menu-flat-nav](./2026-12-15-app-menu-flat-nav-design.md)）；`is_platform_admin` / builtin 角色判定不变  
**Non-goal relative to ADR-030:** 不推翻普通用户的应用绑定与分应用侧栏；只把超管从「又一个多应用用户」改成「运维控制台主体」。

## 1. 问题

平铺导航后，侧栏按会话 `app_key` 过滤。超管隐式持有全部已启用应用，但仍必须：

1. 登录选应用（或多应用时进选择页）；
2. 绑在「平台管理」时看不到商城 / CMS / CRM 等菜单；
3. 点外应用路由会 `app_scope_denied`。

这对业务账号合理，对部署超管不合理：超管的工作是跨应用运维，不是「扮演某个业务应用的用户」。

## 2. 目标与非目标

### 2.1 目标

1. `is_platform_admin` 登录后默认进入平台应用会话，**不强制**应用选择页（仍可事后切换）。
2. 超管侧栏返回其角色可见的**全部**菜单定义（不再 `filter_menus_by_app`）。
3. 超管访问任意已挂载 Admin 路由时，**跳过** `app_scope` 绑定校验；权限码 / RBAC 仍生效。
4. 普通用户行为不变：单应用直绑；多应用仍选应用 + 分应用侧栏；路由仍校验 `app_key`。
5. 文档明确：ADR-030 的应用外层门闩对超管改为「授权全集 + 控制台导航」，对普通用户保持原语义。

### 2.2 非目标

1. 不引入「合集侧栏 + 点击时静默切 app」的会话抖动方案。
2. 不改变 ModuleKind / ApplicationSurface / 平铺菜单归属推导。
3. 不把「平台应用」菜单种子改成包含业务模块；过滤豁免在**查询路径**完成。
4. 不新增超级权限码；继续用现有 `is_platform_admin`（builtin / 平台管理员判定）。
5. 不改变 Global 租户会话（平台控制台、无业务 `app_key`）的既有规则。

## 3. 角色矩阵（权威）

| 角色 | 登录绑定 | 侧栏 | Admin 路由 `app_scope` |
|---|---|---|---|
| 超管 / `is_platform_admin` | 默认 `forge.app.platform`；`selection_required = false`（多应用时也不进选择页） | 全量菜单 ∩ 角色 `menu_ids` / wildcard | **放行**（无绑定或绑其它应用也不因 scope 拒绝） |
| 普通 · 单应用授权 | 直绑该应用 | 仅该 `app_key` | 校验绑定 == 路由应用 |
| 普通 · 多应用授权 | 选择页 / 切换器 | 仅当前绑定应用 | 校验 |
| 普通 · `multi_app=false` 且多个业务授权 | 仍失败 `multi_app_disabled_multiple_grants` | — | — |

说明：

- 「超管默认绑平台」是为了有稳定的 `home_path`（`/dashboard`）与会话字段非空；不是为了再用平台键过滤菜单。
- 超管仍可调用 `POST /admin/session/app` 切换绑定（例如想以业务身份自测）；切换**不**重新打开「必须选择」门闸，侧栏在超管身份下始终全量。
- 超管 `POST /admin/session/tenant` 切到具体租户时**重绑** `forge.app.platform`（`app_selection_required = false`）；切到 Global 仍清空 `app_key`。普通用户租户切换后仍清空应用并要求重选。

## 4. 行为细则

### 4.1 登录绑定（`resolve_login_app_binding`）

在现有 grant 解析之后、`multi_app` 分支之前（或之内优先）：

```text
if is_platform_admin(user):
  app_key = Some(PLATFORM_APP_KEY)   # 必须在 catalog
  applications = all granted summaries（catalog 顺序，便于切换器展示）
  selection_required = false
  return
# else: keep existing multi_app / single-business rules
```

MFA 完成后的 `bind_app_after_mfa` 走同一函数，自动获得默认平台绑定。

前端：`app_selection_required == false` 时即使 `applications.length > 1` 也**不得**再强制跳转 `/select-app`（修正当前 `auth-provider` 里 `applications.length > 1` 的过宽条件）。落地路径必须按登录响应的绑定 `app_key` 在 `applications` 里解析 `home_path`，**禁止**用 `applications[0]`（catalog 按 `sort` 排序，平台应用常排在业务应用之后，取首项会误进商城等）。

### 4.2 菜单树（`menus_tree`）

```text
all = list_menus()
if !is_platform_admin_actor(user):
  all = filter_menus_by_app(all, bound_app_key, catalog)
tree = authorized_menu_tree(permissions, granted_menu_ids, wildcard, all)
```

超管仍受角色菜单授予与 builtin wildcard 约束；只去掉应用维过滤。

`?app=` 显式请求：普通用户规则不变；超管可忽略应用过滤（或仍允许用 `?app=` 做调试窄化——**本设计选择：超管忽略 `?app=` 过滤，始终全量**，避免两个「半全量」模式）。

### 4.3 路由 `app_scope_layer`

在已取得 `CurrentUser` 后：

```text
if is_platform_admin(&user.user):  // same predicate as grants
  return next.run(request)
# else: existing None / bound==app_key / denied
```

未绑定普通用户仍 `app_selection_required`。超管即使用户会话 `app_key` 为 `None`（边界情况）也不因 scope 挡路由；登录路径应尽量保证超管有平台绑定。

### 4.4 菜单管理写路径

`validate_menu_app_domain` **保持**：超管也不能把菜单挂到退役 `forge.app.*` 根或跨应用父级。全量侧栏不等于取消同域写入约束。

## 5. 文档与升级

- 修订 ADR-030 §4：增加「Platform operator exception」——超管导航与路由 scope 豁免；普通用户不变。
- `UPGRADING.md` 短注：升级后超管登录不再进选择页；侧栏可见全部已授权菜单；无需数据迁移。
- 平铺菜单 design 不改归属模型；本 spec 只改**谁在读路径上跳过过滤**。

## 6. 测试

1. 超管 + 多应用 catalog：`resolve_login_app_binding` → `app_key = platform`，`selection_required = false`。
2. 超管 `menus_tree`：含 mall/cms 等他应用种子（在角色 wildcard 或授予下）。
3. 超管绑定 platform 时请求 mall 前缀 Admin API：不再 `app_scope_denied`；无权限码仍 403。
4. 普通用户多应用：仍 `selection_required`；侧栏仍过滤；跨应用路由仍 denied。
5. 前端：登录响应 `app_selection_required=false` 且多个 applications 时直达 `home_path`，不进 `/select-app`。

## 7. 决策摘要

采用 **方案 A：超管 = 运维控制台**。  
普通多应用用户继续选应用 + 分应用侧栏。  
不采用静默切 app，不把业务菜单种子并进平台 owner。
