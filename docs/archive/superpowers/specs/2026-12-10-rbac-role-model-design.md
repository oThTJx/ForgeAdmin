> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# RBAC 角色模型重构设计（菜单/按钮驱动 + 角色数据范围）

> **Superseded as live guidance.** Accepted via
> [`ADR-028`](../../ADR/028-rbac-role-model.md); D5 tenancy later superseded by
> [`ADR-031`](../../ADR/031-foundational-multi-tenancy.md). Wherever this draft
> says `FORGE_TENANT_MODE=required|off`, read `multi|single`.

- 状态：Accepted via ADR-028（草案正文保留作历史）
- 日期：2026-12-10
- 关联：ADR-002（授权四维与 Session 失效契约）、ADR-021（Module/Bundle/Profile）、ADR-025（运行时边界）
- 影响范围：`forge-kernel`、`forge-auth`、`forge-admin-runtime`、`forge-module-system`、业务模块菜单种子、`apps/forge-admin`（server/web）

## 1. 背景与目标

现状已具备四维授权（资源/动作/记录/字段）、行级 scope、租户 AND、权限快照 + `perm_version` 失效、越权授予拦截，方向正确。主要问题：

1. 菜单（`menu_ids`）与权限码（`permissions`）双轨，角色表单两个互不联动的控件，授权后仍可能不可见。
2. 数据范围靠每个资源手写 `{res}.scope.all|dept` 权限码表达，无角色级选择、无自定义部门集、无 UI。
3. 内置超管角色/用户无保护，可被删除或降权导致全员锁死。
4. API key 代签缺少“签发者覆盖目标”校验，可提权。
5. 角色保存/传播是多段非原子写，存在丢更新。
6. `FORGE_TENANT_MODE=required` 下 `/admin/users|depts` 无租户过滤。
7. 权限目录无元数据，前端硬编码标签；通配只有 `*`。

目标：

- **单一事实源**：菜单/按钮节点（自带权限码）是唯一授权事实源；角色只授权节点。
- **角色级数据范围**：`all / dept / dept_and_sub / self / custom`，删除各模块 scope 权限码。
- **安全不变量**：内置超管不可灭失；API key 不可提权；权限变更原子生效。
- **租户隔离**：用户/部门按租户隔离，角色/菜单为平台全局模板。
- **前缀通配**：支持 `system.*` 分级通配。
- 旧数据无损迁移。

## 2. 非目标

- 不做角色继承/角色组、不做 ABAC/CEL 策略语言、不做按资源的 scope 覆盖。
- 不做前端 403 路由守卫、拒绝审计、role→users 反查索引（用户已明确不纳入本次，作为后续项）。
- 角色/菜单不做租户隔离（平台全局模板）。
- 不做登录日志/会话列表的租户过滤（后续项，本次仅用户/部门）。

## 3. 数据模型

### 3.1 菜单/按钮（`MenuRecord`）

`menu_type` 取值扩展为 `dir | menu | button | link`。

按钮节点规则：

- 必须 `parent_id` 指向一个 `menu`（或 `dir`）节点。
- 必须 `permission` 非空，且该码必须存在于已发布权限目录。
- `dir` 节点不得携带 `permission`（目录只做结构，不参与授权派生）；违反返回 `menu.dir.permission_forbidden`，`ensure_schema` 会清空存量目录码。
- 权限派生只取 `menu` / `link` / `button` 节点的 `permission`。
- 不得带路由字段：`path`、`component_key`、`redirect`、`link_url`、`active_path` 必须为空；`iframe=false`。
- 强制 `visible=false`、`keep_alive=false`、`hide_tab=false`、`fixed_tab=false`、`badge_dot=false`、`badge_text=None`、`query_params={}`。
- 导航树（`menus_tree`）排除 `button`；角色授权树包含全部节点。

校验：`menu_validate::validate_menu` 增加 `button` 分支与上述约束，错误码：

- `menu.button.parent_required`
- `menu.button.parent_invalid`
- `menu.button.permission_required`
- `menu.button.route_forbidden`

`permission` 码唯一性：同一权限码允许出现在多个节点（如 `system.monitor.access` 同时属于工作台与服务器监控），角色派生取并集；CI 覆盖测试只要求“每个已发布码至少有一个节点”。

菜单启停语义：`enabled=false` 只影响导航可见性，**不影响权限派生与 API 校验**（与现状一致：改菜单状态本来就不回收用户权限码）。回收权限必须改角色。

### 3.2 角色（`RoleRecord` v2）

| 字段 | 类型 | 默认 | 说明 |
|---|---|---|---|
| `id` | String | uuid | |
| `name` | String | | 非空，≤64 |
| `remark` | Option<String> | None | ≤200 |
| `menu_ids` | Vec<String> | [] | 菜单 + 按钮节点 id |
| `data_scope` | enum | `self` | `all/dept/dept_and_sub/self/custom` |
| `dept_ids` | Vec<String> | [] | 仅 `custom` 生效；精确匹配，不含下级 |
| `status` | enum | `active` | `active/disabled` |
| `sort` | i32 | 0 | ≥0 |
| `builtin` | bool | false | 服务端只读；内置超管角色 |
| `created_at` | u64 | now | unix 秒 |
| `updated_at` | u64 | now | unix 秒 |

**删除 `RoleRecord.permissions` 字段与 `forge_roles.permissions` 列。** 角色权限由 `menu_ids` 派生。

- 内置角色（`builtin=true`）：
  - 种子创建 `role-admin`；升级迁移时，旧角色若持有 `*` 也置为 `builtin=true`（保持其超管语义，避免升级后隐性降权）。
  - 恒等价于持有 `*`，`menu_ids` 不参与派生。
  - 不可删除、不可停用、不可修改任何字段（含名称/备注/授权）；HTTP 返回 `403 builtin_role_immutable`。
  - 客户端创建/更新时传 `builtin=true` 一律 `403 server_owned_field`。
  - `POST /admin/roles` 请求体携带非空 `id` → `400 client_id_forbidden`（创建只由服务端生成 id）；更新只走 `PUT /admin/roles/{id}`。

### 3.3 用户物化

用户有效权限（保持现有 `UserAccount.permissions` 快照）：

```
permissions(user) = union(
  role.builtin ? ["*"] : [node.permission for node in menus where node.id ∈ role.menu_ids and node.permission.is_some()],
  for role in user.roles where role.status == active
)
```

用户有效数据范围物化为身份 attrs：

- `data_scope`: `all | dept | dept_and_sub | custom | self`
- `data_scope_depts`: 逗号分隔部门 id（仅 custom 可能非空）

多角色合成规则（明确的“最宽优先”全序）：

```
all > dept_and_sub > dept > custom > self
```

- 取持有角色（仅启用）中排名最高者。
- 排名最高为 `custom` 时，`data_scope_depts` 取所有 `custom` 角色的 `dept_ids` 并集。
- 无启用角色 → `self`。

新增受保护 attrs：`data_scope`、`data_scope_depts`（加入 `PROTECTED_ATTR_KEYS`，客户端不可写）。

### 3.4 部门（`DeptRecord`）

新增 `tenant_id: Option<String>`：

- `FORGE_TENANT_MODE=off`：忽略该字段，行为不变。
- `required`：列表/保存/删除按身份 `tenant` 过滤；跨租户目标返回 404；新建由服务端盖章。
- `NULL` 仅存在于 off 模式存量数据；required 模式启动时若无 tenant 部门则告警，不自动创造。

### 3.5 租户过滤状态与全局模板写权限

`SystemState` 新增：

```rust
pub tenant_scoped: bool, // = FORGE_TENANT_MODE=required
```

- 盖章只取当前请求身份 `attrs["tenant"]`，缺失即 `403 tenant_required`（**禁止发明默认租户**）。
- required 模式下，角色与菜单的**写**操作（`/admin/roles` 的 POST/PUT/DELETE、`/admin/menus` 的写、`/admin/permission-tree` 不限制读）要求操作者持有 `*`（平台超管）；租户管理员只能把既有全局角色分配给本租户用户，不能增删改全局模板。违反返回 `403 platform_admin_required`。
- off 模式不施加该限制。

## 4. 授权语义

### 4.1 权限派生与校验

- 角色保存校验：
  1. 所有 `menu_ids` 必须存在；重复去重。
  2. 派生权限集合的每个码必须 ∈ 已发布权限目录。
  3. 每个派生码必须被操作者权限覆盖（`actor_covers`，前缀通配参与覆盖）。
  4. `data_scope=custom` 时 `dept_ids` 非空、全部存在；required 模式下全部属于操作者租户。
  5. 非 `*` 操作者不得授予比自己更宽的数据范围（见 4.3）。
  6. required 模式下操作者必须持有 `*`（见 3.5）。
- 菜单导航授予集合只统计**启用**角色（`status=active`）；停用角色不贡献菜单与权限。
- 用户保存校验（沿用并扩展 `validate_user_mutation`）：
  - 禁止自改角色/状态/租户（现状保留）。
  - 无法授予超出自己的权限（现状保留，改用派生集合）。
  - 不得停用/降级/删除“最后一个活跃超管”。

### 4.2 数据范围 → `RecordScope`

`PermissionPolicy::record_scope` 改为读取身份 attrs，不再有 `{res}.scope.*` 后缀：

| `data_scope` | 资源声明 `dept_field` | 结果 |
|---|---|---|
| `all` | 任意 | `All` |
| `dept` | 是 | `DeptTree(dept_field, [attrs.dept_id])`；缺 `dept_id` → `None` |
| `dept_and_sub` | 是 | `DeptTree(dept_field, attrs.dept_scope 逗号拆分)`；空 → `None` |
| `custom` | 是 | `DeptTree(dept_field, attrs.data_scope_depts 逗号拆分)`；空 → `None` |
| `self` | `owner_field` 声明 | `AttrBound(owner_field, user_id)` |
| 任意上述但资源未声明所需字段 | | `None`（fail-closed） |
| 缺失/未知 | | `None` |

- `dept/dept_and_sub/custom` 只对声明了 `dept_field` 的资源生效；`self` 只对声明了 `owner_field` 的资源生效。
- 现有 `PermissionPolicy::scope_by_dept("dept_id")` 保留为“资源默认 dept 列”配置；`scope_all_suffix`/`scope_dept_suffix` 字段删除。
- 租户 `apply_tenant` 不变，仍 AND 在最终 scope 上；缺 tenant attr → `None`。

### 4.3 数据范围防提权

非 `*` 操作者修改角色时：

- 请求的 `data_scope` 排名不得高于操作者自身 `data_scope`（缺失视为 `self`）。
- `custom` 的 `dept_ids` 必须是操作者可见部门集合的子集：操作者 `all` 不限；否则必须在操作者 `dept_scope` attr 内（无 attr → 只能为空，故禁止 custom）。
- 违反返回 `403 scope_escalation` / `403 dept_out_of_scope`。

### 4.4 前缀通配

`permissions_grant(granted, required)` 语义：

1. `granted` 含 `*` → 允许。
2. `granted` 含 `required`（精确）→ 允许。
3. `granted` 含尾部 `p.*`，且 `required == prefix` 或以 `prefix.` 开头 → 允许。

  其中 `prefix = p`（去掉末尾 `.*`），例如 `system.*` 匹配 `system.user.access`。

- 模式仅允许形如 `a.*`、`a.b.*`（末尾 `.*`，前缀为点分段且不含 `*`）与 `*`；发布目录不包含模式。
- 角色派生不产生模式（整域授权通过勾选整棵子树实现）。
- 模式用于：API key scopes、`actor_covers` 覆盖校验、运维手工授权。
- 前端 `hasPermission` 同步实现同一规则。

### 4.5 动作/字段权限

不变：`AdminResourceSpec` 的 access/action/field 权限码继续由资源声明；它们必须作为按钮/菜单节点出现在目录中（见 6.1），否则 CI 失败。

## 5. 安全不变量（P0）

1. **内置超管不可灭失**：`role-admin` 有 `builtin=true`；持有任一 `builtin` 角色的非删除用户为超管。任何会使用户集合从“≥1 活跃超管”变为“0”的更新/删除返回 `403 last_super_admin`。
2. **禁止自删**：`delete_user` 目标为当前用户 → `403 self_delete`。
3. **内置用户保护**：种子 `admin` 用户（`id == "admin"`）不可删除、不可停用、不可改角色/部门（其 `data_scope` 恒为 `all`），返回 `403 builtin_user_protected`；该限制独立于“最后一个超管”规则。
4. **API key 覆盖**：`issue_key` 的代签（`actor` 指定他人）必须满足：
   - 操作者拥有 `system.apikey.manage`；
   - `actor_covers(操作者权限, 目标账号权限)`（目标为 `*` 则操作者必须 `*`）；
   - 显式 `scopes` 同时满足“目标持有”和“操作者覆盖”（模式按 4.4 覆盖判定）；
   - `inherit_permissions=true` 要求操作者覆盖目标全部权限。
   违反返回 `403 api_key_scope_escalation`。
5. **原子权限变更**：所有影响权限/范围的变更统一走系统模块内部助手：

   ```rust
   pub struct ScopeAttrs {
       pub data_scope: DataScope,
       pub dept_ids: Vec<String>,
   }

   async fn apply_user_authz(
       users: &dyn UserDirectory,
       inv: &dyn SessionInvalidation,
       user_id: &str,
       permissions: Vec<String>,
       scope: ScopeAttrs,
   ) -> Result<()>
   ```

   流程：读取最新账号 → 更新 `permissions`、`perm_version+1`、`attrs.data_scope`、`attrs.data_scope_depts` → **一次** `save` → `revoke_user_sessions`。角色保存、角色启停、角色删除、用户改角色/部门、菜单权限码变更、部门变更统一调用。
6. **角色删除**：不存在 → 404；内置 → 403；其余先按 5 重算并撤销持有者，再删角色。
7. **角色启停**：停用 → 重算持有者（该角色不再贡献权限/范围）；启用 → 重算并恢复。
8. **越权授予**：沿用 `validate_role_grants` / `validate_user_mutation`，不得削弱。
9. **部门删除清理**：删除部门时，从所有角色的 `dept_ids` 移除该 id，并重算持有者（`apply_user_authz`），避免 custom 范围残留失效 id；部门树变更同时沿用既有 `refresh_dept_scopes`。

## 6. 种子、目录与覆盖

### 6.1 按钮种子

- `forge-admin-runtime` 新增 helper：`button_seed(parent_id, permission, title_zh, title_en, sort)`；以及 `action_button_seeds(menu_id, &AdminResourceSpec)`，按资源 actions 生成 CRUD 按钮（create/update/delete/自定义动作），标签取动作 i18n/名称。
- 各模块在自己的菜单种子函数中挂按钮：
  - 页面级 CRUD：`orders`、`crm`、`member`、`mall`、`distribution`、`affiliate`、`case-analysis`、`ai`、`assistant`、`task`、`storage`、`messaging`、`integrations`。
  - 系统：`system.user`、`system.role`、`system.menu`、`system.dept`、`system.dict`、`system.param`、`system.session`、`system.login_log`、`system.monitor`、`system.apikey`、`audit.read`、`admin.saved_views.share`。
- 无页面归属的全局能力：新增一个隐藏 `dir` 节点 `capabilities`（`visible=false`），把 `system.apikey.manage`、`admin.saved_views.share` 作为其下按钮，在角色树底部以“全局能力”分组展示；`audit.read` 挂在既有 `monitor.audit` 菜单下。
- `*` 不是节点，仅内置角色隐含。

### 6.2 覆盖测试

扩展 `crates/modules/forge-module-system/tests/menu_coverage.rs`：

- 已发布权限码（`system_permission_codes` + 全模块贡献，剔除 `*`）== 菜单/按钮节点 `permission` 集合（要求全覆盖，允许重复）。
- 不存在已删除的 scope 权限码（`*.scope.all`、`*.scope.dept`）。
- 每个 `button` 节点满足 3.1 的字段约束。

CI 脚本同步：`scripts/check-admin-frontends.mjs` 校验生成 schema 的 checksum；`scripts/check-standards.ps1` 增加按钮种子/覆盖检查（若列入标准）。

### 6.3 删除 scope 权限码（分类处理）

- 删除由 `PermissionPolicy` 消费的通用数据范围码与元数据：`system.user.scope.*`、`orders.scope.*`、`crm.*.scope.*`，以及 `AdminResourceSpec.scopes` 的 `.scope(...)` 声明（契约字段保留给 Capability，产品资源不再填充）。
- Messaging 的 `messaging.campaign.scope.all|dept` 是**业务受众能力**，不是数据范围：改名为 `messaging.campaign.audience_all|audience_dept`，补按钮节点，行为不变。
- 其余模块如有 `*.scope.*`，先审计用途：通用数据范围删除；业务能力改名后保留。

## 7. HTTP 接口

| 方法 | 路径 | 变化 |
|---|---|---|
| GET | `/admin/roles` | 返回 v2 字段；按 `sort, created_at` 排序；分页 |
| POST | `/admin/roles` | 只创建（携带非空 id → 400）；v2 校验；返回创建行；required 模式下要求操作者持有 `*` |
| PUT | `/admin/roles/{id}` | 严格更新；不存在 404；内置 403；原子传播；required 模式下要求 `*` |
| DELETE | `/admin/roles/{id}` | 404/内置 403；原子传播后删除；required 模式下要求 `*` |
| GET | `/admin/permission-tree` | 新增：`{ data: MenuTreeNodeV2[] }`，含 `button`，带 `permission`、`title/title_i18n`、`enabled`、`sort`；需 `system.role.access` |
| GET | `/admin/permission-codes` | 保留扁平码表（含 `*`，不含模式），供 API key scope 选择与校验 |
| GET/POST/PUT/DELETE | `/admin/users` | required 模式按 tenant 过滤/盖章；自删/最后超管/内置用户保护；错误码 `self_delete`、`last_super_admin`、`tenant_required`、`builtin_user_protected` |
| GET/POST/PUT/DELETE | `/admin/depts` | 新增 `tenant_id`；required 模式过滤/盖章；跨租户 404 |
| POST/PUT | `/admin/menus` | `button` 类型校验 |
| POST | `/admin/security/api-keys` | 4.5 覆盖校验；scopes 支持 `p.*` |

错误统一为 `WebError`（400/403/404/409），403 带稳定 reason code（写入响应 message 前缀，与现有 `WebError::Forbidden(String)` 兼容）。

角色保存请求体（v2）：

```json
{
  "name": "运营",
  "remark": "订单与 CRM",
  "status": "active",
  "sort": 10,
  "data_scope": "dept_and_sub",
  "dept_ids": [],
  "menu_ids": ["business", "biz.orders", "biz.orders.create", "biz.orders.update", "biz.orders.delete"]
}
```

## 8. 前端

### 8.1 角色页

- `RESOURCE_OVERRIDES["system.roles"]` 改为：`name/remark/status/sort/data_scope/dept_ids/menu_ids`；移除 `permissions`。
- 新增编辑器类型：
  - `dataScope`：下拉 + 条件渲染部门树多选（`custom` 时）；部门树数据按租户过滤。
  - `permissionTree`（替换 `menuTree` 与 `permissionCodes`）：`/admin/permission-tree` 数据，三态级联、搜索、整域全选、按钮节点显示权限码徽标；内置角色整块只读。
- 列表列：名称、状态（badge）、数据范围（本地化标签）、授权节点数、排序、备注。
- 提交体：`menu_ids` 只保留叶子与显式勾选节点（含按钮）；`dept_ids` 仅 custom 传。

### 8.2 菜单页（`MenusPage`）

- 类型选项 `dir/menu/button/link`；选择 `button` 时隐藏路由字段，显示权限码选择器（来自扁平码表）与父菜单选择。
- 管理树展示按钮节点（权限码徽标）；导航树/标签页排除按钮。

### 8.3 用户页

- 角色下拉：停用角色置灰并标注；内置超管用户行禁用“删除/停用/改角色”并提示原因。
- 部门下拉：required 模式下只出现本租户部门。

### 8.4 权限标签

- 角色编辑器与 API key scope 选择器改用 `/admin/permission-tree` + `/admin/permission-codes`。
- `admin/shell/permissions.ts` 的 `RESOURCE_LABEL_KEYS` 降级为孤儿码兜底，新增模块无需再手改前端。

### 8.5 检查工具

- `hasPermission` 支持 `p.*`（与后端一致）。
- 生成 schema：运行 `pnpm generate:admin-spec`，`check-admin-frontends.mjs` 校验 checksum。

## 9. 迁移

启动时在 `PgCatalog::ensure_schema` 之后执行 `migrate_rbac_v2`（幂等）：

1. DDL：
   - `forge_roles` 增列 `status TEXT NOT NULL DEFAULT 'active'`、`sort INT NOT NULL DEFAULT 0`、`data_scope TEXT NOT NULL DEFAULT 'self'`、`dept_ids JSONB NOT NULL DEFAULT '[]'`、`builtin BOOLEAN NOT NULL DEFAULT FALSE`、`created_at BIGINT NOT NULL DEFAULT 0`、`updated_at BIGINT NOT NULL DEFAULT 0`。
   - `forge_depts` 增列 `tenant_id TEXT` + 索引 `forge_depts_tenant_idx`。
2. 菜单种子同步（含按钮）由现有 `sync_menu_seeds` 执行；必须在步骤 3 之前完成，保证节点存在。
3. 若 `forge_roles.permissions` 列仍存在：
   - 依据权限码映射到节点：对每个 role，把 `permissions` 每个码对应节点的 id 并入 `menu_ids`。
   - 推断 `data_scope`：含 `*` → `all`；含任一 `*.scope.dept` → `dept_and_sub`（沿用原 dept_scope 子树语义）；否则 `self`。
   - `role-admin` 与任何持有 `*` 的旧角色置 `builtin=true`、`data_scope='all'`（旧 `*` 角色把 `menu_ids` 填满全部节点）。
   - 完成后 `ALTER TABLE forge_roles DROP COLUMN permissions`。
4. 用户回填：对每个用户重算 permissions + `data_scope`/`data_scope_depts`；仅在结果变化时 `save + perm_version+1 + revoke_user_sessions`（首次升级会撤销一次会话）。`tenant` 不猜测：required 模式下缺 `tenant` 的存量用户保持不可见，需运营补录。
5. 种子补缺：
   - `role-admin` 若缺失则重建为 `builtin=true`、`data_scope=all`。
   - `admin` 用户 attrs 确保 `data_scope=all`、`data_scope_depts` 空。
   - 租户样例用户创建独立 `root-tenant-b` 部门（`tenant_id=tenant-b`），不再复用 shared root。
6. `root` 部门 `tenant_id='default'`（off 模式忽略）。

回滚：迁移只增列并最终删旧列；升级前备份 `forge_roles`。若需回滚，使用备份恢复（旧二进制不识别新列，但新列有默认值，兼容读取旧列缺失会失败，故必须整库回滚）。

## 10. 测试

### Rust

- `forge-kernel`：`permissions_grant` 精确/`*`/`p.*` 边界（`sys` 不匹配 `system.*`；`system` 不匹配 `system.*`；`system.user` 被 `system.*` 匹配）。
- `forge-auth`：`set_permissions`/撤销语义（单次写、版本递增、撤销）；API key 代签覆盖（含 `*`、模式）。
- `forge-admin-runtime`：`record_scope` 对五种 `data_scope` 的映射、缺字段 fail-closed、租户 AND；多角色合成（素材在 system 侧）。
- `forge-module-system`：
  - 角色派生（含内置、停用角色、按钮节点）。
  - 数据范围合成与 attrs 物化；custom 并集。
  - 内置超管保护矩阵（自删、删最后超管、停用最后超管、降级最后超管、删内置角色、改内置角色）。
  - API key 提权拒绝。
  - 租户用户/部门过滤与盖章；跨租户 404；required 模式下租户管理员写角色/菜单被拒（`platform_admin_required`）。
  - 菜单覆盖测试（6.2）；按钮校验错误码。
  - 迁移：旧 `permissions` → `menu_ids`、scope 推断、删列。
- 现有 `security_surface.rs`、`user_lifecycle.rs` 更新以匹配新模型。

### 前端

- 权限树：三态级联、整域选择、搜索、按钮徽标。
- 数据范围表单：custom 条件渲染、部门树数据源。
- 内置角色只读；超管用户受保护操作禁用。
- `hasPermission` 模式匹配。

### 验证命令

```powershell
cargo test -p forge-kernel -p forge-auth -p forge-admin-runtime -p forge-module-system
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
pnpm --filter forge-admin-web test
```

手工验收：`admin` 登录 → 建角色（勾菜单+按钮+数据范围）→ 分配用户 → 该用户登录验证导航/接口/列表范围 → 停用角色验证即时失效 → 尝试删除/停用最后一个超管被拒。

## 11. 文档

- 新增 `docs/ADR/028-rbac-role-model.md`（决策：菜单/按钮事实源、角色数据范围、内置超管、前缀通配、租户口径）。
- 更新 `docs/USER-GUIDE.md`（角色/数据范围操作）、`docs/PLATFORM-CONTRACTS.md`（授权事实源与 scope 语义）、`docs/STANDARDS.md`（按钮种子与覆盖测试要求）、`docs/MODULE-AUTHORING.md`（如何声明按钮）。
- 重新生成 `apps/forge-admin/web/src/spec/admin-schema.json` 与 `generated.ts`。

## 12. 决策记录

| # | 决策 | 理由 |
|---|---|---|
| D1 | 菜单/按钮节点为权限唯一事实源，删除 `RoleRecord.permissions` | 消除双轨漂移；贴近 RuoYi/Keycloak |
| D2 | 角色级数据范围枚举，删除 `{res}.scope.*` 权限码 | 数据范围是角色属性，不是能力；避免每模块手写 |
| D3 | 多角色范围“最宽优先”全序：all > dept_and_sub > dept > custom > self | 单一 enum 可物化、可解释；custom 视为比结构范围更窄、比 self 宽 |
| D4 | 范围物化到身份 attrs，认证热路径零额外查询 | 与既有 dept_scope/tenant 模式一致 |
| D5 | 内置超管由 `builtin` 角色判定，最后一个不可灭失 | 防止锁死，主流后台共识 |
| D6 | API key 代签双向覆盖校验 | 修复提权 |
| D7 | 角色/菜单为平台全局模板，用户/部门按租户隔离 | 用户已确认口径，兼顾 SaaS 与改动量 |
| D8 | 前缀通配仅 `p.*`，角色 UI 用整树勾选实现同等表达 | 简单可验证，避免模式爆炸 |
| D9 | 菜单启停不影响权限派生 | 与现有语义一致，避免大规模重算 |
| D10 | 迁移幂等、按差异写回、不引入迁移标记表 | 简单、可重复执行 |

## 13. 风险

- **升级首启动撤销会话**：用户回填首次全部变化会撤销会话，需在发布说明中告知。
- **旧角色授权语义变化**：无 `*` 且无 scope 码的角色迁移后为 `self`（与旧默认 owner-only 一致）；有 `scope.dept` 的映射为 `dept_and_sub`（保持旧子树语义）。
- **按钮种子工作量大**：跨模块改动集中但机械；覆盖测试兜底。
- **custom 多角色并集的口径**：按 D3 取最高范围；若业务需要“范围 OR 组合”，后续引入 `RecordScope::Any`。
- **传播非事务**：角色保存与持有者重算分属角色表与用户表，无法共享单事务；传播中途失败会留下“角色已更新、部分持有者未同步”的窗口。缓解：传播按用户幂等（`apply_user_authz` 仅差异写），失败可重试；启动回填会纠正。管理端应在失败时提示重试。
