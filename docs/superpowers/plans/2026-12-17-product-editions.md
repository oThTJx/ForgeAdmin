# 产品发行版（SKU）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 为「产品私有化交付」打基础：以 Profile 作为 SKU（发行版），把平台控制面（产品/租户/菜单管理）改为 `forge-module-system` 内 `platform-console` feature 门控子域（host feature `module-console` 转发，产品 SKU 编译期缺席），并把前端从「整包 + 运行期过滤」改为「构建期页面清单裁剪」，用 strip matrix 双端断言最小性。

**Architecture:** 控制面不新建模块 crate——ADR-023 禁止模块间实现 crate 导入，控制面是 system 自身管理域（依赖 10 个内部 store trait 等 ~3.8k 行，不宜抽为 -api 契约）；改为 `forge-module-system` 的 Cargo feature `platform-console`，host feature `module-console` 转发到它（仅 platform SKU 编译）。门控四处注册点：路由 catalog/router、`ADMIN_ROUTE_PREFIXES`、四条平台菜单种子、对应权限码；handler/数据模型/URL 不变。SKU 由该 profile 的 `[compile].features` 表达（单一来源），启动时 fail-closed 校验；前端打包清单由该 SKU 二进制导出的 schema 驱动，`registry.ts` 从生成清单导入 meta，未激活页面不进入依赖图。

**Tech Stack:** Rust（axum、Cargo features、forge_compose）、React + Ant Design（Vite、Vitest）、Node 脚本（生成器与门禁）、PowerShell strip matrix。

**Spec:** [docs/superpowers/specs/2026-12-17-product-editions-design.md](../specs/2026-12-17-product-editions-design.md)

## Global Constraints

- 不改任何已发布 URL、resource id、权限码、菜单 id；`/admin/tenants*`、`/admin/products*`、`/admin/menus*` 的 URL 在前端与接口层保持不变。
- Schema 只走版本化迁移；本计划**不新增表**，产品/租户/菜单表留在 system 迁移中，console 无 `migrations`。
- Module/Bundle/Profile 词汇与结构不变；本计划不新增模块（控制面为 `forge-module-system` 内 `platform-console` feature 门控子域），不手改 `module_registry.generated.rs`。
- 依赖门禁：`check-dep-edges.ps1` 必须保持全绿（ADR-023：模块间只经 `-api`；控制面不跨 crate）。
- profile 启用而未编译 feature → fail closed；feature 只裁剪二进制（AGENTS.md 既有规则，本计划沿用）。
- 前端不得恢复 `import.meta.glob` 全量页面发现；不得新增依赖。
- 每批结构改动后跑：`powershell -File scripts/check-standards.ps1`、`powershell -File scripts/check-dep-edges.ps1`、`node scripts/check-admin-frontends.mjs`；文档改动后跑 `node scripts/check-docs-links.mjs && node scripts/check-docs-meta.mjs && node scripts/check-docs-claims.mjs`。
- 提交信息使用中文，格式 `type(scope): 摘要`。

---

## W0：机制基础

### Task 1: SKU 编译配置（Profile `[compile]`）与 fail-closed

**Files:**
- Modify: `crates/compose/forge-compose/src/types.rs`（`ProfileManifest` 增加 `[compile]`；`ResolvedProfile` 增加 `compile_features`）
- Modify: `apps/forge-admin/server/src/profile.rs`（`validate_profile`）
- Modify: `apps/forge-admin/profile.toml`（`[compile] features` 写实）
- Create: `apps/forge-admin/server/tests/profile_compile.rs`

**Interfaces:**
- Produces: `forge_compose::CompileSection { features: Vec<String> }`；`ResolvedProfile.compile_features: Vec<String>`；`forge_admin_server::profile::validate_profile(&ResolvedProfile) -> Result<(), String>`。

Profile 是 SKU 的单一权威，编译 feature 集写在 profile 内：

```toml
# apps/forge-admin/profile.toml（platform SKU；Task 2 追加 "module-console"）
[compile]
# 恒链接模块（modules.toml 中 feature = ""，如 system/task/storage）不列，始终编入。
features = [
  "crm", "member", "module-ai",
  "module-payment", "payment-wechat", "payment-alipay",
  "module-distribution", "module-mall", "module-cms",
  "profile-health", "profile-worker",
]
```

- [ ] **Step 1: 写失败测试**（`apps/forge-admin/server/tests/profile_compile.rs`）

```rust
use forge_admin_server::profile::validate_profile;
use forge_compose::ResolvedProfile;

fn profile_with(features: &[&str]) -> ResolvedProfile {
    ResolvedProfile {
        name: "test".into(),
        kind: forge_compose::HostKind::Admin,
        modules: vec![],
        ai: None,
        assistant: None,
        compile_features: features.iter().map(|s| (*s).to_string()).collect(),
    }
}

#[test]
fn console_declared_but_not_compiled_fails_closed() {
    // module-console feature 在 Task 2 才创建；本任务阶段必然被拒绝
    //（避免在 feature 未声明时写 cfg(feature = "module-console")）。
    let err = validate_profile(&profile_with(&["module-console"])).unwrap_err();
    assert!(err.contains("module-console"), "{err}");
}

#[test]
fn empty_compile_features_ok() {
    assert!(validate_profile(&profile_with(&[])).is_ok());
}

#[test]
fn embedded_platform_profile_declares_kernel_features() {
    let raw = forge_admin_server::profile::embedded_profile_toml();
    let manifest = forge_admin_server::profile::parse_profile_manifest(raw).expect("parse");
    let features = manifest.compile.map(|c| c.features).unwrap_or_default();
    assert!(
        features.iter().any(|f| f == "profile-health"),
        "[compile].features must parse from the embedded profile"
    );
}
```

> console 相关断言（platform profile 声明并编译 `module-console`）在 Task 2 追加，见 Task 2 Step 1。

- [ ] **Step 2: 跑测试确认失败**

Run: `cargo test -p forge-admin-server --test profile_compile`
Expected: 编译失败（`compile_features` 字段与 `validate_profile` 不存在）。

- [ ] **Step 3: 实现**

`crates/compose/forge-compose/src/types.rs`：

```rust
#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct CompileSection {
    #[serde(default)]
    pub features: Vec<String>,
}

// ProfileManifest 增加：
    #[serde(default)]
    pub compile: Option<CompileSection>,

// ResolvedProfile 增加：
    pub compile_features: Vec<String>,
```

`crates/compose/forge-compose/src/lib.rs`（`load_resolved_with_catalog` 构造 `ResolvedProfile` 处）：

```rust
compile_features: manifest
    .compile
    .as_ref()
    .map(|c| c.features.clone())
    .unwrap_or_default(),
```

`apps/forge-admin/server/src/profile.rs`：

```rust
/// Parse a profile TOML into its manifest (tests / tooling; no runtime validation).
pub fn parse_profile_manifest(raw: &str) -> Result<forge_compose::ProfileManifest, String> {
    toml::from_str(raw).map_err(|e| format!("profile.toml: {e}"))
}

/// Fail closed: a profile declaring the platform console must run a binary
/// that compiled it (profile is authoritative; features only trim the binary).
pub fn validate_profile(profile: &ResolvedProfile) -> Result<(), String> {
    if profile.compile_features.iter().any(|f| f == "module-console")
        && !cfg!(feature = "module-console")
    {
        return Err(format!(
            "profile {:?} declares module-console but the binary was built without it",
            profile.name
        ));
    }
    Ok(())
}
```

`load_boot_profile` 末尾调用 `validate_profile(&resolved)?`（在 `validate_ai_section` 之后）。

`apps/forge-admin/profile.toml` 追加（Task 2 再补 `module-console`）：

```toml
[compile]
# 恒链接模块（feature = ""）不列。构建：
# cargo build -p forge-admin-server --no-default-features --features "<本列表>"
features = [
  "crm", "member", "module-ai",
  "module-payment", "payment-wechat", "payment-alipay",
  "module-distribution", "module-mall", "module-cms",
  "profile-health", "profile-worker",
]
```

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p forge-admin-server --test profile_compile && cargo run -p forge-admin-server --bin forge-admin -- --check-profile`
Expected: 3 passed；`--check-profile` 输出含 `platform` 且退出码 0（此时 profile 尚未声明 console，校验通过）。

- [ ] **Step 5: 提交**

```bash
git add crates/compose/forge-compose apps/forge-admin/server/src/profile.rs apps/forge-admin/server/tests/profile_compile.rs apps/forge-admin/profile.toml
git commit -m "feat(profile): 新增 SKU 编译 feature 配置与 fail-closed 校验"
```

---

### Task 2: 平台控制面 feature 骨架（system 内门控）

**Files:**
- Modify: `crates/modules/platform/forge-module-system/Cargo.toml`（新增 `[features] platform-console = []`）
- Modify: `apps/forge-admin/server/Cargo.toml`（`module-console = ["forge-module-system/platform-console"]`，加入 `default`；不新增 optional dep）
- Modify: `apps/forge-admin/profile.toml`（`[compile].features` 追加 `"module-console"`；若已含则该步为空验证）
- Modify: `apps/forge-admin/server/tests/profile_compile.rs`（`console_declared_but_not_compiled_fails_closed` 按 feature 条件断言：feature on → Ok，off → Err）
- Revert (if present from an earlier skeleton): 删除 `crates/modules/platform/forge-module-console/`、`modules.toml` 的 console 行、registry 生成的 console 条目、`module_builds.rs` 的 `forge_module_console`、`bundles/admin.bundle.toml` 的 console 行、根 `Cargo.toml` 的 console member、`forge-module-console` 的 optional dep；重跑 `node scripts/generate-module-registry.mjs`

**说明（为何不是独立 crate）：** `check-dep-edges` 强制 ADR-023（模块间编译期依赖只走 `-api`，实现 crate 永不被其他模块导入），而控制面消费 system 的 10 个内部 store trait（`CatalogStore = RoleStore + MenuStore + DeptStore + TenantStore + ProductStore + DictionaryStore + ConfigStore + LoginLogStore + DashboardStore + MembershipStore`）与 `tenant_provision` / `app_catalog` / `role_product` 等内部实现（合计约 3.8k 行），不适合抽成契约。控制面改为 `forge-module-system` 的 Cargo feature `platform-console` 门控子域，host feature `module-console` 转发到它；`--no-default-features` 的产品 SKU 不带该 feature，相关路由/种子/权限码编译期缺席。

**Interfaces:**
- Produces: `forge-module-system` feature `platform-console`；host feature `module-console = ["forge-module-system/platform-console"]`；`profile_compile.rs` 的 console 声明断言（feature 双向）。

- [ ] **Step 1: 写失败验证（feature 尚未声明）**

Run: `cargo check -p forge-module-system --features platform-console`
Expected: FAIL（`the package 'forge-module-system' does not contain this feature: platform-console`）。

`apps/forge-admin/server/tests/profile_compile.rs` 中 Task 1 的断言改为（若 Task 2 前置提交已改则保持）：
```rust
#[test]
fn console_declared_but_not_compiled_fails_closed() {
    let result = validate_profile(&profile_with(&["module-console"]));
    if cfg!(feature = "module-console") {
        assert!(result.is_ok());
    } else {
        assert!(result.unwrap_err().contains("module-console"));
    }
}
```

- [ ] **Step 2: 实现 feature 转发**

`crates/modules/platform/forge-module-system/Cargo.toml`：
```toml
[features]
platform-console = []
```

`apps/forge-admin/server/Cargo.toml`：
- `[features]` 中 `default` 含 `"module-console"`；
- `module-console = ["forge-module-system/platform-console"]`（若此前是指向 optional dep，改为转发并删除 optional dep 行）。

`apps/forge-admin/profile.toml` 的 `[compile].features` 确含 `"module-console"`。

若存在早期 console crate 产物，按 Files 的 Revert 清单删除并重跑 `node scripts/generate-module-registry.mjs`。

- [ ] **Step 3: 跑测试确认通过（两侧）**

Run:
```bash
cargo test -p forge-admin-server --test profile_compile
cargo test -p forge-admin-server --test profile_compile --no-default-features --features profile-health
cargo check -p forge-admin-server
```
Expected: 默认构建（含 module-console）与无 console 构建（`--no-default-features --features profile-health`）均全绿；`profile_compile` 的 console 断言在两侧分别走 Ok/Err 分支。

- [ ] **Step 4: 提交**

```bash
git add crates/modules/platform/forge-module-system/Cargo.toml apps/forge-admin/server/Cargo.toml apps/forge-admin/profile.toml apps/forge-admin/server/tests/profile_compile.rs
# 若做了 Revert，一并 git add 删除/改动（modules.toml、registry、module_builds.rs、admin.bundle.toml、根 Cargo.toml、Cargo.lock）
git commit -m "refactor(console): 控制面改为 system 内 platform-console feature 门控"
```

---

## W1：控制面迁移（URL 不变）

### Task 3: 产品/租户/产品目录管理路由按 `platform-console` 门控

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/mod.rs`（控制面路由注册加 `#[cfg(feature = "platform-console")]`）
- Modify: `crates/modules/platform/forge-module-system/src/lib.rs`（`ADMIN_ROUTE_PREFIXES` / `contribute()` 中控制面 scope 前缀按 feature 门控）
- Modify: `apps/forge-admin/server/tests/strip_matrix.rs`（with/without console 路由断言）

**门控清单（精确）：**
- `protected_route_catalog()` 与 `protected_routes()` 中的注册仅在 `#[cfg(feature = "platform-console")]` 下加入：`/admin/tenants`（GET/POST）、`/admin/tenants/{id}`（PUT/DELETE）、`/admin/products`（GET/POST）、`/admin/products/options`、`/admin/products/{id}`（PUT/DELETE）、`/admin/product-catalog`（GET/POST）、`/admin/product-catalog/options`、`/admin/product-catalog/{id}`（PUT/DELETE）。
- 无条件保留（运行内核）：`/admin/products/mine` 与 `/admin/session/product`（`routes/apps.rs` 会话绑定）、`resolve_login_tenant_binding` 等其余全部路由。
- `ADMIN_ROUTE_PREFIXES`：`/admin/tenants`、`/admin/product-catalog`（以及列表中的 `/admin/system.tenants` 等控制面资源 CRUD 前缀）在无 feature 时不得出现在 `AdminRouteScope` 前缀里。实现：把清单拆成恒在前缀 + `#[cfg(feature = "platform-console")]` 前缀（例如 `console_route_prefixes() -> Vec<&'static str>`，feature off 返回空），`contribute()` 合并两者；若存在外部引用 `ADMIN_ROUTE_PREFIXES` 的测试/代码，同步调整到新机制（以 `cargo check` 为准）。
- **不改** `wiring/admin_scope.rs`（`GLOBAL_ADMIN_PREFIXES` 是 host 豁免政策）；**不改** `route_mount.rs`；**不移动** handler 文件（`routes/tenants.rs`、`routes/products.rs` 原位保留）。

**实现要点（零上下文实现者）：** 现有 `protected_route_catalog()` / `protected_routes()` 是链式 builder 一次构建；改为可变绑定后条件追加：

```rust
let mut catalog = RouteCatalog::new()
    /* 现有内核 .route(...) 链，去掉控制面部分 */;
#[cfg(feature = "platform-console")]
{
    catalog = catalog
        .route(Method::GET, "/admin/tenants")
        /* ...其余控制面路由，逐条照搬原注册... */;
}
catalog
```

`protected_routes(state)` 同理：`let mut router = axum::Router::new().route(/* 内核 */);` → `#[cfg(feature = "platform-console")] { router = router.route(...); }` → `router.with_state(state)`（保持既有 `RouterContribution` 返回形态）。

**Interfaces:**
- Consumes: Task 2 的 host feature `module-console` → system `platform-console` 转发。
- Produces: 无 feature 构建中控制面路由不存在（编译期缺席）；有 feature 构建行为与 URL 完全不变。

- [ ] **Step 1: 写测试**

`apps/forge-admin/server/tests/strip_matrix.rs` 追加：

```rust
#[cfg(feature = "module-console")]
mod with_console {
    #[test]
    fn tenant_and_product_admin_routes_present_with_console() {
        let keys = forge_module_system::routes::protected_route_catalog();
        for key in [
            "GET /admin/tenants",
            "POST /admin/tenants",
            "GET /admin/products",
            "GET /admin/product-catalog",
        ] {
            assert!(keys.routes().contains_key(key), "{key} must exist with module-console");
        }
    }
}

#[cfg(not(feature = "module-console"))]
mod without_console {
    #[test]
    fn tenant_and_product_admin_routes_absent_without_console() {
        // RouteCatalog 不是匹配器；routes() 的 key 形如 "GET /admin/tenants"。
        let catalog = forge_module_system::routes::protected_route_catalog();
        let keys = catalog.routes();
        for key in [
            "GET /admin/tenants",
            "POST /admin/tenants",
            "GET /admin/products",
            "PUT /admin/products/{id}",
            "GET /admin/product-catalog",
        ] {
            assert!(
                !keys.contains_key(key),
                "{key} must not exist without module-console"
            );
        }
        assert!(
            keys.contains_key("GET /admin/products/mine"),
            "session product binding stays in the kernel"
        );
    }
}
```

> 若 `forge_module_system::routes` 不是 pub，先补 `pub mod routes;`（以 `cargo check` 为准）。

- [ ] **Step 2: 跑测试确认失败（门控前路由仍无条件存在）**

Run: `cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health`
Expected: FAIL（`/admin/tenants` 仍存在）。

- [ ] **Step 3: 实现门控**

按门控清单修改 `routes/mod.rs` 与 `lib.rs`（scope 前缀）。

- [ ] **Step 4: 跑测试确认通过（platform 与 product 两侧）**

Run: `cargo test -p forge-admin-server && cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health`
Expected: platform 默认构建全绿（URL 行为不变，既有 HTTP 测试覆盖 `/admin/tenants`、`/admin/products`）；无 console 侧断言通过。

- [ ] **Step 5: 提交**

```bash
git add crates/modules/platform/forge-module-system apps/forge-admin/server/tests/strip_matrix.rs
git commit -m "refactor(console): 产品与租户管理路由按 platform-console 门控"
```

---

### Task 4: 菜单管理路由与平台专属菜单种子/权限码按 `platform-console` 门控

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/mod.rs`（`/admin/menus` 管理端注册加 cfg；`/admin/menus/tree` 保持无条件）
- Modify: `crates/modules/platform/forge-module-system/src/lib.rs`（`default_menu_seeds()` 中 `system.tenants`、`system.menus`、`system.products`、`system.apps` 种子及对应按钮种子加 cfg；`system_permission_codes()` 中控制面按钮权限码加 cfg）
- Verify: `crates/modules/platform/forge-module-system/src/platform_only_menus.rs` 不变
- Verify: `apps/forge-admin/server/src/wiring/admin_scope.rs` 不改
- Modify: `apps/forge-admin/server/tests/strip_matrix.rs`（种子/权限码断言）

**门控清单（精确）：**
- 路由：`/admin/menus`（GET/POST）、`/admin/menus/{id}`（PUT/DELETE）、`/admin/menus/reorder`（PUT）→ `#[cfg(feature = "platform-console")]`；`/admin/menus/tree`（运行期壳）保留内核。
- 菜单种子：`system.tenants`、`system.menus`、`system.products`、`system.apps` 及其按钮种子（`parent_id` 指向这四条的 `button_seed(...)`）→ cfg。
- 权限码：上述按钮对应的权限码在 `system_permission_codes()` 中 → cfg；权限码字符串不变。
- Handler 不移动：`routes/system/menus.rs` 原位保留（`menus_tree` 与 `list_menus_admin`/`save_menu`/`delete_menu`/`reorder_menus` 同文件，无需拆分）。
- `platform_only_menus` 清单不变（校验语义仍归 system）。

**实现要点：** `default_menu_seeds()` 末尾可用 `#[cfg(feature = "platform-console")] { menus.extend([...]); }`（或对现有四条加 `#[cfg]` 块）；`system_permission_codes()` 同理。保持种子顺序无关紧要（id 为准）。

**Interfaces:**
- Consumes: Task 2 的 host feature 转发；Task 3 的路由门控模式。
- Produces: 无 feature 构建中菜单管理端路由、四条平台菜单种子与相关权限码不存在；有 feature 构建行为不变。

- [ ] **Step 1: 写测试**

`apps/forge-admin/server/tests/strip_matrix.rs` 追加：

```rust
#[cfg(not(feature = "module-console"))]
mod without_console {
    #[test]
    fn platform_console_menu_seeds_absent_without_console() {
        let seeds = forge_module_system::system_menu_seeds();
        for id in ["system.tenants", "system.products", "system.apps", "system.menus"] {
            assert!(
                seeds.iter().all(|seed| seed.id != id),
                "{id} must be absent without module-console"
            );
        }
        // 运行内核菜单仍在。
        assert!(seeds.iter().any(|seed| seed.id == "system.users"));
        assert!(seeds.iter().any(|seed| seed.id == "system.roles"));
    }
}

#[cfg(feature = "module-console")]
mod with_console {
    #[test]
    fn platform_console_menu_seeds_present_with_console() {
        let seeds = forge_module_system::system_menu_seeds();
        for id in ["system.tenants", "system.products", "system.apps", "system.menus"] {
            assert!(seeds.iter().any(|seed| seed.id == id), "{id} must exist with module-console");
        }
    }
}
```

- [ ] **Step 2: 跑测试确认失败**

Run: `cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health`
Expected: FAIL（四条种子仍在）。

- [ ] **Step 3: 实现门控**

按门控清单修改 `routes/mod.rs` 与 `lib.rs`（种子 + 权限码）。

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p forge-admin-server && cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health && powershell -File scripts/check-standards.ps1 && powershell -File scripts/check-dep-edges.ps1`
Expected: 全绿；platform SKU 菜单树/管理页行为不变。

- [ ] **Step 5: 提交**

```bash
git add crates/modules/platform/forge-module-system apps/forge-admin/server/tests/strip_matrix.rs
git commit -m "refactor(console): 菜单管理与平台专属菜单种子按 platform-console 门控"
```

---

## W2：前端构建期裁剪

### Task 5: 生成器产出 `bundled-pages.ts` + 页面目录重排

**Files:**
- Move: `apps/forge-admin/web/src/modules/system/{tenants,products,apps,menus}` → `apps/forge-admin/web/src/modules/console/`
- Modify: `apps/forge-admin/web/scripts/generate-admin-spec.mjs`（扫描 meta、生成 bundled-pages、修正注释）
- Generated: `apps/forge-admin/web/src/spec/bundled-pages.ts`
- Modify: `scripts/check-admin-frontends.mjs`（校验 bundled-pages 与 active-keys 一致）

**Interfaces:**
- Produces: `spec/bundled-pages.ts` 导出 `BUNDLED_PAGES: Record<string, PageMeta>`，仅含 active keys；每条为静态 import 的 `meta.ts` 默认导出。
- 生成算法：`globSync("src/modules/**/meta.ts")` → 解析每个文件文本提取 `key: "..."`（正则 `key:\s*"([^"]+)"`）与相对路径 → 按 `activeKeys` 过滤 → 排序 → 生成 import 语句与映射。

- [ ] **Step 1: 写失败测试**（`apps/forge-admin/web/tests/runtime/bundled-pages.test.ts`）

```ts
import { describe, expect, it } from "vitest";
import { BUNDLED_PAGES } from "@/spec/bundled-pages";
import { ACTIVE_COMPONENT_KEYS } from "@/spec/active-keys";

describe("bundled-pages", () => {
  it("contains exactly the active keys", () => {
    expect(Object.keys(BUNDLED_PAGES).sort()).toEqual([...ACTIVE_COMPONENT_KEYS].sort());
  });
  it("every entry exposes a load function", () => {
    for (const meta of Object.values(BUNDLED_PAGES)) {
      expect(typeof meta.load).toBe("function");
    }
  });
});
```

- [ ] **Step 2: 跑测试确认失败**

Run: `cd apps/forge-admin/web && pnpm vitest run tests/runtime/bundled-pages.test.ts`
Expected: FAIL（模块不存在）。

- [ ] **Step 3: 实现生成器与目录移动**

`generate-admin-spec.mjs` 追加（在写 active-keys 之后；把 `readdirSync` 并入既有 `node:fs` import、`relative` 并入既有 `node:path` import，**不要新增重复 import 行**）：

```js
function* walkMeta(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) yield* walkMeta(full);
    else if (entry.name === "meta.ts") yield full;
  }
}

const modulesDir = join(root, "src", "modules");
const keyByFile = new Map();
const missingKey = [];
for (const file of walkMeta(modulesDir)) {
  const key = readFileSync(file, "utf8").match(/key:\s*"([^"]+)"/)?.[1];
  if (!key) {
    missingKey.push(file);
    continue;
  }
  keyByFile.set(key, relative(join(root, "src"), file).replace(/\\/g, "/").replace(/\.ts$/, ""));
}
// fail-fast：任一 meta.ts 缺字面量 key 即构建失败（防页面静默掉出清单）。
if (missingKey.length) {
  throw new Error(`meta.ts missing literal key: ${missingKey.join(", ")}`);
}

const imports = [];
const entries = [];
let i = 0;
for (const key of activeKeyList) {
  const rel = keyByFile.get(key);
  if (!rel) continue;
  const name = `meta${i++}`;
  imports.push(`import ${name} from "../${rel}";`);
  entries.push(`  ${JSON.stringify(key)}: ${name},`);
}
const bundledPagesBody = `/* eslint-disable */
/**
 * GENERATED FILE — do not edit by hand.
 * Source: admin-schema.json + modules/**/meta.ts.
 * Only active page metas are imported; inactive pages never enter the
 * dependency graph, so their lazy page chunks are not bundled.
 */
import type { PageMeta } from "@/core/page-meta";
${imports.join("\n")}

export const BUNDLED_PAGES: Record<string, PageMeta> = {
${entries.join("\n")}
};
`;
writeFileSync(join(root, "src", "spec", "bundled-pages.ts"), bundledPagesBody);
```

同时删除 `generate-admin-spec.mjs` 里「never bundled」的错误注释，改为：active keys 由构建该 SKU 的二进制导出，`bundled-pages.ts` 仅静态引用 active 页面。

目录移动（先建父目录，否则 git mv 失败）：

```bash
mkdir -p apps/forge-admin/web/src/modules/console
git mv apps/forge-admin/web/src/modules/system/tenants apps/forge-admin/web/src/modules/console/tenants
git mv apps/forge-admin/web/src/modules/system/products apps/forge-admin/web/src/modules/console/products
git mv apps/forge-admin/web/src/modules/system/apps apps/forge-admin/web/src/modules/console/apps
git mv apps/forge-admin/web/src/modules/system/menus apps/forge-admin/web/src/modules/console/menus
```

meta.ts 内 `key` 不变；页面内相对 import 不跨模块引用则无需改路径（`@/` 别名不受影响）。

`check-admin-frontends.mjs` 追加：解析 `bundled-pages.ts` 的 key 集与 `active-keys.ts` 比对，不一致即 fail；校验文件头带 GENERATED 标记。

- [ ] **Step 4: 跑生成与测试**

Run: `cd apps/forge-admin/web && node scripts/generate-admin-spec.mjs && pnpm vitest run tests/runtime/bundled-pages.test.ts && node ../../../scripts/check-admin-frontends.mjs`
Expected: 生成、测试、门禁全绿。

- [ ] **Step 5: 提交**

```bash
git add apps/forge-admin/web scripts/check-admin-frontends.mjs
git commit -m "feat(web): 生成构建期页面清单 bundled-pages"
```

---

### Task 6: registry 改用清单导入，删除全量 glob

**Files:**
- Modify: `apps/forge-admin/web/src/runtime/registry.ts`
- Modify: `apps/forge-admin/web/tests/runtime/registry.test.ts`（若不存在则创建）
- Modify: `apps/forge-admin/web/src/spec/active-keys.ts` 头部注释（描述与新机制一致，生成器改动已在 Task 5 完成）

**Interfaces:**
- Consumes: `BUNDLED_PAGES`（Task 5）。
- Produces: `buildPages` 签名不变（`discovered` 入参由 `BUNDLED_PAGES` 提供）；`registry.ts` 不再使用 `import.meta.glob`。

- [ ] **Step 1: 写失败测试**（`registry.test.ts` 追加）

```ts
import { describe, expect, it } from "vitest";
import { buildPages } from "@/runtime/registry";

const fake = {
  a: { default: { key: "a", archetype: "table", load: async () => ({ default: () => null }) } },
  b: { default: { key: "b", archetype: "table", load: async () => ({ default: () => null }) } },
} as never;

describe("buildPages", () => {
  it("filters to active keys only", () => {
    const { pages, declared } = buildPages(fake, ["a"]);
    expect([...pages.keys()]).toEqual(["a"]);
    expect(declared.size).toBe(2);
  });
});
```

- [ ] **Step 2: 跑测试确认失败**

Run: `cd apps/forge-admin/web && pnpm vitest run tests/runtime/registry.test.ts`
Expected: FAIL（若已有测试则因导入链失败；确认失败原因后继续）。

- [ ] **Step 3: 实现**

```ts
import { BUNDLED_PAGES } from "@/spec/bundled-pages";

// 删除：import { ACTIVE_COMPONENT_KEYS } from "@/spec/active-keys";
// 删除：const discovered = import.meta.glob(...)
const discovered = Object.fromEntries(
  Object.entries(BUNDLED_PAGES).map(([key, meta]) => [key, { default: meta }]),
);

export const { declared, pages } = buildPages(discovered, Object.keys(BUNDLED_PAGES));
```

> `ACTIVE_COMPONENT_KEYS` 与 `BUNDLED_PAGES` 的 key 集由门禁保证一致（Task 5 Step 3），运行期不再二次过滤；`buildPages` 的过滤逻辑保留用于单测。

- [ ] **Step 4: 跑测试与全量前端验证**

Run: `cd apps/forge-admin/web && pnpm vitest run && pnpm build && node ../../../scripts/check-admin-frontends.mjs`
Expected: 全绿；dist 中仍含 platform SKU 的全部页面 chunk（默认构建是 platform）。

- [ ] **Step 5: 提交**

```bash
git add apps/forge-admin/web/src/runtime apps/forge-admin/web/src/spec
git commit -m "refactor(web): registry 改用构建期页面清单并移除全量 glob"
```

---

## W3：验证与门禁

### Task 7: strip matrix 双端最小性断言

**Files:**
- Create: `scripts/build-profile.mjs`（SKU 操作面：读 profile 的 `[compile].features`；`--print-features <profile>` / `--check <profile>` / 默认打印构建命令）
- Verify: `apps/forge-admin/server/tests/strip_matrix.rs`（路由/种子缺席断言已由 Task 3/4 落地，本任务不新增后端测试）
- Modify: `scripts/check-strip-matrix.ps1`（platform profile 的 `--check`；commerce 轮次由 Task 9 在 profile 创建后接入）
- Modify: `scripts/check-admin-frontends.mjs`（新增 dist 控制面 chunk 缺席断言）

**Interfaces:**
- Consumes: Task 1-6 产物。
- Produces: `node scripts/build-profile.mjs --print-features apps/forge-admin/profile.toml` 输出逗号分隔 feature 集；`--check <profile>` 校验 profile 内 bundles 与 `[compile]` 一致；`powershell -File scripts/check-strip-matrix.ps1` 覆盖 platform 与 commerce 两个 SKU（commerce 轮次于 Task 9 接通）。

- [ ] **Step 1: 复核 Task 3/4 的双端断言**

Run: `cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health`
Expected: PASS（路由/种子缺席断言已在 Task 3/4 落地；本任务不新增后端测试）。

- [ ] **Step 2: 实现 build-profile 脚本并扩展 strip matrix**- [ ] **Step 3: 实现 build-profile 脚本并扩展 strip matrix**

`scripts/build-profile.mjs`（最小 TOML 子集解析：单表 / `[[数组表]]` / 字符串 / 布尔 / 字符串数组；不引新依赖）：

```js
#!/usr/bin/env node
// SKU 操作面：profile 的 [compile].features 是构建参数单一来源。
// --check 校验同一 profile 内 bundles 启用模块的 feature 覆盖。
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));

function parseValue(raw) {
  const s = raw.replace(/\s+#.*$/, "").trim();
  if (s.startsWith("[")) return [...s.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  if (s === "true") return true;
  if (s === "false") return false;
  return s.replace(/^"|"$/g, "");
}

function parseToml(text) {
  const tables = {};
  let current = tables;
  for (const line of text.split(/\r?\n/)) {
    const t = line.trim();
    if (!t || t.startsWith("#")) continue;
    const arrayHead = t.match(/^\[\[([^\]]+)\]\]$/);
    if (arrayHead) {
      tables[arrayHead[1]] = tables[arrayHead[1]] ?? [];
      current = {};
      tables[arrayHead[1]].push(current);
      continue;
    }
    const head = t.match(/^\[([^\]]+)\]$/);
    if (head) {
      tables[head[1]] = tables[head[1]] ?? {};
      current = tables[head[1]];
      continue;
    }
    const kv = t.match(/^([\w-]+)\s*=\s*(.+)$/);
    if (kv) current[kv[1]] = parseValue(kv[2]);
  }
  return tables;
}

function loadProfile(path) {
  const tables = parseToml(readFileSync(path, "utf8"));
  return {
    name: tables.name,
    bundles: tables.bundles ?? [],
    modules: tables.modules ?? [],
    compileFeatures: tables.compile?.features ?? [],
  };
}

// --check <profilePath>：profile/bundles 启用的模块，其 feature 必须在 [compile].features 内。
// 恒链接模块（modules.toml feature = ""）跳过。缺失即失败（编制期，早于运行期 require_feature）。
function check(profilePath) {
  const profile = loadProfile(profilePath);
  const features = new Set(profile.compileFeatures);
  const modules = parseToml(readFileSync(join(root, "modules.toml"), "utf8")).module ?? [];
  const featureOf = new Map(modules.map((m) => [m.id, m.feature ?? ""]));
  const ids = new Set();
  for (const bundle of profile.bundles) {
    const file = parseToml(readFileSync(join(root, "bundles", `${bundle}.bundle.toml`), "utf8"));
    for (const row of file.modules ?? []) if (row.enable === true) ids.add(row.module);
  }
  for (const row of profile.modules) if (row.enable === true) ids.add(row.module);
  const missing = [];
  for (const id of ids) {
    const feature = featureOf.get(id);
    if (feature === undefined) missing.push(`${id} (not in modules.toml)`);
    else if (feature && !features.has(feature)) missing.push(`${id} -> ${feature}`);
  }
  if (missing.length) throw new Error(`profile ${profile.name} misses features: ${missing.join(", ")}`);
  console.log(`profile ${profile.name} covers ${ids.size} enabled module(s)`);
}

const args = process.argv.slice(2);
if (args[0] === "--print-features") {
  console.log(loadProfile(args[1]).compileFeatures.join(","));
} else if (args[0] === "--check") {
  check(args[1]);
} else if (args[0]) {
  const profile = loadProfile(args[0]);
  const features = profile.compileFeatures.join(",");
  console.log(`cargo build -p forge-admin-server --release --no-default-features --features "${features}"`);
  console.log(`cargo run -p forge-admin-server --bin export-admin-schema --no-default-features --features "${features}" -- apps/forge-admin/web/src/spec/admin-schema.json`);
} else {
  console.error("usage: build-profile.mjs <profile.toml> | --print-features <profile.toml> | --check <profile.toml>");
  process.exit(1);
}
```

`check-strip-matrix.ps1` 追加 platform 轮次（commerce 轮次由 Task 9 在 `profile.commerce.toml` 创建后接入，见 Task 9 Step 3）：

```powershell
node scripts/build-profile.mjs --check apps/forge-admin/profile.toml
if ($LASTEXITCODE -ne 0) { throw "platform profile does not cover bundle modules" }
```

> 轮次分工：Task 2/3 的 `--no-default-features --features profile-health` 只是「无 console 可编译」的编译轮；commerce SKU 的最小性由 Task 9 接入的全集轮次断言，二者不可互相替代。

`check-admin-frontends.mjs` 追加：

```js
// 非平台 SKU 的 dist 中不得出现控制面页面。
if (!keys.includes("system.tenants")) {
  const hits = assets.filter((f) => readFileSync(f, "utf8").includes("system.tenants"));
  if (hits.length) fail(`console pages bundled into a product build: ${hits.join(", ")}`);
}
```

- [ ] **Step 3: 跑门禁**

Run: `powershell -File scripts/check-strip-matrix.ps1`
Expected: platform 轮、product 轮、前端产物断言全部通过。

- [ ] **Step 4: 提交**

```bash
git add apps/forge-admin/server/tests/strip_matrix.rs scripts
git commit -m "test(strip): 增加 commerce SKU 双端最小性断言与 build-profile 命令"
```

---

### Task 8: 文档与纪律门禁

**Files:**
- Verify: `docs/ADR/034-product-editions.md` 已存在（Status: Accepted）；本任务补充 STANDARDS/AGENTS/ARCHITECTURE 与索引复核
- Verify: `docs/ADR/README.md`（索引行 034 已存在）
- Modify: `docs/STANDARDS.md`（纪律五条，指向 ADR-034）
- Modify: `docs/ARCHITECTURE.md`（一行：platform-console feature 门控与 SKU 裁剪）
- Modify: `AGENTS.md`（Hard rules 补一条：控制面进 console；前端页面走生成清单）

- [ ] **Step 1: 复核 ADR-034 与索引**

ADR-034 与 `docs/ADR/README.md` 索引行已存在（Status: Accepted，SKU = Profile 表述）。若与收敛后的 spec 不一致，按 spec 修正措辞；不再新建 ADR。

- [ ] **Step 2: 更新 STANDARDS / AGENTS / ARCHITECTURE**

把 spec §5 五条纪律（含第 0 条裁剪边界准则）写入 STANDARDS 对应小节；AGENTS.md Hard rules 增补一行；ARCHITECTURE.md 补一行：控制面在 `forge-module-system` 的 `platform-console` feature 门控下，产品 SKU 编译期缺席。

- [ ] **Step 3: 跑文档门禁**

Run: `node scripts/check-docs-links.mjs && node scripts/check-docs-claims.mjs && node scripts/check-docs-meta.mjs`
Expected: 全绿。

- [ ] **Step 4: 提交**

```bash
git add docs AGENTS.md
git commit -m "docs(adr): 记录产品发行版与平台控制面切分决策"
```

---

## W4：commerce 私有化 SKU 试点

### Task 9: commerce SKU 的 profile、产品种子与端到端验证

（`[compile].features` 随 profile 在本任务写实；不涉及独立配置文件。）

**Files:**
- Create: `apps/forge-admin/profile.commerce.toml`（`kind = "admin"`；`bundles = ["base", "commerce", "payments"]`；`[compile].features` 写实）
- Create: `apps/forge-admin/products.commerce.toml`（仅 `commerce.suite` 一条；构建/部署时经 `FORGE_PROFILE_DIR` 或 build.rs 资产选择使用）
- Modify: `apps/forge-admin/server/build.rs`（当 `FORGE_PRODUCTS_FILE` 环境变量存在时嵌入指定产品种子文件；默认 `products.toml` 不变）
- Modify: `scripts/check-strip-matrix.ps1`（接入 commerce SKU 的 `--check` 与构建轮次）

**Interfaces:**
- Produces: profile + 单产品种子；`node scripts/build-profile.mjs --check apps/forge-admin/profile.commerce.toml` 通过；启动后 `/admin/tenants` 返回 404；登录绑定 `default` 租户与唯一产品 `commerce.suite`。

- [ ] **Step 1: 写失败测试（profile 尚不存在 → 必然红）**

`apps/forge-admin/server/tests/profile_compile.rs` 追加：

```rust
#[test]
fn commerce_profile_omits_console_and_includes_commerce_features() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../profile.commerce.toml");
    let raw = std::fs::read_to_string(&path).expect("profile.commerce.toml");
    let manifest = forge_admin_server::profile::parse_profile_manifest(&raw).expect("parse");
    let features = manifest.compile.map(|c| c.features).unwrap_or_default();
    assert!(!features.iter().any(|f| f == "module-console"));
    assert!(features.iter().any(|f| f == "module-mall"));
}
```

- [ ] **Step 2: 跑交叉校验确认失败（profile 尚不存在）**

Run: `node scripts/build-profile.mjs --check apps/forge-admin/profile.commerce.toml`
Expected: FAIL（`ENOENT ... profile.commerce.toml`）。

- [ ] **Step 3: 实现 profile 与单产品种子**

`apps/forge-admin/profile.commerce.toml`：

```toml
name = "commerce"
kind = "admin"
bundles = ["base", "commerce", "payments"]

[compile]
# 恒链接模块不列。构建：--no-default-features --features "<本列表>"
features = [
  "profile-health", "profile-worker",
  "module-mall", "module-cms", "module-distribution",
  "module-payment", "payment-wechat", "payment-alipay",
]
```

`apps/forge-admin/products.commerce.toml` 仅保留 `commerce.suite` 产品条目（从 `products.toml` 复制该条，`version = 1`）。`build.rs` 支持 `FORGE_PRODUCTS_FILE` 指定产品种子后参与嵌入。

`scripts/check-strip-matrix.ps1` 追加 commerce SKU 轮次：

```powershell
node scripts/build-profile.mjs --check apps/forge-admin/profile.commerce.toml
if ($LASTEXITCODE -ne 0) { throw "commerce profile does not cover bundle modules" }
$commerceFeatures = node scripts/build-profile.mjs --print-features apps/forge-admin/profile.commerce.toml
if (-not $commerceFeatures) { throw "commerce profile features empty" }
Invoke-CargoStripTest -Label "commerce-sku" -NoDefaultFeatures -ExtraFeatures $commerceFeatures.Split(",")
```

- [ ] **Step 4: 端到端验证**

```bash
node scripts/build-profile.mjs --check apps/forge-admin/profile.commerce.toml            # 期望：covers N enabled module(s)
node scripts/build-profile.mjs apps/forge-admin/profile.commerce.toml                    # 打印构建命令
features=$(node scripts/build-profile.mjs --print-features apps/forge-admin/profile.commerce.toml)
cargo build -p forge-admin-server --release --no-default-features --features "$features"
cargo run -p forge-admin-server --bin export-admin-schema --no-default-features --features "$features" -- apps/forge-admin/web/src/spec/admin-schema.json
cd apps/forge-admin/web && node scripts/generate-admin-spec.mjs && pnpm build
grep -rl "system.tenants" dist/assets | wc -l                                            # 期望 0
```

启动（独立库、`FORGE_TENANT_MODE=single`、`FORGE_PRODUCTS_FILE=apps/forge-admin/products.commerce.toml`）后：

```bash
curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:3020/admin/tenants        # 期望 404
curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:3020/admin/products/mine # 期望 200/401（路由存在）
```

Expected: 404 / 路由存在 / 0 个控制面 chunk；登录后直达 `commerce.suite` 首页且无产品选择页；支付/短信等运维面由部署（platform）域管理员可用。

- [ ] **Step 5: 提交**

```bash
git add apps/forge-admin/profile.commerce.toml apps/forge-admin/products.commerce.toml apps/forge-admin/server/build.rs apps/forge-admin/server/tests/profile_compile.rs scripts/check-strip-matrix.ps1
git commit -m "feat(sku): 试点 commerce 私有化发行版"
```

---

## 自审记录

- Spec 覆盖：形态与边界（Task 1/8）、控制面切分（Task 2-4）、前端构建裁剪（Task 5-6）、最小性判据（Task 3/4/7/9）、操作面 build-profile（Task 7）、纪律（Task 8）、试点（Task 9）。非目标（域名/微服务）未纳入，符合 spec §6。
- 无占位：每个代码步骤给出可落地骨架；被迁移 handler 的内部路径换算以 `cargo check` 为准（Task 3 已注明）；API 已按真实签名核验（`ModuleDescriptor::new(id).module_kind(...)`、`RouteCatalog::routes()` 的 `"METHOD path"` key）。
- 类型一致性：`ResolvedProfile.compile_features: Vec<String>`、`BUNDLED_PAGES: Record<string, PageMeta>`、`#[cfg(feature = "platform-console")]` 门控点（路由 catalog/router、前缀、种子、权限码）在 Task 1-6 间一致。
- 单一来源：feature 集只在各 SKU 的 profile `[compile]` 段；路由 scope 只在模块贡献与 `ADMIN_ROUTE_PREFIXES`，host `GLOBAL_ADMIN_PREFIXES` 不动。
