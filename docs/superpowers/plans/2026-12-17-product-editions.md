# 产品发行版（SKU）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 为「产品私有化交付」打基础：以 Profile 作为 SKU（发行版），把平台控制面（产品/租户/菜单管理）从 system 恒链接内核切到独立 `forge-module-console`，并把前端从「整包 + 运行期过滤」改为「构建期页面清单裁剪」，用 strip matrix 双端断言最小性。

**Architecture:** 新增 platform 类模块 `forge.module.console`（feature `module-console`，仅 platform SKU 编译）；system 保留数据模型、绑定与运行路由，console 单向依赖 system，并通过自有的 `ConsoleState`（catalog/products/sessions/invalidation/audit）接收端口，不复用 `SystemState`；SKU 由该 profile 的 `[compile].features` 表达（单一来源），启动时 fail-closed 校验；前端打包清单由该 SKU 二进制导出的 schema 驱动，`registry.ts` 从生成清单导入 meta，未激活页面不进入依赖图。

**Tech Stack:** Rust（axum、Cargo features、forge_compose）、React + Ant Design（Vite、Vitest）、Node 脚本（生成器与门禁）、PowerShell strip matrix。

**Spec:** [docs/superpowers/specs/2026-12-17-product-editions-design.md](../specs/2026-12-17-product-editions-design.md)

## Global Constraints

- 不改任何已发布 URL、resource id、权限码、菜单 id；`/admin/tenants*`、`/admin/products*`、`/admin/menus*` 的 URL 在前端与接口层保持不变。
- Schema 只走版本化迁移；本计划**不新增表**，产品/租户/菜单表留在 system 迁移中，console 无 `migrations`。
- Module/Bundle/Profile 词汇与结构不变；console 在 `modules.toml` 登记、经 `node scripts/generate-module-registry.mjs` 生成注册表，禁止手改 `module_registry.generated.rs`。
- 依赖方向：console → system 单向；`check-dep-edges.ps1` 不得出现反向边。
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

### Task 2: `forge-module-console` 模块骨架

**Files:**
- Create: `crates/modules/platform/forge-module-console/Cargo.toml`
- Create: `crates/modules/platform/forge-module-console/src/lib.rs`
- Modify: `modules.toml`（新增 console 行）
- Modify: `apps/forge-admin/profile.toml`（`[compile].features` 追加 `"module-console"`）
- Modify: `apps/forge-admin/server/Cargo.toml`（`module-console` feature + optional dep + default features）
- Modify: `apps/forge-admin/server/src/module_builds.rs`（`forge_module_console` 工厂）
- Modify: `bundles/admin.bundle.toml`（启用 console；platform 控制面归 admin bundle）
- Regenerate: `apps/forge-admin/server/src/module_registry.generated.rs`（`node scripts/generate-module-registry.mjs`）
- Modify: `apps/forge-admin/server/tests/strip_matrix.rs`（console 存在/缺席断言）
- Modify: `apps/forge-admin/server/tests/profile_compile.rs`（platform profile 的 console 声明断言）

**参考写法（零上下文实现者）：** 新建 crate 的 `Cargo.toml` 依赖风格与 `crates/modules/internal/forge-module-health/Cargo.toml` 一致（注意它在 `internal/` 下，不是 `platform/`）；`catalog_descriptor()` 参照 `crates/modules/platform/forge-module-system/src/lib.rs:1027` 的真实构造链：

```rust
ModuleDescriptor::new(MODULE_ID)
    .module_kind(forge_kernel::module::ModuleKind::Platform)
    .try_version(env!("CARGO_PKG_VERSION"))
    .expect("CARGO_PKG_VERSION must be valid semver")
```

（不存在 `ModuleDescriptor::new(id, title, kind)` 这种三参构造；无 seams 时不写 `.provides()`。）console 尚不贡献菜单/路由，`contribute()` 返回 `ModuleContributions::default()`。

**Cargo 依赖（骨架阶段）：** `forge-kernel`、`forge-assembly`；Task 3 起再加 `forge-module-system`、`forge-admin-runtime`、`forge-web-axum`、`axum`、`serde_json`。

**preflight 注记：** `preflight_module_kinds` 对 Platform 类模块的应用归属校验以实际实现为准；system 已贡献 `forge.app.platform` 的 `ApplicationSurfaceContribution`，console **不新增** application surface，菜单种子沿用 system 的 `owner_id` 映射（`forge.host.*` → `forge.app.platform`）。

**Interfaces:**
- Produces: `forge_module_console::{MODULE_ID, ConsoleModule, build, catalog_descriptor}`；host feature `module-console`；registry 条目 `forge.module.console`。

- [ ] **Step 1: 写失败测试**

`apps/forge-admin/server/tests/strip_matrix.rs` 追加：

```rust
#[cfg(feature = "module-console")]
mod with_console {
    #[test]
    fn console_compiled_in_platform_sku() {
        assert!(
            forge_admin_server::module_registry::entry("forge.module.console").is_some(),
            "console must be linked when module-console is on"
        );
    }
}

#[cfg(not(feature = "module-console"))]
mod without_console {
    #[test]
    fn console_absent_in_product_sku() {
        assert!(
            forge_admin_server::module_registry::entry("forge.module.console").is_none(),
            "console must not be linked without module-console"
        );
    }
}
```

`apps/forge-admin/server/tests/profile_compile.rs` 追加（读取嵌入的 platform profile）：

```rust
#[test]
fn platform_profile_declares_console() {
    let raw = forge_admin_server::profile::embedded_profile_toml();
    let manifest = forge_admin_server::profile::parse_profile_manifest(raw).expect("parse");
    let features = manifest.compile.map(|c| c.features).unwrap_or_default();
    assert!(features.iter().any(|f| f == "module-console"));
}

#[cfg(feature = "module-console")]
#[test]
fn platform_profile_valid_with_console_compiled() {
    assert!(forge_admin_server::profile::load_boot_profile(None, None).is_ok());
}

#[cfg(not(feature = "module-console"))]
#[test]
fn platform_profile_rejected_without_console_feature() {
    let err = forge_admin_server::profile::load_boot_profile(None, None).unwrap_err();
    assert!(err.contains("module-console"), "{err}");
}
```

> `load_boot_profile` 内部已调用 `validate_profile`：无 console feature 的构建下它本身返回 `Err`，因此拒绝断言用 `unwrap_err()`（不要先 `expect` 再验证）。

- [ ] **Step 2: 跑测试确认失败**

Run: `cargo test -p forge-admin-server --test strip_matrix`
Expected: FAIL/编译失败（crate 不存在）。

- [ ] **Step 3: 实现骨架**

`apps/forge-admin/profile.toml`：`[compile].features` 追加 `"module-console"`（Task 1 已建该段）。

`crates/modules/platform/forge-module-console/src/lib.rs`：

```rust
//! Platform console module: product / tenant / menu management surfaces.
//! Compiled only in the `platform` SKU (feature `module-console`);
//! depends on `forge-module-system` ports one way (console -> system).

use forge_assembly::{ContributedModule, ModuleContributions};
use forge_kernel::module::{ModuleDescriptor, ModuleKind, ModuleResult};
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.console";

pub struct ConsoleModule;

pub fn build() -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(ConsoleModule))
}

pub fn catalog_descriptor() -> ModuleDescriptor {
    forge_kernel::module::ModuleDescriptor::new(MODULE_ID)
        .module_kind(forge_kernel::module::ModuleKind::Platform)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
}

impl ContributedModule for ConsoleModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions::default())
    }
}
```

`modules.toml` 追加：

```toml
[[module]]
id = "forge.module.console"
crate = "forge-module-console"
api = ""
descriptor = "catalog_descriptor"
contract_version = "0.1.0"
feature = "module-console"
```

`apps/forge-admin/server/Cargo.toml`：`[features]` 加 `module-console = ["dep:forge-module-console"]` 并加入 `default = [...]`；`[dependencies]` 加 `forge-module-console = { path = "../../../crates/modules/platform/forge-module-console", optional = true }`。`bundles/admin.bundle.toml` 追加 `module = "forge.module.console"` 行（`enable = true`）。`module_builds.rs`：

```rust
#[cfg(feature = "module-console")]
pub fn forge_module_console(_host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    forge_module_console::build()
}
```

- [ ] **Step 4: 重新生成注册表并跑测试**

Run: `node scripts/generate-module-registry.mjs && cargo test -p forge-admin-server --test strip_matrix && cargo test -p forge-admin-server --test profile_compile && cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health`
Expected: 默认（platform）`with_console` 与 `platform_profile_valid_with_console_compiled` 通过；`--no-default-features` 下 `without_console` 与 `platform_profile_rejected_without_console_feature` 通过（后两者需另一条编译轮次跑 profile_compile：`cargo test -p forge-admin-server --test profile_compile --no-default-features --features profile-health`）。

- [ ] **Step 5: 提交**

```bash
git add crates/modules/platform/forge-module-console modules.toml apps/forge-admin/profile.toml apps/forge-admin/server bundles/admin.bundle.toml
git commit -m "feat(console): 新增平台控制面模块骨架"
```

---

## W1：控制面迁移（URL 不变）

### Task 3: 产品/租户管理路由迁入 console

**Files:**
- Move: `crates/modules/platform/forge-module-system/src/routes/tenants.rs` → `crates/modules/platform/forge-module-console/src/routes/tenants.rs`
- Move: `crates/modules/platform/forge-module-system/src/routes/products.rs` → `crates/modules/platform/forge-module-console/src/routes/products.rs`
- Create: `crates/modules/platform/forge-module-console/src/state.rs`（`ConsoleState`：显式端口，不复用 `SystemState`）
- Create: `crates/modules/platform/forge-module-console/src/routes/mod.rs`（console 路由组装）
- Modify: `crates/modules/platform/forge-module-system/src/routes/mod.rs`（移除管理路由与 scope 前缀）
- Modify: `crates/modules/platform/forge-module-system/src/lib.rs`（`ADMIN_ROUTE_PREFIXES` 移除 `/admin/tenants`、`/admin/product-catalog`）
- Modify: `crates/modules/platform/forge-module-console/src/lib.rs`（`admin_route_scopes` 贡献 `/admin/tenants`、`/admin/product-catalog`）
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`（cfg 构造 `ConsoleState` 并挂载 console 路由）

**迁移清单（精确）：**
- system `routes/mod.rs` 中要移除的注册：`protected_route_catalog()` 与 `protected_routes()` 中的 `/admin/tenants`（GET/POST）、`/admin/tenants/{id}`（PUT/DELETE）、`/admin/products`（GET/POST）、`/admin/products/options`、`/admin/products/{id}`（PUT/DELETE）、`/admin/product-catalog`（GET/POST）、`/admin/product-catalog/options`、`/admin/product-catalog/{id}`（PUT/DELETE）。保留 `/admin/products/mine` 与 `/admin/session/product`（会话绑定，属运行内核，在 `routes/apps.rs`）。
- `wiring/admin_scope.rs` **不改**：`GLOBAL_ADMIN_PREFIXES`（含 `/admin/products`、`/admin/menus`）是 host 的全局豁免政策，不是模块归属清单。
- 租户的 schema 驱动 CRUD 前缀 `/admin/system.tenants` 归属 console：随 `resource_definition` 的 AdminResource 移到 console 后，host 的 `mount_resource_crud` 会按 resource 自动挂载；scope 归属以 `ADMIN_ROUTE_PREFIXES` 调整为准（把 `/admin/system.tenants` 从 system 列表移到 console 贡献）。以 `validate_admin_route_coverage` 在启动/测试中不报错为准。
- console `state.rs`（显式端口，边界判据）：

```rust
//! ConsoleState: only the ports the console handlers actually use.
//! Login/MFA/captcha/webauthn/api_keys stay out — they are kernel concerns.

use forge_admin_runtime::SharedAudit;
use forge_module_system::routes::{SharedCatalog, SharedSessions};
use forge_module_system::SharedProductRegistry;
use forge_module_system::SharedInvalidation;

#[derive(Clone)]
pub struct ConsoleState {
    pub catalog: SharedCatalog,
    pub products: SharedProductRegistry,
    pub sessions: SharedSessions,
    pub invalidation: SharedInvalidation,
    pub audit: SharedAudit,
}

// 迁移过来的 handler 用 `State<SharedCatalog>` 等提取器；with_state(ConsoleState)
// 要求逐项 FromRef。端口集合以被迁移 handler 实际使用的 State 提取器为准
// （cargo check 报错即补一项，不引入无关端口）。
macro_rules! console_from_ref {
    ($($field:ident : $ty:ty),+ $(,)?) => {
        $(
            impl axum::extract::FromRef<ConsoleState> for $ty {
                fn from_ref(state: &ConsoleState) -> Self {
                    state.$field.clone()
                }
            }
        )+
    };
}

console_from_ref!(
    catalog: SharedCatalog,
    products: SharedProductRegistry,
    sessions: SharedSessions,
    invalidation: SharedInvalidation,
    audit: SharedAudit,
);
```

> system 的 `pub use` 以实际为准：`SharedProductRegistry` / `SharedInvalidation` 若未在 crate 根导出，补 `pub use`（只加被 console 使用的项，不加新 trait）。

- console `routes/mod.rs`：

```rust
use crate::state::ConsoleState;
use forge_web_axum::{RouteCatalog, RouterContribution};
use axum::routing::{delete, get, post, put};

mod products;
mod tenants;

pub fn protected_route_catalog() -> RouteCatalog {
    RouteCatalog::new()
        .route(axum::http::Method::GET, "/admin/tenants")
        .route(axum::http::Method::POST, "/admin/tenants")
        .route(axum::http::Method::PUT, "/admin/tenants/{id}")
        .route(axum::http::Method::DELETE, "/admin/tenants/{id}")
        .route(axum::http::Method::GET, "/admin/products")
        .route(axum::http::Method::POST, "/admin/products")
        .route(axum::http::Method::GET, "/admin/products/options")
        .route(axum::http::Method::PUT, "/admin/products/{id}")
        .route(axum::http::Method::DELETE, "/admin/products/{id}")
        .route(axum::http::Method::GET, "/admin/product-catalog")
        .route(axum::http::Method::POST, "/admin/product-catalog")
        .route(axum::http::Method::GET, "/admin/product-catalog/options")
        .route(axum::http::Method::PUT, "/admin/product-catalog/{id}")
        .route(axum::http::Method::DELETE, "/admin/product-catalog/{id}")
}

pub fn protected_routes(state: ConsoleState) -> RouterContribution {
    let router = axum::Router::new()
        .route("/admin/tenants", get(tenants::list_tenants).post(tenants::create_tenant))
        .route("/admin/tenants/{id}", put(tenants::update_tenant).delete(tenants::delete_tenant))
        .route("/admin/products", get(products::list_products).post(products::create_product))
        .route("/admin/products/options", get(products::product_options))
        .route("/admin/products/{id}", put(products::update_product).delete(products::delete_product))
        .with_state(state);
    RouterContribution { router, catalog: protected_route_catalog() }
}
```

> product-catalog 的 handler 名以 system `routes/mod.rs:179-182` 现有注册为准，原样迁移。

> 实现者注意：被移动的 handler 内部 `crate::` 路径改为 `forge_module_system::`（例如 `crate::catalog::CatalogStore` → `forge_module_system::catalog::CatalogStore`，`crate::routes::SharedCatalog` → `forge_module_system::routes::SharedCatalog`）。system 需要 `pub use` 补齐被移动 handler 引用的公开项（以 `cargo check` 报错为准，只补被 console 使用的类型，不加新 trait）。

`route_mount.rs`（`mount_product_routes` 中 system 合并之后，显式构造 ConsoleState）：

```rust
#[cfg(feature = "module-console")]
{
    let console_state = forge_module_console::state::ConsoleState {
        catalog: input.catalog.clone(),
        products: input.products.clone(),
        sessions: input.sessions.clone(),
        invalidation: input.invalidation.clone(),
        audit: input.audit.clone(),
    };
    let prot_console = forge_module_console::routes::protected_routes(console_state);
    protected = protected.merge(prot_console.router);
    protected_catalog.merge(prot_console.catalog);
}
```

- [ ] **Step 1: 写失败测试**（`apps/forge-admin/server/tests/strip_matrix.rs` 的 `without_console` 追加）

```rust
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
```

> 若 `forge_module_system::routes` 不是 pub，先补 `pub mod routes;`（以 `cargo check` 为准）。

- [ ] **Step 2: 跑测试确认失败（迁移前路由仍在 system）**

Run: `cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health`
Expected: FAIL（`/admin/tenants` 仍存在）。

- [ ] **Step 3: 执行迁移**

按上方清单移动文件与路由；补 `pub use`；挂载 console 路由。

- [ ] **Step 4: 跑测试确认通过（platform 与 product 两侧）**

Run: `cargo test -p forge-admin-server && cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health`
Expected: platform 默认构建全绿（URL 行为不变，既有 HTTP 测试覆盖 `/admin/tenants`、`/admin/products`）；product 侧断言通过。

- [ ] **Step 5: 提交**

```bash
git add crates/modules/platform/forge-module-console crates/modules/platform/forge-module-system apps/forge-admin/server
git commit -m "refactor(console): 产品与租户管理路由迁入控制面模块"
```

---

### Task 4: 菜单管理路由与平台专属菜单种子迁入 console

**Files:**
- Modify: `crates/modules/platform/forge-module-system/src/routes/mod.rs`（移除 `/admin/menus` 管理端注册；保留 `/admin/menus/tree`）
- Move handlers: `crates/modules/platform/forge-module-system/src/routes/system/menus.rs` 中的管理端函数（`list_menus_admin`、`save_menu`、`delete_menu`、`reorder_menus`）→ `crates/modules/platform/forge-module-console/src/routes/menus.rs`；`menus_tree` 留在 system。
- Modify: `crates/modules/platform/forge-module-system/src/lib.rs`（`default_menu_seeds()` 删除 `system.tenants`、`system.menus`、`system.products`、`system.apps` 四条；对应按钮种子一并移除）
- Modify: `crates/modules/platform/forge-module-console/src/lib.rs`（贡献四条菜单种子与对应按钮权限码；`admin_route_scopes` 维持 Task 3 的 `/admin/tenants`、`/admin/product-catalog`，**不加 `/admin/menus`**——它在 host 的 `GLOBAL_ADMIN_PREFIXES` 里是全局豁免）
- Verify: `crates/modules/platform/forge-module-system/src/platform_only_menus.rs` 清单不变（校验语义仍归 system）
- **Do not modify:** `apps/forge-admin/server/src/wiring/admin_scope.rs`（host 豁免政策，与模块归属无关）

**范围澄清（核实过）：** 后端不存在 `/admin/apps*` CRUD——前端 `modules/system/apps/page.tsx` 读的是 host 挂载的只读 `/admin/app-catalog`。因此 console 只接管 `system.apps` 菜单种子与前端页（Task 5 移目录）；`app-catalog` 的挂载与 owner（`forge.host.admin`）不动。

- [ ] **Step 0: 列出 handler 白名单**

Run: `grep -n "pub(super) async fn\|pub async fn" crates/modules/platform/forge-module-system/src/routes/system/menus.rs`
Expected: 得到该文件全部 handler；在任务记录中列白名单：管理端（`list_menus_admin`/`save_menu`/`delete_menu`/`reorder_menus` 及文件内实际同名函数）迁 console；`menus_tree` 与权限树相关留在 system。白名单之外不搬。

**迁移清单（精确）：**
- 菜单种子：`system.tenants`（lib.rs ~220 行）、`system.menus`（~262）、`system.products`（~304）、`system.apps`（~340），及其 `button_seed(...)` 按钮（以种子中 `parent_id` 指向这四条的按钮为准）。
- 菜单管理路由：`/admin/menus`（GET/POST）、`/admin/menus/{id}`（PUT/DELETE）、`/admin/menus/reorder`（PUT）→ console；`/admin/menus/tree`（运行期壳）留 system。
- 权限码：为上述管理端按钮贡献的 code 从 system `system_permission_codes()` 移入 console `permission_codes()`；字符串不变。

- [ ] **Step 1: 写失败测试**（`apps/forge-admin/server/tests/strip_matrix.rs` `without_console` 追加）

```rust
#[test]
fn platform_console_menu_seeds_absent_without_console() {
    let seeds = forge_module_system::system_menu_seeds();
    for id in ["system.tenants", "system.products", "system.apps", "system.menus"] {
        assert!(
            seeds.iter().all(|seed| seed.id != id),
            "{id} must be contributed by console, not the kernel"
        );
    }
    // 运行内核菜单仍在。
    assert!(seeds.iter().any(|seed| seed.id == "system.users"));
    assert!(seeds.iter().any(|seed| seed.id == "system.roles"));
}
```

- [ ] **Step 2: 跑测试确认失败**

Run: `cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health`
Expected: FAIL（四条种子仍在 system）。

- [ ] **Step 3: 执行迁移**

移动种子与 handler；console `contribute()`：

```rust
Ok(ModuleContributions {
    menus: forge_admin_runtime::MenuContribution::from_seeds(menu_seeds()),
    permissions: forge_admin_runtime::PermissionContribution::from_codes(permission_codes()),
    admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
        scopes: vec![forge_admin_runtime::AdminRouteScope {
            owner_id: MODULE_ID.into(),
            prefixes: vec!["/admin/tenants".into(), "/admin/product-catalog".into()],
        }],
    },
    ..ModuleContributions::default()
})
```

- [ ] **Step 4: 跑测试确认通过**

Run: `cargo test -p forge-admin-server && cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health && powershell -File scripts/check-standards.ps1 && powershell -File scripts/check-dep-edges.ps1`
Expected: 全绿；platform SKU 菜单树/管理页行为不变。

- [ ] **Step 5: 提交**

```bash
git add crates/modules/platform/forge-module-console crates/modules/platform/forge-module-system apps/forge-admin/server
git commit -m "refactor(console): 菜单管理与平台专属菜单种子迁入控制面模块"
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
- Modify: `apps/forge-admin/server/tests/strip_matrix.rs`（console 缺席时的路由/种子断言已在 Task 3/4 加入，本任务补充 console 模块级断言）
- Modify: `scripts/check-strip-matrix.ps1`（platform profile 的 `--check`；commerce 轮次由 Task 9 在 profile 创建后接入）
- Modify: `scripts/check-admin-frontends.mjs`（新增 dist 控制面 chunk 缺席断言）

**Interfaces:**
- Consumes: Task 1-6 产物。
- Produces: `node scripts/build-profile.mjs --print-features apps/forge-admin/profile.toml` 输出逗号分隔 feature 集；`--check <profile>` 校验 profile 内 bundles 与 `[compile]` 一致；`powershell -File scripts/check-strip-matrix.ps1` 覆盖 platform 与 commerce 两个 SKU（commerce 轮次于 Task 9 接通）。

- [ ] **Step 1: 写失败测试**（`strip_matrix.rs` `without_console` 追加）

```rust
#[test]
fn console_module_entry_absent() {
    assert!(forge_admin_server::module_registry::entry("forge.module.console").is_none());
    assert!(forge_admin_server::module_registry::entry("forge.module.system").is_some());
}
```

- [ ] **Step 2: 跑测试确认失败（若 Task 2 后未同步该断言）**

Run: `cargo test -p forge-admin-server --test strip_matrix --no-default-features --features profile-health`
Expected: 视当前状态通过或失败；失败则补实现（无实现可补，仅断言；若通过则记录输出）。

- [ ] **Step 3: 实现 build-profile 脚本并扩展 strip matrix**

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

- [ ] **Step 4: 跑门禁**

Run: `powershell -File scripts/check-strip-matrix.ps1`
Expected: platform 轮、product 轮、前端产物断言全部通过。

- [ ] **Step 5: 提交**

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
- Modify: `docs/ARCHITECTURE.md`（一行：console 模块与 SKU 裁剪）
- Modify: `AGENTS.md`（Hard rules 补一条：控制面进 console；前端页面走生成清单）

- [ ] **Step 1: 复核 ADR-034 与索引**

ADR-034 与 `docs/ADR/README.md` 索引行已存在（Status: Accepted，SKU = Profile 表述）。若与收敛后的 spec 不一致，按 spec 修正措辞；不再新建 ADR。

- [ ] **Step 2: 更新 STANDARDS / AGENTS / ARCHITECTURE**

把 spec §5 五条纪律（含第 0 条裁剪边界准则）写入 STANDARDS 对应小节；AGENTS.md Hard rules 增补一行；ARCHITECTURE.md 模块表补 `forge.module.console`。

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
- Create: `apps/forge-admin/profile.commerce.toml`（`kind = "admin"`；`bundles = ["base", "commerce"]`；`[compile].features` 写实）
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
bundles = ["base", "commerce"]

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
- 类型一致性：`ResolvedProfile.compile_features: Vec<String>`、`ConsoleState`（显式端口）、`BUNDLED_PAGES: Record<string, PageMeta>`、`protected_routes(state: ConsoleState) -> RouterContribution` 在 Task 1/3/5/6 间一致。
- 单一来源：feature 集只在各 SKU 的 profile `[compile]` 段；路由 scope 只在模块贡献与 `ADMIN_ROUTE_PREFIXES`，host `GLOBAL_ADMIN_PREFIXES` 不动。
