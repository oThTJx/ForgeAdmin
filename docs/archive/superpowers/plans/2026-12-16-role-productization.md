# 角色产品化 Implementation Plan

> **Historical.** Completed 2026-12-17 on `master` (`feat/role-productization` merge).
> Archived from `docs/superpowers/plans/`. Checkboxes are execution history, not
> a live backlog. Current authority: `docs/STANDARDS.md`, ADR-028/030/031,
> and the role-productization design under `docs/superpowers/specs/`.

**Goal:** 把授权收敛为"角色属于产品"：产品自动派生系统角色，租户多管理员持有系统角色，业务角色在产品内选菜单；产品入口由角色推导，下线用户-应用授权。

**Architecture:** 产品=能力包（应用+菜单/按钮+Hosted）；系统角色由产品物化（部署一份 + 每租户克隆一份），只读；业务角色单产品、菜单子集；会话一次一个租户+产品；缓存键三维（user+tenant+product）。超管产品入口=全目录；平台域不进租户。

**Tech Stack:** Rust (axum, sqlx/Memory 双实现)、PostgreSQL 版本化迁移、React + Ant Design Pro、Vitest。

**Spec:** [docs/superpowers/specs/2026-12-16-role-productization-design.md](../specs/2026-12-16-role-productization-design.md)

## Global Constraints

- Schema 只走版本化迁移：系统模块 `crates/modules/platform/forge-module-system/src/migrations/NNNN_*.sql`；宿主 `apps/forge-admin/server/src/database/migrations/`；已应用版本不得修改。
- 迁移需在 `lib.rs` `migration_fragments()` 注册；新增宿主路由需 OpenAPI 元数据（fail-closed）。
- Memory 与 PG 双后端同步改 `RoleRecord` 读写列；资源 `AdminFieldSpec` 补 `product_id`/`system`。
- 角色授权只走 `menu_ids`（物化快照）；系统角色 `system` 与通配 `builtin` 语义分离。
- 权限物化/失效复用 `authz_sync`（`refresh_membership` / `refresh_account_authz` / `resync_*`）。
- 身份域互斥：租户域（有成员关系）与部署域（无成员关系）；平台运维不靠写成租户成员进租户。
- **发布硬约束：** 同一发布内 `0009 → RoleProductSeeder → 入口切换代码`；禁止只合入口切换。
- 单产品会话；菜单缓存/标签键 `user + tenant + product`。
- **零兼容**：不保留 deprecated 路由/别名/双轨语义；旧模型（`user_apps`、`app_key`、`builtin`、空目录回退）在同一发布内删除，不做补丁式保留。
- 提交信息使用中文；文档改动后跑 `node scripts/check-docs-links.mjs && node scripts/check-docs-meta.mjs && node scripts/check-docs-claims.mjs`。
- 结构改动后跑 `powershell -File scripts/check-standards.ps1`、`powershell -File scripts/check-dep-edges.ps1`、`node scripts/check-admin-frontends.mjs`。
- 本机编译：`RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo ...`。

---

## R1 角色模型与系统角色

### Task 1: 角色表增加产品与系统标记

**Files:**
- Create: `crates/modules/platform/forge-module-system/src/migrations/0009_role_product.sql`
- Modify: `crates/modules/platform/forge-module-system/src/lib.rs`（fragments + roles 资源字段）
- Modify: `crates/modules/platform/forge-module-system/src/catalog/mod.rs`（`RoleRecord`、`Default`、`clone_into_role`、`RoleTemplateRecord` 若需透传）
- Modify: `crates/modules/platform/forge-module-system/src/pg_catalog/pg_roles.rs`、`pg_catalog/mod.rs`（`ROLE_COLUMNS`）
- Modify: `crates/modules/platform/forge-module-system/src/catalog/memory_roles.rs`
- Modify: 角色相关 OpenAPI / 路由响应类型（fail-closed 元数据）

**Interfaces:**
- Produces: `RoleRecord { product_id: Option<String>, system: bool, .. }`；`ROLE_COLUMNS` 含两列。

- [ ] **Step 1: 迁移 + 注册**

```sql
ALTER TABLE public.forge_roles
  ADD COLUMN product_id text,
  ADD COLUMN system boolean NOT NULL DEFAULT false;
CREATE INDEX IF NOT EXISTS forge_roles_product_idx
  ON public.forge_roles (tenant_id, product_id);
```

`lib.rs` 追加 `MigrationFragment::new(9, "role_product", include_str!("migrations/0009_role_product.sql"))`。
**开发期约定**：该增量迁移只服务于开发分支；合并前由 Task 25 的基线重置折叠进 `0001_baseline.sql`，不保留升级路径。

- [ ] **Step 2: 结构与仓储**

`RoleRecord` 在 `source_template_id` 后加：

```rust
#[serde(default, skip_serializing_if = "Option::is_none")]
pub product_id: Option<String>,
#[serde(default)]
pub system: bool,
```

`Default` 与 `RoleTemplateRecord::clone_into_role` 补 `product_id: None, system: false`。  
PG + Memory：`INSERT`/`ON CONFLICT UPDATE`/`role_from_row`/`ROLE_COLUMNS` 同步。  
`AdminFieldSpec`：`product_id`（只读）、`system`（只读）。

- [ ] **Step 3: 失败测试**

`crates/modules/platform/forge-module-system/tests/role_product.rs`：

```rust
#[tokio::test]
async fn system_role_round_trips_product_and_flag() {
    let catalog = MemoryCatalog::new();
    catalog.save_role(RoleRecord {
        id: "sys:p".into(), name: "P 管理员".into(), tenant_id: None,
        scope: RoleScope::Deployment, product_id: Some("p".into()),
        system: true, ..Default::default()
    }).await.unwrap();
    let row = catalog.get_platform_role("sys:p".into()).await.unwrap().unwrap();
    assert_eq!(row.product_id.as_deref(), Some("p"));
    assert!(row.system);
}
```

- [ ] **Step 4: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --test role_product
git add crates/modules/platform/forge-module-system
git commit -m "feat(role): 角色增加产品归属与系统标记"
```

### Task 2: 产品系统角色构造器

**Files:**
- Create: `crates/modules/platform/forge-module-system/src/role_product.rs`
- Modify: `crates/modules/platform/forge-module-system/src/lib.rs`（`pub mod role_product;`）

**Interfaces:**
- Produces:

```rust
pub fn deployment_system_role_id(product_id: &str) -> String;   // "sys:{product}"
pub fn tenant_system_role_id(tenant_id: &str, product_id: &str) -> String; // "{tenant}:sys:{product}"
pub fn product_menus(product: &Product, apps: &AppCatalog, menus: &[MenuRecord]) -> Vec<String>;
pub fn build_system_role(scope: RoleScope, tenant_id: Option<&str>, product: &Product, menus: Vec<String>, now: u64) -> RoleRecord;
pub fn system_role_display_name(product: &Product, existing_names: &[String]) -> String;
```

- [ ] **Step 1: 失败测试**

```rust
#[test]
fn explicit_product_menus_include_ancestors() { /* system/users -> system + system/users */ }
#[test]
fn all_mode_menus_cover_every_product_app() { /* mall+cms → 两应用全部菜单/按钮 */ }
#[test]
fn display_name_avoids_domain_collision() { /* 已有「商城管理员」→ 带 product_id 后缀 */ }
```

- [ ] **Step 2: 实现**

`product_menus`：explicit 用 `product.expanded_menu_ids(&by_id)`；all 用 `resolve_menu_app_key(...) ∈ product.apps` 过滤全部菜单（含按钮）。  
`build_system_role`：`system=true`，`builtin=false`，`sort=0`，`status=Active`；名称经 `system_role_display_name`。

- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --test role_product
git commit -am "feat(role): 产品系统角色构造器"
```

### Task 3: 产品保存派生部署系统角色并级联

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/products.rs`
- Modify: `crates/modules/platform/forge-module-system/src/role_product.rs`
- Test: `crates/modules/platform/forge-module-system/tests/role_product.rs`

**Interfaces:**
- Produces: `pub async fn sync_product_system_roles(catalog, users, inv, apps, product) -> Result<usize, String>`（部署角色 + 该产品所有租户角色重算）。

- [ ] **Step 1: 失败测试**

```rust
#[tokio::test]
async fn saving_product_materializes_system_roles() {
    let catalog: SharedCatalog = MemoryCatalog::shared();
    let users = Arc::new(MemoryUserDirectory::new());
    let inv = NoopSessionInvalidation;
    let apps = apps();
    let product = Product { id: "commerce.suite".into(), title: "商城".into(),
        apps: vec!["forge.app.mall".into()], home_path: "/biz/mall".into(), ..Default::default() };
    catalog.upsert_product(product.clone()).await.unwrap();
    let count = sync_product_system_roles(&catalog, &users, &inv, &apps, &product).await.unwrap();
    assert!(count >= 1);
    let deployment = catalog.get_platform_role(deployment_system_role_id("commerce.suite").into()).await.unwrap();
    assert!(deployment.is_some_and(|role| role.system && !role.menu_ids.is_empty()));
}
```

- [ ] **Step 2: 实现**

- `sync_product_system_roles`：
  1. 计算 `product_menus`；
  2. upsert `deployment_system_role_id`（名称冲突走 `system_role_display_name`）；
  3. `list_tenants()` 中分配了该产品的租户 → upsert `tenant_system_role_id`；
  4. 业务角色（`product_id==Some` 且 `system==false`）裁剪越界菜单并保存；
  5. 受影响成员走 `resync_role_holders` / `refresh_account_authz`（会话失效）。
- `create_product`/`update_product` 在 `upsert` 后调用（需要新增 `State(users)`、`State(inv)`）。
- `delete_product`：在现有 `product_in_use` 保护之外，删除该产品的部署系统角色与该产品的全部租户系统角色（此时已无分配）；业务角色按级联任务清理。

- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --test role_product
git commit -am "feat(product): 保存产品派生并级联系统角色"
```

### Task 4: 产品编辑器警告与级联提示

**Files:**
- Modify: `apps/forge-admin/web/src/modules/system/products/page.tsx`
- Test: `apps/forge-admin/web/tests/pages/product-editor-warning.test.tsx`（新建）

- [ ] **Step 1: 失败测试**：explicit 菜单缺少 `system.users/system.roles` 时出现警告文案；保存前出现"将影响租户/角色/会话"确认。
- [ ] **Step 2: 实现**：按 `menus` 勾选结果计算是否包含用户/角色管理菜单；仅警告不拦截；保存确认弹窗（`Modal.confirm`）。

- [ ] **Step 3: 运行与提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/pages/product-editor-warning.test.tsx
git commit -am "feat(web): 产品编辑器能力与级联提示"
```

### Task 5: 租户开通同步租户系统角色

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/tenants.rs`
- Modify: `crates/modules/platform/forge-module-system/src/role_product.rs`
- Test: `crates/modules/platform/forge-module-system/tests/role_product.rs`

**Interfaces:**
- Produces: `pub async fn sync_tenant_system_roles(catalog, apps, products, tenant_id, product_ids) -> Result<usize, String>`（只增不删；删除级联在 R5）。

- [ ] **Step 1: 失败测试**

```rust
#[tokio::test]
async fn tenant_sync_creates_system_role_per_product() {
    // tenant t1 已分配 commerce.suite
    let count = sync_tenant_system_roles(&catalog, &apps, &products, "t1", &["commerce.suite".into()]).await.unwrap();
    assert_eq!(count, 1);
    let role = catalog.get_role("t1".into(), tenant_system_role_id("t1", "commerce.suite")).await.unwrap();
    assert!(role.is_some_and(|row| row.system && row.product_id.as_deref() == Some("commerce.suite")));
}
```

- [ ] **Step 2: 实现**：`create_tenant` 与 `update_tenant` 在产品写入后调用（handler 已有 `State(apps)`/`State(products)`）。**不再克隆 builtin 管理员模板**（Task 22 删除 builtin）；管理员身份只由系统角色表达（见 Task 9 挂载）。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --lib tenant
git commit -am "feat(tenant): 开通与编辑同步租户系统角色"
```

### Task 6: 系统角色只读

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/system/roles.rs`
- Test: `crates/modules/platform/forge-module-system/tests/role_product.rs`

- [ ] **Step 1: 失败测试**：PUT/DELETE 系统角色 → `Forbidden("system_role_immutable")`。
- [ ] **Step 2: 实现**：`save_role_put`/`delete_role` 在 before/before-platform 分支检查 `system` 并拒绝；`save_role`（创建）强制 `system=false`、不接受客户端 `product_id`（产品由上下文/校验决定）。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --lib role_route_tests
git commit -am "feat(role): 系统角色只读保护"
```

### Task 7: 角色保存校验（产品上下文）

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/system/roles.rs`
- Test: `crates/modules/platform/forge-module-system/src/routes/system/mod.rs`（role_route_tests）

**Interfaces:**
- 租户业务角色：`role.product_id = 当前会话 product_id`（服务端赋值）。
- 部署业务角色：客户端或上下文提供的 `product_id` 必填；校验 ∈ 目录 + 菜单上限 +「只能授出自己持有」（超管豁免）。

- [ ] **Step 1: 失败测试**：当前产品未在租户已分配产品中 → `Forbidden("product_not_assigned")`；菜单超出产品上限 → `BadRequest("role_menu_out_of_product")`；部署域无产品 → `BadRequest("product_required")`。
- [ ] **Step 2: 实现**：`save_role`/`save_role_put` 按域分支校验；需 `State(apps)`、`State(products)`，用 `role_product::product_menus` 求交集。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --lib role_route_tests
git commit -am "feat(role): 业务角色按当前产品校验"
```

### Task 8: 角色页面产品化

**Files:**
- Replace: `apps/forge-admin/web/src/modules/system/roles/page.tsx`（由 15 行资源壳改为专用页）
- Modify: `apps/forge-admin/web/src/core/http/admin-api.ts`（roles 列表/保存类型补 `product_id/system`）
- Test: `apps/forge-admin/web/tests/roles/roles-product.test.tsx`（新建）

- [ ] **Step 1: 失败测试**：系统角色行只读、显示"跟随产品"；新建角色只显示当前产品的菜单树（`/admin/menus/tree`），默认全选、可取消。
- [ ] **Step 2: 实现**：专用页面：列表（名称/产品/系统标记/操作）；系统行禁用编辑删除；编辑器菜单树来自当前会话产品作用域的 `/admin/menus/tree`；保存 `{name, menu_ids, data_scope...}`（product_id 服务端赋值）。
- [ ] **Step 3: 运行与提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/roles/roles-product.test.tsx
git commit -am "feat(web): 角色管理按产品与系统角色"
```

---

## R2 租户管理员多选

### Task 9: 租户创建/编辑多管理员并分配系统角色

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/tenants.rs`
- Test: `crates/modules/platform/forge-module-system/src/routes/tenants.rs`（测试模块）

**Interfaces:**
- Produces: `CreateTenantBody { admin_user_ids: Vec<String> }`、`UpdateTenantBody { admin_user_ids: Option<Vec<String>> }`；**硬改名**，不保留 `admin_user_id`。

- [ ] **Step 1: 失败测试**

```rust
#[tokio::test]
async fn both_admins_get_the_product_system_role() {
    // create_tenant(admin_user_ids=[a,b], product_ids=[commerce.suite])
    let system_role = tenant_system_role_id("t1", "commerce.suite");
    for user in ["a", "b"] {
        let membership = catalog.get_membership(user.into(), "t1".into()).await.unwrap().unwrap();
        assert!(membership.role_ids.iter().any(|id| id == &system_role));
    }
}
```

- [ ] **Step 2: 实现**：`provision_new_tenant` 仍只接收 bootstrap 用户（首个）；系统角色创建后，对 `admin_user_ids` **全部**（含首个）执行成员关系 upsert：`role_ids` 并入该租户各产品系统角色 id，`refresh_account_authz`；不把平台运维账号默认写成租户成员。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --lib tenant
git commit -am "feat(tenant): 管理员支持多选"
```

### Task 10: 最后管理员守卫与审计

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/tenants.rs`
- Test: 同文件测试模块

- [ ] **Step 1: 失败测试**

```rust
#[tokio::test]
async fn cannot_remove_the_last_tenant_admin() {
    let err = update_tenant_with_admins(&["a"], &[]).await.unwrap_err();
    assert!(matches!(err, WebError::BadRequest(ref code) if code == "tenant_admin_required"));
}
#[tokio::test]
async fn removing_one_admin_revokes_their_sessions() {
    // update admin_user_ids from [a,b] to [a] → inv.revoked contains b
}
```

- [ ] **Step 2: 实现**：`update_tenant` 计算目标管理员集合：为空拒绝；差集移除——清理成员 `role_ids` 中系统角色、`refresh_account_authz`、`inv.revoke_user_sessions`；业务角色可保留；写审计 `tenant_admin.add/remove`。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --lib tenant
git commit -am "feat(tenant): 管理员守卫与审计"
```

### Task 11: 租户管理管理员多选 UI

**Files:**
- Modify: `apps/forge-admin/web/src/modules/system/tenants/page.tsx`
- Test: `apps/forge-admin/web/tests/pages/tenant-admins.test.tsx`（新建）

- [ ] **Step 1: 失败测试**：表单选两人 → payload `admin_user_ids`；编辑时回填。
- [ ] **Step 2: 实现**：把 `admin_user_id` Input 换为多选（`USER_SELECT_EDITOR` 复用）；列表列展示管理员。
- [ ] **Step 3: 运行与提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/pages/tenant-admins.test.tsx
git commit -am "feat(web): 租户管理员多选"
```

---

## R3 数据回填后切换产品入口

> **本波顺序：** Task 12（角色产品解析）→ Task 13（入口切换）→ Task 14（菜单）→ Task 15（前端下线）。无存量回填；合并期由 Task 25 基线重置收口。

### Task 12: 角色产品集合解析

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/apps.rs`（或 `role_product.rs`）
- Test: `crates/modules/platform/forge-module-system/tests/role_product.rs`

**Interfaces:**
- Produces: `pub(super) async fn role_product_ids(catalog, user, tenant: Option<&str>) -> Result<BTreeSet<String>, WebError>`
- **忽略** `builtin`（不通配产品）；只收集带 `product_id` 的角色（含 `system`）。

- [ ] **Step 1: 失败测试**

```rust
#[tokio::test]
async fn role_products_union_from_membership_roles() { /* sys:a + business:b → {a,b} */ }
#[tokio::test]
async fn builtin_role_does_not_grant_products() {
    // 仅 builtin、无 product_id 角色 → empty
}
```

- [ ] **Step 2: 实现**：租户：`get_membership` → `role_ids` → `get_role` → `product_id`；部署：`list_platform_memberships` → `get_platform_role`。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --test role_product
git commit -am "feat(auth): 角色产品集合解析"
```

### Task 13: 登录产品候选改用角色推导

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/apps.rs`（`resolve_login_product_binding`）
- Test: `crates/modules/platform/forge-module-system/src/routes/apps.rs` 测试

- [ ] **Step 1: 失败测试**

```rust
#[tokio::test]
async fn product_candidates_follow_roles_not_app_grants() {
    // user_apps 授 mall；成员角色仅含 product_id="content.suite"
    let binding = resolve_login_product_binding(&catalog, &apps, &products, &scope_single(), &account("u1"), &TenantBinding::tenant("t1")).await.unwrap();
    assert_eq!(binding.products.len(), 1);
    assert_eq!(binding.products[0]["id"], "content.suite");
}
#[tokio::test]
async fn super_admin_sees_all_catalog_products_without_roles() {
    let admin = account("root", ); // is_super_admin=true helper
    let binding = resolve_login_product_binding(&catalog, &apps, &products, &scope_single(), &admin, &TenantBinding::Global).await.unwrap();
    assert_eq!(binding.products.len(), products.entries().len());
}
```

- [ ] **Step 2: 实现**：
  - `is_super_admin` → 目录全量（唯一根例外）；
  - 否则候选 = `role_product_ids`（租户域再 ∩ `list_tenant_products`）∩ catalog；
  - `/admin/products/mine` 同步；错误码统一为 `no_product_granted`（删除旧 `no_app_granted`，前后端与 UPGRADING 同步）。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --lib product_binding
git commit -am "feat(auth): 产品入口由角色推导"
```

### Task 14: 菜单过滤移除用户应用授权维度

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/system/menus.rs`
- Test: `crates/modules/platform/forge-module-system/tests/menu_product_scope.rs`

- [ ] **Step 1: 失败测试**：无 user_apps、角色菜单含 mall 菜单 → 商城产品菜单可见；角色不含 → 隐藏；收缩 `features` → Hosted 菜单不可见。
- [ ] **Step 2: 实现**：`app_keys = product.apps`（去掉 `granted_app_keys` 交集）；RBAC 菜单仍经 `authorized_menu_tree`；Hosted 仍按 shell/`features`。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --test menu_product_scope
git commit -am "feat(menu): 菜单仅由产品与角色决定"
```

### Task 15: 下线用户-应用授权 UI 与产品访问报表

**Files:**
- Delete: `apps/forge-admin/web/src/modules/system/users/UserAppGrants.tsx`
- Modify: `apps/forge-admin/web/src/modules/system/users/page.tsx`
- Create: `apps/forge-admin/web/src/modules/system/users/ProductAccess.tsx`（只读，由用户角色推导产品并集）
- Test: `apps/forge-admin/web/tests/pages/users-page.test.tsx`（新建或更新）

**读路径收口（本波前端）：**

| 路径 | 本波 |
|---|---|
| 用户页「应用授权」按钮/弹窗 | 删除 |
| 只读「产品访问」 | 新增：按用户角色的 `product_id` 展示，无写入口 |
| `GET /admin/users/{id}/apps` | 本波保留仅供报表迁移，Task 20 删除 |

- [ ] **Step 1: 测试**：用户页不再渲染「应用授权」；「产品访问」只读展示角色推导结果。
- [ ] **Step 2: 实现**：删除写组件；报表从角色列表按 `product_id` 聚合，不调用 `user_apps` 接口。
- [ ] **Step 3: 运行与提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/pages/users-page.test.tsx
git commit -am "feat(web): 应用授权入口下线并展示产品访问"
```

### Task 16: 菜单缓存键三维

**Files:**
- Modify: `apps/forge-admin/web/src/runtime/menu-cache.ts`、`runtime/menu-context.tsx`
- Test: `apps/forge-admin/web/tests/shell/menu-cache.test.ts`

- [ ] **Step 1: 失败测试**：同 user+product 不同 tenant 互不命中；版本前缀升 `v6`。
- [ ] **Step 2: 实现**：键 `${V6}:${user}:${tenant}:${product}`；`identity.tenant_binding.tenant_id` 参与。
- [ ] **Step 3: 运行与提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/shell/menu-cache.test.ts
git commit -am "feat(web): 菜单缓存按租户与产品隔离"
```

### Task 17: 标签页键加租户

**Files:**
- Modify: `apps/forge-admin/web/src/runtime/tab-context.tsx`
- Test: `apps/forge-admin/web/tests/shell/tab-context.test.tsx`

- [ ] **Step 1: 失败测试**：不同租户同产品标签不串。
- [ ] **Step 2: 实现**：`tabStorageKey(user, tenant, product)`；切换后恢复各自标签。
- [ ] **Step 3: 运行与提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/shell/tab-context.test.tsx
git commit -am "feat(web): 标签页按租户与产品隔离"
```

### Task 18: 切换入口统一到用户菜单

**Files:**
- Modify: `apps/forge-admin/web/src/layout/HeaderActions.tsx`、`layout/TenantSwitcher.tsx`
- Test: `apps/forge-admin/web/tests/auth/switchers.test.tsx`（新建）

- [ ] **Step 1: 测试**：用户菜单在候选 >1 时同时出现「切换系统」「切换租户」；顶栏不再渲染租户 Select。
- [ ] **Step 2: 实现**：**必须**把顶栏 TenantSwitcher Select 收进用户菜单动作；产品切换与之并列、交互一致（选后轮换会话 / 清绑定按现有协议）。
- [ ] **Step 3: 运行与提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/auth/switchers.test.tsx
git commit -am "feat(web): 统一租户与产品切换入口"
```

---

## R5 级联收口与文档

### Task 19: 取消租户产品分配级联

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/tenants.rs`（update 流程）
- Test: `crates/modules/platform/forge-module-system/src/routes/tenants.rs`（测试模块）

- [ ] **Step 1: 失败测试**

```rust
#[tokio::test]
async fn unassigning_a_product_removes_its_roles() {
    // t1 原分配 commerce.suite，update 为 [] → 系统角色与业务角色删除
    let roles = catalog.list_roles("t1".into()).await.unwrap();
    assert!(roles.iter().all(|role| role.product_id.as_deref() != Some("commerce.suite")));
}
```

- [ ] **Step 2: 实现**：`update_tenant` 计算被移除产品；对每个移除产品：列出该租户该产品角色（系统+业务）→ 从成员剥离并 `refresh_account_authz` → 删除角色 → `inv.revoke_user_sessions`；审计 `tenant.product.remove`。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --lib tenant
git commit -am "feat(tenant): 取消产品分配级联清理"
```

### Task 20: 彻底删除用户-应用授权域

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/apps.rs`（删除 `list_user_apps` / `assign_user_app` / `remove_user_app` 与 `granted_app_keys` 的授权语义）
- Modify: `crates/modules/platform/forge-module-system/src/catalog/app_grants.rs`（删除存储 trait/实现）
- Modify: `crates/modules/platform/forge-module-system/src/routes/tenants.rs`（删除开通时写应用授权的逻辑）
- Modify: `apps/forge-admin/server/src/wiring/*`（若引用）
- Test: 删除对应路由/存储测试，补充"路由不存在/表不存在"的回归（断言 404）

- [ ] **Step 1: 失败测试**：`GET/POST/DELETE /admin/users/{id}/apps` 返回 404；引用 `forge_user_apps` 的代码无法编译。
- [ ] **Step 2: 实现**：删除路由与 CatalogStore 的 `AppGrantStore`；删除种子/开通写入；更新 OpenAPI 元数据；前端报表改走角色（表由 Task 25 基线重置移除）。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system
git commit -am "refactor(auth): 删除用户应用授权域"
```

### Task 21: 删除应用绑定旧模型

**Files:**
- Modify: `crates/runtime/forge-auth/src/session.rs`、`extract.rs`、`postgres.rs`（删除 `app_key` 字段与列）
- Modify: `crates/modules/platform/forge-module-system/src/routes/apps.rs`（删除 `bind_session_app`、`list_my_apps`、`resolve_menu_app` 回退）
- Modify: `crates/modules/platform/forge-module-system/src/routes/auth.rs`（登录/切换响应去掉 app 字段；错误码 `app_selection_required` → `product_selection_required`）
- Modify: `crates/runtime/forge-auth/src/extract.rs`（`evaluate_app_scope` 只依据产品绑定）
- Test: 相关单测/前端 latch 文案同步

- [ ] **Step 1: 失败测试**：未绑产品 → 403 `product_selection_required`；`/admin/session/app`、`/admin/apps` 404。
- [ ] **Step 2: 实现**：删除 `app_key`（会话、CurrentUser；列由 Task 25 基线重置移除）、单应用回退、旧错误码与前端 `app_selection_required` 分支。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-auth -p forge-module-system
git commit -am "refactor(auth): 删除应用绑定旧模型"
```

### Task 22: builtin 退场与模板清理

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/catalog/mod.rs`（`RoleRecord`/`RoleTemplateRecord` 删除 `builtin`）
- Modify: `authz_guard.rs`、`authz_sync.rs`、`role_model.rs`、`tenant_provision.rs`、种子与模板
- Test: rbac/role_model/seed 相关

- [ ] **Step 1: 失败测试**：不存在 builtin 分支；新租户不再生成通配管理员，管理员仅为系统角色。
- [ ] **Step 2: 实现**：删除 `builtin` 字段与所有通配分支（wildcard 只来自 `is_super_admin`；列由 Task 25 基线重置移除）；模板不带 builtin；租户开通只发系统角色。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system
git commit -am "refactor(auth): builtin 退场"
```

### Task 23: 产品目录必选、移除空目录回退

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/auth.rs`、`apps.rs`（删除空产品目录回退）
- Modify: `apps/forge-admin/server/src/host.rs`（single 模式同样强制产品目录非空）
- Test: `login_binding` / `product_binding`

- [ ] **Step 1: 失败测试**：产品目录为空 → 启动/登录失败并提示种子缺失。
- [ ] **Step 2: 实现**：删除 `product_id=None→应用作用域` 回退；启动校验产品目录非空（single 与 multi 一致）；种子保证默认产品存在。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-admin-server --lib seed
git commit -am "refactor(auth): 产品目录必选"
```

### Task 24: 最后超管只认 `is_super_admin`

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/authz_sync.rs`（`super_admin_ids`）
- Modify: `crates/modules/platform/forge-module-system/src/authz_guard.rs`（相关测试/注释）
- Test: `crates/modules/platform/forge-module-system/tests/authz_sync.rs`

- [ ] **Step 1: 失败测试**

```rust
#[tokio::test]
async fn builtin_tenant_admin_is_not_a_deployment_super() {
    // u1 持有 active builtin 租户角色、is_super_admin=false
    let supers = super_admin_ids(&catalog, &users).await.unwrap();
    assert!(!supers.contains(&"u1".to_string()));
}
#[tokio::test]
async fn super_admin_flag_still_counts() {
    // u2 is_super_admin=true → supers contains u2
}
```

- [ ] **Step 2: 实现**：`super_admin_ids` 只返回 active 且 `is_super_admin` 的账号；删除"builtin 持有者即超管"的规则；`would_remove_last_super_admin` 使用该集合；租户内的最后管理员保护由 Task 10 的守卫承担（与部署超管解耦）。
- [ ] **Step 3: 运行与提交**

```bash
RUST_MIN_STACK=134217728 CARGO_TARGET_DIR=target-stack cargo test -p forge-module-system --test authz_sync
git commit -am "refactor(auth): 最后超管只认 is_super_admin"
```

### Task 25: 基线重置（fresh database required）

**Files:**
- Modify: `apps/forge-admin/server/src/database/migrations/0001_baseline.sql`（删除 `forge_sessions.app_key`；`forge_user_apps` 若在宿主基线则删除）
- Modify: `crates/modules/platform/forge-module-system/src/migrations/0001_baseline.sql`（`forge_roles` 增加 `product_id/system`、删除 `builtin`；删除 `forge_user_apps` 表定义）
- Delete: `crates/modules/platform/forge-module-system/src/migrations/0009_role_product.sql`（折叠进基线；历史增量不再保留）
- Modify: `apps/forge-admin/server/src/seed/products.rs`（删除 v2 空表面回填逻辑；保留"仅插入缺失产品"的新库种子语义）
- Modify: `docs/UPGRADING.md`（fresh database required 步骤，引用 2026-12-12 先例）
- Test: `scripts/check-migrations.mjs --update-lock` 后全门禁

- [ ] **Step 1: 基线改写**：按上表修改两份基线；确认 `rg "app_key|user_apps|builtin"` 在 schema/会话/角色代码中为零（迁移文件与历史文档除外）。
- [ ] **Step 2: 刷新锁并重建开发库**

```bash
node scripts/check-migrations.mjs --update-lock
docker compose -f docker-compose.yml -f /tmp/forge-compose.local.yml down
docker volume rm base-admin_forge_pgdata
docker compose -f docker-compose.yml -f /tmp/forge-compose.local.yml up -d
```

- [ ] **Step 3: 启动验证**：`/ready` 200、种子生成产品/菜单、无旧模型列/表。
- [ ] **Step 4: 提交**

```bash
git add apps/forge-admin/server/src/database crates/modules/platform/forge-module-system/src/migrations apps/forge-admin/server/src/seed/products.rs docs/UPGRADING.md scripts/migrations.lock.json
git commit -m "refactor(schema): 角色产品化基线重置"
```

### Task 26: ADR / UPGRADING

**Files:**
- Modify: `docs/ADR/030-module-kind-and-app-scope.md`、`docs/ADR/031-foundational-multi-tenancy.md`、`docs/UPGRADING.md`
- Modify: `docs/superpowers/specs/2026-12-16-product-scope-and-domains-design.md`（Partially superseded 指针若尚未加）
- Modify: spec 状态 → `Approved`

- [ ] **Step 1: ADR-030 补段**：产品入口由角色 `product_id` 推导；超管=全目录；`user_apps` 不再作登录/菜单开通范围；角色属于产品且保存期校验上限。
- [ ] **Step 2: ADR-031 补段**：租户管理员=系统角色持有人；平台域不进租户；builtin 不通配产品入口；最后超管只认 `is_super_admin`。
- [ ] **Step 3: UPGRADING 新节（置顶升级顺序）**：`0009` → Seeder `forge.host.role-products` order 22 → 重登；行为变化列表；`user_apps` 写 deprecated。
- [ ] **Step 4: 门禁**

```bash
node scripts/check-docs-links.mjs && node scripts/check-docs-meta.mjs && node scripts/check-docs-claims.mjs
powershell -File scripts/check-standards.ps1 && powershell -File scripts/check-dep-edges.ps1 && node scripts/check-admin-frontends.mjs
```

- [ ] **Step 5: 提交**

```bash
git add docs && git commit -m "docs: 角色产品化 ADR 与升级说明"
```

---

## R6 运行时验证

### Task 27: 真实栈验证

**Files:** 无代码改动（验证记录写入 `.superpowers/sdd/.../progress.md`）。

- [ ] **Step 1: 构建与启动**

```bash
docker compose build api
docker compose -f docker-compose.yml -f /tmp/forge-compose.local.yml up -d --force-recreate --no-deps api
```

- [ ] **Step 2: 校验迁移与种子**：`forge_schema_migrations` 含 role_product；`forge_seed_history` 含 `forge.host.role-products`；`forge_roles` 存在 system 行；确认 Seeder 跑在入口逻辑生效的同一镜像内。
- [ ] **Step 3: 端到端**：
  - 超管无 user_apps 仍可选全产品；
  - admin 登录 → 选产品 → 菜单仅产品范围；
  - 创建租户（多产品、多管理员）→ 管理员子账号登录 → 选租户/产品 → 业务角色去退款 → 客服看不到退款；
  - 平台运维（部署系统角色）进产品；平台列表按租户筛选（不切成员）；
  - 多租户/多产品切换缓存不串；取消产品分配后角色清理。
- [ ] **Step 4: 记录结果并提交验证记录（不提交构建产物）。**

---

## 验证清单（全部完成后）

- [ ] `cargo test -p forge-module-system`、`-p forge-auth`、`-p forge-admin-server --lib` 全绿
- [ ] `cd apps/forge-admin/web && npx vitest run tests/shell tests/menu tests/auth tests/pages` 通过
- [ ] `check-standards` / `check-dep-edges` / `check-admin-frontends` / `check-migrations` / `check-tenant-schema` / docs 全绿
- [ ] 运行时验证：迁移、Seeder、登录、超管全目录、租户/产品切换、业务角色差异、缓存隔离、审计、`user_apps` 写拒绝
