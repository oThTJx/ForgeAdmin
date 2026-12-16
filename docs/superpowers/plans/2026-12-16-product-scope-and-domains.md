# 产品作用域与身份域 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把会话作用域从「单应用」升级为「产品」，拆分 `is_platform_admin` 为 `is_super_admin` + 身份域 + 权限码，并让平台应用可选进入产品，消除超管侧栏菜单堆叠。

**Architecture:** 一套 RBAC（域是参数）、一个根（`is_super_admin`）、两种身份域（tenant/platform）、产品作为会话作用域（产品 ⊃ 应用 ⊃ Hosted）。菜单归属仍由 `resolve_menu_app_key` 推导；产品绑定只收窄视图不授予权利。

**Tech Stack:** Rust (axum, sqlx/pg, Memory + Pg 双实现)、PostgreSQL 版本化迁移、React + Ant Design Pro (Vite)、Vitest。

**Spec:** [docs/superpowers/specs/2026-12-16-product-scope-and-domains-design.md](../specs/2026-12-16-product-scope-and-domains-design.md)

## Global Constraints

- Rust 版本按仓库 `rust-version = "1.88"`；不新增依赖。
- Schema 只走版本化迁移：系统模块 `crates/modules/platform/forge-module-system/src/migrations/NNNN_*.sql`；宿主 `apps/forge-admin/server/src/database/migrations/`；RLS `apps/forge-admin/server/src/database/rls/migrations/`。已应用版本不得修改。
- 菜单 id 禁止 `forge.app.*` 前缀；菜单归属只经 `resolve_menu_app_key`。
- 菜单子集授权只走角色 `menu_ids`，不新增授权表。
- 授权分层只做「产品上限 ∩ 角色授予」，不做保存期交叉校验：产品保存只校验自身菜单集（存在且经 `resolve_menu_app_key` 归属其 `app_key`），角色保存只走既有越权校验。交集为空是正常态（菜单静默隐藏、越界路由 `app_scope` 403），不报错、不建诊断表。
- 产品不下发权限码；`forge_users.permissions` 只按「部署角色 ∪ 当前租户角色」物化，不按产品裁剪。产品 `features`（Hosted 模块级，含非菜单面）与 `menu_scope`（菜单级）互不推导；`features` 未开时其 Hosted 菜单无条件消失。
- API Key 保持应用级；Member 路由（ADR-029）不改语义。
- 单租户模式（`FORGE_TENANT_MODE=single`）：所有人绑默认租户，平台域不启用。
- 提交信息使用中文；文档改动后跑 `node scripts/check-docs-links.mjs && node scripts/check-docs-meta.mjs && node scripts/check-docs-claims.mjs`。
- 结构改动后跑 `powershell -File scripts/check-standards.ps1`、`powershell -File scripts/check-dep-edges.ps1`、`node scripts/check-admin-frontends.mjs`。

---

## W0：语义拆分与基础数据（行为不变的收敛）

### Task 1: `is_platform_admin` 重命名为 `is_super_admin`

**Files:**
- Modify: `apps/forge-admin/server/src/database/migrations/0002_user_super_admin.sql`（新建）
- Modify: `apps/forge-admin/server/src/database/schema.rs`（`host_migrations()`）
- Modify: Rust 全仓引用（约 120 处）、`apps/forge-admin/web/src/core/platform/types.ts`、`apps/forge-admin/web/src/core/auth/tenant-mode.ts`

**Interfaces:**
- Produces: `UserAccount.is_super_admin: bool`；`is_super_admin(&UserAccount) -> bool`；`is_super_admin_actor(&CurrentUser) -> bool`；identity JSON 字段 `is_super_admin`。

- [ ] **Step 1: 写迁移**

```sql
-- apps/forge-admin/server/src/database/migrations/0002_user_super_admin.sql
ALTER TABLE public.forge_users RENAME COLUMN is_platform_admin TO is_super_admin;
```

在 `schema.rs` 的 `host_migrations()` 追加 `Migration::new(2, "user-super-admin", include_str!("migrations/0002_user_super_admin.sql").to_string())`。

- [ ] **Step 2: 全仓改名（排除已冻结的迁移）**

```bash
rg -l "is_platform_admin" crates apps \
  --glob '!apps/forge-admin/server/src/database/migrations/**' \
  --glob '!apps/forge-admin/server/src/database/rls/migrations/**' \
  | xargs sed -i 's/is_platform_admin/is_super_admin/g'
rg -n "is_platform_admin" apps/forge-admin/server/src/database/migrations/0001_baseline.sql
```

`0001_baseline.sql` 必须保持历史原样（含旧的 `is_platform_admin` 列），由新迁移 `0002` 完成重命名；`crates/runtime/forge-auth/src/postgres.rs` 的 ensure DDL 随 sed 更新。

- [ ] **Step 3: 运行编译与相关测试**

```bash
cargo check -p forge-admin-server
cargo test -p forge-module-system --lib tenant_scope
```

Expected: 编译通过；`tenant_scope` 测试通过（`actor_access` 语义暂不变）。

- [ ] **Step 4: 更新种子与前端类型**

`apps/forge-admin/server/src/seed/mod.rs` 中管理员账号字段改名；`types.ts` 的 `is_platform_admin?` 改为 `is_super_admin?`；`tenant-mode.ts` 引用同步。

- [ ] **Step 5: 提交**

```bash
git add apps/forge-admin/server/src/database/migrations/0002_user_super_admin.sql apps/forge-admin/server/src/database/schema.rs crates apps/forge-admin/web/src
git commit -m "refactor(auth): is_platform_admin 更名为 is_super_admin"
```

### Task 2: RBAC 域化（角色与成员关系加 scope）

**Files:**
- Create: `crates/modules/platform/forge-module-system/src/migrations/0007_rbac_domains.sql`
- Modify: `crates/modules/platform/forge-module-system/src/catalog/mod.rs`（`RoleRecord`、`CatalogStore` 方法）
- Modify: `crates/modules/platform/forge-module-system/src/catalog/membership.rs`（`UserTenantMembership`）
- Modify: `crates/modules/platform/forge-module-system/src/catalog/memory_roles.rs`、`pg_catalog/pg_roles.rs`、`pg_catalog/pg_memberships.rs`
- Modify: `crates/modules/platform/forge-module-system/src/lib.rs`（`migration_fragments`）
- 不改 RLS：`forge_roles` / `forge_user_tenants` 在 `rls/0001_policies.sql` 的 `exempt` 清单内，保持无策略，隔离靠查询域过滤。

**Interfaces:**
- Produces:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoleScope { Deployment, Tenant }

pub struct RoleRecord {
    pub scope: RoleScope,
    pub tenant_id: Option<String>,   // Tenant: Some; Deployment: None
    // 其余字段不变
}

pub struct UserTenantMembership {
    pub scope: RoleScope,
    pub tenant_id: Option<String>,
    // 其余字段不变
}
```

- Consumes: 现有 `save_role` / `delete_role` / `list_roles` / 成员读写。

- [ ] **Step 1: 写迁移**

```sql
-- 0007_rbac_domains.sql
ALTER TABLE public.forge_roles ADD COLUMN scope text NOT NULL DEFAULT 'tenant';
ALTER TABLE public.forge_roles ALTER COLUMN tenant_id DROP NOT NULL;
ALTER TABLE public.forge_roles DROP CONSTRAINT forge_roles_tenant_nonempty;
ALTER TABLE public.forge_roles
  ADD CONSTRAINT forge_roles_scope_check CHECK (scope IN ('deployment','tenant'));
ALTER TABLE public.forge_roles
  ADD CONSTRAINT forge_roles_scope_tenant_check
  CHECK ((scope = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
      OR (scope = 'deployment' AND tenant_id IS NULL));
-- 现有唯一约束是 CONSTRAINT，不是裸索引
ALTER TABLE public.forge_roles DROP CONSTRAINT IF EXISTS forge_roles_tenant_name_key;
CREATE UNIQUE INDEX forge_roles_domain_name_key
  ON public.forge_roles (scope, tenant_id, name) NULLS NOT DISTINCT;

ALTER TABLE public.forge_user_tenants ADD COLUMN scope text NOT NULL DEFAULT 'tenant';
ALTER TABLE public.forge_user_tenants ALTER COLUMN tenant_id DROP NOT NULL;
ALTER TABLE public.forge_user_tenants DROP CONSTRAINT forge_user_tenants_tenant_nonempty;
ALTER TABLE public.forge_user_tenants
  ADD CONSTRAINT forge_user_tenants_scope_check CHECK (scope IN ('deployment','tenant'));
ALTER TABLE public.forge_user_tenants
  ADD CONSTRAINT forge_user_tenants_scope_tenant_check
  CHECK ((scope = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
      OR (scope = 'deployment' AND tenant_id IS NULL));
-- 主键包含 tenant_id，NULL 不允许；改为域唯一索引
ALTER TABLE public.forge_user_tenants DROP CONSTRAINT forge_user_tenants_pkey;
CREATE UNIQUE INDEX forge_user_tenants_domain_key
  ON public.forge_user_tenants (user_id, scope, tenant_id) NULLS NOT DISTINCT;
```

配套代码改动（同任务内完成）：

- `pg_catalog/pg_memberships.rs`：INSERT 增加 `scope`，冲突目标改
  `ON CONFLICT (user_id, scope, tenant_id)`；
- `catalog/membership.rs`：`MembershipMap` 键从 `(user_id, tenant_id)` 改为 `(user_id, scope, tenant_id_or_default)`；
  新增 `get_platform_membership(user_id)`；`sort_by` 对 `Option` 排序；
- `RoleRecord` 已有 `Default` impl；`UserTenantMembership` **没有**，补 `Default` derive/impl；
- 仓储文档注释（`RoleRecord` 上方"always owned by a real tenant"）同步改写。

RLS 保持豁免：不要为 `forge_roles` / `forge_user_tenants` 添加策略（它们在 `0001_policies.sql` 的 `exempt` 清单内，当前 `relrowsecurity = false`）。域隔离由仓储查询与 handler 校验保证。

- [ ] **Step 2: 写失败测试（双实现契约）**

在 `crates/modules/platform/forge-module-system/tests/` 新建 `rbac_domains.rs`：

```rust
#[tokio::test]
async fn deployment_role_survives_tenant_scoped_listing() {
    let catalog = MemoryCatalog::new();
    let role = RoleRecord { scope: RoleScope::Deployment, tenant_id: None,
        id: "platform.ops".into(), name: "平台运营".into(),
        menu_ids: vec!["system.users".into()], ..RoleRecord::default() };
    catalog.save_role(role.clone()).await.unwrap();
    assert!(catalog.list_roles("default".into()).await.unwrap().is_empty());
    assert_eq!(catalog.list_platform_roles().await.unwrap().len(), 1);
}

#[tokio::test]
async fn deployment_builtin_role_is_rejected() {
    let catalog = MemoryCatalog::new();
    let role = RoleRecord { scope: RoleScope::Deployment, tenant_id: None,
        id: "platform.root".into(), name: "平台根".into(), builtin: true,
        ..RoleRecord::default() };
    assert!(catalog.save_role(role).await.is_err());
}

#[tokio::test]
async fn platform_role_for_user_with_tenant_membership_is_rejected() {
    // 已有 tenant 成员关系 → 授予 deployment 角色/成员关系返回错误
}
```

- [ ] **Step 3: 运行确认失败**

```bash
cargo test -p forge-module-system --test rbac_domains
```

Expected: 编译失败（`RoleScope` / `list_platform_roles` 不存在）。

- [ ] **Step 4: 实现仓储与约束**

- `RoleRecord`/`UserTenantMembership` 加字段；
- 新增 `CatalogStore::list_platform_roles()`、`save_membership`/`list_platform_memberships()`（Pg + Memory 双实现）；
- `save_role` 校验 scope/tenant 组合，并拒绝 `scope=deployment && builtin=true`；
- 部署域角色/成员关系授予前校验目标用户无租户成员关系；
- `delete_role(id)` 按 id 删除（不再依赖 tenant_id 前缀）；
- **调用点清扫**（这次改动面最大，必须一次性做完）：

```bash
rg -n "list_roles\(|delete_role\(|save_role\(|membership\.tenant_id|list_active_memberships_for_user" crates apps
```

逐处改为 Option/域签名，覆盖：登录解析、`tenant_provision`、`authz_sync`、`routes/system/roles.rs`、`routes/users/*`、`pg_catalog/pg_roles.rs`、`pg_catalog/pg_memberships.rs`、仪表盘统计、测试夹具。

- [ ] **Step 5: 运行测试并提交**

```bash
cargo test -p forge-module-system --test rbac_domains
cargo test -p forge-module-system --lib role_model
git add crates/modules/platform/forge-module-system apps/forge-admin/server/src/database
git commit -m "feat(rbac): 角色与成员关系按身份域参数化"
```

### Task 3: 平台域权限物化与超管根

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/authz_sync.rs`
- Modify: `crates/modules/platform/forge-module-system/src/role_model.rs`
- Modify: `crates/modules/platform/forge-module-system/src/tenant.rs`
- Test: `crates/modules/platform/forge-module-system/tests/rbac_domains.rs`（追加）

**Interfaces:**
- Produces: `refresh_account_authz` 汇总「会话域」的角色；`is_super_admin` 仍是唯一通配来源。
- Consumes: Task 2 的 scope 仓储。

- [ ] **Step 1: 写失败测试**

```rust
#[tokio::test]
async fn deployment_role_contributes_permissions_without_tenant() {
    let catalog = MemoryCatalog::new();
    let role = RoleRecord { scope: RoleScope::Deployment, tenant_id: None,
        id: "platform.ops".into(), name: "平台运营".into(),
        menu_ids: vec!["system.users".into()], ..RoleRecord::default() };
    catalog.save_role(role.clone()).await.unwrap();
    catalog.save_membership(UserTenantMembership {
        scope: RoleScope::Deployment, tenant_id: None,
        user_id: "u1".into(), role_ids: vec!["platform.ops".into()],
        status: MembershipStatus::Active, permissions: vec![],
        ..UserTenantMembership::default()
    }).await.unwrap();
    let user = load_account(&catalog, "u1").await;
    assert!(user.permissions.iter().any(|p| p == "system.user.access"));
}
```

- [ ] **Step 2: 实现物化**

- `authz_sync` 按「部署角色 ∪ 当前租户角色」计算账户权限缓存；无租户账户只取部署角色；
- `super_admin_ids`：`is_super_admin` 或部署域 builtin 角色持有者；
- 保留目标保护：`would_remove_last_super_admin`、`validate_user_mutation` 不变。

- [ ] **Step 3: 运行并提交**

```bash
cargo test -p forge-module-system --test rbac_domains
git add crates/modules/platform/forge-module-system/src/authz_sync.rs crates/modules/platform/forge-module-system/src/role_model.rs
git commit -m "feat(rbac): 平台域权限物化与超管根判定"
```

### Task 4: 平台级路由守卫改为「域 + 权限码」

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/tenants.rs`（`require_console_admin`，5 处）
- Modify: `crates/modules/platform/forge-module-system/src/routes/products.rs`（5 处）
- Modify: `crates/modules/platform/forge-module-system/src/routes/apps.rs`（`assign_user_app` 等控制台写路径）
- Test: `crates/modules/platform/forge-module-system/tests/console_guard.rs`（新建）

**边界（避免误伤租户自助）：**
- 只有 `tenants.rs` / `products.rs` / `apps.rs` 的控制台写路径加「域 + 权限码」双守卫。
- `routes/system/users|roles|depts|dicts.rs` **不得**加平台域守卫：租户管理员通过平台应用的菜单子集使用它们，现有按 `actor_access` 的租户内隔离保持不变。

**Interfaces:**
- Produces: `require_platform_domain(&CurrentUser) -> Result<(), WebError>`（`TenantBinding::Global` 才通过）与既有 `require_perm` 组合。
- 删除 `require_console_admin`。

- [ ] **Step 1: 写失败测试**

```rust
#[tokio::test]
async fn tenant_admin_cannot_list_tenants_even_with_code() {
    // 租户会话 + system.tenant.access → 403 platform_domain_required
}
```

- [ ] **Step 2: 实现**

```rust
pub(super) fn require_platform_domain(user: &CurrentUser) -> Result<(), WebError> {
    match user.tenant {
        forge_auth::TenantBinding::Global => Ok(()),
        _ => Err(WebError::Forbidden("platform_domain_required".into())),
    }
}
```

租户/产品/应用管理路由：`require_platform_domain(&user)?; require_perm(&user, "<code>")?;`。超管通过权限通配，不单独放行。

- [ ] **Step 3: 运行并提交**

```bash
cargo test -p forge-module-system --test console_guard
git commit -am "refactor(system): 平台级路由按域与权限码守卫"
```

### Task 5: 产品模型放开平台应用 + surface 字段

**Files:**
- Create: `crates/modules/platform/forge-module-system/src/migrations/0008_product_surface.sql`
- Modify: `crates/modules/platform/forge-module-system/src/lib.rs`（`migration_fragments` 注册 0007/0008）
- Modify: `crates/modules/platform/forge-module-system/src/product_catalog.rs`（`Product::validate`、`Product` 字段 + `menu_scope`）
- Modify: `crates/modules/platform/forge-module-system/src/pg_catalog/pg_products.rs`（读取/写入 icon、sort、home_path、menu_mode、menu_scope）
- Modify: `crates/modules/platform/forge-module-system/src/catalog/memory_products.rs`（同上）
- Modify: `crates/modules/platform/forge-module-system/src/tenant_provision.rs`（新建租户默认分配「租户管理」产品 + 授予 bootstrap 用户产品应用）
- Modify: `crates/modules/platform/forge-module-system/src/routes/products.rs`（`product_options`、产品保存校验）
- Modify: `apps/forge-admin/products.toml`
- Create: `apps/forge-admin/server/src/seed/products.rs`（ProductSeeder）
- Modify: `apps/forge-admin/server/src/seed/registry.rs`、`seed/mod.rs`（版本断言）
- Modify: `apps/forge-admin/web/src/modules/system/products/page.tsx`
- Test: `crates/modules/platform/forge-module-system/src/product_catalog.rs`（单测）、`apps/forge-admin/server/tests/seed_defaults.rs`

**Interfaces:**
- Produces:

```rust
pub struct Product {
    pub id: String,
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    #[serde(default)] pub icon: Option<String>,
    #[serde(default)] pub sort: i32,
    #[serde(default)] pub home_path: String,
    pub apps: Vec<String>,
    #[serde(default)] pub includes: Vec<ProductInclude>,
    #[serde(default)] pub features: Vec<String>,
}
```

- [ ] **Step 1: 写失败测试**

```rust
#[test]
fn platform_app_can_join_product() {
    let apps = catalog_with(["forge.app.platform", "forge.app.mall"]);
    let p = product("platform.console", &["forge.app.platform"]);
    assert!(ProductCatalog::build(vec![p], &apps).is_ok());
}

#[test]
fn explicit_mode_with_empty_scope_is_rejected() {
    let apps = catalog_with(["forge.app.platform"]);
    let mut p = product("tenant.admin", &["forge.app.platform"]);
    p.menu_mode = ProductMenuMode::Explicit;
    p.menu_scope = vec![];
    assert!(ProductCatalog::build(vec![p], &apps).is_err());
}
```

删除 `platform_app_fails` 测试。

- [ ] **Step 2: 改实现**

- `validate` 去掉 `entry.platform` 拒绝；
- `product_options` 不再跳过 platform 条目；
- `Product` 增加菜单模式与集合：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductMenuMode { All, Explicit }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductMenuScope {
    pub app_key: String,
    #[serde(default)]
    pub menu_ids: Vec<String>,
}

pub struct Product {
    // ...existing fields
    #[serde(default = "default_menu_mode")]
    pub menu_mode: ProductMenuMode, // 默认 All（新建产品选应用即全选）
    #[serde(default)]
    pub menu_scope: Vec<ProductMenuScope>,
}
```

- 迁移：

```sql
ALTER TABLE public.forge_products
  ADD COLUMN icon text, ADD COLUMN sort integer NOT NULL DEFAULT 0,
  ADD COLUMN home_path text NOT NULL DEFAULT '',
  ADD COLUMN menu_mode text NOT NULL DEFAULT 'all'
    CHECK (menu_mode IN ('all','explicit'));

CREATE TABLE IF NOT EXISTS public.forge_product_menu_scope (
    product_id text NOT NULL REFERENCES public.forge_products(id) ON DELETE CASCADE,
    app_key    text NOT NULL,
    menu_id    text NOT NULL,
    PRIMARY KEY (product_id, app_key, menu_id)
);
```

- 保存校验（`explicit` 模式）：
  - `menu_scope.app_key` 必须属于该产品 `apps`；
  - 每个应用至少一条菜单，否则 `BadRequest("product_menu_scope_empty")`；
  - 菜单 id 必须存在于当前菜单表；**禁止**把空集解释为全部；
  - 菜单 id 必须经 `resolve_menu_app_key` 归属到该 `menu_scope.app_key`，禁止跨应用授菜单（`product_menu_scope_cross_app`）；
  - 产品保存**不**校验角色是否引用这些菜单（角色不绑产品，交集在运行期求）。
- 存储读写必须同步：`pg_products::upsert_product` 目前只写 title 字段，需补
  `icon/sort/home_path/menu_mode` 与 `forge_product_menu_scope` 的整表替换；`list_products`/memory 实现同步。
  `upsert_product` 已自带 `product_catalog_version + 1` 与 `pg_notify`，ProductSeeder 直接复用它即可。
- `products.toml` 的 TOML 键必须与结构字段一致（用 `menu_ids`，不要写 `menus`）：

```toml
[[product]]
id = "platform.console"
title = "平台管理"
apps = ["forge.app.platform"]
home_path = "/dashboard"
menu_mode = "all"

[[product]]
id = "tenant.admin"
title = "租户管理"
apps = ["forge.app.platform"]
home_path = "/system/users"
menu_mode = "explicit"
[[product.menu_scope]]
app_key = "forge.app.platform"
menu_ids = ["system.users", "system.roles", "system.depts", "settings.general"]

[[product]]
id = "commerce.suite"
title = "商城系统"
apps = ["forge.app.mall", "forge.app.cms"]
home_path = "/biz/mall"
menu_mode = "all"
```

- `provision_new_tenant`：
  - multi 模式产品集合默认追加 `tenant.admin`（若运营显式停用则跳过）；
  - 为 bootstrap 用户写入 `forge_user_apps`（scope=tenant），值 = 产品 apps ∪ 现有已授权应用，
    否则租户管理员会因"无应用授权"登录失败（现状 provision 不写应用授权）。
- 产品目录编辑页：选择应用时**默认勾选该应用全部菜单**；取消勾选保存为 `menu_mode = explicit` 的明确集合，任一应用被清空则阻止保存。

- [ ] **Step 3: 存量库种子（必须，否则老部署永远没有平台产品）**

`ProductRegistry::load` 只在产品表为空时写种子；新增 `platform.console` 不会自动落库。实现 `ProductSeeder`：

```rust
// apps/forge-admin/server/src/seed/products.rs
pub struct ProductSeeder { pub catalog: SharedCatalog, pub products: Vec<Product> }
impl Seeder for ProductSeeder {
    fn id(&self) -> &'static str { "forge.host.products" }
    fn version(&self) -> u64 { 1 }
    fn order(&self) -> i32 { 15 } // 在 menus(10) 之后、admin(20) 之前
    fn checksum(&self) -> &str { "v1-product-surface-and-platform-console" }
    // run(): 按 id upsert 缺失产品，写入后 bump product_catalog_version 触发 LISTEN/NOTIFY 刷新
}
```

注册到 `seed/registry.rs`，并在 `seed/mod.rs` 的版本断言里固定 `version() == 1`。测试：空库跑种子后有 `platform.console`；已有产品库只补缺失 id、不覆盖运营改过的产品。

- [ ] **Step 4: 前端产品表单补 icon/sort/home_path 三个字段（沿用现有 Form.Item 模式）**

- [ ] **Step 5: 运行并提交**

```bash
cargo test -p forge-module-system --lib product
cargo test -p forge-admin-server --test seed_defaults
git commit -am "feat(product): 平台应用可选进入产品并增加 surface 与存量种子"
```

---

## W1：服务端产品作用域

### Task 6: 会话绑定产品

**Files:**
- Create: `apps/forge-admin/server/src/database/migrations/0003_session_product.sql`
- Modify: `apps/forge-admin/server/src/database/schema.rs`、`crates/runtime/forge-auth/src/session.rs`、`postgres.rs`、`extract.rs`
- Modify: `crates/modules/platform/forge-module-system/src/routes/apps.rs`（`resolve_login_app_binding` → 产品解析）
- Modify: `crates/modules/platform/forge-module-system/src/routes/auth.rs`（identity payload）
- Test: `crates/modules/platform/forge-module-system/tests/product_binding.rs`（新建）

**Interfaces:**
- Produces:

```rust
pub struct SessionRecord { /* 既有字段 */ pub product_id: Option<String> }

pub struct ProductBinding {
    pub product_id: Option<String>,
    pub products: Vec<Value>,       // 选择页卡片（含 icon/sort/home_path）
    pub selection_required: bool,
}

pub(super) async fn resolve_login_product_binding(...) -> Result<ProductBinding, WebError>
```

- 语义变化（本任务同时落地）：
  - `granted_app_keys` 不再按超管 flag 返回全部应用：**部署域应用授权**（`forge_user_apps.scope = deployment`）∪ 本租户租户域授权；`is_super_admin` 才返回全部应用；
  - Global 登录门禁从 flag 改为「无租户成员关系」：任何未绑租户的后台用户获得 Global 会话，权限完全来自平台域角色；单租户模式下仍统一绑默认租户。

- [ ] **Step 1: 迁移与结构**

```sql
ALTER TABLE public.forge_sessions ADD COLUMN product_id text;
```

`SessionRecord` 增加字段；所有构造点（登录、MFA、bind、refresh）补 `product_id`。

- [ ] **Step 2: 失败测试**

```rust
#[tokio::test]
async fn tenant_with_two_products_requires_selection() { /* selection_required == true */ }
#[tokio::test]
async fn tenant_with_one_product_binds_directly() { /* product_id == Some(...) */ }
#[tokio::test]
async fn non_super_user_without_tenant_gets_global_session() { /* tenant == Global, 权限来自部署角色 */ }
#[tokio::test]
async fn single_mode_binds_default_tenant_for_every_user() { /* tenant == Tenant(default) */ }
```

- [ ] **Step 3: 实现登录解析**

产品候选 = 租户已购产品 ∩ 用户授权应用（产品 apps 与用户授权应用有交集即候选）；平台域 = 部署授权产品；超管 = 全部产品。单产品直绑，多产品 `selection_required = true`，零产品 → `no_app_granted`。

**Global 会话的数据范围**：平台域会话不再读取 `attrs.tenant` 做上下文（当前 `actor_access` 会据此收窄到某租户）；
Global = 部署级全量，租户只通过查询过滤。登录流程需清除/忽略平台用户的租户 attrs，并加测试锁定。

**错误码兼容**：路由中间件的未绑定 403 继续使用 `app_selection_required` 字符串（客户端 latch 与测试已依赖），语义改为「需要选择产品」；前端收到后跳 `/select-product`。不新增第二套错误码。

`POST /admin/session/product`（新路由，OpenAPI 元数据必须同步添加）轮换会话并绑定 `product_id`；`GET /admin/products/mine` 返回候选产品（含 icon/sort/home_path）。

- [ ] **Step 4: identity payload**

`/auth/me` 增加 `domain`、`is_super_admin`、`product_id`、`products`；保留 `tenant_binding`；`memberships`（租户名列表）对所有租户域用户返回，供租户切换器使用。

- [ ] **Step 5: 运行并提交**

```bash
cargo test -p forge-module-system --test product_binding
git commit -am "feat(auth): 会话绑定产品并暴露身份域"
```

### Task 7: 菜单按产品应用集过滤

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/app_catalog.rs`（新增 `filter_menus_by_apps`）
- Modify: `crates/modules/platform/forge-module-system/src/routes/system/menus.rs`
- Test: `crates/modules/platform/forge-module-system/tests/menu_product_scope.rs`（新建）

**Interfaces:**
- Produces: `filter_menus_by_apps(menus: Vec<MenuRecord>, app_keys: &BTreeSet<String>, catalog: &AppCatalog) -> Vec<MenuRecord>`；`filter_menus_by_app` 改为其单元素封装；菜单树节点输出新增 `app_key: Option<String>`（`resolve_menu_app_key` 结果），供前端按应用分组。

- [ ] **Step 1: 失败测试**

```rust
#[test]
fn product_union_keeps_mall_and_cms_menus_only() {
    // apps = {mall, cms}；结果含 商城管理/内容管理，不含 CRM/平台菜单
}
```

- [ ] **Step 2: 实现与接线**

`menus_tree`：

```text
app_keys = product.apps ∩ granted_apps(user)
all = filter_menus_by_apps(listed, &app_keys, catalog)
if product.menu_mode == Explicit:
    all = all.filter(|m| product.menu_scope.contains(resolve_menu_app_key(m), m.id))
```

删除超管跳过过滤分支；删除 `resolve_menu_app` 中「未绑定超管回落到平台应用」的分支——未绑定产品一律返回
`app_selection_required`。Shell pack 投影按各应用视图执行（`project_shell_menus` 对每个 app 视图合并）。

交集为空是正常态：菜单静默隐藏，路由仍按 `app_scope` 403；不新增诊断表。`user.permissions` 不按产品裁剪，
产品上限只影响菜单视图与路由作用域。

- [ ] **Step 3: 运行并提交**

```bash
cargo test -p forge-module-system --test menu_product_scope
git commit -am "feat(menu): 按产品应用集过滤菜单"
```

### Task 8: 路由作用域与壳解析按产品并集

**Files:**
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`（`app_scope_layer`）
- Modify: `crates/modules/platform/forge-module-system/src/shell_resolver.rs`
- Test: `apps/forge-admin/server/tests/app_scope_product.rs`（新建）

**Interfaces:**
- Produces: `ShellResolver::resolve_product(tenant, product) -> ResolvedProductShell { allowed_prefixes: Vec<String>, features: BTreeSet<String> }`。

- [ ] **Step 1: 失败测试**

```rust
async fn route_inside_second_app_of_product_is_allowed() { /* /admin/cms 200 */ }
async fn route_outside_product_is_denied() { /* /admin/crm 403 */ }
```

- [ ] **Step 2: 实现**

`app_scope_layer`：会话 `product_id` → 产品 apps ∩ granted → 对每个 app 调 `shell_resolver.resolve` → 前缀并集 → `evaluate_app_scope`。删除超管短路分支（Task 4 的域判定保留在 console 路由上）。

Hosted features 限定在产品 `features` 内（`entitled_features` 增加 product 过滤参数）。

**全局路径审计**：核对 `GLOBAL_ADMIN_PREFIXES`（`/admin/apps`、`/admin/session`、`/admin/menus`、`/admin/meta` 等）在产品作用域下是否仍应豁免；`/admin/menus` 目前豁免，需确认菜单管理页仍只对平台域可见（靠菜单授权而非路由作用域）。

API Key 请求的合成会话 `app_key = None`：维持现有 fail-closed 行为（未绑定 → `app_selection_required`），不改 API Key 模型。

- [ ] **Step 3: 运行并提交**

```bash
cargo test -p forge-admin-server --test app_scope_product
git commit -am "feat(scope): 路由作用域按产品应用并集计算"
```

### Task 9: 租户切换收敛

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/auth.rs`（`resolve_login_tenant_binding`、切租户 handler）
- Test: `crates/modules/platform/forge-module-system/tests/tenant_switch.rs`（新建）

**Interfaces:**
- Produces: 切租户仅允许 `TenantBinding::Tenant` 且目标 ∈ 用户 active 成员关系；切换后 `product_id = None`。

- [ ] **Step 1: 失败测试**

```rust
async fn platform_session_switch_is_rejected() { /* 403 platform_domain_required */ }
async fn switch_clears_product_binding() { /* product_id == None, selection_required */ }
```

- [ ] **Step 2: 实现**

删除「超管切租户重绑应用」分支；切换轮换会话、清产品；前端重进选择页由 Task 12 承接。

- [ ] **Step 3: 运行并提交**

```bash
cargo test -p forge-module-system --test tenant_switch
git commit -am "refactor(auth): 租户切换限定租户域并重置产品绑定"
```

### Task 10: 列表查询的租户过滤维度

**Files:**
- Modify: `crates/contracts/forge-contracts/src/data/query.rs`（`tenant_id` 过滤字段）
- Modify: `crates/modules/platform/forge-module-system/src/routes/users/mod.rs`、`routes/monitor.rs`、`routes/tenants.rs`（平台域列表）
- Test: `crates/modules/platform/forge-module-system/tests/tenant_filter.rs`（新建）

**Interfaces:**
- Produces: `ListQuery { ..., tenant_id: Option<String> }`；平台域生效，租户域拒绝（`Forbidden("tenant_filter_not_allowed")`）。

- [ ] **Step 1: 失败测试**

```rust
async fn platform_actor_filters_by_tenant() { /* 只返回 tenant=t1 的行 */ }
async fn tenant_actor_cannot_override_tenant() { /* 403 */ }
```

- [ ] **Step 2: 实现**

接线 `GET /admin/users`、`GET /admin/monitor/sessions`、`GET /admin/audit` 三个列表；SQL 追加 `AND tenant_id = $n`；确认 `tenant_id` 索引存在（缺失则补迁移）。

- [ ] **Step 3: 运行并提交**

```bash
cargo test -p forge-module-system --test tenant_filter
git commit -am "feat(query): 平台域列表支持租户过滤维度"
```

---

## W2：前端

### Task 11: 身份域类型与登录跳转

**Files:**
- Modify: `apps/forge-admin/web/src/core/platform/types.ts`、`core/auth/identity.ts`、`runtime/auth/auth-provider.tsx`、`core/auth/post-login-nav.ts`
- Test: `apps/forge-admin/web/tests/auth/post-login.test.tsx`（新建）

- [ ] **Step 1: 写失败测试**：`selection_required=true` → `/select-product`；单产品 → `home_path`。
- [ ] **Step 2: 实现**：Identity 增加 `domain`、`is_super_admin`、`product_id`、`products`；跳转按 `product_selection_required`。
- [ ] **Step 3: 运行并提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/auth/post-login.test.tsx
git commit -am "feat(web): 身份域与产品选择跳转"
```

### Task 12: 产品选择页

**Files:**
- Create: `apps/forge-admin/web/src/app/routes/select-product.tsx`
- Modify: `apps/forge-admin/web/src/app/routes.tsx`、`core/auth/auth-api.ts`
- Delete: `apps/forge-admin/web/src/app/routes/select-app.tsx`（被替代）
- Test: `apps/forge-admin/web/tests/auth/select-product.test.tsx`

- [ ] **Step 3: 测试**：渲染产品卡（图标/名称），点击调用 `bindProduct` 并跳 `home_path`；顶栏「切换产品」入口（仅多产品时显示）回到本页。
- [ ] **Step 4: 实现**：复用 select-app 的卡片与 busy 态；API `POST /admin/session/product`；`HeaderActions` 增加产品切换入口（`identity.products.length > 1`）。
- [ ] **Step 5: 运行并提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/auth/select-product.test.tsx
git commit -am "feat(web): 替换应用选择页为产品选择页"
```

### Task 13: 菜单缓存按产品建键

**Files:**
- Modify: `apps/forge-admin/web/src/runtime/menu-cache.ts`、`runtime/menu-context.tsx`
- Test: `apps/forge-admin/web/tests/menu/menu-cache-product.test.ts`（新建）

- [ ] **Step 1: 测试**：同一用户两个产品互不串缓存；版本前缀升到 `v5`；切换产品后 `TabKeepAlive` 的 `flat` 同步刷新，不残留旧产品页面。
- [ ] **Step 2: 实现**：键 `${v5}:${userId}:${productId ?? "none"}`；`MenuProvider` 依赖 `product_id` 重新拉取；`TabKeepAlive` 消费同一 context，无需另建缓存。
- [ ] **Step 3: 按产品记住标签页**：`tab-context` 的持久化键改为 `user+product`；切换产品时保存当前标签集、恢复目标产品上次标签集（无则落到产品 `home_path`）。
- [ ] **Step 3: 运行并提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/menu/menu-cache-product.test.ts
git commit -am "feat(web): 菜单缓存按用户与产品隔离"
```

### Task 14: 产品内按应用分组

**Files:**
- Modify: `apps/forge-admin/web/src/core/menu/runtime.ts`（`toNavTree` 分组选项）、`runtime/menu-context.tsx`、`layout/pro-routes.tsx`
- Test: `apps/forge-admin/web/tests/menu/nav-app-groups.test.ts`

- [ ] **Step 1: 测试**：两应用产品 → 顶层生成两个分组头（应用名），单应用产品 → 不分组。
- [ ] **Step 2: 实现**：Task 7 的菜单节点已携带 `app_key`（`resolve_menu_app_key` 结果）；前端按产品内应用顺序（catalog sort）插入合成分组节点（仅导航层，不写库、不进菜单管理）。
- [ ] **Step 3: 运行并提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/menu/nav-app-groups.test.ts
git commit -am "feat(web): 产品内导航按应用分组"
```

### Task 15: 租户切换器收敛

**Files:**
- Modify: `apps/forge-admin/web/src/layout/TenantSwitcher.tsx`、`layout/HeaderActions.tsx`、`core/auth/tenant-mode.ts`
- Test: `apps/forge-admin/web/tests/auth/tenant-switcher.test.tsx`

- [ ] **Step 1: 测试**：平台域隐藏；租户域单成员隐藏；多成员显示并在切换后跳产品选择。
- [ ] **Step 2: 实现**：显示条件 `domain === "tenant" && memberships.length > 1`；切换后清产品缓存并跳 `/select-product`。
- [ ] **Step 3: 运行并提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/auth/tenant-switcher.test.tsx
git commit -am "feat(web): 租户切换器仅租户域多成员可用"
```

### Task 16: 平台角色与用户授权管理

**Files:**
- Modify: `apps/forge-admin/web/src/modules/system/roles/page.tsx`、`use-roles.ts`
- Modify: `apps/forge-admin/web/src/modules/system/users/page.tsx`（用户编辑抽屉增加应用授权）
- Test: `apps/forge-admin/web/tests/roles/roles-domain.test.tsx`、`tests/users/user-app-grants.test.tsx`

- [ ] **Step 1: 测试**：平台域会话请求角色接口带 `scope=deployment`；租户域带本租户；平台域用户编辑可授予/回收部署应用（`assign_user_app` / 删除），决定其可选产品。
- [ ] **Step 2: 实现**：角色页按 `identity.domain` 传 scope；用户页按域调用应用授权接口（平台=deployment，租户=tenant）；授权变化后清产品/菜单缓存。角色授权树**不**按产品上限置灰：产品上限是平台运营的商业配置，不对租户管理员暴露；仅按身份域与 Task 18 的平台专用菜单分类过滤。
- [ ] **Step 3: 运行并提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/roles/roles-domain.test.tsx
git commit -am "feat(web): 角色管理按身份域展示"
```

### Task 17: 列表租户筛选控件

**Files:**
- Create: `apps/forge-admin/web/src/ui/TenantFilter.tsx`
- Modify: 平台域含租户数据的列表页（`modules/system/users`、`modules/monitor/*` 至少两处）
- Test: `apps/forge-admin/web/tests/ui/tenant-filter.test.tsx`

- [ ] **Step 1: 测试**：平台域渲染选择器并写入 `tenant_id` 查询参数；租户域不渲染。
- [ ] **Step 2: 实现**：统一控件 + 查询键；平台域租户列表来自 `/admin/tenants` 简表。
- [ ] **Step 3: 运行并提交**

```bash
cd apps/forge-admin/web && npx vitest run tests/ui/tenant-filter.test.tsx
git commit -am "feat(web): 平台域列表统一租户筛选"
```

---

## W3：安全与回归

### Task 18: 「仅平台」菜单分类单一事实源

**Files:**
- Create: `crates/modules/platform/forge-module-system/src/platform_only_menus.rs`
- Modify: `crates/modules/platform/forge-module-system/src/routes/system/roles.rs`（授权校验）、`routes/products.rs`（产品组合警告）
- Test: `crates/modules/platform/forge-module-system/tests/platform_only_menus.rs`

**Interfaces:**
- Produces: `pub fn is_platform_only_menu(id: &str) -> bool`；分类清单（`system.tenants`、`system.apps`、`monitor.*`、`ops.*`、`system.infra*` 等）。

- [ ] **Step 1: 测试**：租户角色保存含 `system.tenants` → `BadRequest("platform_only_menu")`；覆盖测试保证清单内 id 均存在。
- [ ] **Step 2: 实现**：校验接入角色保存；前端授权树按域过滤（Task 16 页面）。角色保存不校验「菜单是否在租户产品上限内」（角色跨产品复用，上限由 Task 7 运行期菜单求交执行）。
- [ ] **Step 3: 运行并提交**

```bash
cargo test -p forge-module-system --test platform_only_menus
git commit -am "feat(authz): 平台专用菜单禁止授予租户角色"
```

### Task 19: 跨域安全测试套件

**Files:**
- Create: `apps/forge-admin/server/tests/domain_security.rs`
- Test: 同上

- [ ] **Step 1: 写测试**

```rust
// 1. 租户管理员访问 /admin/tenants → 403 platform_domain_required
// 2. 租户会话传 tenant_id 过滤 → 403
// 3. 产品外应用路由 → 403 app_scope_denied
// 4. 平台域绑定产品后访问平台级路由仍按权限码（非超管无码 → 403）
// 5. 删除最后一个超管 → 拒绝
// 6. 单租户模式：登录绑定 default，平台域判定不启用，租户切换接口拒绝
```

- [ ] **Step 2: 运行并提交**

```bash
cargo test -p forge-admin-server --test domain_security
git commit -m "test(security): 跨域越权回归套件"
```

### Task 20: 跨租户读取审计

**Files:**
- Create: `crates/modules/platform/forge-module-system/src/tenant_read_audit.rs`
- Modify: `crates/modules/platform/forge-module-system/src/routes/users/mod.rs`、`routes/monitor.rs`、`routes/tenants.rs`
- Test: `crates/modules/platform/forge-module-system/tests/tenant_read_audit.rs`（新建）

**Interfaces:**
- Produces: `audit_cross_tenant_read(audit: &dyn Audit, actor: &CurrentUser, resource: &str, tenant_filter: Option<&str>)`；
  平台域读取写 `forge_audit`（action = `read`，resource = 列表资源，detail 含 tenant 过滤值）。

- [ ] **Step 1: 写失败测试**

```rust
#[tokio::test]
async fn platform_read_with_tenant_filter_writes_audit() {
    // 平台会话 GET /admin/users?tenant_id=t1 → 生成 read 审计，detail.tenant_id = "t1"
}

#[tokio::test]
async fn tenant_read_does_not_write_cross_tenant_audit() {
    // 租户会话同请求 → 无跨租户审计行
}
```

- [ ] **Step 2: 实现并接线 Task 10 的三个列表**

- [ ] **Step 3: 运行并提交**

```bash
cargo test -p forge-module-system --test tenant_read_audit
git commit -am "feat(audit): 平台域跨租户读取留痕"
```

### Task 21: 文档、ADR 与门禁

**Files:**
- Modify: `docs/ADR/030-module-kind-and-app-scope.md`、`docs/ADR/031-foundational-multi-tenancy.md`、`docs/ADR/README.md`、`docs/UPGRADING.md`
- Modify: `docs/FRONTENDS.md`（应用选择 → 产品选择）、`docs/TROUBLESHOOTING.md`（app_selection_required 语义）、`docs/CONFIGURATION.md`（如涉及租户模式说明）
- Modify: spec 状态 `Draft — awaiting review` → `Approved`
- Test: docs 脚本

- [ ] **Step 1: ADR 修订**：按 spec §17 写「Product 会话作用域 / 身份域 / 删除 is_platform_admin / RBAC 域化」。
- [ ] **Step 2: UPGRADING**：迁移 v2/v3（host）、系统 v7/v8、RLS 不变；`FORGE_RUN_SEEDS=false` 的手工步骤；并写明：
  - 存量会话没有 `product_id`，升级后需重新登录并选择产品；
  - 多租户存量部署需为租户用户补 `forge_user_apps`（否则升级后 `no_app_granted`），给出最小回填 SQL（按租户产品 apps 授予内置管理员）；
  - 「租户管理」产品由 ProductSeeder v1 补入，既有租户默认分配需要一次性 SQL 或运营在产品目录里批量追加。
- [ ] **Step 3: 跑门禁**

```bash
node scripts/check-docs-links.mjs && node scripts/check-docs-meta.mjs && node scripts/check-docs-claims.mjs
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
```

- [ ] **Step 3b: 租户 schema 门禁覆盖终态列名**（Task 1 已提前落地）：`scripts/check-tenant-schema.mjs` 除断言冻结基线仍含 `is_platform_admin` 外，还断言终态列名——`0002_user_super_admin.sql` 存在且含 `RENAME COLUMN is_platform_admin TO is_super_admin`，并断言该迁移已在 `apps/forge-admin/server/src/database/schema.rs` 的 `host_migrations()` 中注册（`user-super-admin` + `migrations/0002_user_super_admin.sql` include 路径）。删除或漏注册 0002 时门禁 fail closed。

- [ ] **Step 4: 提交**

```bash
git add docs
git commit -m "docs: 产品作用域与身份域 ADR 与升级说明"
```

---

## 验证清单（全部完成后）

- [ ] `cargo test -p forge-module-system`、`cargo test -p forge-admin-server` 全绿
- [ ] `cd apps/forge-admin/web && npx vitest run`（目标文件与相关套件）
- [ ] 本地栈重建后：超管登录 → 产品选择（含平台管理）→ 平台侧栏无业务菜单；商城系统产品一次进入显示商城+内容分组；租户管理员仅见被授菜单
- [ ] 「租户管理」产品菜单上限生效：租户管理员只看到用户/角色/部门/设置，看不到租户/应用/监控/运维
- [ ] 产品切换器：切换后恢复该产品上次标签页；同一会话只绑一个产品
- [ ] 平台域按租户筛选读取生成审计事件
- [ ] 全仓 `rg "is_platform_admin"` 零命中
- [ ] 文档与门禁脚本全绿
