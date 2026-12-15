# Tenant Product Entitlement Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add the product axis: a declarative `products.toml` defines products as app sets; each tenant carries one `product_id`; effective access is `user grants ∩ tenant product entitlement` (single-tenant mode = all apps).

**Architecture:** `ProductCatalog` is built at boot and validated against `AppCatalog`. `forge_tenants.product_id` is the tenant binding. All access resolution funnels through one helper (`granted_app_keys`) so login, picker, session bind, grant listing and grant writes cannot diverge. Product changes revoke removed grants and stale sessions.

**Tech Stack:** Rust (`forge-module-system`, `forge-admin-server`), Postgres migration, Axum, React/TanStack Query, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-15-shared-admin-surface-design.md` (Draft v2, §3.4–§3.5, §6)

## Global Constraints

- Products are a **tenant-authorization** concept (ADR-030), not an ADR-021 composition noun.
- `products.toml` is the single definition source; no DB product CRUD.
- Tenant ↔ exactly one product in this wave; add-ons are out of scope.
- `tenant_mode=single` → entitlement = all catalog apps; `product_id` must stay `NULL`.
- Deployment-scope grants are intersected with the tenant entitlement at read time (available ≠ purchased).
- Do **not** commit unless the human partner authorizes commits.
- Server tests may OOM: prefer `cargo test -p forge-admin-server -j1`.

## File map

| File | Role |
|---|---|
| `crates/modules/forge-module-system/src/product_catalog.rs` (new) | `Product`, `ProductCatalog`, entitlement |
| `crates/modules/forge-module-system/src/entitlement.rs` (new) | `entitled_app_keys` helper |
| `crates/modules/forge-module-system/src/catalog/mod.rs` | `TenantRecord.product_id` |
| `crates/modules/forge-module-system/src/pg_catalog/{mod,pg_tenants}.rs` | `SCHEMA_SQL` + SQL |
| `crates/modules/forge-module-system/src/migrations/0002_tenant_product.sql` (new) | **system-owner** ALTER (ADR-033) |
| `crates/modules/forge-module-system/src/lib.rs` | register fragment in `migration_fragments()` / `contribute()` |
| `crates/modules/forge-module-system/src/routes/{apps,tenants}.rs` | intersection, validation, revocation |
| `crates/modules/forge-module-system/src/routes/products.rs` (new) | `GET /admin/product-catalog` |
| `apps/forge-admin/server/src/openapi/auth.rs` | `document_system_routes` entry for `GET /admin/product-catalog` (same shard as `/admin/tenants`) |
| `apps/forge-admin/products.toml` (new) | product definitions |
| `apps/forge-admin/server/src/products.rs` (new) | loader |
| `apps/forge-admin/server/src/{host.rs,wiring/modules.rs,wiring/route_mount.rs}` | boot wiring |
| `apps/forge-admin/web/src/modules/system/tenants/page.tsx` | product selector |
| `docs/ADR/030-…`, `docs/UPGRADING.md`, README, spec status | closeout |

## Deliberately deferred

- **API Key / non-session principals** carrying tenant context: session login/picker/grant paths **must** intersect entitlement in this plan; API Key parity is a follow-up task (spec §6.1). Do not claim done until a dedicated task lands.
- Interim guarantee while deferred: a regression test must prove an identity-only / API-key principal cannot reach app-scoped `/admin/*` (no `CurrentUser` extension → `app_selection_required`). If that test cannot be written, API Key parity stops being deferrable.
- Multi-product / add-ons per tenant; product CRUD UI; `ProductShellOverride`.

---

### Task 1: `ProductCatalog` + entitlement helper

**Files:**
- Create: `crates/modules/forge-module-system/src/product_catalog.rs`
- Create: `crates/modules/forge-module-system/src/entitlement.rs`
- Modify: `crates/modules/forge-module-system/src/lib.rs`

**Interfaces — Consumes:** `AppCatalog` (Task A3). **Produces:**
```rust
pub struct Product { pub id: String, pub title: String,
    pub title_i18n: BTreeMap<String, String>, pub apps: Vec<String> }
pub struct ProductCatalog { /* entries + by_id */ }
impl ProductCatalog {
    pub fn build(products: Vec<Product>, apps: &crate::app_catalog::AppCatalog) -> Result<Self, String>;
    pub fn get(&self, id: &str) -> Option<&Product>;
    pub fn entries(&self) -> &[Product];
    pub fn entitled(&self, product_id: Option<&str>, scope: &crate::tenant::TenantScope,
        apps: &crate::app_catalog::AppCatalog) -> BTreeSet<String>;
}
pub type SharedProductCatalog = std::sync::Arc<ProductCatalog>;

pub fn entitled_app_keys(products: &ProductCatalog, scope: &crate::tenant::TenantScope,
    tenant_product: Option<&str>, apps: &crate::app_catalog::AppCatalog) -> BTreeSet<String>;
```

- [ ] **Step 1: Failing tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_catalog::AppCatalog;
    use crate::tenant::TenantScope;
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};

    fn catalog() -> AppCatalog {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
        ];
        let surface = |owner: &str| (owner.to_string(), ApplicationSurface {
            title: owner.into(), title_i18n: Default::default(), icon: None,
            sort: 1, home_path: "/x".into(), includes: ShellIncludes::default(),
        });
        let surfaces = vec![
            surface("forge.module.system"),
            surface("forge.module.mall"),
            surface("forge.module.cms"),
        ];
        AppCatalog::build(&descriptors, &surfaces).unwrap()
    }

    fn product(id: &str, apps: &[&str]) -> Product {
        Product { id: id.into(), title: id.into(), title_i18n: Default::default(),
            apps: apps.iter().map(|a| a.to_string()).collect() }
    }

    #[test]
    fn duplicate_id_fails() {
        let apps = catalog();
        assert!(ProductCatalog::build(vec![
            product("p", &["forge.app.mall"]), product("p", &["forge.app.cms"]),
        ], &apps).is_err());
    }

    #[test]
    fn unknown_app_fails() {
        let apps = catalog();
        assert!(ProductCatalog::build(vec![product("p", &["forge.app.nope"])], &apps).is_err());
    }

    #[test]
    fn platform_app_fails() {
        let apps = catalog();
        assert!(ProductCatalog::build(vec![product("p", &["forge.app.platform"])], &apps).is_err());
    }

    #[test]
    fn empty_apps_fails() {
        let apps = catalog();
        assert!(ProductCatalog::build(vec![product("p", &[])], &apps).is_err());
    }

    #[test]
    fn multi_without_product_is_empty() {
        let apps = catalog();
        let products = ProductCatalog::build(vec![product("p", &["forge.app.mall"])], &apps).unwrap();
        assert!(entitled_app_keys(&products, &TenantScope::Multi, None, &apps).is_empty());
    }

    #[test]
    fn product_apps_are_entitled() {
        let apps = catalog();
        let products = ProductCatalog::build(vec![product("commerce.suite", &["forge.app.mall"])], &apps).unwrap();
        let keys = entitled_app_keys(&products, &TenantScope::Multi, Some("commerce.suite"), &apps);
        assert_eq!(keys.into_iter().collect::<Vec<_>>(), vec!["forge.app.mall".to_string()]);
    }

    #[test]
    fn single_mode_is_all_apps() {
        let apps = catalog();
        let products = ProductCatalog::build(vec![], &apps).unwrap();
        let keys = entitled_app_keys(&products, &TenantScope::Single, None, &apps);
        assert_eq!(keys.len(), apps.entries().len());
    }

    #[test]
    fn unknown_product_is_empty() {
        let apps = catalog();
        let products = ProductCatalog::build(vec![], &apps).unwrap();
        assert!(entitled_app_keys(&products, &TenantScope::Multi, Some("gone"), &apps).is_empty());
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-system --lib product_catalog::`
Expected: compile error.

- [ ] **Step 3: Implement**

`product_catalog.rs`:
```rust
use crate::app_catalog::AppCatalog;
use crate::tenant::TenantScope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Product {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    pub apps: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ProductCatalog {
    entries: Vec<Product>,
    by_id: BTreeMap<String, usize>,
}

pub type SharedProductCatalog = std::sync::Arc<ProductCatalog>;

impl ProductCatalog {
    pub fn build(products: Vec<Product>, apps: &AppCatalog) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut by_id = BTreeMap::new();
        for product in products {
            if product.id.trim().is_empty() {
                return Err("product: empty id".into());
            }
            if product.apps.is_empty() {
                return Err(format!("product `{}`: empty apps", product.id));
            }
            for app in &product.apps {
                let entry = apps.get(app)
                    .ok_or_else(|| format!("product `{}`: unknown app `{app}`", product.id))?;
                if entry.platform {
                    return Err(format!("product `{}`: platform app `{app}` is implicit", product.id));
                }
            }
            if by_id.contains_key(&product.id) {
                return Err(format!("duplicate product `{}`", product.id));
            }
            by_id.insert(product.id.clone(), entries.len());
            entries.push(product);
        }
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        let by_id = entries
            .iter()
            .enumerate()
            .map(|(index, product)| (product.id.clone(), index))
            .collect();
        Ok(Self { entries, by_id })
    }

    pub fn get(&self, id: &str) -> Option<&Product> {
        self.by_id.get(id).map(|index| &self.entries[*index])
    }

    pub fn entries(&self) -> &[Product] {
        &self.entries
    }

    pub fn entitled(
        &self,
        product_id: Option<&str>,
        scope: &TenantScope,
        apps: &AppCatalog,
    ) -> BTreeSet<String> {
        match scope {
            TenantScope::Single => apps.keys().map(str::to_string).collect(),
            TenantScope::Multi => product_id
                .and_then(|id| self.get(id))
                .map(|product| product.apps.iter().cloned().collect())
                .unwrap_or_default(),
        }
    }
}
```
`entitlement.rs`:
```rust
use crate::app_catalog::AppCatalog;
use crate::product_catalog::ProductCatalog;
use crate::tenant::TenantScope;
use std::collections::BTreeSet;

pub fn entitled_app_keys(
    products: &ProductCatalog,
    scope: &TenantScope,
    tenant_product: Option<&str>,
    apps: &AppCatalog,
) -> BTreeSet<String> {
    products.entitled(tenant_product, scope, apps)
}
```
`lib.rs`:
```rust
pub mod entitlement;
pub mod product_catalog;
pub use product_catalog::{Product, ProductCatalog, SharedProductCatalog};
```

- [ ] **Step 4: Run**

Run: `cargo test -p forge-module-system --lib product_catalog::`
Expected: PASS (8 tests).

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/modules/forge-module-system/src
git commit -m "feat(system): product catalog and tenant entitlement helper"
```

---

### Task 2: `products.toml` loader + boot wiring

**Files:**
- Create: `apps/forge-admin/products.toml`
- Create: `apps/forge-admin/server/src/products.rs`
- Modify: `apps/forge-admin/server/src/lib.rs` (`pub mod products;`)
- Modify: `apps/forge-admin/server/src/host.rs` (build catalog after `app_catalog`)
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs` (`RouteMountInput.products`)
- Modify: `crates/modules/forge-module-system/src/routes/state.rs` (`SystemState.products`)

**Interfaces — Consumes:** Task 1. **Produces:** `load_products(path: Option<&Path>) -> Result<Vec<Product>, String>` and a boot `SharedProductCatalog`.

- [ ] **Step 1: Create `apps/forge-admin/products.toml`**

```toml
version = 1

[[product]]
id = "commerce.suite"
title = "商城"
title_i18n = { zh-CN = "商城", en-US = "Commerce" }
apps = ["forge.app.mall"]

[[product]]
id = "content.suite"
title = "内容"
title_i18n = { zh-CN = "内容", en-US = "Content" }
apps = ["forge.app.cms"]

[[product]]
id = "crm.suite"
title = "客户"
title_i18n = { zh-CN = "客户", en-US = "CRM" }
apps = ["forge.app.crm"]
```

- [ ] **Step 2: Write the loader (failing test first)**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_manifest_parses() {
        let products = load_products(None).expect("products");
        assert!(products.iter().any(|p| p.id == "commerce.suite"));
    }

    #[test]
    fn wrong_version_fails() {
        let err = parse_products("version = 2\n").unwrap_err();
        assert!(err.contains("version"), "{err}");
    }

    #[test]
    fn unknown_app_fails_at_catalog_build() {
        // Parsing succeeds; AppCatalog validation happens in ProductCatalog::build (Task 1).
        let products = parse_products(
            "version = 1\n[[product]]\nid = \"x\"\ntitle = \"X\"\napps = [\"forge.app.nope\"]\n",
        )
        .unwrap();
        assert_eq!(products[0].id, "x");
    }
}
```
Run: `cargo test -p forge-admin-server products::` → FAIL (module missing).

- [ ] **Step 3: Implement**

```rust
use forge_module_system::Product;
use std::path::Path;

#[derive(serde::Deserialize)]
struct ProductsFile {
    version: u32,
    #[serde(default, rename = "product")]
    product: Vec<Product>,
}

const EMBEDDED: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../products.toml"));

fn parse_products(raw: &str) -> Result<Vec<Product>, String> {
    let file: ProductsFile = toml::from_str(raw).map_err(|e| format!("products.toml: {e}"))?;
    if file.version != 1 {
        return Err(format!("products.toml: unsupported version {}", file.version));
    }
    Ok(file.product)
}

pub fn load_products(path: Option<&Path>) -> Result<Vec<Product>, String> {
    match path {
        Some(path) => {
            let raw = std::fs::read_to_string(path)
                .map_err(|e| format!("read {}: {e}", path.display()))?;
            parse_products(&raw)
        }
        None => parse_products(EMBEDDED),
    }
}
```
Add `pub mod products;` to `apps/forge-admin/server/src/lib.rs`.

- [ ] **Step 4: Boot wiring**

In `host.rs`, after `app_catalog`:
```rust
let products_path = std::env::var("FORGE_PRODUCTS_FILE").ok().map(std::path::PathBuf::from);
let products = Arc::new(
    forge_module_system::ProductCatalog::build(
        crate::products::load_products(products_path.as_deref())?,
        app_catalog.as_ref(),
    )
    .map_err(|e| format!("product catalog: {e}"))?,
);
if tenant_mode == TenantMode::Multi && products.entries().is_empty() {
    return Err("product catalog is empty in multi-tenant mode".into());
}
```
Pass `products: products.clone()` into `RouteMountInput`; in `wiring/route_mount.rs` add
```rust
pub products: forge_module_system::SharedProductCatalog,
```
and in `build_system_state`:
```rust
products: input.products.clone(),
```
`SystemState` adds:
```rust
pub products: crate::product_catalog::SharedProductCatalog,
```
with `from_ref_field!(products, crate::product_catalog::SharedProductCatalog);`.

- [ ] **Step 5: Run**

Run: `cargo test -p forge-admin-server --lib products:: -j1`
Run: `cargo check -p forge-admin-server`
Expected: PASS.

- [ ] **Step 6: Commit (only if authorized)**

```bash
git add apps/forge-admin/products.toml apps/forge-admin/server/src
git commit -m "feat(admin): declarative products.toml and boot product catalog"
```

---

### Task 3: Tenant product column + stores

**Files:**
- Create: `crates/modules/forge-module-system/src/migrations/0002_tenant_product.sql`
- Modify: `crates/modules/forge-module-system/src/lib.rs` (`migration_fragments` / `contribute` migrations)
- Modify: `crates/modules/forge-module-system/src/pg_catalog/mod.rs` (`SCHEMA_SQL`)
- Modify: `crates/modules/forge-module-system/src/catalog/mod.rs` (`TenantRecord`)
- Modify: `crates/modules/forge-module-system/src/pg_catalog/pg_tenants.rs`
- **Do not** add this column under `apps/forge-admin/server/src/database/migrations/` (host owner); tenants are system-owned (ADR-033 / `docs/MIGRATIONS.md`).

**Interfaces — Produces:** `TenantRecord.product_id: Option<String>` persisted end to end.

- [ ] **Step 1: System-owner migration (ADR-033)**

`crates/modules/forge-module-system/src/migrations/0002_tenant_product.sql`:
```sql
ALTER TABLE public.forge_tenants
    ADD COLUMN IF NOT EXISTS product_id text;
```

Register on the system owner (today `migration_fragments()` / `enterprise_auth::migration_fragments()` only ships v1 `schema-baseline`):
```rust
pub fn migration_fragments() -> Vec<forge_admin_runtime::MigrationFragment> {
    let mut fragments = enterprise_auth::migration_fragments(); // v1 baseline
    fragments.push(forge_admin_runtime::MigrationFragment::new(
        2,
        "tenant_product",
        include_str!("migrations/0002_tenant_product.sql"),
    ));
    fragments
}
```
Ensure `SystemModule::contribute()` uses `crate::migration_fragments()` (not only `enterprise_auth::migration_fragments()`).

Mirror for empty-DB bootstrap in `pg_catalog::SCHEMA_SQL`:
```sql
CREATE TABLE IF NOT EXISTS forge_tenants (
    ...
    updated_at BIGINT NOT NULL DEFAULT 0,
    product_id TEXT,
    ...
);
-- Keep ADD COLUMN for recreate/idempotent bootstrap helpers if present:
ALTER TABLE forge_tenants ADD COLUMN IF NOT EXISTS product_id TEXT;
```
Do **not** edit frozen `migrations/0001_baseline.sql`.

- [ ] **Step 2: Record field**

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TenantRecord {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub status: TenantStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_id: Option<String>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
}
```
Add `product_id` to every `TenantRecord { .. }` construction in tests (`rg "TenantRecord \\{"`).

- [ ] **Step 3: SQL columns**

`pg_tenants.rs` — every SELECT gains `product_id`; every INSERT gains the column/bind:
```rust
"SELECT id, name, status, description, product_id, created_at, updated_at FROM forge_tenants ..."
...
product_id: row.get("product_id"),
...
"INSERT INTO forge_tenants (id, name, status, description, product_id, created_at, updated_at)
 VALUES ($1,$2,$3,$4,$5,$6,$7)
 ON CONFLICT (id) DO UPDATE SET ..., product_id=EXCLUDED.product_id, ..."
...
.bind(&tenant.product_id)
```
Apply to `list_tenants`, `get_tenant`, `save_tenant`, and `provision_tenant`.

- [ ] **Step 4: List response**

In `routes/tenants.rs` `list_tenants` json macro add:
```rust
"product_id": tenant.product_id,
```

- [ ] **Step 5: Run**

Run: `cargo test -p forge-module-system --lib tenants -j1`
Run: `cargo check -p forge-admin-server`
Expected: PASS (memory store needs no change beyond the struct).

- [ ] **Step 6: Commit (only if authorized)**

```bash
git add apps/forge-admin/server/src/database crates/modules/forge-module-system/src
git commit -m "feat(system): persist tenant product_id"
```

---

### Task 4: Entitlement intersection in every access path

**Files:**
- Modify: `crates/modules/forge-module-system/src/routes/apps.rs` (`granted_app_keys`, `resolve_login_app_binding`, `bind_app_after_mfa`, `list_my_apps`, `list_user_apps`, `assign_user_app`)
- Modify: `crates/modules/forge-module-system/src/routes/auth.rs:358`
- Modify: `crates/modules/forge-module-system/src/routes/mfa.rs` (call sites)
- Test: `routes/apps.rs` tests

**Interfaces — Consumes:** Tasks 1/3. **Produces:**
```rust
pub(super) async fn granted_app_keys(
    catalog: &dyn crate::catalog::CatalogStore,
    apps: &AppCatalog,
    products: &crate::product_catalog::ProductCatalog,
    scope: &crate::tenant::TenantScope,
    user: &UserAccount,
    tenant: Option<&str>,
) -> Result<BTreeSet<String>, WebError>;
```

- [ ] **Step 1: Failing tests** in `routes/apps.rs` tests:

```rust
fn account(id: &str) -> forge_auth::UserAccount {
    forge_auth::UserAccount {
        id: id.into(), username: id.into(), password: String::new(),
        status: forge_auth::user::UserStatus::Active, permissions: Vec::new(),
        perm_version: 1, deleted: false, attrs: Default::default(),
        allowed_entries: Vec::new(), locale: "en-US".into(), is_platform_admin: false,
    }
}

async fn fixture() -> (MemoryCatalog, AppCatalog, ProductCatalog) {
    use crate::catalog::{MemoryCatalog, TenantRecord, TenantStatus, TenantStore};
    use crate::product_catalog::{Product, ProductCatalog};
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};

    let descriptors = vec![
        ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
        ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
        ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
    ];
    let surface = |owner: &str| (owner.to_string(), ApplicationSurface {
        title: owner.into(), title_i18n: Default::default(), icon: None,
        sort: 1, home_path: "/x".into(), includes: ShellIncludes::default(),
    });
    let apps = AppCatalog::build(&descriptors, &[
        surface("forge.module.system"), surface("forge.module.mall"),
        surface("forge.module.cms"),
    ]).unwrap();
    let products = ProductCatalog::build(vec![Product {
        id: "commerce.suite".into(), title: "商城".into(), title_i18n: Default::default(),
        apps: vec!["forge.app.mall".into()],
    }], &apps).unwrap();
    let catalog = MemoryCatalog::default();
    catalog.save_tenant(TenantRecord {
        id: "t1".into(), name: "T1".into(), status: TenantStatus::Active,
        description: None, product_id: Some("commerce.suite".into()),
        created_at: 0, updated_at: 0,
    }).await.unwrap();
    (catalog, apps, products)
}

#[tokio::test]
async fn tenant_without_product_has_no_apps() {
    let (catalog, apps, products) = fixture().await;
    catalog.save_tenant(crate::catalog::TenantRecord {
        id: "t2".into(), name: "T2".into(), status: crate::catalog::TenantStatus::Active,
        description: None, product_id: None, created_at: 0, updated_at: 0,
    }).await.unwrap();
    let keys = granted_app_keys(&catalog, &apps, &products, &TenantScope::Multi,
        &account("u1"), Some("t2")).await.unwrap();
    assert!(keys.is_empty());
}

#[tokio::test]
async fn deployment_grant_is_filtered_by_product() {
    let (catalog, apps, products) = fixture().await;
    catalog.save_app_grant(AppGrantRecord::new(
        "u1", "forge.app.mall", AppGrantScope::Deployment, None, 0,
    ).unwrap()).await.unwrap();
    catalog.save_app_grant(AppGrantRecord::new(
        "u1", "forge.app.cms", AppGrantScope::Deployment, None, 0,
    ).unwrap()).await.unwrap();
    let keys = granted_app_keys(&catalog, &apps, &products, &TenantScope::Multi,
        &account("u1"), Some("t1")).await.unwrap();
    assert!(keys.contains("forge.app.mall"));
    assert!(!keys.contains("forge.app.cms"));
}
```
(`MemoryCatalog`, `TenantStore`, `AppCatalog` and `MemoryCatalog`'s grant store are already in scope in this module's test module; import as shown.)

- [ ] **Step 2: Run to verify failure** → signature mismatch.

- [ ] **Step 3: Implement `granted_app_keys`**

```rust
pub(super) async fn granted_app_keys(
    catalog: &dyn crate::catalog::CatalogStore,
    apps: &AppCatalog,
    products: &crate::product_catalog::ProductCatalog,
    scope: &crate::tenant::TenantScope,
    user: &UserAccount,
    tenant: Option<&str>,
) -> Result<BTreeSet<String>, WebError> {
    if is_platform_admin(user) {
        return Ok(apps.keys().map(str::to_string).collect());
    }
    let keys = effective_app_keys(catalog, &user.id, tenant)
        .await
        .map_err(WebError::Internal)?;
    let product_id = match tenant {
        Some(tenant) => catalog
            .get_tenant(tenant.to_string())
            .await
            .map_err(WebError::Internal)?
            .and_then(|record| record.product_id),
        None => None,
    };
    let entitled = crate::entitlement::entitled_app_keys(products, scope, product_id.as_deref(), apps);
    Ok(keys
        .into_iter()
        .filter(|key| apps.contains(key) && entitled.contains(key))
        .collect())
}
```

- [ ] **Step 4: Thread the params**

- `resolve_login_app_binding(catalog, apps, products, policy, scope, user, binding)`
- `bind_app_after_mfa(...)` same additions
- `list_my_apps` / `list_user_apps` add `State(products)`, `State(scope)` (already has scope) and pass through
- `auth.rs:358` and `mfa.rs` call sites add `&state.products, state.tenant_scope.as_ref()`

In `list_user_apps`, replace the `available` field with the entitled set:
```rust
let product_id = match tenant.as_deref() {
    Some(tenant) => catalog
        .get_tenant(tenant.to_string())
        .await
        .map_err(WebError::Internal)?
        .and_then(|record| record.product_id),
    None => None,
};
let available = crate::entitlement::entitled_app_keys(
    products.as_ref(), scope.as_ref(), product_id.as_deref(), apps.as_ref(),
);
let available = app_summary(apps.as_ref(), &available);
```
(`tenant=None` means Global/no tenant context → empty availability; never query an empty tenant id.)

- [ ] **Step 5: Grant write validation** in `assign_user_app`, after `resolve_grant_target`:

```rust
if grant_scope == AppGrantScope::Tenant {
    let tenant_id = tenant_id.clone().ok_or_else(|| WebError::BadRequest("tenant_required".into()))?;
    let record = catalog
        .get_tenant(tenant_id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    let entitled = crate::entitlement::entitled_app_keys(
        products.as_ref(),
        scope.as_ref(),
        record.product_id.as_deref(),
        apps.as_ref(),
    );
    if !entitled.contains(&app_key) {
        return Err(WebError::BadRequest("app_not_in_product".into()));
    }
}
```
Add `State(products): State<SharedProductCatalog>` to `assign_user_app`.

- [ ] **Step 6: Run**

Run: `cargo test -p forge-module-system --lib routes::apps -j1`
Run: `cargo check -p forge-admin-server`
Expected: PASS.

- [ ] **Step 7: Commit (only if authorized)**

```bash
git add crates/modules/forge-module-system/src
git commit -m "feat(system): intersect app access with tenant product entitlement"
```

---

### Task 5: Tenant create/update product + revocation + `GET /admin/product-catalog`

**Files:**
- Create: `crates/modules/forge-module-system/src/routes/products.rs`
- Modify: `crates/modules/forge-module-system/src/routes/tenants.rs` (`create_tenant`, `update_tenant`)
- Modify: `crates/modules/forge-module-system/src/routes/mod.rs` (route + catalog)
- Modify: system `ADMIN_ROUTE_PREFIXES` (Plan A Task 4) to include `/admin/product-catalog`
- Test: `routes/tenants.rs`

**Interfaces — Consumes:** Tasks 1/3/4. **Produces:** product validation on tenant writes, grant/session revocation on product change, read-only product list.

- [ ] **Step 1: Failing tests** (pure helpers, no async handler fixtures)

```rust
#[cfg(test)]
mod product_tests {
    use super::*;
    use crate::catalog::{AppGrantRecord, AppGrantScope, TenantRecord, TenantStatus};

    fn tenant(product_id: Option<&str>) -> TenantRecord {
        TenantRecord {
            id: "t1".into(), name: "T1".into(), status: TenantStatus::Active,
            description: None, product_id: product_id.map(str::to_string),
            created_at: 0, updated_at: 0,
        }
    }

    #[test]
    fn multi_requires_product() {
        let err = validate_tenant_product_with(&tenant(None), &TenantScope::Multi, |_| true)
            .unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));
    }

    #[test]
    fn multi_rejects_unknown_product() {
        let err = validate_tenant_product_with(&tenant(Some("gone")), &TenantScope::Multi, |id| id == "commerce.suite")
            .unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));
    }

    #[test]
    fn single_rejects_product() {
        let err = validate_tenant_product_with(&tenant(Some("commerce.suite")), &TenantScope::Single, |_| true)
            .unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));
    }

    #[test]
    fn multi_accepts_known_product() {
        assert!(validate_tenant_product_with(&tenant(Some("commerce.suite")), &TenantScope::Multi, |id| id == "commerce.suite").is_ok());
    }

    #[test]
    fn prune_keeps_only_entitled_tenant_grants() {
        let grant = |app: &str| {
            AppGrantRecord::new("u1", app, AppGrantScope::Tenant, Some("t1".into()), 0).unwrap()
        };
        let entitled: std::collections::BTreeSet<String> =
            ["forge.app.mall".to_string()].into_iter().collect();
        let grants = vec![grant("forge.app.mall"), grant("forge.app.cms")];
        let pruned = grants_to_prune(&grants, &entitled);
        assert_eq!(pruned.len(), 1);
        assert_eq!(pruned[0].app_key, "forge.app.cms");
    }
}
```

- [ ] **Step 2: Implement tenant validation** (shared fn in `tenants.rs`)

```rust
fn validate_tenant_product_with(
    tenant: &TenantRecord,
    scope: &TenantScope,
    known: impl Fn(&str) -> bool,
) -> Result<(), WebError> {
    match scope {
        TenantScope::Single => {
            if tenant.product_id.as_deref().map(str::trim).is_some_and(|v| !v.is_empty()) {
                return Err(WebError::BadRequest("product_mode_single".into()));
            }
        }
        TenantScope::Multi => {
            let product_id = tenant
                .product_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| WebError::BadRequest("product_required".into()))?;
            if !known(product_id) {
                return Err(WebError::BadRequest("product_invalid".into()));
            }
        }
    }
    Ok(())
}

fn validate_tenant_product(
    tenant: &TenantRecord,
    scope: &TenantScope,
    products: &crate::product_catalog::ProductCatalog,
) -> Result<(), WebError> {
    validate_tenant_product_with(tenant, scope, |id| products.get(id).is_some())
}

fn grants_to_prune<'a>(
    grants: &'a [AppGrantRecord],
    entitled: &std::collections::BTreeSet<String>,
) -> Vec<&'a AppGrantRecord> {
    grants
        .iter()
        .filter(|grant| grant.scope == AppGrantScope::Tenant && !entitled.contains(&grant.app_key))
        .collect()
}
```
Call `validate_tenant_product` in `create_tenant` and `update_tenant` after `validate_shape`; normalize `tenant.product_id = Some(trimmed)` in multi.

- [ ] **Step 3: Revocation on product change** in `update_tenant` after `save_tenant`:

```rust
if before.product_id != tenant.product_id {
    let entitled = crate::entitlement::entitled_app_keys(
        products.as_ref(),
        scope.as_ref(),
        tenant.product_id.as_deref(),
        apps.as_ref(),
    );
    let grants = catalog
        .list_app_grants_for_tenant(tenant.id.clone())
        .await
        .map_err(WebError::Internal)?;
    for grant in grants_to_prune(&grants, &entitled) {
        catalog
            .delete_app_grant(
                grant.user_id.clone(),
                grant.scope,
                grant.tenant_id.clone(),
                grant.app_key.clone(),
            )
            .await
            .map_err(WebError::Internal)?;
        let _ = inv.bump_perm_version(&grant.user_id).await;
        let _ = inv.revoke_user_sessions(&grant.user_id).await;
    }
}
```
Add `State(products)`, `State(scope)`, `State(apps)` to create/update. Import `AppGrantScope`.

- [ ] **Step 4: `GET /admin/product-catalog`**

`routes/products.rs`:
```rust
use super::*;

pub(crate) async fn list_products(
    user: CurrentUser,
    State(products): State<crate::product_catalog::SharedProductCatalog>,
) -> Result<Json<Value>, WebError> {
    require_platform_admin_for_console(&user)?;
    Ok(Json(json!({ "data": products.entries() })))
}
```
If no shared helper exists, reuse `crate::routes::tenants::require_console_admin` (make it `pub(super)` or add `pub(crate)`).

Mount in `routes/mod.rs`:
```rust
.route(Method::GET, "/admin/product-catalog")
...
.route("/admin/product-catalog", get(products::list_products))
```
Add `mod products;` to `routes/mod.rs`. Append `"/admin/product-catalog"` to the system `ADMIN_ROUTE_PREFIXES` (Plan A Task 4) so coverage passes.

- [ ] **Step 5: OpenAPI operation metadata (required — boot fails closed without it)**

Add `GET /admin/product-catalog` beside the `/admin/tenants` operations in
`apps/forge-admin/server/src/openapi/auth.rs` (`document_system_routes`):
operation id, summary, tags, security. Boot calls
`openapi_docs.build_checked(&catalog)` (`wiring/http.rs`), so a missing
operation fails startup; run `cargo test -p forge-admin-server --lib openapi -j1`
or `cargo check -p forge-admin-server` to catch it.

- [ ] **Step 6: Run**

Run: `cargo test -p forge-module-system --lib routes::tenants -j1`
Run: `cargo test -p forge-module-system --lib products -j1`
Run: `cargo check -p forge-admin-server`
Expected: PASS.

- [ ] **Step 7: Commit (only if authorized)**

```bash
git add crates/modules/forge-module-system/src apps/forge-admin/server/src/openapi
git commit -m "feat(system): tenant product assignment, revocation and product list"
```

---

### Task 6: Frontend tenant product selector

**Files:**
- Modify: `apps/forge-admin/web/src/modules/system/tenants/page.tsx`
- Test: `apps/forge-admin/web/tests/pages/tenants-product.test.ts` (new)

- [ ] **Step 1: Types + policy**

```tsx
import { useTenantUiPolicy } from "@/core/auth/tenant-mode";
import { useQuery } from "@tanstack/react-query";

type TenantRow = { /* existing */ product_id?: string | null };
type TenantForm = { /* existing */ product_id?: string };

type ProductRow = { id: string; title: string; title_i18n?: Record<string, string>; apps: string[] };
```

- [ ] **Step 2: Load products + render field**

```tsx
const policy = useTenantUiPolicy();
const { data: products = [] } = useQuery({
  queryKey: ["admin", "products"],
  queryFn: async () => {
    const body = await client.get<{ data: ProductRow[] }>("/admin/product-catalog");
    return body.data ?? [];
  },
  enabled: policy.mode === "multi",
});
```
Form (after `status`):
```tsx
{policy.mode === "multi" && (
  <Form.Item
    name="product_id"
    label="产品"
    rules={[{ required: true, message: "请选择产品" }]}
  >
    <Select
      options={products.map((product) => ({
        value: product.id,
        label: product.title_i18n?.["zh-CN"] ?? product.title,
      }))}
    />
  </Form.Item>
)}
```
Payload:
```tsx
const body = {
  name: values.name.trim(),
  status: values.status,
  description: values.description?.trim() || null,
  product_id: policy.mode === "multi" ? values.product_id : null,
};
```
`openEdit` sets `product_id: row.product_id ?? undefined`.

- [ ] **Step 3: Extract the payload builder + test**

Create `apps/forge-admin/web/src/modules/system/tenants/payload.ts`:
```ts
export type TenantPayloadInput = {
  name: string;
  status: "active" | "disabled";
  description?: string;
  product_id?: string;
};

export function buildTenantPayload(values: TenantPayloadInput, mode: "single" | "multi") {
  return {
    name: values.name.trim(),
    status: values.status,
    description: values.description?.trim() || null,
    product_id: mode === "multi" ? values.product_id ?? null : null,
  };
}
```
`page.tsx` imports `buildTenantPayload` and calls it with `policy.mode`.

Test `apps/forge-admin/web/tests/pages/tenants-product.test.ts`:
```ts
import { describe, expect, it } from "vitest";
import { buildTenantPayload } from "../../src/modules/system/tenants/payload";

describe("tenant product payload", () => {
  it("sends product_id in multi mode", () => {
    expect(buildTenantPayload(
      { name: " T ", status: "active", product_id: "commerce.suite" }, "multi",
    )).toMatchObject({ name: "T", product_id: "commerce.suite" });
  });
  it("sends null in single mode", () => {
    expect(buildTenantPayload({ name: "T", status: "active" }, "single"))
      .toMatchObject({ product_id: null });
  });
});
```

- [ ] **Step 4: Run**

Run: `pnpm -C apps/forge-admin/web test -- tenants-product`
Run: `pnpm -C apps/forge-admin/web exec tsc --noEmit`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add apps/forge-admin/web/src/modules/system/tenants apps/forge-admin/web/tests/pages
git commit -m "feat(web): tenant product selector"
```

---

### Task 7: Docs closeout

**Files:**
- Modify: `docs/ADR/030-module-kind-and-app-scope.md`
- Modify: `docs/UPGRADING.md`
- Modify: `docs/superpowers/README.md`
- Modify: `docs/superpowers/specs/2026-12-15-shared-admin-surface-design.md` (Status → Approved)
- Modify: `docs/ADR/022-contribution-contract-metadata.md` (one-line naming note)

- [ ] **Step 1: ADR-030**

Add §4.5:
```markdown
### 4.5 Product entitlement (tenant)

A `Product` is a declarative set of business `app_key`s (`products.toml`). Each
tenant carries one `product_id`; effective app access is
`user grants ∩ tenant product`. Single-tenant mode entitles every catalog app.
Products do not grant permission codes and do not change shell composition.
Changing a tenant's product deletes grants outside the new product and bumps
the affected users' `perm_version`.
```
Also note in §1 that `ShellPack` is a projection, not a capability contract.

- [ ] **Step 2: UPGRADING**

```markdown
## Tenant products and shell projection

- Multi-tenant deployments now require `product_id` on tenant create; tenants
  without one cannot bind a business application (`no_app_granted`).
- System-owner migration `forge.module.system` v2 `tenant_product` adds
  `forge_tenants.product_id` (not a host migration).
- Application sidebars may contain synthetic `shell.embed.<pack>` directories
  (identity / dictionaries / content). They are response DTOs, never DB rows.
- `/admin/users|roles|depts|dict-*` and `/admin/cms/*` are now application-scoped;
  a bound app only reaches them through its shell allowlist.
```

- [ ] **Step 3: README status + spec status + ADR-022 note**

Set the program entry to `Implemented` only after Plan A + Plan B tests pass; spec header `Status: Approved for implementation`. ADR-022 add: `ShellPack (ADR-030) is a navigation projection, not a Capability descriptor.`

- [ ] **Step 4: Run the gates**

```bash
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
cargo check --workspace --all-targets
cargo test -p forge-module-system --lib -j1
cargo test -p forge-admin-runtime -p forge-assembly
```
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add docs
git commit -m "docs: tenant product entitlement and shell projection"
```

---

## Self-review

- Spec coverage: §3.4/§3.5 → T1–T3; §6.1 session paths → T4; §6.2 → T5; §6.3 → T5; §10 product tests → T1/T4/T5; §11 docs → T7; frontend → T6.
- No placeholders: every code step carries the implementation; UI helper extraction is named.
- Type consistency: `ProductCatalog::entitled(product_id, scope, apps)` and `entitled_app_keys(products, scope, tenant_product, apps)` are used consistently; `SharedProductCatalog` is the state type.
- Review fixes (2026-12-15): `product_id` migration is **system-owner** `migrations/0002_tenant_product.sql` (ADR-033); `/admin/product-catalog` requires OpenAPI ops; API Key entitlement explicitly deferred.
