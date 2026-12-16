> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Admin 菜单管理重构 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 用一套严格菜单契约完成 Rust 菜单模型、授权、事务、迁移、种子生命周期，以及 React 导航、页签和专用管理页。

**Architecture:** 后端以 `MenuRecord` 为持久化事实源，使用 `MenuWrite` 作为写边界、`MenuTreeNode` 派生树输出；CatalogStore 负责原子排序、删除和 seed 对账。前端只维护一套菜单模型与树函数，从 `@/admin/menu` 派生导航、页签和角色树；专用菜单页删除通用 CRUD 双实现。

**Tech Stack:** Rust（axum / sqlx / serde）、React 19、React Router 7、TanStack Query 5、Ant Design 5、ProLayout、dnd-kit、Iconify。

**Spec:** `docs/superpowers/specs/2026-12-08-menu-management-design.md`

## Global Constraints

- 不自动提交；除非用户明确要求 `commit push`，每个任务结束只验证与检查 diff。
- 服务端校验是菜单写入权威；前端预校验使用同一字段语义。
- 菜单类型只允许 `dir | menu | link`；禁止任何 `button` 运行时分支。
- 唯一菜单持久化类型是 `MenuRecord`；前端不得再维护 `MenuRow` 副本。
- 树输出必须从 `MenuRecord` 派生，禁止手写第二份字段 JSON。
- 角色回填必须发生在菜单 seeder v9 完成之后；migration 19 不回填 `menu_ids`。
- 删除 `backfill_menu_i18n`、`iconKeyFor`、`SIDEBAR_HIDDEN_KEYS`、`flattenMenusRaw`、`/admin/menus/all` 和菜单 overrides。
- 缓存只读写 `forge_menu_tree:v2:<user>`；旧键只做一次性删除。
- 删除、排序和 seed 对账必须是事务；所有管理写操作必须审计。
- 不修改冻结的 `SCHEMA_SQL`；新列进入 additive migration 19 和 `ensure_schema` 共用常量。
- 每个任务结束时仓库必须可编译、相关测试通过；禁止留下跨任务 typecheck 红态。
- 最终执行 Spec §13 的全量门禁。

## Review Focus

- **升级后空侧栏**：角色 `menu_ids` 必须在全部新菜单 seed 完成后回填，否则新菜单不会出现在非 wildcard 角色中。
- **非法祖先绕过授权**：子菜单的完整祖先链必须存在、enabled 且为 dir；不能把断链节点提升为根。
- **旧缓存进入新运行时**：旧 `forge_menu_tree:<user>` 不能直接解析为 v2 数据。
- **管理员编辑与 seed 生命周期**：seeder 不得保留 i18n 二次补写；同一行被管理员保存后 seed 只能保留管理员值；`admin_edited` 只阻止字段覆盖，模块不再声明该菜单时 owner 对账仍删除并清理角色引用。
- **父级删除后残留授权**：菜单删除与角色 `menu_ids` 清理必须在同一事务。
- **图标配置不可渲染**：Iconify API 调用、seed icon 和 fallback icon 必须有自动校验。

---

### Task 1: 严格菜单契约、字段校验与树输出

**Files:**
- Modify: `crates/modules/forge-module-system/src/catalog.rs`
- Modify: `crates/modules/forge-module-system/src/lib.rs`
- Create: `crates/modules/forge-module-system/src/menu_validate.rs`
- Create: `crates/modules/forge-module-system/src/menu_tree.rs`
- Modify: `crates/modules/forge-module-system/tests/menu_coverage.rs`
- Modify: `crates/modules/forge-module-system/tests/catalog_paging.rs`
- Modify: `apps/forge-admin/server/src/openapi/admin_crud.rs`

**Interfaces:**
- Produces: `MenuRecord` 完整持久化契约和 `Default`。
- Produces: `MenuWrite` 写请求契约；不含 `id`、`owner_id`、`admin_edited`。
- Produces: `MenuWrite::into_record(self, id: String, owner_id: Option<String>, admin_edited: bool) -> MenuRecord`。
- Produces: `MenuTreeNode { menu: MenuRecord, children: Vec<MenuTreeNode> }`，序列化时 flatten `menu`。
- Produces: `canonicalize_menu_path(&str) -> Result<String, MenuValidationError>`。
- Produces: `validate_menu(&MenuRecord, &[MenuRecord]) -> Result<(), MenuValidationError>`。
- Produces: `MenuValidationError::new(code: &'static str)` 与 `.code() -> &'static str`；HTTP 层只暴露稳定 code 和脱敏字段名。

**Step 1: 写字段契约失败测试**

在 `tests/menu_coverage.rs` 增加默认值和类型契约断言：

```rust
#[test]
fn menu_record_defaults_keep_runtime_flags_on() {
    let menu = MenuRecord::default();
    assert!(menu.enabled);
    assert!(menu.visible);
    assert!(menu.keep_alive);
    assert!(menu.always_show);
    assert!(!menu.iframe);
    assert!(!menu.fixed_tab);
    assert!(!menu.hide_tab);
    assert!(menu.query_params.is_empty());
}
```

在 `tests/catalog_paging.rs` 增加所有 `MenuRecord` 字面量的 `..Default::default()`，不保留另一个构造器。

**Step 2: 验证测试失败**

Run:

```powershell
cargo test -p forge-module-system --test menu_coverage
```

Expected: FAIL，`MenuRecord` 缺少新字段或 `Default`。

**Step 3: 实现完整 `MenuRecord` 和 `MenuWrite`**

字段严格按 Spec §5.1/§5.4。`MenuRecord.admin_edited` 使用 `#[serde(skip)]`。

`MenuWrite::into_record` 只做字段搬移：

```rust
pub fn into_record(
    self,
    id: String,
    owner_id: Option<String>,
    admin_edited: bool,
) -> MenuRecord
```

不得在转换中补默认业务字段；默认值由请求反序列化契约和表单明确承担。

**Step 4: 写路径和字段范围失败测试**

在 `menu_validate.rs` 的测试模块写表驱动用例，至少覆盖：

```rust
#[test]
fn rejects_non_canonical_paths() {
    for path in ["system", "/system/", "//system", "/sys tem", "/sys?x=1", "/sys: id"] {
        assert_eq!(
            canonicalize_menu_path(path).unwrap_err().code(),
            "menu.path.invalid"
        );
    }
}

#[test]
fn rejects_invalid_field_scope() {
    // dir + path
    // dir + iframe
    // menu + link_url
    // link(iframe=false) + path
    // menu + fixed_tab=true + hide_tab=true
    // non-dir + always_show
}

#[test]
fn redirect_requires_enabled_routable_target() {
    // 目标不存在、disabled、redirect-only 菜单均返回 menu.redirect.invalid_target。
}

#[test]
fn ancestor_cycle_is_rejected() {
    // 自身、直接父、深层后代三条路径均返回 menu.parent.cycle。
}
```

同时覆盖 title/path/badge/description 长度、query key/value、URL parser、父级存在性、目录有子节点和删除约束。

**Step 5: 验证校验测试失败**

Run:

```powershell
cargo test -p forge-module-system menu_validate
```

Expected: FAIL，函数或错误码不存在。

**Step 6: 实现统一校验**

- `canonicalize_menu_path` 按 Spec §5.3。
- `validate_menu` 先做通用字段校验，再做类型范围校验，最后做跨行校验。
- redirect 只允许指向 enabled 且可路由的 menu 或 iframe link。
- active_path 只允许指向 enabled 菜单 path。
- `link_url` 使用 URL parser 验证 scheme、host 和禁止空白。
- 不返回自然语言拼接错误；返回稳定 code。

**Step 7: 写树输出失败测试**

在 `menu_tree.rs` 增加：

```rust
#[test]
fn tree_serialization_contains_every_public_menu_field() {
    let node = MenuTreeNode { menu: fixture_menu(), children: Vec::new() };
    let value = serde_json::to_value(node).unwrap();
    assert!(value.get("enabled").is_some());
    assert!(value.get("description").is_some());
    assert!(value.get("admin_edited").is_none());
}
```

**Step 8: 实现 typed tree**

`MenuTreeNode` 只负责 children 与 flatten；禁止保留手写 `json!` 字段清单。

**Step 9: 更新 OpenAPI 和 schema 类型**

- `MenuNode` 枚举只含 `dir/menu/link`。
- 增加 `MenuWrite` schema，字段与 Rust 契约一致。
- 运行：

```powershell
cargo test -p forge-module-system
cargo check -p forge-module-system --features postgres
```

Expected: PASS。

**Step 10: Checkpoint**

检查 `git diff --stat`，不得包含前端页面或 migration 改动。

---

### Task 2: 事务持久化、migration、授权树与 HTTP

**Files:**
- Create: `crates/modules/forge-module-system/src/menu_schema.rs`
- Modify: `crates/modules/forge-module-system/src/catalog.rs`
- Modify: `crates/modules/forge-module-system/src/pg_catalog.rs`
- Modify: `crates/modules/forge-module-system/src/lib.rs`
- Modify: `crates/modules/forge-module-system/src/menu_tree.rs`
- Modify: `crates/modules/forge-module-system/src/routes/system.rs`
- Modify: `crates/modules/forge-module-system/src/routes/mod.rs`
- Modify: `apps/forge-admin/server/src/database/migrations.rs`
- Modify: `apps/forge-admin/server/src/openapi/auth.rs`
- Modify: `apps/forge-admin/server/src/openapi/admin_crud.rs`
- Modify: `crates/modules/forge-module-system/tests/pg_catalog.rs`
- Create: `crates/modules/forge-module-system/tests/menu_tree.rs`
- Create: `apps/forge-admin/server/tests/menu_http.rs`

**Interfaces:**
- Consumes: Task 1 的 `MenuRecord`、`MenuWrite`、`MenuTreeNode`、`validate_menu`。
- Produces: `MenuRecord::into_write(&self) -> MenuWrite` 供管理页使用。
- Produces: `authorized_menu_tree(permissions, granted_ids, wildcard, menus) -> Vec<MenuTreeNode>`。
- Produces: `CatalogStore::delete_menu(id)` 为原子删除并清理角色引用。
- Produces: `CatalogStore::reorder_menus(parent_id, ordered_ids)` 为事务内校验和写入。
- Produces: additive `MENU_PRESENTATION_SQL` 与 migration 19。

**Step 1: 写授权失败测试**

在 `tests/menu_tree.rs` 增加：

```rust
#[test]
fn missing_ancestor_drops_candidate() {
    let mut orphan = menu("orphan", "menu", Some("/orphan"));
    orphan.parent_id = Some("missing".into());

    let tree = authorized_menu_tree(
        &["*".into()],
        &BTreeSet::new(),
        true,
        vec![orphan],
    );
    assert!(tree.is_empty());
}

#[test]
fn non_directory_ancestor_drops_candidate() {
    let leaf_parent = menu("leaf", "menu", Some("/leaf"));
    let mut child = menu("child", "menu", Some("/child"));
    child.parent_id = Some("leaf".into());

    let tree = authorized_menu_tree(
        &["*".into()],
        &BTreeSet::new(),
        true,
        vec![leaf_parent, child],
    );
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].menu.id, "leaf");
}

#[test]
fn authorization_intersects_permissions_and_role_menu_ids() {
    // 未勾选 -> 不可见；勾选但 permission 不满足 -> 不可见；
    // 勾选且 permission 满足 -> 可见；wildcard 忽略 menu_ids。
}

#[test]
fn hidden_enabled_menu_is_returned_but_disabled_is_not() {
    // visible=false + enabled=true 返回；enabled=false 不返回。
}

#[test]
fn cyclic_data_is_fail_closed() {
    // a.parent=b, b.parent=a 时两节点都不返回。
}
```

**Step 2: 验证授权测试失败**

Run:

```powershell
cargo test -p forge-module-system --test menu_tree
```

Expected: FAIL。

**Step 3: 实现授权树**

- enabled 过滤。
- permission 与 `menu_ids` 交集。
- 祖先链只做存在性、`enabled=true`、`menu_type=dir` 结构校验，不重复套 `menu_ids ∩ permission`。
- 循环保护。
- 兄弟按 `(sort, id)`。
- 树节点使用 Task 1 的 `MenuTreeNode`。

**Step 4: 写事务失败测试**

在 MemoryCatalog 测试中增加：

```rust
#[tokio::test]
async fn reorder_rejects_non_sibling_or_incomplete_set() {
    // parent mismatch、重复 id、缺 sibling 都返回错误；
    // 成功时 sort 精确为 0..n。
}

#[tokio::test]
async fn delete_menu_removes_role_references() {
    // 删除后所有角色 menu_ids 均不再包含目标 id。
}

#[tokio::test]
async fn seed_sync_deletes_stale_owner_rows_and_role_refs() {
    // owner 仍在 active 集合但 seed 删除某 id -> 删除行并清理角色。
    // owner 不在 active 集合 -> 删除该 owner 的全部模块菜单。
}
```

**Step 5: 实现 CatalogStore 事务语义**

- `MemoryCatalog` 在同一锁内完成校验、写入和相关集合清理。
- `PgCatalog` 使用事务；逐条更新必须检查 `rows_affected`。
- `delete_menu` 在一个事务中删除菜单并 UPDATE 所有角色 `menu_ids`。
- `sync_menu_seeds` 在一个事务中 upsert、删除 stale owner 行并清理角色引用。

**Step 6: 写 migration 验证**

新增 ignored PG test 或 host migration integration test，必须断言：

```text
button + path + component -> menu
button 无 path/component -> 自身和后代删除
角色引用随 button 删除清理
重复 enabled path -> migration 失败并给出冲突 path
非法父级/环 -> migration 失败
正常库 -> migration 19 幂等
```

**Step 7: 实现 `MENU_PRESENTATION_SQL` 和 migration 19**

- 不改 `SCHEMA_SQL`。
- 先加列。
- 转换/删除 button。
- 清理 dir 不允许字段。
- 数据审计失败则中止 migration。
- 添加 enabled path 部分唯一索引、menu_type CHECK、parent 非自环 CHECK。
- 不写角色 `menu_ids` 回填。

**Step 8: 写 HTTP 失败测试**

在 `apps/forge-admin/server/tests/menu_http.rs` 覆盖：

- 列表无分页参数也返回全量。
- `/admin/menus/all` 为 404。
- save 使用 `MenuWrite`，路径 id 覆盖 body id。
- owner_id 不能被请求篡改。
- reorder 在 parent mismatch、缺 sibling、并发变化时返回 400。
- 所有写操作产生 audit；禁止只测 200。

**Step 9: 实现路由**

- `GET /admin/menus/tree`
- `GET /admin/menus`
- `POST /admin/menus`
- `PUT /admin/menus/{id}`
- `DELETE /admin/menus/{id}`
- `PUT /admin/menus/reorder`

更新 RouteCatalog、axum Router 和 OpenAPI。

**Step 10: 验证**

Run:

```powershell
cargo test -p forge-module-system
cargo test -p forge-admin-server
cargo check -p forge-module-system --features postgres
```

Expected: PASS；需要数据库的测试按仓库既有 ignored 流程执行。

**Step 11: Checkpoint**

检查 migration 1 未改动、`SCHEMA_SQL` checksum 未变化。

---

### Task 3: 种子对账、v9 角色回填与图标契约

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/menu_seed.rs`
- Modify: `crates/modules/forge-module-system/src/catalog.rs`
- Modify: `crates/modules/forge-module-system/src/pg_catalog.rs`
- Modify: `crates/modules/forge-module-system/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs`
- Modify: `apps/forge-admin/server/src/wiring/seeds.rs`
- Modify: `apps/forge-admin/server/src/database/seeders/menus.rs`
- Modify: 所有 `MenuSeed` 字面量文件
- Create: `scripts/check-menu-icons.mjs`
- Modify: `scripts/check-admin-frontends.mjs`

**Interfaces:**
- Consumes: Task 2 的 `CatalogStore::sync_menu_seeds` 和角色回填方法。
- Produces: `MenuSeed` 完整公开字段与 `Default`。
- Produces: `active_menu_owner_ids() -> Vec<String>`：active module ids + active host feature menu owners。
- Produces: `apply_menu_seeds(catalog, active_owner_ids, seeds) -> CatalogResult<MenuSeedSyncReport>`。
- Produces: `MenusSeeder` v9，在 sync 成功后执行一次角色回填。

**Step 1: 写 seed 生命周期失败测试**

```rust
#[tokio::test]
async fn seed_sync_keeps_admin_edited_row_same_id_but_removes_stale_id() {
    // 同 id：admin_edited=true 时 seed 不覆盖字段。
    // 不同 id：owner 的旧 seed 行被删除，即使 admin_edited=true 也不阻止生命周期删除；
    // 角色 menu_ids 同步清理。
}

#[tokio::test]
async fn v9_backfill_runs_after_new_seeds_exist() {
    // 旧角色 menu_ids=[]；seeder 新增 biz.new；
    // 完成 v9 后角色 menu_ids 包含 biz.new。
}
```

**Step 2: 验证失败**

Run:

```powershell
cargo test -p forge-module-system seed_sync
cargo test -p forge-admin-server v9_backfill
```

Expected: FAIL。

**Step 3: 扩展 `MenuSeed`**

- 字段与 `MenuRecord` 的公开字段一致，不含 admin_edited。
- 提供 `Default`。
- 所有现有字面量补 `..MenuSeed::default()`，再补本任务要求的 icon。

**Step 4: 实现 active owner 收集**

在 host wiring 中收集：

- 当前 Profile 启用的 Module ids；
- 当前 Cargo feature/host wiring 实际注册的 host menu owner ids。

同一结果传给 seeder 和测试，禁止测试手写另一份 owner 列表。

**Step 5: 实现 seed 同步**

- 删除 `backfill_menu_i18n` trait 方法、Memory/Pg 实现和调用。
- `apply_menu_seeds` 分组后调用 `sync_menu_seeds`。
- wildcard 角色不写 `menu_ids`。
- v9 在菜单全部 sync 后调用一次
  `grant_all_enabled_menus_to_empty_non_wildcard_roles()`。
- `UPGRADING.md` 的升级说明由 Task 7 完成。

**Step 6: 补 icon 和失败测试**

给所有 seed 补真实存在的 Iconify ID。使用当前集合中存在的名称；不得复制不存在的历史名称。

新增 `scripts/check-menu-icons.mjs`：

1. 扫描所有 Rust `icon: Some("...")`。
2. 加载 `ri` / `lucide` 的 `icons.json`。
3. 对每个 ID 校验 prefix 和 name。
4. 失败时列出文件、行号和 ID。

在 `check-admin-frontends.mjs` 调用该脚本。

**Step 7: 宿主聚合 seed 测试**

在 `apps/forge-admin/server/tests/` 使用与 host 相同的 `ModuleAssembly.menus` 与 host wiring 聚合函数：

```rust
#[test]
fn host_aggregated_menu_seeds_have_unique_ids_and_icons() {
    let seeds = active_menu_seed_fixture();
    assert!(!seeds.is_empty());
    assert_eq!(unique_count(&seeds), seeds.len());
    assert!(seeds.iter().all(|seed| seed.icon.as_deref().is_some_and(|i| !i.is_empty())));
}
```

不得用“system seeds + 手写模块列表”的替代测试。

**Step 8: 验证**

Run:

```powershell
cargo test -p forge-module-system
cargo test -p forge-admin-server
node scripts/check-menu-icons.mjs
cargo check -p forge-admin-server
```

Expected: PASS。

**Step 9: Checkpoint**

确认 seeder 中不再存在 `backfill_menu_i18n`、`presentation_seeded` 或二次展示字段写入。

---

### Task 4: 前端唯一模型、v2 缓存、Iconify 与导航投影

**Files:**
- Create: `apps/forge-admin/web/src/admin/menu/model.ts`
- Create: `apps/forge-admin/web/src/admin/menu/runtime.ts`
- Delete: `apps/forge-admin/web/src/admin/menu/tree.ts`
- Delete: `apps/forge-admin/web/src/admin/shell/menus.ts`
- Delete: `apps/forge-admin/web/tests/shell/menus.test.ts`
- Modify: `apps/forge-admin/web/src/admin/index.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/types.ts`
- Modify: `apps/forge-admin/web/src/shell/menu-cache.ts`
- Modify: `apps/forge-admin/web/src/menu-context.tsx`
- Create: `apps/forge-admin/web/src/components/icon.tsx`
- Modify: `apps/forge-admin/web/src/layout/AdminLayout.tsx`
- Modify: `apps/forge-admin/web/package.json`
- Create: `apps/forge-admin/web/tests/admin/menu-model.test.ts`
- Create: `apps/forge-admin/web/tests/admin/menu-runtime.test.ts`
- Modify: `apps/forge-admin/web/tests/shell/menu-cache.test.ts`

**Interfaces:**
- Produces: `MenuNode` 严格平面 API 类型，字段与后端公开字段一致，可带可选 children。
- Produces: `MenuTreeNode = Omit<MenuNode, "children"> & { children: MenuTreeNode[] }`。
- Produces: `MenuWrite` 前端写类型，不含 id/owner/admin_edited。
- Produces: `buildMenuTree(rows: readonly MenuNode[]): MenuTreeNode[]`。
- Produces: `flattenMenus`、`toNavTree`、`findHomePath`、`menuTrail`、`appendQuery`、`fetchMenuTree`。
- Produces: `MenuIcon`、`ensureIconCollections`、`availableIcons`、`iconPrefix`。

**Step 1: 写模型和 runtime 失败测试**

```ts
it("keeps hidden routes in flat but removes them from nav", () => {
  const tree = [menuNode({ id: "hidden", path: "/hidden", visible: false })];
  expect(toNavTree(tree, "zh-CN")).toHaveLength(0);
  expect(flattenMenus(tree, { locale: "zh-CN" })).toHaveLength(1);
});

it("builds breadcrumb for iframe links", () => {
  const tree = [linkNode({ id: "outer", path: "/outer", iframe: true })];
  expect(menuTrail(tree, "/outer", "zh-CN")).toHaveLength(1);
});

it("does not guess icons from id/title/path", () => {
  expect("iconKeyFor" in runtimeExports).toBe(false);
});
```

同时覆盖 `always_show`、query 追加、external、active_path、unknown component key 和 redirect。

**Step 2: 验证失败**

Run:

```powershell
pnpm --dir apps/forge-admin/web test tests/admin/menu-model.test.ts tests/admin/menu-runtime.test.ts
```

Expected: FAIL。

**Step 3: 实现唯一前端模型**

- `MenuNode` 使用严格 `menu_type` union。
- `MenuWrite` 与后端字段一致。
- 删除 `MenuRow`、`flattenMenusRaw` 和两个旧文件的重复函数。
- 同一任务更新所有 importer；旧测试内容迁入 `tests/admin/menu-runtime.test.ts`。不提供旧路径 re-export。
- 管理树、角色树、运行时都从 `@/admin/menu/model` 与 `runtime` 导入。

**Step 4: 写缓存切换失败测试**

```ts
it("ignores and removes the unversioned old cache", () => {
  storage.setItem("forge_menu_tree:user-a", JSON.stringify([{ id: "old" }]));
  expect(readCachedMenuTree(storage, "user-a")).toBeNull();
  expect(storage.getItem("forge_menu_tree:user-a")).toBeNull();
});

it("round-trips only forge_menu_tree:v2", () => {
  writeCachedMenuTree(storage, "user-a", tree);
  expect(storage.getItem("forge_menu_tree:v2:user-a")).not.toBeNull();
});
```

**Step 5: 实现 v2 缓存**

- 新键前缀：`forge_menu_tree:v2:`。
- 清理旧的未版本化键和 v1 键。
- 读取时校验数组和关键字段；非法 payload 丢弃。
- 菜单请求失败只保留内存中上一棵 v2 树。

**Step 6: 安装并实现 Iconify**

Run:

```powershell
pnpm --dir apps/forge-admin/web add @iconify/react @iconify-json/ri @iconify-json/lucide
```

实现要求：

```ts
const loadRi = () => import("@iconify-json/ri").then(({ icons }) => icons);
addCollection(data);
listIcons(undefined, prefix);
```

`availableIcons(prefix)` 必须返回去前缀后的 icon name；选择器再拼回完整 ID。

**Step 7: 写 icon 测试并验证**

测试 `ri`/`lucide` 加载、枚举、未知 ID 兜底，以及 seed/fallback 固定 ID 的集合归属。

Run:

```powershell
pnpm --dir apps/forge-admin/web test tests/admin/menu-runtime.test.ts tests/shell/menu-cache.test.ts
node scripts/check-menu-icons.mjs
```

Expected: PASS。

**Step 8: 更新 AdminLayout 编译消费**

- 删除 `iconKeyFor`、`navIcon` 旧 switch 和 `SIDEBAR_HIDDEN_KEYS`。
- 图标只通过 `node.icon` + `MenuIcon`。
- 隐藏菜单由 seed 的 `visible=false` 表达。
- `visible` 在菜单刷新后同步到导航与命令面板。

**Step 9: 类型验证**

Run:

```powershell
pnpm --dir apps/forge-admin/web typecheck
pnpm --dir apps/forge-admin/web lint
```

Expected: PASS；本任务不得留下 tab/管理页 typecheck 红态。

**Step 10: Checkpoint**

确认仓库中除生成产物外不再出现 `iconKeyFor`、`SIDEBAR_HIDDEN_KEYS`、`flattenMenusRaw`。

---

### Task 5: Shell 页签、iframe、redirect 与 keep-alive

**Files:**
- Modify: `apps/forge-admin/web/src/tab-context.tsx`
- Modify: `apps/forge-admin/web/src/shell/tabs-ops.ts`
- Create: `apps/forge-admin/web/src/shell/tabs-meta.ts`
- Create: `apps/forge-admin/web/src/layout/IframePane.tsx`
- Modify: `apps/forge-admin/web/src/layout/TabKeepAlive.tsx`
- Modify: `apps/forge-admin/web/src/layout/MultiTabs.tsx`
- Modify: `apps/forge-admin/web/src/layout/AdminLayout.tsx`
- Modify: `apps/forge-admin/web/src/layout/CommandPalette.tsx`
- Modify: `apps/forge-admin/web/src/styles/shell.css`
- Create: `apps/forge-admin/web/tests/admin/tab-meta.test.ts`
- Modify: `apps/forge-admin/web/tests/shell/tabs-ops.test.ts`
- Modify: `apps/forge-admin/web/tests/layout/tab-keep-alive.test.tsx`
- Modify: `apps/forge-admin/web/tests/layout/multi-tabs.test.tsx`

**Interfaces:**
- Consumes: Task 4 的 `MenuItem` 和 runtime 导航函数。
- Produces: `resolveTabMeta(item, homePath) -> AppTab`。
- Produces: `retainAllowedTabs` 删除所有不允许页签，包括 fixed。

**Step 1: 写页签失败测试**

```ts
it("drops fixed tabs when their menu is no longer allowed", () => {
  const tabs = [{ path: "/fixed", closable: false }];
  expect(retainAllowedTabs(tabs, ["/dashboard"])).toEqual([]);
});

it("keeps hide_tab pages mounted but out of the tab strip", () => {
  // tabs 包含 hidden；MultiTabs 只渲染 visibleTabs；TabKeepAlive 仍保留 hidden。
});

it("unmounts inactive keep_alive=false tab", () => {
  // 切走后组件状态重置。
});
```

**Step 2: 验证失败**

Run:

```powershell
pnpm --dir apps/forge-admin/web test tests/admin/tab-meta.test.ts tests/shell/tabs-ops.test.ts
```

Expected: FAIL。

**Step 3: 实现 tabs-meta 和类型**

`AppTab` 至少包含：

```ts
{
  path; title; title_i18n; component_key;
  closable; hidden; fixed; keepAlive; iframe;
  linkUrl?; badgeDot; badgeText?; activePath?;
}
```

`closable = !fixed && path !== homePath`。

**Step 4: 实现 redirect/query/fixed 水合**

- 直接命中 redirect menu 时 replace 到目标。
- query_params 只在进入目标 path/link 时追加。
- fixed tabs 由 flat 构建并按菜单顺序插入。
- 菜单刷新后同步已有 tab meta。
- 不在 flat 的当前路径回首页。

**Step 5: 实现 iframe**

- `IframePane` 始终提供“新窗口打开”。
- sandbox 不含 `allow-same-origin`。
- `TabKeepAlive` 在读取 component registry 前判断 `tab.iframe`。
- `__iframe__` 不进入 registry。

**Step 6: 实现 hidden/keep-alive/fixed**

- `retainAllowedTabs` 只按 allowed set 过滤。
- `closeAll` 保留仍 allowed 且 non-closable 的页签。
- `MultiTabs` 只渲染 `!hidden`。
- `TabKeepAlive` 仍渲染 hidden；keepAlive=false 且非 active 时卸载。

**Step 7: 实现 active_path**

- ProLayout `location.pathname` 使用 `activePath ?? pathname`。
- 面包屑仍使用真实 pathname；menuTrail 支持 iframe link。
- 命令面板排除 `visible=false`。

**Step 8: 验证**

Run:

```powershell
pnpm --dir apps/forge-admin/web test tests/admin/tab-meta.test.ts tests/shell/tabs-ops.test.ts tests/layout/tab-keep-alive.test.tsx tests/layout/multi-tabs.test.tsx tests/layout/command-palette.test.tsx
pnpm --dir apps/forge-admin/web typecheck
```

Expected: PASS。

**Step 9: Checkpoint**

确认没有 fixed 豁免、旧 hidden 逻辑或第二个 keep-alive 缓存。

---

### Task 6: 专用菜单管理页、角色树与删除通用双实现

**Files:**
- Modify: `apps/forge-admin/web/src/pages/menus.tsx`
- Create: `apps/forge-admin/web/src/pages/menus/menu-admin-model.ts`
- Create: `apps/forge-admin/web/src/pages/menus/use-menus-admin.ts`
- Create: `apps/forge-admin/web/src/pages/menus/MenuTreeTable.tsx`
- Create: `apps/forge-admin/web/src/pages/menus/MenuFormDrawer.tsx`
- Create: `apps/forge-admin/web/src/components/icon-picker.tsx`
- Modify: `apps/forge-admin/web/src/pages/crud-page.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/resources.ts`
- Modify: `apps/forge-admin/web/src/admin/resources/overrides.ts`
- Modify: `apps/forge-admin/web/src/admin/index.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`
- Create: `apps/forge-admin/web/tests/admin/menu-admin-model.test.ts`
- Modify: `apps/forge-admin/web/tests/admin/resources.test.ts`

**Interfaces:**
- Consumes: Task 4 的 `MenuNode`、`MenuWrite`、`buildMenuTree`、`MenuIcon`。
- Produces: `MENUS_KEY = ["admin", "menus"] as const`。
- Produces: `useMenusList()`、`useMenuMutations()`。
- Produces: `MenuDraft = Omit<MenuWrite, "query_params"> & { id?: string; query_params: Array<{ key: string; value: string }> }`。
- Produces: `MenuFieldCode`，与后端 `MenuValidationError::code()` 的稳定 code 对齐。
- Produces: `validateMenuDraft(rowId, values, rows) -> MenuFieldCode[]`。
- Produces: `menuDraftToWrite(values) -> MenuWrite`。
- Produces: `menuNodeToWrite(node: MenuNode) -> MenuWrite`。
- Produces: `toRoleTreeData(nodes, locale)`，只做 Ant Tree 投影。

**Step 1: 写管理模型失败测试**

```ts
it("excludes self and descendants from parent options", () => {
  const options = dirTreeOptions(rows, "dir");
  expect(JSON.stringify(options)).not.toContain("dir");
  expect(JSON.stringify(options)).not.toContain("child");
});

it("sends one complete MenuWrite on inline toggle", () => {
  const body = menuNodeToWrite({ ...node, enabled: false });
  expect(body).not.toHaveProperty("id");
  expect(body).not.toHaveProperty("owner_id");
  expect(body).not.toHaveProperty("admin_edited");
  expect(body.enabled).toBe(false);
});

it("rejects field combinations before submit", () => {
  expect(validateMenuDraft(undefined, dirWithPath, rows)).toContain("menu.dir.invalid_field");
  expect(validateMenuDraft(undefined, menuWithLinkUrl, rows)).toContain(
    "menu.menu.invalid_field",
  );
});
```

**Step 2: 验证失败**

Run:

```powershell
pnpm --dir apps/forge-admin/web test tests/admin/menu-admin-model.test.ts
```

Expected: FAIL。

**Step 3: 实现 Query 和 mutation**

- GET 全量，无 `_limit`。
- save：创建 POST，编辑 PUT。
- delete：DELETE。
- reorder：PUT，乐观更新同 parent 的 sort，失败回滚，settled invalidate + reload。
- 写请求只发送 `MenuWrite`。

**Step 4: 实现树表**

- Ant Table tree 模式。
- 同级 dnd；跨 parent 直接拒绝。
- 行内 enabled/visible 使用全量 `MenuWrite`。
- 展开按钮使用 `expandedKeys.length > 0` 判断，不把 `[]` 当已展开。
- 删除确认使用动作词和 danger。
- 模块菜单显示内置标签，删除按钮禁用。

**Step 5: 实现表单和 IconPicker**

- 用 `Form.useForm<MenuDraft>()`，Draft 明确含可选 id。
- Drawer 使用 `forceRender`，不使用 `destroyOnClose`。
- 类型切换时清除不适用字段，但保存仍由服务端最终校验。
- 有子节点的目录禁用类型切换。
- component_key 只能从 `shellManifest.componentKeys` 选择。
- IconPicker 支持搜索、选择、清除和两种集合切换。
- parent 使用目录树，排除当前节点与后代。
- title_i18n 保存时合并原 map，不丢失其他 locale。

**Step 6: 角色树复用模型**

`MenuTreeField`：

- 使用 `useQuery({ queryKey: MENUS_KEY })`。
- 过滤 enabled。
- 通过共享 `buildMenuTree` 和 `toRoleTreeData` 生成 Ant Tree。
- 删除局部 `MenuRow` 和局部 `buildMenuTree`。
- 不按 button 过滤。

**Step 7: 删除双实现**

- 删除 `menusResource` 导出和所有引用。
- 删除 `RESOURCE_BEHAVIORS["system.menus"]`。
- 删除菜单专用 overrides。
- `system.menus` 资源字段和权限仍保留用于 schema/鉴权。
- 更新 resources 测试，确保不再期望菜单通用表单字段。

**Step 8: 补 i18n**

中英文同步增加：类型、图标、外链、iframe、redirect、active_path、参数、状态、页签字段、内置限制、校验码。

**Step 9: 验证**

Run:

```powershell
pnpm --dir apps/forge-admin/web test tests/admin/menu-admin-model.test.ts tests/admin/i18n-coverage.test.ts tests/admin/resources.test.ts
pnpm --dir apps/forge-admin/web typecheck
pnpm --dir apps/forge-admin/web lint
```

Expected: PASS。

**Step 10: Checkpoint**

确认 `menusResource`、菜单 overrides、`MenuRow` 和局部 `buildMenuTree` 已删除。

---

### Task 7: 文档、浏览器验收与全量门禁

**Files:**
- Modify: `docs/UPGRADING.md`
- Modify: `docs/USER-GUIDE.md`
- Modify: `CHANGELOG.md`
- Modify: `apps/forge-admin/web/src/spec/admin-schema.json`
- Modify: `apps/forge-admin/web/src/spec/generated.ts`

**Interfaces:**
- Consumes: Tasks 1–6 的最终契约和实现。
- Produces: 升级说明、用户操作说明、最终 schema 产物和验收证据。

**Step 1: 更新升级文档**

明确：

- additive columns 与 migration 19；
- `SCHEMA_SQL` 不变；
- button 转换/删除；
- 首次 v9 刷新未接管模块行；
- v9 完成后一次性回填空 `menu_ids`；
- hidden/enabled 语义；
- 旧缓存清理；
- 模块菜单不可由管理员删除，但会随 seed/active owner 生命周期对账。

**Step 2: 更新用户指南**

补充：

- 新建目录/菜单/外链；
- 图标选择与清除；
- 同级拖拽；
- enabled/visible 区别；
- 固定/隐藏页签；
- 角色菜单勾选；
- 内置菜单编辑和不可删除。

**Step 3: 生成 schema**

Run:

```powershell
cargo run -p forge-admin-server --bin export-admin-schema --features orders,crm -- apps/forge-admin/web/src/spec/admin-schema.json
pnpm --dir apps/forge-admin/web generate:admin-spec
node scripts/check-admin-frontends.mjs
```

Expected: schema checksum 与 generated 产物一致。

**Step 4: 跑全量命令**

```powershell
cargo test -p forge-module-system
cargo test -p forge-admin-server
cargo check -p forge-module-system --features postgres
cargo check -p forge-admin-server
pnpm --dir apps/forge-admin/web typecheck
pnpm --dir apps/forge-admin/web test
pnpm --dir apps/forge-admin/web lint
pnpm --dir apps/forge-admin/web build
node scripts/check-admin-frontends.mjs
powershell -File scripts/check-frontend-isolation.ps1
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

Expected: 全部 PASS。

**Step 5: 浏览器验收**

逐项验证：

1. 目录、菜单、外链三类 CRUD。
2. 非法 path、重复 path、父级环、字段范围、redirect 目标错误均被拒绝。
3. 角色勾选后菜单可见；清空后为空；`*` 看全部。
4. hidden 路由 URL 直达；disabled 路由不可达且页签被裁。
5. 普通外链新窗口；iframe 页签和新窗口兜底。
6. redirect、active_path、query_params 生效。
7. fixed、hidden、keep_alive 行为正确。
8. 同级拖拽持久化；跨父级拒绝。
9. 内置菜单可编辑不可删；seed/owner 生命周期移除后不残留并清理角色引用；`admin_edited` 不阻止该生命周期删除，只阻止同 id 字段覆盖。
10. 升级前旧缓存不会进入新运行时。

**Step 6: 最终 Checkpoint**

输出：

- 改动文件清单；
- 命令结果；
- 浏览器验收结果；
- 迁移限制和已知风险；
- `git diff --check` 结果。

不提交，等待用户明确指示。

---

## Self-Review

**Spec coverage:** Tasks 1–3 覆盖 Rust 契约、校验、migration、授权、事务和 seed；Tasks 4–6 覆盖前端唯一模型、缓存、图标、导航、页签、管理页和角色树；Task 7 覆盖文档与门禁。

**Placeholder scan:** 无 TBD、无“若需要再补”、无跨任务 typecheck 红态。

**Type consistency:** `MenuRecord` / `MenuWrite` / `MenuTreeNode` / `MenuNode` 的职责固定；`MENUS_KEY`、`sync_menu_seeds`、`authorized_menu_tree`、`resolveTabMeta`、`retainAllowedTabs` 名称前后一致。

**Review Focus:** 六个高风险失败模式分别在 Task 1、2、3、4、5、6 有失败测试和通过验收。

**Proportion:** 本 Plan 只保留接口、字段决策和测试粒度，不复制完整实现代码。

