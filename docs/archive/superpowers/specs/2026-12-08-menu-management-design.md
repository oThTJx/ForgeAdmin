> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Spec: 菜单管理重构（契约 / 授权 / 运行时 / 管理页）

**Status:** Revised after review（2026-12-08）
**Track:** Admin platform（Rust runtime + Admin web）
**Owner:** Platform（`forge-module-system`）+ Admin UI（`apps/forge-admin/web`）
**Benchmarks:** FastAPIAdmin 的菜单管理交互、Soybean Admin 的路由 meta 语义、Ant Design ProLayout
**Inputs:** `MenuRecord` / `forge_menus` / `menusResource` / `MenuProvider` / `TabProvider`；ADR-021/022/025；`docs/STANDARDS.md`

## 0. Cutover rules

- **唯一菜单契约**：后端以 `MenuRecord` 为持久化事实源；树接口使用由 `MenuRecord` 派生的 `MenuTreeNode`；前端使用严格 checked-in 契约类型并由 conformance 测试防止漂移，不再维护 `MenuRow` 副本。
- **不留兼容层**：不做分页兼容、不保留 `/admin/menus/all`、不保留 `iconKeyFor`、不做 v1/v2 双读缓存、不保留旧 `button` 过滤、不为旧 payload 提供默认分支。
- **不留旧类型**：运行时不识别 `button`。迁移后只允许 `dir | menu | link`。
- **不留补丁列**：不增加 `presentation_seeded` 等状态列。管理员接管只使用 `admin_edited`。
- **不留旧隐藏逻辑**：删除 `SIDEBAR_HIDDEN_KEYS` 等硬编码隐藏规则；需要隐藏的种子显式写入 `visible=false`。
- **不留补丁写路径**：`MenuSeed` 已包含全部公开菜单字段，删除 `backfill_menu_i18n` 和任何 seeder 二次补列循环。
- **冻结 `SCHEMA_SQL`**：host migration 1 的 SQL 与校验和保持不变；新列只进入 additive migration 和 `ensure_schema` 的追加常量。
- **管理页单一实现**：菜单管理使用专用树表页面。删除 `menusResource`、`RESOURCE_BEHAVIORS["system.menus"]` 和仅服务通用 CRUD 弹窗的菜单 overrides。

## 1. Objective

把菜单从“薄导航数据 + 通用 CRUD 弹窗”升级为统一驱动导航、路由解析、页签和授权的系统：

1. Rust 侧拥有严格菜单契约、字段范围校验、授权树、原子排序/删除、迁移和种子生命周期。
2. React shell 严格消费菜单字段：图标、外链、iframe、redirect、active_path、隐藏路由、keep-alive、固定/隐藏页签、角标、路由参数。
3. 管理页是树表 + 宽抽屉：按类型显示字段、Iconify 图标选择器、同级拖拽、行内启用/显示开关。
4. 角色勾选 `menu_ids` 后真实参与可见性，权限与菜单 ID 的交集 fail-closed。

## 2. Decisions

| # | 问题 | 选择 |
|---|------|------|
| Q1 | 字段是否驱动运行时 | 所有公开字段必须有运行时、授权或管理端行为 |
| Q2 | 菜单类型与授权 | 仅 `dir / menu / link`；删除 `button`；`menu_ids ∩ permission`；`*` 看全部 |
| Q3 | 参考字段口径 | React 原生：无路由名称、无终端、无 `.vue`；页面由 `component_key` 注册表解析 |
| Q4 | 模块自带菜单 | 管理员可编辑，不可删除；管理员保存后 `admin_edited=true`，种子不再覆盖该行 |
| Q5 | 页面形态 | 树表 + 宽抽屉；同级拖拽排序；行内状态开关 |
| Q6 | 图标方案 | Iconify 离线集合 `ri` + `lucide`；图标 ID 必须有自动校验 |
| Q7 | 列表 API | 仅 `GET /admin/menus` 全量、无分页 |
| Q8 | 升级策略 | migration 只转换结构；角色 `menu_ids` 回填在菜单 seeder v9 完成后执行一次 |
| Q9 | 契约分层 | `MenuRecord` / `MenuTreeNode` / `MenuWrite` / 前端运行时投影；不复制持久化模型 |
| Q10 | 双实现 | 专用菜单管理页是唯一编辑实现；角色树只复用模型和树投影，不再维护菜单 CRUD overrides |

## 3. Non-goals

- 移动端 shell、终端字段、PC/移动分流。
- Vue 路由名称、`.vue` 文件路径、Soybean/FastAPIAdmin 的按钮权限节点。
- 动态路径参数菜单项；菜单 path 只允许稳定静态路径。
- 动态角标计数；只支持静态红点或文字角标。
- 菜单版本历史、回收站、恢复默认、恢复种子。
- 跨父级拖拽；层级通过“父级”字段调整。
- 菜单列表分页、双端点别名、旧类型过滤器、旧缓存双读。
- 通用 CRUD 与专用菜单表单并行维护。

## 4. Current state（证据）

- 模型：`crates/modules/forge-module-system/src/catalog.rs` 的 `MenuRecord` 目前只有 11 个字段。
- 表：`crates/modules/forge-module-system/src/pg_catalog.rs` 的 `forge_menus` DDL 冻在 migration 1。
- 管理页：`apps/forge-admin/web/src/pages/menus.tsx` 仍使用通用 `CrudModalPage`。
- 双树实现：`admin/shell/menus.ts` 与 `admin/menu/tree.ts` 各自维护 flatten 逻辑。
- 授权树：`routes/system.rs` 的 `menus_tree` 当前只检查 `visible` 和 permission，不检查角色 `menu_ids`。
- 种子：`upsert_menu_seed` 只比较 `owner_id`，没有 `admin_edited`；`MenusSeeder` 还执行 i18n 补写。
- 缓存：`shell/menu-cache.ts` 当前键为 `forge_menu_tree:<user>`，直接升级会让旧 payload 进入新运行时。
- 旧逻辑：`iconKeyFor`、`SIDEBAR_HIDDEN_KEYS`、`button` 分支均需删除。

## 5. Data model

### 5.1 `forge_menus` columns

基线列：

`id`、`parent_id`、`title`、`title_i18n`、`path`、`component_key`、`permission`、`menu_type`、`sort`、`visible`、`owner_id`

新增列：

| 列 | 类型 | 默认 | 语义 |
|---|---|---|---|
| `icon` | TEXT NULL | NULL | Iconify ID，例如 `ri:settings-2-line` |
| `enabled` | BOOLEAN NOT NULL | TRUE | false 时不下发、不可达、刷新后裁掉页签（含 fixed） |
| `redirect` | TEXT NULL | NULL | 仅 menu；必须指向已启用且可路由的菜单 path |
| `active_path` | TEXT NULL | NULL | 仅 menu 或 iframe link；用于高亮其他菜单 |
| `link_url` | TEXT NULL | NULL | 仅 link；合法 `http/https` URL |
| `iframe` | BOOLEAN NOT NULL | FALSE | true 时 link 在页签内嵌入，false 时新窗口打开 |
| `keep_alive` | BOOLEAN NOT NULL | TRUE | false 时切走即卸载 |
| `fixed_tab` | BOOLEAN NOT NULL | FALSE | 常驻且不可关闭；仍受 `enabled` 裁剪 |
| `hide_tab` | BOOLEAN NOT NULL | FALSE | 可访问但不进标签条 |
| `always_show` | BOOLEAN NOT NULL | TRUE | 仅 dir；单可见子项时是否保留目录层 |
| `badge_dot` | BOOLEAN NOT NULL | FALSE | 红点 |
| `badge_text` | TEXT NULL | NULL | 文字角标，优先于红点 |
| `query_params` | JSONB NOT NULL | `{}` | 字符串键值；追加到 path 或 link_url |
| `description` | TEXT NULL | NULL | 管理说明，不参与授权 |
| `admin_edited` | BOOLEAN NOT NULL | FALSE | 内部列；管理员保存后种子不覆盖 |

索引与约束：

- 启用且有 path 的行必须 path 唯一：部分唯一索引 `WHERE enabled AND path IS NOT NULL`。
- `menu_type` 只允许 `dir | menu | link`。
- `parent_id <> id`。
- path 是全局导航标识，不再使用 route name。

### 5.2 Field semantics

- `enabled=false`：授权树不返回；导航不可达；刷新后页签裁剪并回到当前首页。
- `visible=false`：仍在树和 flat 路由中，可由 URL 直达；侧栏和命令面板不显示。
- `dir`：不得携带 `path`、`component_key`、`redirect`、`link_url`、`query_params`、`iframe`、页签字段；可有子节点。
- `menu`：必须有静态 path；`component_key` 与 `redirect` 至少一个；不得携带 link 字段。
- `link`：必须有合法 link_url；非 iframe link 不得携带 path；iframe link 必须有 path；不得携带 component/redirect。
- `active_path`：仅 menu 和 iframe link；目标必须存在且 enabled。
- `keep_alive` / `fixed_tab` / `hide_tab`：仅 menu 和 iframe link。
- `always_show`：仅 dir。
- `fixed_tab=true` 与 `hide_tab=true` 不得同时出现。
- `badge_text` 优先于 `badge_dot`。
- `title_i18n` 当前 UI 编辑 `zh-CN` 与 `en-US`；保存时保留已有的其他 locale，不清空 map。
- `description` 只在管理端使用，不进入运行时导航投影。

### 5.3 Path canonicalization

所有写入和迁移共享同一路径规则：

- 必须以单个 `/` 开头，不能以 `//` 开头。
- 禁止空白、反斜杠、`?`、`#`、`:`。
- 禁止尾斜杠；菜单 path 不允许根路径 `/`。
- redirect、active_path 使用相同规则。
- 比较和去重使用规范化后的字符串，不做运行时启发式修补。

### 5.4 Rust contracts

持久化契约：

```rust
pub struct MenuRecord {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub menu_type: String,
    pub path: Option<String>,
    pub component_key: Option<String>,
    pub permission: Option<String>,
    pub icon: Option<String>,
    pub redirect: Option<String>,
    pub active_path: Option<String>,
    pub link_url: Option<String>,
    pub iframe: bool,
    pub enabled: bool,
    pub visible: bool,
    pub keep_alive: bool,
    pub fixed_tab: bool,
    pub hide_tab: bool,
    pub always_show: bool,
    pub badge_dot: bool,
    pub badge_text: Option<String>,
    pub query_params: BTreeMap<String, String>,
    pub description: Option<String>,
    pub sort: i32,
    pub owner_id: Option<String>,
    #[serde(skip)]
    pub admin_edited: bool,
}
```

写请求边界：

```rust
pub struct MenuWrite {
    pub parent_id: Option<String>,
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub menu_type: String,
    pub path: Option<String>,
    pub component_key: Option<String>,
    pub permission: Option<String>,
    pub icon: Option<String>,
    pub redirect: Option<String>,
    pub active_path: Option<String>,
    pub link_url: Option<String>,
    pub iframe: bool,
    pub enabled: bool,
    pub visible: bool,
    pub keep_alive: bool,
    pub fixed_tab: bool,
    pub hide_tab: bool,
    pub always_show: bool,
    pub badge_dot: bool,
    pub badge_text: Option<String>,
    pub query_params: BTreeMap<String, String>,
    pub description: Option<String>,
    pub sort: i32,
}
```

`MenuWrite` 不包含 `id`、`owner_id`、`admin_edited`。更新路由的 Path 参数决定 id；创建由服务端生成 id；owner/admin_edited 由服务端维护。

树输出：

```rust
pub struct MenuTreeNode {
    #[serde(flatten)]
    pub menu: MenuRecord,
    pub children: Vec<MenuTreeNode>,
}
```

不得手写 `json!` 逐字段复制树节点，避免新增字段时树 API 与 `MenuRecord` 漂移。

## 6. Authorization

`GET /admin/menus/tree`：

1. 从当前会话取得 permissions，从用户 extra 取得 role_ids。
2. 读取角色并取当前用户角色 `menu_ids` 的并集。
3. `wildcard = permissions_grant(permissions, "*")`。
4. 对每个 `enabled=true` 菜单：
   - `permission_ok = permission 为空 || permissions_grant(permission)`；
   - `menu_ok = wildcard || granted_ids.contains(id)`；
   - 两者同时满足才进入候选。
5. 对每个候选验证完整祖先链：
   - 每个祖先必须存在、`enabled=true` 且 `menu_type=dir`；
   - 任一祖先不满足时，该候选及其子树不可达；
   - 不能因“祖先缺失”而把节点提升为根。
6. 返回 enabled 树，包含 `visible=false`；兄弟按 `(sort, id)`。
7. 对循环数据 fail-closed：循环链上的节点不返回。

语义：

- 无 `*` 且无勾选菜单 → 空菜单。
- `*` 不要求 `menu_ids`。
- 隐藏菜单也必须勾选。
- 祖先只做结构校验，不重复套 `menu_ids ∩ permission`；目录自身 permission 不满足时，只要其下有已授权子项，目录仍作为结构节点保留。

## 7. Persistence and transactions

### 7.1 CatalogStore

新增或收紧：

```rust
fn reorder_menus(&self, parent_id: Option<String>, ordered_ids: Vec<String>) -> CatalogFuture<'_, ()>;

fn grant_all_enabled_menus_to_empty_non_wildcard_roles(&self) -> CatalogFuture<'_, u64>;

fn sync_menu_seeds(
    &self,
    active_owner_ids: &[String],
    seeds: Vec<MenuRecord>,
) -> CatalogFuture<'_, MenuSeedSyncReport>;
```

```rust
pub struct MenuSeedSyncReport {
    pub upserted: u64,
    pub deleted: u64,
    pub role_links_removed: u64,
}
```

约束：

- `save_menu` 写入 `admin_edited=true`，保留已有 `owner_id`。
- `delete_menu` 在单一事务中删除菜单并清理所有角色 `menu_ids`。
- `reorder_menus` 在单一事务内校验 sibling 全集、parent 匹配和行数命中。
- `sync_menu_seeds` 在单一事务内：
  1. upsert 当前 seeds；
  2. 删除同一 owner 中已不在 seed 集合的行；
  3. 删除 owner 不在 active owner 集合中的旧模块菜单；
  4. 清理被删除菜单在角色中的 `menu_ids`。
- 管理员创建的行 `owner_id=NULL`，不参与种子对账。
- `admin_edited` 只阻止同 id seed 覆盖；模块移除菜单时，种子生命周期仍可删除该行。

### 7.2 Validation

`menu_validate.rs` 返回 `Result<(), MenuValidationError>`，由 HTTP 层映射为 400。规则至少包括：

| 规则 | 错误码 |
|---|---|
| 类型仅 dir/menu/link | `menu.type.invalid` |
| title 非空且 ≤64 | `menu.title.required` / `menu.title.too_long` |
| sort ≥ 0 | `menu.sort.invalid` |
| parent 存在且为 dir | `menu.parent.not_found` / `menu.parent.not_directory` |
| 不得自环或移动到后代下 | `menu.parent.cycle` |
| 有子节点必须保持 dir | `menu.type.has_children` |
| path canonical、≤128、enabled 唯一 | `menu.path.invalid` / `menu.path.too_long` / `menu.path.duplicate` |
| dir 字段范围 | `menu.dir.invalid_field` |
| menu 必需字段与字段范围 | `menu.menu.required_path` / `menu.menu.target_required` / `menu.menu.invalid_field` |
| link URL 使用 URL parser 验证 http/https | `menu.link.invalid_url` |
| iframe link 必需 path | `menu.link.path_required` |
| redirect 目标存在、enabled、可路由且非自身 | `menu.redirect.invalid_target` / `menu.redirect.cycle` |
| active_path 目标存在且 enabled | `menu.active_path.invalid_target` |
| query_params ≤16；key 与 value 长度合法 | `menu.query.invalid` |
| badge_text ≤16；description ≤200 | `menu.text.too_long` |
| fixed_tab 与 hide_tab 不共存 | `menu.tab.conflict` |
| 删除时有子节点或 owner 非空 | `menu.delete.has_children` / `menu.delete.owned` |

`component_key` 在管理 UI 中必须从 `shellManifest.componentKeys` 选择。服务端保存非空值，运行时对未知 key fail-closed 不渲染；内置 seed 的 key 由 `check-admin-frontends` 持续校验。

## 8. HTTP API

| 方法 | 路径 | 权限 | 说明 |
|---|---|---|---|
| GET | `/admin/menus/tree` | 登录 | 授权导航树 |
| GET | `/admin/menus` | `system.menu.access` 或 `system.role.access` | 全量管理行，无分页 |
| POST | `/admin/menus` | `system.menu.update` | 创建 |
| PUT | `/admin/menus/{id}` | `system.menu.update` | 全量更新 |
| DELETE | `/admin/menus/{id}` | `system.menu.delete` | 删除并清理角色引用 |
| PUT | `/admin/menus/reorder` | `system.menu.update` | 同级排序 |

- 删除 `GET /admin/menus/all`。
- 创建、更新、删除、排序全部进入审计。
- OpenAPI 与实际 handler 权限一致。
- 列表返回 `MenuRecord[]`；树返回 `MenuTreeNode[]`；`admin_edited` 永不序列化。

## 9. Migration and seeds

### 9.1 Migration 19

保持 `SCHEMA_SQL` 不变，新增 `MENU_PRESENTATION_SQL`：

1. 添加 5.1 中的所有列。
2. 将带 path+component 的历史 `button` 转为 `menu`。
3. 删除其余 `button` 及其后代；清理角色引用。
4. 对现有 dir 行清理不允许的 path/component/link/iframe/query 字段。
5. 在建立唯一索引前检测 enabled path 重复、父级断链、非 dir 祖先、环和非法类型；发现不可确定的数据冲突时让 migration 失败，不做静默猜测。
6. 建立 enabled path 部分唯一索引、menu_type CHECK、parent 非自环 CHECK。
7. **不在此 migration 回填角色 `menu_ids`**。

`PgCatalog::ensure_schema` 在 `SCHEMA_SQL` 后执行同一常量。

### 9.2 Seeder v9

- `MenuSeed` 扩展为完整公开字段并有 `Default`。
- 所有 host/module 菜单种子补齐 icon 和默认字段。
- `MenusSeeder` 把 active owner IDs 和全部 menu seeds 传给 `sync_menu_seeds`。
- 删除 `backfill_menu_i18n` 调用和方法。
- seeder v9 在 sync 完成后执行一次
  `grant_all_enabled_menus_to_empty_non_wildcard_roles()`；
  依赖 seed history 保证只执行一次，不使用新增状态列。
- wildcard 角色不写入 menu_ids。
- `admin_edited` 阻止同一 id 的 seed 字段覆盖，但不阻止 owner 生命周期删除；模块不再声明某菜单时，该菜单和角色引用仍会被清理。
- 全部 seed icon 必须存在于离线 Iconify 集合。
- 首次 v9 会刷新所有未接管模块行；`UPGRADING.md` 明确说明这一一次性行为。

## 10. React contracts

### 10.1 Single model

前端菜单契约放在 `apps/forge-admin/web/src/admin/menu/`：

- `model.ts`：严格 `MenuNode` / `MenuTreeNode` / `MenuWrite` 与管理树纯函数。
- `runtime.ts`：`fetchMenuTree`、`flattenMenus`、`toNavTree`、`findHomePath`、`menuTrail`、`appendQuery`。
- 删除 `admin/menu/tree.ts` 与 `admin/shell/menus.ts` 的重复实现，由 `@/admin` 统一导出。

要求：

- `MenuNode` 字段与树 API 完全一致，不用 `string` 兜底枚举。
- `admin_edited` 不进入前端类型。
- 不提供旧 payload 默认值或 `button` 分支。
- 角色编辑器、菜单管理页和运行时投影共享同一模型与树构建函数。

### 10.2 Cache

- 键改为 `forge_menu_tree:v2:<userId>`。
- 启动时删除旧的 `forge_menu_tree:<userId>` 和任何 v1 键。
- 只读取 v2；JSON 不是数组或关键字段不合法时直接丢弃。
- 菜单请求失败时保留内存中的上一棵 v2 树，不回退到旧结构。

### 10.3 Icons

- 依赖 `@iconify/react`、`@iconify-json/ri`、`@iconify-json/lucide`。
- 动态导入必须使用命名导出 `{ icons }`。
- `addCollection` 直接接收 `IconifyJSON`。
- 枚举图标使用 `listIcons(undefined, prefix)`。
- `MenuIcon` 对未知集合或未知图标显示确定的类型兜底。
- 脚本校验所有 seed icon、运行时 fallback icon 都存在于对应集合。
- 删除 `iconKeyFor` 和所有语义猜测规则。

### 10.4 Navigation

- `visible=false` 不出侧栏和命令面板，但保留在 flat 路由中。
- 外链新窗口；iframe link 进入页签。
- `always_show=false` 的单子项目录提升子项。
- `appendQuery` 同时用于内部 path 和 link_url。
- `menuTrail` 同时识别 menu 与 iframe link。
- `findHomePath` 只在可见、可路由的 menu 中选择。
- 删除 `SIDEBAR_HIDDEN_KEYS`。

### 10.5 Tabs and layout

- `active_path` 覆盖 ProLayout 选中路径。
- `retainAllowedTabs` 删除所有不在当前授权 flat 集合中的页签，包括 fixed。
- `closeAll` 只保留仍允许且 `closable=false` 的页签。
- `hide_tab=true` 的页签仍挂载和可访问，但不渲染到标签条。
- `keep_alive=false` 的页签在失活时卸载。
- iframe sandbox 固定为 `allow-scripts allow-forms allow-popups`，不包含 `allow-same-origin`。
- iframe 工具条始终提供新窗口打开；`__iframe__` 不注册到 `registry.tsx`。
- fixed 与 hide 互斥由服务端保证。

## 11. Management surfaces

### 11.1 Menu management

- 路径：`pages/menus.tsx` + `pages/menus/*`。
- Query key：`["admin", "menus"]` → `GET /admin/menus`。
- 写后 invalidate Query，并调用 `useMenus().reload()`。
- 专用 `MenuTreeTable` + `MenuFormDrawer` + `IconPicker`。
- 类型切换动态字段；父级排除自身和后代；有子节点的目录不能切为其他类型。
- 行内 enabled/visible 开关发送完整 `MenuWrite`，保存后设置 `admin_edited=true`。
- 同级拖拽只提交 `{parent_id, ordered_ids}`。
- 删除使用 `modal.confirm`，`okText` 使用“删除”，`okButtonProps.danger=true`。
- 列表展开按钮根据当前是否真的展开切换，不使用真值判断空数组。
- 使用 `useForm` 的抽屉采用 `forceRender`；不以 `destroyOnClose` 兼容属性维持表单状态。

### 11.2 Role editor

- `MenuTreeField` 使用同一 `["admin","menus"]` Query。
- 只列 enabled 菜单，包含 hidden 菜单。
- 通过共享 `MenuTreeNode` 构建 Ant Tree 数据，不维护局部 `MenuRow` / `buildMenuTree`。
- 不再过滤 `button`。

### 11.3 Removed code

实现完成后删除：

- `menusResource` 导出与引用；
- `RESOURCE_BEHAVIORS["system.menus"]`；
- 菜单专用 `overrides.ts` 配置；
- `flattenMenusRaw`；
- `iconKeyFor`；
- `SIDEBAR_HIDDEN_KEYS`；
- `backfill_menu_i18n`；
- 所有旧 `button` 分支与旧缓存键读取。

## 12. Admin schema and OpenAPI

- `system_audit_resources().menus` 列出全部公开字段，`owner_id` 只读。
- `admin-schema.json` 与 `generated.ts` 由命令生成并 drift-check。
- OpenAPI `MenuNode` 使用 `dir/menu/link` 枚举并包含全部树字段。
- 增加 `MenuWrite` 与 `MenuReorderRequest` schema。
- 删除 `/admin/menus/all` 与历史 button enum。

## 13. Tests

Rust：

- 表驱动字段校验：类型、字段范围、path canonical、redirect/active_path 目标、URL、参数、长度。
- 授权：wildcard、角色并集、无勾选、hidden、disabled、断链、非 dir 祖先、环。
- 事务：排序 sibling 全集、并发变更、删除角色引用、seed owner 对账。
- migration：button 转换/删除、非法存量数据失败、唯一索引。
- seeder：新建菜单后角色回填、管理员接管不覆盖、删除 seed 后清理。

Frontend：

- 旧缓存键不读取且被清理。
- nav、iframe、query、active_path、visible、always_show。
- fixed/hidden/keep_alive/enabled 页签裁剪。
- 共享树函数、父级排除、展开切换、表单输入输出。
- Iconify 导入、图标枚举和所有固定图标 ID。
- 未知 component_key 不可渲染。

门禁：

`cargo test -p forge-module-system`、`cargo test -p forge-admin-server`、
web typecheck/test/lint/build、`check-admin-frontends`、`check-frontend-isolation`、
`check-standards`、`check-dep-edges`。

## 14. Acceptance

1. 三类菜单 CRUD、字段范围校验、同级拖拽、内置不可删。
2. 角色 `menu_ids ∩ permission` 正确；升级后旧角色和本轮新 seed 都不会意外空栏。
3. 管理员编辑模块菜单后，后续 seed 不覆盖字段；菜单从 seed/owner 生命周期移除后不残留，并清理角色引用。
4. 图标/隐藏/外链/iframe/redirect/active_path/query/页签语义在浏览器生效。
5. `visible=false` 直达可达且不出栏；`enabled=false` 不可达且裁剪页签。
6. 旧缓存、旧 button、旧 hidden 启发式、旧菜单 overrides 均已删除并有关键词门禁。
7. 全量命令通过，migration 对非法存量数据 fail-closed。

