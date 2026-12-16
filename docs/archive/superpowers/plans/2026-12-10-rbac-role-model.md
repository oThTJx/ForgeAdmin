> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# RBAC 角色模型重构实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 以菜单/按钮节点为权限唯一事实源，把数据范围改为角色属性，补内置超管/API key 保护，实现用户/部门租户隔离与 `p.*` 通配，并完成旧数据无损迁移。

**Architecture:** 角色只存 `menu_ids + data_scope + status`，权限由节点派生并物化到用户 `permissions`；数据范围物化到身份 attrs `data_scope`/`data_scope_depts`，由 `PermissionPolicy` 统一解释；菜单种子同步生成按钮节点。

**Tech Stack:** Rust（Axum/sqlx/Postgres）、TypeScript/React（Refine/Ant Design/TanStack Query）。

**Spec:** [docs/superpowers/specs/2026-12-10-rbac-role-model-design.md](../specs/2026-12-10-rbac-role-model-design.md)

## Global Constraints

- 禁止自动 git commit：本项目偏好显式“commit push”。每个任务以“测试通过”为完成标准，不执行 `git commit`，除非用户明确要求。
- 不新增向后兼容分支：旧 `RoleRecord.permissions`、`*.scope.all|dept` 权限码直接删除，不做双路径。
- 权限码格式：精确码或 `*` 或 `segment.*`；发布目录不含模式。
- 数据范围全序：`all > dept_and_sub > dept > custom > self`。
- required 租户模式下：用户/部门按 `tenant` 过滤；角色/菜单写操作要求 `*`；缺失 tenant 一律 `403 tenant_required`，禁止发明默认租户。
- 所有 Rust 变更保持 `cargo fmt` 通过；结构性改动后运行 `scripts/check-standards.ps1` 与 `scripts/check-dep-edges.ps1`。
- 前端改动后运行 `node scripts/check-admin-frontends.mjs` 与 `pnpm --filter forge-admin-web test`。

---

### Task 1: 内核权限匹配支持 `p.*` 前缀通配

**Files:**
- Modify: `crates/kernel/forge-kernel/src/core/authz.rs`
- Test: 同文件 `#[cfg(test)] mod tests`

**Interfaces:**
- Produces:
  - `pub fn permission_pattern_covers(pattern: &str, required: &str) -> bool`
  - `pub fn permission_pattern_is_valid(pattern: &str) -> bool`
  - `permissions_grant` 改为基于 `permission_pattern_covers`

- [ ] **Step 1: 写失败测试**

在 `authz.rs` 的 tests 模块补充：

```rust
#[test]
fn prefix_wildcard_matches_at_segment_boundary() {
    use super::{permission_pattern_covers as covers, permission_pattern_is_valid as valid};
    assert!(covers("*", "system.user.access"));
    assert!(covers("system.*", "system.user.access"));
    assert!(covers("system.*", "system.user"));
    assert!(!covers("system.*", "system"));
    assert!(!covers("sys.*", "system.user.access"));
    assert!(!covers("system.user.*", "system.other"));
    assert!(covers("system.user.access", "system.user.access"));
    assert!(valid("*"));
    assert!(valid("system.*"));
    assert!(valid("system.user.access"));
    assert!(valid("system"));
    assert!(!valid("system.*.access"));
    assert!(!valid("**"));
}

#[test]
fn grant_uses_prefix_wildcards() {
    use super::permissions_grant;
    assert!(permissions_grant(["system.*"], "system.user.access"));
    assert!(permissions_grant(["*"], "anything.at.all"));
    assert!(!permissions_grant(["system.*"], "sysuser.access"));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p forge-kernel permission_pattern -- --nocapture`
Expected: 编译失败（函数不存在）。

- [ ] **Step 3: 实现**

把 `permissions_grant` 替换为：

```rust
/// True when a single granted pattern covers `required`.
///
/// Patterns: exact code, `*`, or trailing `p.*` (matches `p` and `p.<rest>`).
pub fn permission_pattern_covers(pattern: &str, required: &str) -> bool {
    if pattern == "*" || pattern == required {
        return true;
    }
    let Some(prefix) = pattern.strip_suffix(".*") else {
        return false;
    };
    !prefix.is_empty()
        && required.len() > prefix.len()
        && required.starts_with(prefix)
        && required.as_bytes()[prefix.len()] == b'.'
}

/// A publishable / grantable pattern: exact code, `*`, or trailing `.*`.
pub fn permission_pattern_is_valid(pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if pattern.is_empty() || pattern.starts_with('.') || pattern.ends_with('.') {
        return false;
    }
    match pattern.strip_suffix(".*") {
        Some(prefix) => {
            !prefix.contains('*') && prefix.split('.').all(|segment| !segment.is_empty())
        }
        None => !pattern.contains('*'),
    }
}

/// Shared permission match used by Admin / Jobs / Agent principals.
pub fn permissions_grant<'a, I>(granted: I, required: &str) -> bool
where
    I: IntoIterator<Item = &'a str>,
{
    granted
        .into_iter()
        .any(|pattern| permission_pattern_covers(pattern, required))
}
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p forge-kernel -- --nocapture`
Expected: 全部 PASS（含既有 `exact_and_wildcard`）。

---

### Task 2: AdminRuntime 数据范围改读身份 attrs

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/policy.rs:149-419`
- Test: `crates/runtime/forge-admin-runtime/tests/data_scope_attrs.rs`（新建）、`tests/dept_scope.rs`、`tests/authorization_obligations.rs`（改 attrs）

**Interfaces:**
- Consumes: `permissions_grant`（Task 1）
- Produces:
  - `PermissionPolicy` 删除 `scope_all_suffix` / `scope_dept_suffix`
  - `record_scope` 读取 attrs `data_scope` ∈ `all|dept|dept_and_sub|custom|self`，以及 `dept_id|dept_scope|data_scope_depts`
  - 未设置 `data_scope` 时保留旧 `scope_attr`/owner 兜底（供无物化 scope 的调用方）

- [ ] **Step 1: 写失败测试**

新建 `crates/runtime/forge-admin-runtime/tests/data_scope_attrs.rs`：

```rust
use forge_admin_runtime::{AdminPrincipal, AdminResourceSpec, AdminFieldSpec, PermissionPolicy, AdminPolicy};
use forge_kernel::core::AttrMap;

fn resource() -> AdminResourceSpec {
    let mut r = AdminResourceSpec::new("orders", "orders.access");
    r.owner_id = "test".into();
    r.field(AdminFieldSpec::text("id"));
    r.field(AdminFieldSpec::text("dept_id"));
    r.field(AdminFieldSpec::text("owner_id"));
    r
}

fn principal(attrs: &[(&str, &str)], perms: &[&str]) -> AdminPrincipal {
    let mut map = AttrMap::new();
    for (k, v) in attrs {
        map.insert(*k, *v);
    }
    AdminPrincipal::new("u1", perms.iter().copied()).with_attrs(map)
}

#[test]
fn attrs_drive_scope_instead_of_permission_codes() {
    use forge_admin_runtime::RecordScope;
    let policy = PermissionPolicy::new().scope_by_dept("dept_id");
    let r = resource();
    let all = principal(&[("data_scope", "all")], &["orders.access"]);
    assert!(matches!(policy.record_scope(&all, &r), RecordScope::All));

    let dept = principal(&[("data_scope", "dept"), ("dept_id", "d1")], &["orders.access"]);
    assert!(matches!(policy.record_scope(&dept, &r), RecordScope::DeptTree { .. }));

    let self_only = principal(&[("data_scope", "self")], &["orders.access"]);
    assert!(matches!(policy.record_scope(&self_only, &r), RecordScope::AttrBound { .. }));

    let missing_attr = principal(&[], &["orders.access"]);
    assert!(matches!(policy.record_scope(&missing_attr, &r), RecordScope::AttrBound { .. }));
}

#[test]
fn scope_widening_by_permission_code_is_gone() {
    use forge_admin_runtime::RecordScope;
    let policy = PermissionPolicy::new().scope_by_dept("dept_id");
    let r = resource();
    let p = principal(&[], &["orders.access", "orders.scope.all"]);
    assert!(!matches!(policy.record_scope(&p, &r), RecordScope::All));
}

#[test]
fn dept_scope_without_declared_field_fails_closed() {
    use forge_admin_runtime::RecordScope;
    let policy = PermissionPolicy::new().scope_by_dept("dept_id");
    let mut r = AdminResourceSpec::new("notes", "notes.access");
    r.field(AdminFieldSpec::text("id"));
    let p = principal(&[("data_scope", "dept"), ("dept_id", "d1")], &["notes.access"]);
    assert!(matches!(policy.record_scope(&p, &r), RecordScope::None));
}
```

把 `tests/dept_scope.rs` 中的 principal attrs 增加 `("data_scope", "dept_and_sub")`，并删除 `*.scope.dept` 权限码；把 `tests/authorization_obligations.rs` 同样改为 attrs。

受影响的既有测试（全部按同一规则迁移：删除 `*.scope.all|dept` 码；`scope.all` → attrs `data_scope=all`；`scope.dept` → attrs `data_scope=dept_and_sub`，保留其 `dept_scope` attr）：

- `crates/runtime/forge-admin-runtime/tests/`：`dept_scope.rs`、`authorization_obligations.rs`、`admin_authz.rs`、`batch_delete.rs`、`attr_scope.rs`、`p0_security.rs`、`put_semantics.rs`、`pg_table_scope.rs`
- 业务模块测试的 scope 码迁移归 Task 13B（本任务不改模块测试，避免与 13B 重复编辑）。

`scope_by_attr("site")` 的测试（`attr_scope.rs` 等）在没有 `data_scope` attr 时走兼容兜底，可保留；但要把测试权限列表里的 `*.scope.*` 码去掉，避免误导。

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p forge-admin-runtime --test data_scope_attrs -- --nocapture`
Expected: FAIL（`PermissionPolicy` 仍读权限码）。

- [ ] **Step 3: 实现**

修改 `policy.rs`：

```rust
#[derive(Debug, Clone)]
pub struct PermissionPolicy {
    /// Optional attr key used as default list filter when no `data_scope` attr.
    pub scope_attr: Option<String>,
    /// Row column holding the owning department; enables dept scopes.
    pub dept_field: Option<String>,
    /// Column that ties a row to its owner when `self` scope applies.
    pub owner_field: String,
    /// When `Some`, principal.entry must be in this set (ADR-010).
    pub allowed_entries: Option<Vec<String>>,
    /// When set, every scope is AND-ed with identity attr `tenant`.
    pub tenant_field: Option<String>,
}

impl PermissionPolicy {
    pub fn new() -> Self {
        Self {
            scope_attr: None,
            dept_field: None,
            owner_field: "owner_id".into(),
            allowed_entries: None,
            tenant_field: None,
        }
    }
    // scope_by_dept / owner_field / scope_by_attr / enforce_tenant / require_entries 保持不变
}

fn declared<'a>(resource: &'a ExecutionResource, field: &'a str) -> bool {
    resource.fields.iter().any(|f| f == field)
}

fn dept_scope(attrs: &AttrMap, key: &str, field: &str) -> RecordScope {
    let Some(raw) = attrs.get(key) else {
        return RecordScope::None;
    };
    let values: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if values.is_empty() {
        RecordScope::None
    } else {
        RecordScope::DeptTree { key: field.to_string(), values }
    }
}

fn owner_scope(principal: &AdminPrincipal, resource: &ExecutionResource, field: &str) -> RecordScope {
    if !declared(resource, field) {
        return RecordScope::None;
    }
    match principal.user_id() {
        Some(uid) => RecordScope::AttrBound { key: field.to_string(), value: uid.to_string() },
        None => RecordScope::None,
    }
}
```

`impl AdminPolicy for PermissionPolicy` 的 `record_scope` 替换为：

```rust
fn record_scope(&self, principal: &AdminPrincipal, resource: &AdminResourceSpec) -> RecordScope {
    let resource = exec_resource(resource);
    let attrs = &principal.identity.attrs;

    let base = match attrs.get("data_scope") {
        Some("all") => RecordScope::All,
        Some(scope @ ("dept" | "dept_and_sub" | "custom")) => match self.dept_field.as_deref() {
            Some(field) if declared(&resource, field) => {
                let key = match scope {
                    "dept" => "dept_id",
                    "dept_and_sub" => "dept_scope",
                    _ => "data_scope_depts",
                };
                dept_scope(attrs, key, field)
            }
            _ => RecordScope::None,
        },
        Some("self") => owner_scope(principal, &resource, &self.owner_field),
        Some(_) => RecordScope::None,
        // No materialized scope attr: keep the legacy attr/owner fallback for
        // principals constructed without the system module (tests, tools).
        None => {
            if let Some(key) = &self.scope_attr {
                match attrs.get(key) {
                    Some(value) => RecordScope::AttrBound { key: key.clone(), value: value.to_string() },
                    None => owner_scope(principal, &resource, &self.owner_field),
                }
            } else {
                owner_scope(principal, &resource, &self.owner_field)
            }
        }
    };
    self.apply_tenant(principal, &resource, base)
}
```

删除 `scope_all_suffix` / `scope_dept_suffix` 字段与对应旧逻辑。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p forge-admin-runtime -- --nocapture`
Expected: 全部 PASS。

---

### Task 3: 角色 v2 模型与派生规则

**Files:**
- Create: `crates/modules/forge-module-system/src/role_model.rs`
- Modify: `crates/modules/forge-module-system/src/catalog.rs:14-22`（`RoleRecord`）
- Modify: `crates/modules/forge-module-system/src/lib.rs`（`pub mod role_model;` + re-export）
- Test: `role_model.rs` 内联测试

**Interfaces:**
- Produces:
  - `RoleStatus { Active, Disabled }`（serde `snake_case`）
  - `DataScope { All, DeptAndSub, Dept, Custom, Self }`（serde `snake_case`）
  - `RoleRecord { id, name, remark, menu_ids, data_scope, dept_ids, status, sort, builtin, created_at, updated_at }`
  - `permissions_from_roles(&[RoleRecord], &[MenuRecord]) -> Vec<String>`
  - `effective_scope(&[RoleRecord]) -> (DataScope, Vec<String>)`
  - `validate_role_grants(actor_permissions, published, menus, menu_ids) -> Result<Vec<String>, String>`
  - 常量 `SCOPE_ATTR = "data_scope"`、`SCOPE_DEPTS_ATTR = "data_scope_depts"`

- [ ] **Step 1: 写失败测试**

新建 `role_model.rs`：

```rust
//! Role v2 model: node-derived permissions + role data scope.

use crate::catalog::{MenuRecord, RoleRecord};
use forge_kernel::core::permissions_grant;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

pub const SCOPE_ATTR: &str = "data_scope";
pub const SCOPE_DEPTS_ATTR: &str = "data_scope_depts";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RoleStatus {
    #[default]
    Active,
    Disabled,
}

impl RoleStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "active" => Some(Self::Active),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DataScope {
    All,
    DeptAndSub,
    Dept,
    Custom,
    #[default]
    SelfOnly,
}

impl DataScope {
    pub fn rank(self) -> u8 {
        match self {
            Self::All => 5,
            Self::DeptAndSub => 4,
            Self::Dept => 3,
            Self::Custom => 2,
            Self::SelfOnly => 1,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::DeptAndSub => "dept_and_sub",
            Self::Dept => "dept",
            Self::Custom => "custom",
            Self::SelfOnly => "self",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "all" => Some(Self::All),
            "dept_and_sub" => Some(Self::DeptAndSub),
            "dept" => Some(Self::Dept),
            "custom" => Some(Self::Custom),
            "self" => Some(Self::SelfOnly),
            _ => None,
        }
    }
}

pub fn permissions_from_roles(roles: &[RoleRecord], menus: &[MenuRecord]) -> Vec<String> {
    let active: Vec<&RoleRecord> = roles
        .iter()
        .filter(|r| r.status == RoleStatus::Active)
        .collect();
    if active.iter().any(|r| r.builtin) {
        return vec!["*".into()];
    }
    let perm_of: HashMap<&str, &str> = menus
        .iter()
        .filter(|m| m.menu_type != "dir")
        .filter_map(|m| m.permission.as_deref().map(|p| (m.id.as_str(), p)))
        .collect();
    let mut out = BTreeSet::new();
    for role in active {
        for id in &role.menu_ids {
            if let Some(code) = perm_of.get(id.as_str()) {
                out.insert((*code).to_string());
            }
        }
    }
    out.into_iter().collect()
}

pub fn effective_scope(roles: &[RoleRecord]) -> (DataScope, Vec<String>) {
    let active: Vec<&RoleRecord> = roles
        .iter()
        .filter(|r| r.status == RoleStatus::Active)
        .collect();
    if active.iter().any(|r| r.builtin) {
        return (DataScope::All, Vec::new());
    }
    let best = active
        .iter()
        .map(|r| r.data_scope)
        .max_by_key(|s| s.rank())
        .unwrap_or_default();
    let depts = if best == DataScope::Custom {
        active
            .iter()
            .filter(|r| r.data_scope == DataScope::Custom)
            .flat_map(|r| r.dept_ids.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    (best, depts)
}

/// Validate grants, returning the derived permission set.
pub fn validate_role_grants(
    actor_permissions: &[String],
    published: &[String],
    menus: &[MenuRecord],
    menu_ids: &[String],
) -> Result<Vec<String>, String> {
    let known: BTreeSet<&str> = menus.iter().map(|m| m.id.as_str()).collect();
    for id in menu_ids {
        if !known.contains(id.as_str()) {
            return Err(format!("unknown menu node: {id}"));
        }
    }
    let published_set: BTreeSet<&str> = published.iter().map(String::as_str).collect();
    let perm_of: HashMap<&str, &str> = menus
        .iter()
        .filter(|m| m.menu_type != "dir")
        .filter_map(|m| m.permission.as_deref().map(|p| (m.id.as_str(), p)))
        .collect();
    let derived: BTreeSet<String> = menu_ids
        .iter()
        .filter_map(|id| perm_of.get(id.as_str()))
        .map(|code| (*code).to_string())
        .collect();
    for code in &derived {
        if !published_set.contains(code.as_str()) {
            return Err(format!("unknown permission code: {code}"));
        }
        if !permissions_grant(actor_permissions.iter().map(String::as_str), code) {
            return Err(format!("cannot grant beyond your own: {code}"));
        }
    }
    Ok(derived.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(id: &str, status: RoleStatus, scope: DataScope, menus: &[&str], depts: &[&str]) -> RoleRecord {
        RoleRecord {
            id: id.into(),
            name: id.into(),
            menu_ids: menus.iter().map(|s| s.to_string()).collect(),
            data_scope: scope,
            dept_ids: depts.iter().map(|s| s.to_string()).collect(),
            status,
            ..RoleRecord::default()
        }
    }

    fn menu(id: &str, permission: Option<&str>) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            permission: permission.map(str::to_string),
            ..MenuRecord::default()
        }
    }

    #[test]
    fn permissions_union_nodes_and_skip_disabled_roles() {
        let menus = vec![menu("orders", Some("orders.access")), menu("orders.create", Some("orders.create"))];
        let roles = vec![
            role("a", RoleStatus::Active, DataScope::SelfOnly, &["orders", "orders.create"], &[]),
            role("b", RoleStatus::Disabled, DataScope::All, &["orders"], &[]),
        ];
        assert_eq!(
            permissions_from_roles(&roles, &menus),
            vec!["orders.access".to_string(), "orders.create".to_string()]
        );
    }

    #[test]
    fn directory_nodes_do_not_grant_permissions() {
        let mut dir = menu("system", Some("system.user.access"));
        dir.menu_type = "dir".into();
        let leaf = menu("system.users", Some("system.user.access"));
        let roles = vec![role("a", RoleStatus::Active, DataScope::SelfOnly, &["system"], &[])];
        assert!(permissions_from_roles(&roles, &[dir, leaf]).is_empty());
    }

    #[test]
    fn builtin_role_is_wildcard() {
        let mut builtin = role("admin", RoleStatus::Active, DataScope::SelfOnly, &[], &[]);
        builtin.builtin = true;
        assert_eq!(permissions_from_roles(&[builtin], &[]), vec!["*".to_string()]);
        assert_eq!(effective_scope(&[role("x", RoleStatus::Active, DataScope::Custom, &[], &["d1"])]).0, DataScope::Custom);
    }

    #[test]
    fn scope_picks_widest_and_unions_custom_depts() {
        assert_eq!(
            effective_scope(&[
                role("a", RoleStatus::Active, DataScope::Dept, &[], &[]),
                role("b", RoleStatus::Active, DataScope::DeptAndSub, &[], &[]),
            ])
            .0,
            DataScope::DeptAndSub
        );
        let (scope, depts) = effective_scope(&[
            role("a", RoleStatus::Active, DataScope::Custom, &[], &["d1", "d2"]),
            role("b", RoleStatus::Active, DataScope::Custom, &[], &["d2", "d3"]),
        ]);
        assert_eq!(scope, DataScope::Custom);
        assert_eq!(depts, vec!["d1", "d2", "d3"]);
    }

    #[test]
    fn grants_cannot_exceed_actor() {
        let menus = vec![menu("orders.create", Some("orders.create"))];
        let published = vec!["orders.create".to_string()];
        assert!(validate_role_grants(&["orders.*".into()], &published, &menus, &["orders.create".into()]).is_ok());
        assert!(validate_role_grants(&["orders.access".into()], &published, &menus, &["orders.create".into()]).is_err());
        assert!(validate_role_grants(&["*".into()], &published, &menus, &["missing".into()]).is_err());
    }
}
```

把 `catalog.rs` 的 `RoleRecord` 替换为：

```rust
use crate::role_model::{DataScope, RoleStatus};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleRecord {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub menu_ids: Vec<String>,
    pub remark: Option<String>,
    #[serde(default)]
    pub data_scope: DataScope,
    #[serde(default)]
    pub dept_ids: Vec<String>,
    #[serde(default)]
    pub status: RoleStatus,
    #[serde(default)]
    pub sort: i32,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
}

impl Default for RoleRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            menu_ids: Vec::new(),
            remark: None,
            data_scope: DataScope::SelfOnly,
            dept_ids: Vec::new(),
            status: RoleStatus::Active,
            sort: 0,
            builtin: false,
            created_at: 0,
            updated_at: 0,
        }
    }
}
```

在 `lib.rs` 增加 `pub mod role_model;` 并 re-export `role_model::{DataScope, RoleStatus, SCOPE_ATTR, SCOPE_DEPTS_ATTR, effective_scope, permissions_from_roles, validate_role_grants}`。

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p forge-module-system role_model -- --nocapture`
Expected: 编译失败（`RoleRecord` 字段不存在）。

- [ ] **Step 3: 修复编译并让测试通过**

补齐所有 `RoleRecord { .. }` 构造点（`cargo build -p forge-module-system --tests` 会列出）：在测试/种子里补 `..RoleRecord::default()` 或新字段。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p forge-module-system role_model -- --nocapture`
Expected: 4 个测试 PASS。

---

### Task 4: 菜单按钮类型（校验 + 持久化 SQL）

**Files:**
- Modify: `crates/modules/forge-module-system/src/menu_validate.rs`
- Modify: `crates/modules/forge-module-system/src/menu_schema.rs`
- Modify: `crates/modules/forge-module-system/src/menu_tree.rs`（导航排除按钮）
- Test: `crates/modules/forge-module-system/tests/menu_tree.rs`（新建/扩展）

**Interfaces:**
- Consumes: `MenuRecord`（已有 `menu_type: String`）
- Produces:
  - `validate_menu` 接受 `button`，错误码：`menu.button.parent_required`、`menu.button.parent_invalid`、`menu.button.permission_required`、`menu.button.route_forbidden`
  - `authorized_menu_tree` 永远排除 `button`

- [ ] **Step 1: 写失败测试**

新建 `crates/modules/forge-module-system/tests/menu_buttons.rs`：

```rust
use forge_module_system::{validate_menu, MenuRecord};

fn base(id: &str, kind: &str) -> MenuRecord {
    MenuRecord {
        id: id.into(),
        title: id.into(),
        menu_type: kind.into(),
        ..MenuRecord::default()
    }
}

#[test]
fn button_requires_parent_and_permission() {
    let parent = base("orders", "menu");
    let mut button = base("orders.create", "button");
    button.parent_id = Some("orders".into());
    button.permission = Some("orders.create".into());
    assert!(validate_menu(&button, &[parent.clone(), button.clone()]).is_ok());

    let mut no_parent = button.clone();
    no_parent.parent_id = None;
    assert_eq!(
        validate_menu(&no_parent, &[parent.clone()]).unwrap_err().code(),
        "menu.button.parent_required"
    );

    let mut no_perm = button.clone();
    no_perm.permission = None;
    assert_eq!(
        validate_menu(&no_perm, &[parent.clone(), no_perm.clone()]).unwrap_err().code(),
        "menu.button.permission_required"
    );
}

#[test]
fn button_cannot_carry_route_fields() {
    let parent = base("orders", "menu");
    let mut button = base("orders.create", "button");
    button.parent_id = Some("orders".into());
    button.permission = Some("orders.create".into());
    button.path = Some("/biz/orders".into());
    assert_eq!(
        validate_menu(&button, &[parent, button.clone()]).unwrap_err().code(),
        "menu.button.route_forbidden"
    );
}

#[test]
fn buttons_are_hidden_from_navigation_tree() {
    use forge_module_system::{authorized_menu_tree};
    use std::collections::BTreeSet;
    let menus = vec![
        MenuRecord { id: "orders".into(), title: "Orders".into(), menu_type: "menu".into(), path: Some("/orders".into()), component_key: Some("orders".into()), permission: Some("orders.access".into()), ..Default::default() },
        MenuRecord { id: "orders.create".into(), title: "Create".into(), menu_type: "button".into(), parent_id: Some("orders".into()), permission: Some("orders.create".into()), visible: false, ..Default::default() },
    ];
    let tree = authorized_menu_tree(&["*".into()], &BTreeSet::new(), true, menus);
    assert_eq!(tree.len(), 1);
    assert!(tree[0].children.is_empty());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p forge-module-system --test menu_buttons -- --nocapture`
Expected: FAIL（`menu.type.invalid` / 导航包含按钮）。

- [ ] **Step 3: 实现**

`menu_validate.rs`：

1. 类型集合改为 `dir | menu | button | link`。
2. 父级规则替换：

```rust
if let Some(parent_id) = &menu.parent_id {
    // ... 既有 not_found / cycle 检测保留 ...
    let allowed_parent = match menu.menu_type.as_str() {
        "button" => matches!(parent.menu_type.as_str(), "dir" | "menu"),
        _ => parent.menu_type == "dir",
    };
    if !allowed_parent {
        let code = if menu.menu_type == "button" {
            "menu.button.parent_invalid"
        } else {
            "menu.parent.not_directory"
        };
        return Err(MenuValidationError::new(code));
    }
}
```

3. 在既有 `"dir"` 分支开头禁止权限码（目录只做结构，不参与权限派生）：

```rust
"dir" => {
    if menu.permission.is_some() {
        return Err(MenuValidationError::new("menu.dir.permission_forbidden"));
    }
    // ... 既有 dir 字段约束 ...
}
```

4. 在 `match menu.menu_type` 增加 `button` 分支：

```rust
"button" => {
    if menu.parent_id.is_none() {
        return Err(MenuValidationError::new("menu.button.parent_required"));
    }
    if menu.permission.as_deref().map(str::trim).unwrap_or("").is_empty() {
        return Err(MenuValidationError::new("menu.button.permission_required"));
    }
    if menu.path.is_some()
        || menu.component_key.is_some()
        || menu.redirect.is_some()
        || menu.link_url.is_some()
        || menu.active_path.is_some()
        || menu.iframe
        || !menu.query_params.is_empty()
        || menu.fixed_tab
        || menu.hide_tab
        || menu.badge_dot
        || menu.badge_text.is_some()
        || menu.keep_alive
        || menu.visible
    {
        return Err(MenuValidationError::new("menu.button.route_forbidden"));
    }
}
```

5. 子节点规则替换：

```rust
let children: Vec<&MenuRecord> = all.iter().filter(|c| c.parent_id.as_deref() == Some(menu.id.as_str())).collect();
match menu.menu_type.as_str() {
    "link" if !children.is_empty() => {
        return Err(MenuValidationError::new("menu.type.has_children"));
    }
    "menu" if children.iter().any(|c| c.menu_type != "button") => {
        return Err(MenuValidationError::new("menu.type.has_children"));
    }
    "button" if !children.is_empty() => {
        return Err(MenuValidationError::new("menu.type.has_children"));
    }
    _ => {}
}
```

`menu_tree.rs` 的 `include` 过滤增加 `m.menu_type != "button"`：

```rust
let mut include: BTreeSet<String> = enabled
    .values()
    .filter(|m| m.menu_type != "button")
    .filter(|m| { /* 既有 permission/menu 条件 */ })
    .map(|m| m.id.clone())
    .collect();
```

`menu_schema.rs`：
- 删除“删除 button 行/清理 role menu_ids”的 CTE 与 DELETE。
- 删除“button→menu 转换”和“menu_type 不在 dir/menu/link 报错”。
- 增加：

```sql
UPDATE forge_menus
SET path = NULL, component_key = NULL, redirect = NULL, link_url = NULL,
    iframe = FALSE, active_path = NULL, query_params = '{}'::jsonb,
    visible = FALSE, keep_alive = FALSE, fixed_tab = FALSE, hide_tab = FALSE
WHERE menu_type = 'button';

UPDATE forge_menus SET permission = NULL WHERE menu_type = 'dir';
```

- 父级校验改为：

```sql
SELECT c.id INTO bad_id
FROM forge_menus c
JOIN forge_menus p ON p.id = c.parent_id
WHERE (c.menu_type = 'button' AND p.menu_type NOT IN ('dir', 'menu'))
   OR (c.menu_type <> 'button' AND p.menu_type <> 'dir')
LIMIT 1;
IF bad_id IS NOT NULL THEN
  RAISE EXCEPTION 'menu parent type invalid for: %', bad_id;
END IF;
```

- 约束改为先删后加：

```sql
ALTER TABLE forge_menus DROP CONSTRAINT IF EXISTS forge_menus_type_check;
ALTER TABLE forge_menus
  ADD CONSTRAINT forge_menus_type_check
  CHECK (menu_type IN ('dir', 'menu', 'button', 'link'));
```

- 既有测试 `presentation_sql_fail_closes_on_parent_cycles` 保留；新增断言 SQL 含 `menu_type IN ('dir', 'menu', 'button', 'link')` 且不含 `illegal menu_type remaining after button cleanup`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p forge-module-system --test menu_buttons --test menu_tree -- --nocapture`
Expected: PASS。

---

### Task 5: CatalogStore 派生权限/反查/部门清理（内存实现）

**Files:**
- Modify: `crates/modules/forge-module-system/src/catalog.rs:280-370`（trait）、`:411-605`（MemoryCatalog）
- Test: `crates/modules/forge-module-system/tests/catalog_roles.rs`（新建）

**Interfaces:**
- Consumes: Task 3 的 `permissions_from_roles`
- Produces:
  - `CatalogStore::roles_for_menu(menu_id: String) -> CatalogFuture<Vec<String>>`（返回持有该节点的角色 id）
  - `CatalogStore::remove_dept_from_roles(dept_id: String) -> CatalogFuture<Vec<String>>`（移除并返回受影响角色 id）
  - `CatalogStore::migrate_rbac_v2() -> CatalogFuture<RbacMigrationReport>`（默认 `Ok(RbacMigrationReport::default())`）
  - `permissions_for_roles` 改为节点派生

- [ ] **Step 1: 写失败测试**

新建 `crates/modules/forge-module-system/tests/catalog_roles.rs`：

```rust
use forge_module_system::{CatalogStore, DataScope, MemoryCatalog, MenuRecord, RoleRecord, RoleStatus};

fn menu(id: &str, permission: Option<&str>) -> MenuRecord {
    MenuRecord { id: id.into(), title: id.into(), menu_type: "menu".into(), permission: permission.map(str::to_string), ..Default::default() }
}

#[tokio::test]
async fn permissions_derive_from_menu_nodes() {
    let catalog = MemoryCatalog::new();
    catalog.save_menu(menu("orders", Some("orders.access"))).await.unwrap();
    catalog.save_menu(menu("orders.create", Some("orders.create"))).await.unwrap();
    catalog
        .save_role(RoleRecord { id: "r1".into(), name: "ops".into(), menu_ids: vec!["orders".into(), "orders.create".into()], ..Default::default() })
        .await
        .unwrap();
    assert_eq!(catalog.permissions_for_roles(vec!["r1".into()]).await.unwrap(), vec!["orders.access".to_string(), "orders.create".to_string()]);
}

#[tokio::test]
async fn disabled_role_contributes_nothing() {
    let catalog = MemoryCatalog::new();
    catalog.save_menu(menu("orders", Some("orders.access"))).await.unwrap();
    catalog
        .save_role(RoleRecord { id: "r1".into(), name: "ops".into(), menu_ids: vec!["orders".into()], status: RoleStatus::Disabled, ..Default::default() })
        .await
        .unwrap();
    assert!(catalog.permissions_for_roles(vec!["r1".into()]).await.unwrap().is_empty());
}

#[tokio::test]
async fn builtin_role_is_wildcard_and_roles_for_menu_works() {
    let catalog = MemoryCatalog::new();
    catalog.save_menu(menu("orders", Some("orders.access"))).await.unwrap();
    catalog
        .save_role(RoleRecord { id: "admin".into(), name: "Administrator".into(), builtin: true, ..Default::default() })
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord { id: "r1".into(), name: "ops".into(), menu_ids: vec!["orders".into()], data_scope: DataScope::Dept, ..Default::default() })
        .await
        .unwrap();
    assert_eq!(catalog.permissions_for_roles(vec!["admin".into()]).await.unwrap(), vec!["*".to_string()]);
    assert_eq!(catalog.roles_for_menu("orders".into()).await.unwrap(), vec!["r1".to_string()]);
}

#[tokio::test]
async fn remove_dept_from_roles_updates_custom_scopes() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_role(RoleRecord { id: "r1".into(), name: "ops".into(), data_scope: DataScope::Custom, dept_ids: vec!["d1".into(), "d2".into()], ..Default::default() })
        .await
        .unwrap();
    assert_eq!(catalog.remove_dept_from_roles("d1".into()).await.unwrap(), vec!["r1".to_string()]);
    let role = catalog.get_role("r1".into()).await.unwrap().unwrap();
    assert_eq!(role.dept_ids, vec!["d2".to_string()]);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p forge-module-system --test catalog_roles -- --nocapture`
Expected: 编译失败（trait 方法缺失）。

- [ ] **Step 3: 实现**

在 `catalog.rs` 增加：

```rust
#[derive(Debug, Clone, Default, Serialize)]
pub struct RbacMigrationReport {
    pub roles_migrated: u64,
    pub permissions_column_dropped: bool,
}
```

trait 增加：

```rust
fn roles_for_menu(&self, menu_id: String) -> CatalogFuture<'_, Vec<String>>;
fn remove_dept_from_roles(&self, dept_id: String) -> CatalogFuture<'_, Vec<String>>;
fn migrate_rbac_v2(&self) -> CatalogFuture<'_, RbacMigrationReport> {
    Box::pin(async { Ok(RbacMigrationReport::default()) })
}
```

Memory 实现：

```rust
fn roles_for_menu(&self, menu_id: String) -> CatalogFuture<'_, Vec<String>> {
    Box::pin(async move {
        let g = self.inner.lock().expect("poison");
        let mut ids: Vec<String> = g
            .roles
            .values()
            .filter(|r| r.menu_ids.iter().any(|m| m == &menu_id))
            .map(|r| r.id.clone())
            .collect();
        ids.sort();
        Ok(ids)
    })
}

fn remove_dept_from_roles(&self, dept_id: String) -> CatalogFuture<'_, Vec<String>> {
    Box::pin(async move {
        let mut g = self.inner.lock().expect("poison");
        let mut affected = Vec::new();
        for role in g.roles.values_mut() {
            let before = role.dept_ids.len();
            role.dept_ids.retain(|d| d != &dept_id);
            if role.dept_ids.len() != before {
                affected.push(role.id.clone());
            }
        }
        affected.sort();
        Ok(affected)
    })
}
```

`permissions_for_roles` 替换：

```rust
fn permissions_for_roles(&self, role_ids: Vec<String>) -> CatalogFuture<'_, Vec<String>> {
    Box::pin(async move {
        let g = self.inner.lock().expect("poison");
        let roles: Vec<RoleRecord> = role_ids
            .iter()
            .filter_map(|id| g.roles.get(id).cloned())
            .collect();
        let menus: Vec<MenuRecord> = g.menus.values().cloned().collect();
        Ok(crate::role_model::permissions_from_roles(&roles, &menus))
    })
}
```

`grant_all_enabled_menus_to_empty_non_wildcard_roles`：把 `is_wild` 判断改为 `role.builtin`，并只授予非按钮节点：

```rust
let enabled_ids: Vec<String> = g
    .menus
    .values()
    .filter(|m| m.enabled && m.menu_type != "button")
    .map(|m| m.id.clone())
    .collect();
...
if role.builtin || !role.menu_ids.is_empty() { continue; }
role.menu_ids = enabled_ids.clone();
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p forge-module-system --test catalog_roles -- --nocapture`
Expected: PASS。

---

### Task 6: PG 持久化与 RBAC v2 迁移

**Files:**
- Modify: `crates/modules/forge-module-system/src/pg_catalog.rs`（冻结点外的 role CRUD、permissions_for_roles、`roles_for_menu`/`remove_dept_from_roles`、`migrate_rbac_v2`）
- Modify: `crates/modules/forge-module-system/src/lib.rs`（re-export `RbacMigrationReport`）
- Modify: `apps/forge-admin/server/src/database/migrations.rs`（仅追加新版本 24：`forge_roles(menu_ids) USING GIN`；23 已由 Task 4 落地，禁止复用）
- Test: `crates/modules/forge-module-system/tests/pg_catalog.rs`（迁移单测）+ `role_model` 纯函数测试

**Interfaces:**
- Consumes: Task 3/5
- Produces: `PgCatalog::migrate_rbac_v2()` 实现（一次性数据迁移：旧 `permissions → menu_ids`、scope 推断、`DROP COLUMN permissions`；以 `information_schema` 列存在性做幂等闸门）

**审查补充（必须遵守）：**
- `remove_dept_from_roles` 的 PG 实现必须保持顺序：`jsonb_array_elements_text(dept_ids) WITH ORDINALITY AS t(elem, ord)` + `jsonb_agg(elem ORDER BY ord)`（与 Memory 保序一致）。
- `remove_dept_from_roles` 会清空任意 scope 角色的 `dept_ids`（`dept_ids` 只对 custom 有意义）；明确写进 doc。custom 角色被删空后按 deny-all 处理（fail-closed），不自动改 `data_scope`。
- `migrate_rbac_v2` 是一次性、幂等、ledger-backed 的数据迁移：不得放进任何“每次启动都执行”的路径；列不存在时立即返回 `roles_migrated=0, permissions_column_dropped=false`。`DROP COLUMN` 只在此数据迁移内发生。
- 新索引单独走宿主 migration 24（追加，不改 23）。

- [ ] **Step 1: 写失败测试（逻辑层）**

在 `crates/modules/forge-module-system/src/role_model.rs` 的 tests 增加纯函数迁移映射测试：

```rust
#[test]
fn legacy_role_permissions_are_implicitly_derived_from_all_nodes() {
    // 迁移策略：旧 `*` 角色把 menu_ids 填满全部节点；旧 scope.dept 推断 dept_and_sub。
    let menus = vec![
        menu("orders", Some("orders.access")),
        menu("orders.create", Some("orders.create")),
    ];
    let ids: Vec<String> = menus.iter().map(|m| m.id.clone()).collect();
    let role = RoleRecord { id: "ops".into(), name: "ops".into(), menu_ids: ids, ..Default::default() };
    let derived = permissions_from_roles(&[role], &menus);
    assert!(derived.contains(&"orders.access".to_string()));
    assert!(derived.contains(&"orders.create".to_string()));
}
```

- [ ] **Step 2: 运行测试确认当前失败/通过基线**

Run: `cargo test -p forge-module-system role_model -- --nocapture`
Expected: PASS（该测试锁定迁移后派生语义）。

- [ ] **Step 3: 实现 SCHEMA_SQL 与查询**

**冻结迁移约束（审查新增，必须遵守）：** `PG_CATALOG_SCHEMA_SQL` 被钉在宿主 migration 1，`MENU_PRESENTATION_SQL` 被钉在 migration 19，任何文本改动都会触发 checksum 不匹配。因此：

- `SCHEMA_SQL` / `MENU_PRESENTATION_SQL` 必须逐字恢复为 HEAD 原样；
- RBAC v2 DDL 放进新常量 `forge_module_system::RBAC_V2_SQL` 与 `MENU_BUTTONS_SQL`；宿主 `Migration::new(23, "rbac-v2-menu-buttons", ...)` 已由 Task 4 修复轮落地，本任务**只做数据迁移**（`migrate_rbac_v2`），不得再新增 23 号迁移；
- `PgCatalog::ensure_schema` 在冻结 SQL 之后追加执行这两个新常量（供测试/minimal 使用）；
- 新迁移一旦发布也不得再改文本，后续变更只能追加新版本。

RBAC v2 DDL（新常量）：

```sql
ALTER TABLE forge_roles ADD COLUMN IF NOT EXISTS status TEXT NOT NULL DEFAULT 'active';
ALTER TABLE forge_roles ADD COLUMN IF NOT EXISTS sort INT NOT NULL DEFAULT 0;
ALTER TABLE forge_roles ADD COLUMN IF NOT EXISTS data_scope TEXT NOT NULL DEFAULT 'self';
ALTER TABLE forge_roles ADD COLUMN IF NOT EXISTS dept_ids JSONB NOT NULL DEFAULT '[]'::jsonb;
ALTER TABLE forge_roles ADD COLUMN IF NOT EXISTS builtin BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE forge_roles ADD COLUMN IF NOT EXISTS created_at BIGINT NOT NULL DEFAULT 0;
ALTER TABLE forge_roles ADD COLUMN IF NOT EXISTS updated_at BIGINT NOT NULL DEFAULT 0;
ALTER TABLE forge_depts ADD COLUMN IF NOT EXISTS tenant_id TEXT;
CREATE INDEX IF NOT EXISTS forge_depts_tenant_idx ON forge_depts(tenant_id);
```

`list_roles` / `get_role` / `save_role` 使用新列（示例 `save_role`）：

```rust
sqlx::query(
    "INSERT INTO forge_roles
        (id, name, menu_ids, remark, status, sort, data_scope, dept_ids, builtin, created_at, updated_at)
     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
     ON CONFLICT (id) DO UPDATE SET
        name = EXCLUDED.name,
        menu_ids = EXCLUDED.menu_ids,
        remark = EXCLUDED.remark,
        status = EXCLUDED.status,
        sort = EXCLUDED.sort,
        data_scope = EXCLUDED.data_scope,
        dept_ids = EXCLUDED.dept_ids,
        builtin = EXCLUDED.builtin,
        updated_at = EXCLUDED.updated_at",
)
.bind(&role.id)
.bind(&role.name)
.bind(json!(role.menu_ids))
.bind(&role.remark)
.bind(role.status.as_str())
.bind(role.sort)
.bind(role.data_scope.as_str())
.bind(json!(role.dept_ids))
.bind(role.builtin)
.bind(role.created_at as i64)
.bind(role.updated_at as i64)
```

`permissions_for_roles` 实现：先 `SELECT` 指定角色，再 `SELECT` 角色 `menu_ids` 中的所有菜单：

```rust
let rows = sqlx::query_as::<_, (String, JsonValue, bool, String) >(
    "SELECT id, menu_ids, builtin, status FROM forge_roles WHERE id = ANY($1)",
).bind(&role_ids).fetch_all(...).await?;
// 解析 role ids / builtin / status，仅 active 贡献
let node_ids: Vec<String> = rows.iter().flat_map(|r| parse menu_ids).collect();
let menus = sqlx::query(&format!("SELECT {MENU_COLUMNS} FROM forge_menus WHERE id = ANY($1)"))
    .bind(&node_ids).fetch_all(...).await?...;
// 用 role_model::permissions_from_roles 计算（构造 RoleRecord + MenuRecord）
```

`grant_all_enabled_menus_to_empty_non_wildcard_roles` 的 PG 实现改为只处理非内置、空授权的角色，并只授予非按钮节点：

```sql
UPDATE forge_roles
SET menu_ids = (
  SELECT COALESCE(jsonb_agg(id), '[]'::jsonb)
  FROM forge_menus
  WHERE enabled AND menu_type <> 'button'
)
WHERE builtin = FALSE AND menu_ids = '[]'::jsonb;
```

`list_roles` / `get_role` 的 SELECT 列改为：

```sql
SELECT id, name, menu_ids, remark, status, sort, data_scope, dept_ids, builtin, created_at, updated_at
FROM forge_roles
```

`role_from_row` 读取 `status`/`data_scope` 字符串并解析（坏值回退 `active`/`self`，并记录 warn）：

```rust
let status_raw: String = row.try_get("status").map_err(map)?;
let scope_raw: String = row.try_get("data_scope").map_err(map)?;
RoleRecord {
    status: RoleStatus::parse(&status_raw).unwrap_or_default(),
    data_scope: DataScope::parse(&scope_raw).unwrap_or_default(),
    dept_ids: serde_json::from_value(row.try_get("dept_ids").map_err(map)?).unwrap_or_default(),
    // ...其余字段
}
```

`dept_from_row` / `save_dept` / `list_depts` 补 `tenant_id` 列。

`roles_for_menu`：

```sql
SELECT id FROM forge_roles WHERE menu_ids @> to_jsonb($1::text) ORDER BY id
```

`remove_dept_from_roles`：

```sql
UPDATE forge_roles
SET dept_ids = COALESCE(
      (SELECT jsonb_agg(elem) FROM jsonb_array_elements_text(dept_ids) elem WHERE elem <> $1),
      '[]'::jsonb
    ),
    updated_at = EXTRACT(EPOCH FROM NOW())::BIGINT
WHERE dept_ids @> to_jsonb($1::text)
RETURNING id
```

用 `fetch_all` 收集返回的角色 id。

`migrate_rbac_v2`：

```rust
fn migrate_rbac_v2(&self) -> CatalogFuture<'_, RbacMigrationReport> {
    Box::pin(async move {
        let mut report = RbacMigrationReport::default();
        let has_permissions: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns
             WHERE table_schema = current_schema()
               AND table_name = 'forge_roles' AND column_name = 'permissions')",
        )
        .fetch_one(self.db.pool())
        .await
        .map_err(map)?;
        if has_permissions {
            let roles: Vec<(String, JsonValue, JsonValue)> = sqlx::query_as(
                "SELECT id, permissions, menu_ids FROM forge_roles",
            ).fetch_all(self.db.pool()).await.map_err(map)?;
            let nodes: Vec<(String, Option<String>)> = sqlx::query_as(
                "SELECT id, permission FROM forge_menus",
            ).fetch_all(self.db.pool()).await.map_err(map)?;
            let all_node_ids: Vec<String> = nodes.iter().map(|(id, _)| id.clone()).collect();
            let node_by_perm: HashMap<String, Vec<String>> = {
                let mut m: HashMap<String, Vec<String>> = HashMap::new();
                for (id, perm) in &nodes {
                    if let Some(p) = perm {
                        m.entry(p.clone()).or_default().push(id.clone());
                    }
                }
                m
            };
            for (id, perms, menu_ids) in roles {
                let perms: Vec<String> = serde_json::from_value(perms).unwrap_or_default();
                let mut menu_ids: Vec<String> = serde_json::from_value(menu_ids).unwrap_or_default();
                let has_star = perms.iter().any(|p| p == "*");
                if has_star {
                    menu_ids = all_node_ids.clone();
                } else {
                    for code in &perms {
                        if let Some(ids) = node_by_perm.get(code) {
                            menu_ids.extend(ids.iter().cloned());
                        }
                    }
                }
                menu_ids.sort();
                menu_ids.dedup();
                let scope = if has_star {
                    "all"
                } else if perms.iter().any(|p| p.ends_with(".scope.dept")) {
                    "dept_and_sub"
                } else {
                    "self"
                };
                let builtin = id == "role-admin" || has_star;
                sqlx::query(
                    "UPDATE forge_roles
                        SET menu_ids = $2, data_scope = $3, builtin = $4,
                            created_at = CASE WHEN created_at = 0 THEN EXTRACT(EPOCH FROM NOW())::BIGINT ELSE created_at END,
                            updated_at = EXTRACT(EPOCH FROM NOW())::BIGINT
                      WHERE id = $1",
                )
                .bind(&id)
                .bind(json!(menu_ids))
                .bind(scope)
                .bind(builtin)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
                report.roles_migrated += 1;
            }
            sqlx::query("ALTER TABLE forge_roles DROP COLUMN permissions")
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            report.permissions_column_dropped = true;
        }
        Ok(report)
    })
}
```

- [ ] **Step 4: 编译与测试**

Run: `cargo test -p forge-module-system --features postgres --no-run`
Expected: 编译通过。若本机有 `DATABASE_URL`，再运行 `cargo test -p forge-module-system --features postgres pg_catalog`。

---

### Task 7: 原子权限变更与传播助手

**Files:**
- Create: `crates/modules/forge-module-system/src/authz_sync.rs`
- Modify: `crates/modules/forge-module-system/src/lib.rs`（模块导出）
- Test: `crates/modules/forge-module-system/tests/authz_sync.rs`（新建）

**Interfaces:**
- Consumes: `CatalogStore`（Task 5）、`RoleRecord`/`effective_scope`（Task 3）
- Produces:
  - `pub struct ScopeAttrs { pub data_scope: DataScope, pub dept_ids: Vec<String> }`
  - `pub async fn resolve_user_authz(catalog, role_ids) -> Result<(Vec<String>, ScopeAttrs), String>`
  - `pub async fn apply_user_authz(users, inv, user_id, permissions, scope) -> Result<bool, String>`（返回是否发生变化）
  - `pub async fn resync_role_holders(catalog, users, inv, role_id) -> Result<usize, String>`
  - `pub async fn resync_menu_holders(catalog, users, inv, menu_id) -> Result<usize, String>`
  - `pub async fn resync_all_users(catalog, users, inv) -> Result<usize, String>`
  - `pub async fn super_admin_ids(catalog, users) -> Result<Vec<String>, String>`

- [ ] **Step 1: 写失败测试**

新建 `tests/authz_sync.rs`：

```rust
use forge_auth::{MemoryUserDirectory, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, NoopSessionInvalidation};
use forge_module_system::authz_sync::{apply_user_authz, resolve_user_authz, ScopeAttrs};
use forge_module_system::{CatalogStore, DataScope, MemoryCatalog, MenuRecord, RoleRecord, SCOPE_ATTR};
use std::sync::Arc;

async fn user(id: &str) -> UserAccount {
    UserAccount {
        id: id.into(),
        username: id.into(),
        password: "x".into(),
        status: UserStatus::Active,
        permissions: vec![],
        perm_version: 1,
        deleted: false,
        attrs: AttrMap::new(),
        allowed_entries: vec![],
        locale: "zh-CN".into(),
    }
}

#[tokio::test]
async fn apply_writes_permissions_scope_and_bumps_version_once() {
    let users = Arc::new(MemoryUserDirectory::new());
    users.upsert(user("u1").await).await.unwrap();
    let inv = NoopSessionInvalidation;
    let changed = apply_user_authz(
        users.as_ref(),
        &inv,
        "u1",
        vec!["orders.access".into()],
        ScopeAttrs { data_scope: DataScope::Dept, dept_ids: vec![] },
    )
    .await
    .unwrap();
    assert!(changed);
    let saved = users.find_by_id("u1").await.unwrap().unwrap();
    assert_eq!(saved.permissions, vec!["orders.access".to_string()]);
    assert_eq!(saved.perm_version, 2);
    assert_eq!(saved.attrs.get(SCOPE_ATTR), Some("dept"));
    let again = apply_user_authz(
        users.as_ref(),
        &inv,
        "u1",
        vec!["orders.access".into()],
        ScopeAttrs { data_scope: DataScope::Dept, dept_ids: vec![] },
    )
    .await
    .unwrap();
    assert!(!again);
    assert_eq!(users.find_by_id("u1").await.unwrap().unwrap().perm_version, 2);
}

#[tokio::test]
async fn resolve_uses_role_nodes_and_scope() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_menu(MenuRecord { id: "orders".into(), title: "Orders".into(), menu_type: "menu".into(), permission: Some("orders.access".into()), ..Default::default() })
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord { id: "r1".into(), name: "ops".into(), menu_ids: vec!["orders".into()], data_scope: DataScope::Custom, dept_ids: vec!["d1".into()], ..Default::default() })
        .await
        .unwrap();
    let (perms, scope) = resolve_user_authz(catalog.as_ref(), &["r1".into()]).await.unwrap();
    assert_eq!(perms, vec!["orders.access".to_string()]);
    assert_eq!(scope.data_scope, DataScope::Custom);
    assert_eq!(scope.dept_ids, vec!["d1".to_string()]);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p forge-module-system --test authz_sync -- --nocapture`
Expected: 编译失败（模块不存在）。

- [ ] **Step 3: 实现**

```rust
//! Permission/scope materialization and propagation.

use crate::catalog::{CatalogStore, UserProfileExtra};
use crate::role_model::{effective_scope, DataScope, RoleStatus, SCOPE_ATTR, SCOPE_DEPTS_ATTR};
use forge_auth::{UserDirectory, UserStatus};
use forge_kernel::core::SessionInvalidation;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeAttrs {
    pub data_scope: DataScope,
    pub dept_ids: Vec<String>,
}

pub async fn resolve_user_authz(
    catalog: &dyn CatalogStore,
    role_ids: &[String],
) -> Result<(Vec<String>, ScopeAttrs), String> {
    let permissions = catalog.permissions_for_roles(role_ids.to_vec()).await?;
    let mut roles = Vec::new();
    for id in role_ids {
        if let Some(role) = catalog.get_role(id.clone()).await? {
            roles.push(role);
        }
    }
    let (data_scope, dept_ids) = effective_scope(&roles);
    Ok((permissions, ScopeAttrs { data_scope, dept_ids }))
}

pub async fn apply_user_authz(
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    user_id: &str,
    permissions: Vec<String>,
    scope: ScopeAttrs,
) -> Result<bool, String> {
    let Some(mut account) = users.find_by_id(user_id).await.map_err(|e| e.to_string())? else {
        return Ok(false);
    };
    let depts = scope.dept_ids.join(",");
    let current_depts = account.attrs.get(SCOPE_DEPTS_ATTR).unwrap_or("");
    let changed = account.permissions != permissions
        || account.attrs.get(SCOPE_ATTR) != Some(scope.data_scope.as_str())
        || current_depts != depts;
    if !changed {
        return Ok(false);
    }
    account.permissions = permissions;
    account.attrs.insert(SCOPE_ATTR, scope.data_scope.as_str());
    if depts.is_empty() {
        account.attrs.remove(SCOPE_DEPTS_ATTR);
    } else {
        account.attrs.insert(SCOPE_DEPTS_ATTR, depts);
    }
    account.perm_version = account.perm_version.saturating_add(1);
    users.save(account).await.map_err(|e| e.to_string())?;
    let _ = inv.revoke_user_sessions(user_id).await;
    Ok(true)
}

pub async fn resync_role_holders(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    role_id: &str,
) -> Result<usize, String> {
    let mut changed = 0;
    for account in users.list().await.map_err(|e| e.to_string())? {
        let extra = catalog.get_user_extra(account.id.clone()).await?;
        if !extra.role_ids.iter().any(|r| r == role_id) {
            continue;
        }
        let (perms, scope) = resolve_user_authz(catalog, &extra.role_ids).await?;
        if apply_user_authz(users, inv, &account.id, perms, scope).await? {
            changed += 1;
        }
    }
    Ok(changed)
}

pub async fn resync_menu_holders(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    menu_id: &str,
) -> Result<usize, String> {
    let role_ids = catalog.roles_for_menu(menu_id.to_string()).await?;
    let mut changed = 0;
    for role_id in role_ids {
        changed += resync_role_holders(catalog, users, inv, &role_id).await?;
    }
    Ok(changed)
}

pub async fn resync_all_users(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
) -> Result<usize, String> {
    let mut changed = 0;
    for account in users.list().await.map_err(|e| e.to_string())? {
        if account.deleted || account.status != UserStatus::Active {
            continue;
        }
        let extra = catalog.get_user_extra(account.id.clone()).await?;
        let (perms, scope) = resolve_user_authz(catalog, &extra.role_ids).await?;
        if apply_user_authz(users, inv, &account.id, perms, scope).await? {
            changed += 1;
        }
    }
    Ok(changed)
}

pub async fn super_admin_ids(catalog: &dyn CatalogStore, users: &dyn UserDirectory) -> Result<Vec<String>, String> {
    let builtin: BTreeSet<String> = catalog
        .list_roles()
        .await?
        .into_iter()
        .filter(|r| r.builtin && r.status == RoleStatus::Active)
        .map(|r| r.id)
        .collect();
    let mut out = Vec::new();
    for account in users.list().await.map_err(|e| e.to_string())? {
        if account.deleted || account.status != UserStatus::Active {
            continue;
        }
        let extra: UserProfileExtra = catalog.get_user_extra(account.id.clone()).await?;
        if extra.role_ids.iter().any(|r| builtin.contains(r)) {
            out.push(account.id);
        }
    }
    Ok(out)
}
```

`lib.rs` 增加 `pub mod authz_sync;`。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p forge-module-system --test authz_sync -- --nocapture`
Expected: PASS。

---

### Task 8: 角色路由重写 + 权限树接口

**Files:**
- Modify: `crates/modules/forge-module-system/src/routes/system.rs:24-161`
- Modify: `crates/modules/forge-module-system/src/routes/mod.rs:120-177,182-291`
- Modify: `apps/forge-admin/server/src/openapi/auth.rs`（登记 `/admin/permission-tree`）
- Modify: `crates/modules/forge-module-system/src/lib.rs`（roles resource spec 字段/视图）
- Test: `crates/modules/forge-module-system/src/routes/system.rs` 末尾 `#[cfg(test)] mod role_route_tests`

**Interfaces:**
- Consumes: Task 3/7、`SharedPermissionCodes`、`SharedUsers`、`SharedInvalidation`、Task 11 的 `SharedTenantScope`/`require_platform_admin`（若严格按序执行，先完成 Task 11 Step 3 中 `tenant.rs` 与 `SystemState.tenant_scope` 的类型接线，再回到本任务）
- Produces:
  - `GET /admin/permission-tree` → `permission_tree`
  - `save_role` / `save_role_put` / `delete_role` v2 语义
  - `menus_tree` 仅统计启用角色且排除按钮

- [ ] **Step 1: 写失败测试**

在 `crates/modules/forge-module-system/src/routes/system.rs` 末尾追加 crate 内测试（可调用 `pub(super)` handler）：

```rust
#[cfg(test)]
mod role_route_tests {
    use super::*;
    use crate::tenant::{SharedTenantScope, TenantScope};
    use crate::{DataScope, MemoryCatalog};
    use axum::extract::State;
    use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
    use forge_auth::{UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity};
    use std::sync::Arc;

fn admin() -> CurrentUser {
    CurrentUser {
        session_id: "s1".into(),
        user: UserAccount {
            id: "admin".into(),
            username: "admin".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec!["*".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
        },
        identity: Identity { user_id: Some("admin".into()), entry: None, attrs: AttrMap::new(), perm_version: 1 },
    }
}

fn scope() -> SharedTenantScope {
    Arc::new(TenantScope { required: false })
}

#[tokio::test]
async fn create_rejects_client_id() {
    let catalog: SharedCatalog = MemoryCatalog::shared();
    let err = save_role(
        admin(),
        State(catalog.clone()),
        State(Arc::new(vec!["orders.create".to_string()])),
        State(scope()),
        State(Arc::new(MemoryAuditLog::shared()) as SharedAudit),
        Json(RoleRecord { id: "client".into(), name: "x".into(), ..Default::default() }),
    )
    .await
    .unwrap_err();
    assert!(format!("{err:?}").contains("client_id_forbidden"));
}

#[tokio::test]
async fn create_derives_permissions_from_nodes() {
    let catalog: SharedCatalog = MemoryCatalog::shared();
    catalog
        .save_menu(MenuRecord { id: "orders.create".into(), title: "Create".into(), menu_type: "button".into(), parent_id: Some("orders".into()), permission: Some("orders.create".into()), ..Default::default() })
        .await
        .unwrap();
    let out = save_role(
        admin(),
        State(catalog.clone()),
        State(Arc::new(vec!["orders.create".to_string()])),
        State(scope()),
        State(Arc::new(MemoryAuditLog::shared()) as SharedAudit),
        Json(RoleRecord { name: "ops".into(), menu_ids: vec!["orders.create".into()], data_scope: DataScope::SelfOnly, ..Default::default() }),
    )
    .await
    .unwrap();
    let body = out.0;
    assert!(body["data"]["id"].as_str().unwrap().len() > 10);
}
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p forge-module-system role_route_tests -- --nocapture`
Expected: FAIL（当前 `save_role` 接受客户端 id、无按钮校验）。

- [ ] **Step 3: 实现**

`routes/system.rs` 顶部引入：

```rust
use crate::authz_sync::{apply_user_authz, resolve_user_authz, resync_menu_holders, resync_role_holders};
use crate::role_model::{DataScope, RoleStatus, validate_role_grants};
use crate::tenant::{require_platform_admin, SharedTenantScope};
use std::time::{SystemTime, UNIX_EPOCH};

fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
```

`routes/system.rs` 先增加形状/范围校验助手。`validate_scope_escalation` 放在 `authz_guard.rs`（Task 9 的测试会覆盖它）：

```rust
// authz_guard.rs
use crate::role_model::{DataScope, SCOPE_ATTR};
use forge_kernel::core::AttrMap;
use std::collections::BTreeSet;

pub fn validate_scope_escalation(
    actor_permissions: &[String],
    actor_attrs: &AttrMap,
    requested: DataScope,
    dept_ids: &[String],
) -> Result<(), String> {
    if forge_kernel::core::permissions_grant(actor_permissions.iter().map(String::as_str), "*") {
        return Ok(());
    }
    let actor = actor_attrs
        .get(SCOPE_ATTR)
        .and_then(DataScope::parse)
        .unwrap_or(DataScope::SelfOnly);
    if requested.rank() > actor.rank() {
        return Err("scope_escalation".into());
    }
    if requested == DataScope::Custom && actor != DataScope::All {
        let allowed: BTreeSet<&str> = actor_attrs
            .get("dept_scope")
            .map(|raw| raw.split(',').map(str::trim).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        if dept_ids.iter().any(|id| !allowed.contains(id.as_str())) {
            return Err("dept_out_of_scope".into());
        }
    }
    Ok(())
}
```

在 `lib.rs` 的 `pub use authz_guard::{...}` 追加 `validate_scope_escalation`。

`routes/system.rs` 的形状/范围校验：

```rust
fn validate_role_shape(role: &RoleRecord) -> Result<(), String> {
    if role.name.trim().is_empty() {
        return Err("role.name.required".into());
    }
    if role.name.chars().count() > 64 {
        return Err("role.name.too_long".into());
    }
    if role.sort < 0 {
        return Err("role.sort.invalid".into());
    }
    if role.data_scope == DataScope::Custom && role.dept_ids.is_empty() {
        return Err("role.scope_depts.required".into());
    }
    if role.data_scope != DataScope::Custom && !role.dept_ids.is_empty() {
        return Err("role.scope_depts.unexpected".into());
    }
    Ok(())
}

async fn validate_role_scope(
    user: &CurrentUser,
    role: &RoleRecord,
    catalog: &dyn crate::catalog::CatalogStore,
) -> Result<(), WebError> {
    if !role.dept_ids.is_empty() {
        let known: std::collections::BTreeSet<String> = catalog
            .list_depts()
            .await
            .map_err(WebError::Internal)?
            .into_iter()
            .map(|d| d.id)
            .collect();
        for id in &role.dept_ids {
            if !known.contains(id) {
                return Err(WebError::BadRequest(format!("role.scope_depts.unknown: {id}")));
            }
        }
    }
    crate::validate_scope_escalation(
        &user.user.permissions,
        &user.user.attrs,
        role.data_scope,
        &role.dept_ids,
    )
    .map_err(WebError::Forbidden)
}
```

`save_role` 重写为：

```rust
pub(super) async fn save_role(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    require_platform_admin(&user, &scope)?;
    if !role.id.is_empty() {
        return Err(WebError::BadRequest("client_id_forbidden".into()));
    }
    role.id = Uuid::new_v4().to_string();
    role.builtin = false;
    role.created_at = now_unix();
    role.updated_at = role.created_at;
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    validate_role_grants(&user.user.permissions, published.as_slice(), &menus, &role.menu_ids)
        .map_err(WebError::Forbidden)?;
    validate_role_scope(&user, &role, &*catalog).await?;
    catalog.save_role(role.clone()).await.map_err(WebError::Internal)?;
    append_audit(&*audit, Some(&user.user.id), "system.roles", Some(&role.id), "create", None, serde_json::to_value(&role).ok()).await?;
    Ok(Json(json!({ "data": role })))
}
```

`save_role_put`：

```rust
pub(super) async fn save_role_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    require_platform_admin(&user, &scope)?;
    let before = catalog.get_role(id.clone()).await.map_err(WebError::Internal)?.ok_or(WebError::NotFound)?;
    if before.builtin {
        return Err(WebError::Forbidden("builtin_role_immutable".into()));
    }
    role.id = id;
    role.builtin = false;
    role.created_at = before.created_at;
    role.updated_at = now_unix();
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    validate_role_grants(&user.user.permissions, published.as_slice(), &menus, &role.menu_ids)
        .map_err(WebError::Forbidden)?;
    validate_role_scope(&user, &role, &*catalog).await?;
    catalog.save_role(role.clone()).await.map_err(WebError::Internal)?;
    if before.status != role.status
        || before.menu_ids != role.menu_ids
        || before.data_scope != role.data_scope
        || before.dept_ids != role.dept_ids
    {
        resync_role_holders(&*catalog, &*users, &*inv, &role.id).await.map_err(WebError::Internal)?;
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.roles",
        Some(&role.id),
        "update",
        serde_json::to_value(&before).ok(),
        serde_json::to_value(&role).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": role })))
}
```

注意：`resync_role_holders` 需要 `SharedUsers`，因此 `save_role_put` 增加 `State(users): State<SharedUsers>` 参数；`save_role` 也加上以保持一致（创建无持有者，可不调用）。

`delete_role` 重写：

```rust
pub(super) async fn delete_role(
    user, Path(id), State(catalog), State(users), State(inv), State(scope), State(audit),
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.delete")?;
    require_platform_admin(&user, &scope)?;
    let before = catalog.get_role(id.clone()).await.map_err(WebError::Internal)?.ok_or(WebError::NotFound)?;
    if before.builtin {
        return Err(WebError::Forbidden("builtin_role_immutable".into()));
    }
    for account in users.list().await.map_err(WebError::from)? {
        let mut extra = catalog.get_user_extra(account.id.clone()).await.map_err(WebError::Internal)?;
        if !extra.role_ids.iter().any(|r| r == &id) {
            continue;
        }
        extra.role_ids.retain(|r| r != &id);
        catalog.set_user_extra(account.id.clone(), extra.clone()).await.map_err(WebError::Internal)?;
        let (perms, attrs) = crate::authz_sync::resolve_user_authz(&*catalog, &extra.role_ids).await.map_err(WebError::Internal)?;
        crate::authz_sync::apply_user_authz(&*users, &*inv, &account.id, perms, attrs).await.map_err(WebError::Internal)?;
    }
    catalog.delete_role(id.clone()).await.map_err(WebError::Internal)?;
    append_audit(...).await?;
    Ok(Json(json!({ "ok": true })))
}
```

`list_roles`：在 `page_records` 前按 `(sort, created_at, id)` 升序排序，保证角色列表稳定。

`permission_tree`：

```rustpub(super) async fn permission_tree(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    let mut menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    menus.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    Ok(Json(json!({ "data": crate::build_menu_tree(&menus) })))
}
```

`menus_tree` 修改：只统计启用角色：
```rust
let granted: BTreeSet<String> = roles
    .iter()
    .filter(|role| role.status == crate::RoleStatus::Active)
    .filter(|role| extra.role_ids.iter().any(|id| id == &role.id))
    .flat_map(|role| role.menu_ids.iter().cloned())
    .collect();
let wildcard = roles.iter().any(|r| r.status == crate::RoleStatus::Active && r.builtin)
    || permissions_grant(user.user.permissions.iter().map(String::as_str), "*");
```

菜单变更传播：

- `save_menu_put`：保存后若 `before.permission != menu.permission`，调用 `resync_menu_holders(&*catalog, &*users, &*inv, &menu.id)`（新增 `State(users)`/`State(inv)` 参数）。
- `save_menu`（新建按钮/菜单）：无需传播（尚无角色持有）。
- `delete_menu`：先 `let holders = catalog.roles_for_menu(id.clone()).await?;`，删除菜单后对每个角色调用 `resync_role_holders`。

`routes/mod.rs`：

- 新路由：`.route(Method::GET, "/admin/permission-tree")`（catalog）与 `.route("/admin/permission-tree", get(system::permission_tree))`（router）。
- 角色路由的 State 参数已由 `SystemState` 的 FromRef 提供；`SharedTenantScope` 在 Task 11 定义，若尚未就绪，本任务先引入 `SharedTenantScope` 类型别名并在 Task 11 填充实现（顺序可调整：先做 Task 11 的类型，再做本任务）。

清理旧接口：删除 `authz_guard::validate_role_permissions` 及其单测（已被 `validate_role_grants` 取代），并从 `lib.rs` 的 re-export 中移除；`crate::validate_role_permissions` 的其他引用一并删除。

`lib.rs` roles spec：
```rust
let roles = system_crud(
    "system.roles",
    "system.role.access",
    "system.role.update",
    "system.role.update",
    "system.role.delete",
)
.field(AdminFieldSpec::text("id").required().read_only())
.field(AdminFieldSpec::text("name").required())
.field(AdminFieldSpec::json("menu_ids"))
.field(AdminFieldSpec::text("remark"))
.field(AdminFieldSpec::text("status"))
.field(AdminFieldSpec::int("sort"))
.field(AdminFieldSpec::text("data_scope"))
.field(AdminFieldSpec::json("dept_ids"))
.field(AdminFieldSpec::bool("builtin").read_only());
let mut roles = roles;
roles.views = system_views(
    &["id", "name", "status", "data_scope", "sort", "remark"],
    &["name", "remark", "status", "sort", "data_scope", "dept_ids", "menu_ids"],
);
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p forge-module-system role_route_tests -- --nocapture`
Expected: PASS。

---

### Task 9: 内置超管/用户保护

**Files:**
- Modify: `crates/modules/forge-module-system/src/authz_guard.rs`
- Modify: `crates/modules/forge-module-system/src/routes/users.rs`
- Test: `crates/modules/forge-module-system/tests/user_guards.rs`（新建）

**Interfaces:**
- Consumes: Task 7 `super_admin_ids`
- Produces:
  - `pub fn is_builtin_user(id: &str) -> bool`
  - `pub fn would_remove_last_super_admin(supers: &[String], target: &str, remains_super: bool) -> bool`
  - users 路由错误码：`self_delete`、`builtin_user_protected`、`last_super_admin`

- [ ] **Step 1: 写失败测试**

```rust
use forge_kernel::core::AttrMap;
use forge_module_system::{is_builtin_user, validate_scope_escalation, would_remove_last_super_admin, DataScope};

#[test]
fn admin_user_is_builtin() {
    assert!(is_builtin_user("admin"));
    assert!(!is_builtin_user("alice"));
}

#[test]
fn last_super_admin_cannot_be_removed() {
    assert!(would_remove_last_super_admin(&["admin".into()], "admin", false));
    assert!(!would_remove_last_super_admin(&["admin".into()], "admin", true));
    assert!(!would_remove_last_super_admin(&["admin".into(), "ops".into()], "admin", false));
}

#[test]
fn scope_escalation_is_rejected() {
    let mut attrs = AttrMap::new();
    attrs.insert("data_scope", "dept");
    attrs.insert("dept_scope", "d1,d2");
    assert!(validate_scope_escalation(&["system.role.update".into()], &attrs, DataScope::Dept, &[]).is_ok());
    assert!(validate_scope_escalation(&["system.role.update".into()], &attrs, DataScope::All, &[]).is_err());
    assert!(validate_scope_escalation(&["system.role.update".into()], &attrs, DataScope::Custom, &["d1".into()]).is_ok());
    assert!(validate_scope_escalation(&["system.role.update".into()], &attrs, DataScope::Custom, &["d9".into()]).is_err());
    assert!(validate_scope_escalation(&["*".into()], &AttrMap::new(), DataScope::All, &[]).is_ok());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p forge-module-system --test user_guards -- --nocapture`
Expected: 编译失败。

- [ ] **Step 3: 实现**

`authz_guard.rs` 增加（`validate_scope_escalation` 已在 Task 8 落地，本任务只补下列函数与测试）：

```rust
pub fn is_builtin_user(id: &str) -> bool {
    id == "admin"
}

pub fn would_remove_last_super_admin(supers: &[String], target: &str, remains_super: bool) -> bool {
    if remains_super {
        return false;
    }
    let others = supers.iter().filter(|id| id.as_str() != target).count();
    others == 0
}
```

`authz_sync.rs` 增加：

```rust
pub async fn builtin_role_ids(catalog: &dyn CatalogStore) -> Result<std::collections::BTreeSet<String>, String> {
    Ok(catalog
        .list_roles()
        .await?
        .into_iter()
        .filter(|r| r.builtin)
        .map(|r| r.id)
        .collect())
}
```

并在 `lib.rs` 的 `pub use authz_guard::{...}` 中追加 `is_builtin_user`、`validate_scope_escalation`、`would_remove_last_super_admin`。

`routes/users.rs`：

- `delete_user` 开头（在拉到目标账号并完成 Task 11 的租户校验之后）：

```rust
if id == user.user.id {
    return Err(WebError::Forbidden("self_delete".into()));
}
if crate::is_builtin_user(&id) {
    return Err(WebError::Forbidden("builtin_user_protected".into()));
}
let supers = crate::authz_sync::super_admin_ids(&*catalog_state, &*users).await.map_err(WebError::Internal)?;
if crate::would_remove_last_super_admin(&supers, &id, false) {
    return Err(WebError::Forbidden("last_super_admin".into()));
}
```

（`delete_user` 需要新增 `State(catalog): State<SharedCatalog>`；`catalog` 已用于其它 handler。）

- `update_user`：

```rust
if crate::is_builtin_user(&id)
    && (input.status.is_some()
        || input.role_ids.is_some()
        || input.dept_id.is_some()
        || input.username != account.username)
{
    return Err(WebError::Forbidden("builtin_user_protected".into()));
}
let removes_super = if input.status.as_deref() == Some("disabled") {
    true
} else if let Some(role_ids) = &input.role_ids {
    let builtin = crate::authz_sync::builtin_role_ids(&*catalog).await.map_err(WebError::Internal)?;
    !role_ids.iter().any(|r| builtin.contains(r))
} else {
    false
};
if removes_super {
    let supers = crate::authz_sync::super_admin_ids(&*catalog, &*users).await.map_err(WebError::Internal)?;
    if crate::would_remove_last_super_admin(&supers, &id, false) {
        return Err(WebError::Forbidden("last_super_admin".into()));
    }
}
```

- 用户创建/更新权限与范围改走 Task 7：

```rust
let (permissions, scope) = crate::authz_sync::resolve_user_authz(&*catalog, &role_ids)
    .await
    .map_err(WebError::Internal)?;
// 在 users.save 之前写入同一份 account：
account.permissions = permissions;
account.attrs.insert(crate::SCOPE_ATTR, scope.data_scope.as_str());
if scope.dept_ids.is_empty() {
    account.attrs.remove(crate::SCOPE_DEPTS_ATTR);
} else {
    account.attrs.insert(crate::SCOPE_DEPTS_ATTR, scope.dept_ids.join(","));
}
```

更新路径保持“一次 `users.save`”：把 `resolve_user_authz` 结果写入 `account` 后保存；若角色、权限、范围或状态发生变化，递增 `perm_version` 并调用 `inv.revoke_user_sessions`。不要再先 `bump_perm_version` 再二次保存。

- 受保护 attrs：在 `authz_guard::PROTECTED_ATTR_KEYS` 增加 `SCOPE_ATTR` 与 `SCOPE_DEPTS_ATTR`（客户端不可写）。
- `update_user` 处理 `input.attrs` 的整表替换时，先暂存服务端维护的 `SCOPE_ATTR`/`SCOPE_DEPTS_ATTR`（以及 `dept_id`/`dept_scope`/`tenant`），重建 attrs 后写回；否则一次普通资料编辑会清空数据范围，把用户降级为 legacy owner 兜底。

- [ ] **Step 4: 运行测试确认通过**

Run: `cargo test -p forge-module-system --test user_guards -- --nocapture`
Expected: PASS。

---

### Task 10: API key 覆盖校验与模式校验

**Files:**
- Modify: `crates/modules/forge-module-system/src/routes/api_keys.rs:50-112`
- Test: `crates/modules/forge-module-system/tests/api_key_scope.rs`（新建，纯函数测试）

**Interfaces:**
- Consumes: Task 1 `permission_pattern_is_valid`、`permissions_grant`
- Produces: `issue_key` 返回 `403 api_key_scope_escalation`

- [ ] **Step 1: 写失败测试**

```rust
use forge_kernel::core::{permission_pattern_is_valid, permissions_grant};

#[test]
fn scopes_must_be_covered_by_issuer() {
    let issuer = vec!["system.*".to_string()];
    let target = vec!["system.user.access".to_string()];
    assert!(permissions_grant(issuer.iter().map(String::as_str), "system.user.access"));
    assert!(!permissions_grant(target.iter().map(String::as_str), "system.*"));
}

#[test]
fn pattern_validation() {
    assert!(permission_pattern_is_valid("system.*"));
    assert!(permission_pattern_is_valid("system.user.*"));
    assert!(permission_pattern_is_valid("system.user.access"));
    assert!(!permission_pattern_is_valid("system.*.access"));
}
```

- [ ] **Step 2: 运行测试确认失败/基线**

Run: `cargo test -p forge-module-system --test api_key_scope -- --nocapture`
Expected: PASS（内核函数来自 Task 1），但 `issue_key` 尚未使用覆盖校验；继续 Step 3。

- [ ] **Step 3: 实现**

在 `issue_key` 中，`let account = ...` 之后、scopes 校验之前：

```rust
let target_permissions = account.permissions.clone();
let issuer_permissions = user.user.permissions.clone();
if let Some(other) = input.actor.as_deref() {
    require_perm(&user, "system.apikey.manage")?;
    if !crate::actor_covers(
        issuer_permissions.iter().map(String::as_str),
        target_permissions.iter().map(String::as_str),
    ) {
        return Err(WebError::Forbidden("api_key_scope_escalation".into()));
    }
    let _ = other;
}
```

scopes 循环改为：

```rust
for scope in &scopes {
    if !forge_kernel::core::permission_pattern_is_valid(scope) {
        return Err(WebError::BadRequest(format!("invalid scope pattern: {scope}")));
    }
    if !permissions_grant(target_permissions.iter().map(String::as_str), scope) {
        return Err(WebError::Forbidden(format!("scope not held: {scope}")));
    }
    if !permissions_grant(issuer_permissions.iter().map(String::as_str), scope) {
        return Err(WebError::Forbidden("api_key_scope_escalation".into()));
    }
}
```

`inherit_permissions=true` 分支在 `input.actor` 为他人时已由上面的覆盖校验拦截；同时把原来的 `has_star` 改为基于目标账号（保留）。

- [ ] **Step 4: 运行测试**

Run: `cargo test -p forge-module-system --test api_key_scope -- --nocapture`
Expected: PASS。

---

### Task 11: 租户隔离（用户/部门）与平台管理员写保护

**Files:**
- Modify: `crates/modules/forge-module-system/src/catalog.rs`（`DeptRecord.tenant_id`）
- Modify: `crates/modules/forge-module-system/src/pg_catalog.rs`（dept SQL）、`catalog.rs` Memory
- Create: `crates/modules/forge-module-system/src/tenant.rs`
- Modify: `crates/modules/forge-module-system/src/routes/state.rs`（`tenant_scoped` + `SharedTenantScope`）
- Modify: `crates/modules/forge-module-system/src/routes/users.rs`、`routes/system.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`
- Test: `crates/modules/forge-module-system/tests/tenant_scope.rs`（新建）

**Interfaces:**
- Produces:
  - `SystemState.tenant_scope: SharedTenantScope`
  - `pub struct TenantScope { pub required: bool }`、`SharedTenantScope = Arc<TenantScope>`
  - `pub fn require_platform_admin(user: &CurrentUser, scope: &TenantScope) -> Result<(), WebError>`
  - `pub fn actor_tenant(user: &CurrentUser, scope: &TenantScope) -> Result<Option<String>, WebError>`
  - `pub fn tenant_visible(scope, actor_tenant, target_tenant) -> bool`

- [ ] **Step 1: 写失败测试**

```rust
use forge_module_system::tenant::{tenant_visible, TenantScope};

#[test]
fn off_mode_allows_everything() {
    let scope = TenantScope { required: false };
    assert!(tenant_visible(&scope, None, Some("a")));
}

#[test]
fn required_mode_isolates_tenants() {
    let scope = TenantScope { required: true };
    assert!(tenant_visible(&scope, Some("a"), Some("a")));
    assert!(!tenant_visible(&scope, Some("a"), Some("b")));
    assert!(!tenant_visible(&scope, Some("a"), None));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p forge-module-system --test tenant_scope -- --nocapture`
Expected: 编译失败。

- [ ] **Step 3: 实现**

`tenant.rs`：

```rust
use forge_auth::CurrentUser;use forge_kernel::core::permissions_grant;
use forge_web_axum::WebError;

#[derive(Debug, Clone, Copy)]
pub struct TenantScope {
    pub required: bool,
}

pub type SharedTenantScope = std::sync::Arc<TenantScope>;

pub fn actor_tenant(user: &CurrentUser, scope: &TenantScope) -> Result<Option<String>, WebError> {
    if !scope.required {
        return Ok(None);
    }
    user.user
        .attrs
        .get("tenant")
        .map(|t| Some(t.to_string()))
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))
}

pub fn tenant_visible(scope: &TenantScope, actor: Option<&str>, target: Option<&str>) -> bool {
    if !scope.required {
        return true;
    }
    match (actor, target) {
        (Some(a), Some(t)) => a == t,
        _ => false,
    }
}

pub fn require_platform_admin(user: &CurrentUser, scope: &TenantScope) -> Result<(), WebError> {
    if !scope.required {
        return Ok(());
    }
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        Ok(())
    } else {
        Err(WebError::Forbidden("platform_admin_required".into()))
    }
}
```

在 `lib.rs` 增加 `pub mod tenant;`，并 re-export `TenantScope`、`SharedTenantScope`。

`state.rs`：`SystemState` 增加 `pub tenant_scope: SharedTenantScope`；`from_ref_field!(tenant_scope, SharedTenantScope);`。

`route_mount.rs`：`RouteMountInput` 增加 `tenant_scoped: bool`，`build_system_state` 填 `tenant_scope: Arc::new(TenantScope { required: input.tenant_scoped })`；宿主构造处传入 `config.tenant_mode == TenantMode::Required`。

`DeptRecord` 增加 `#[serde(default)] pub tenant_id: Option<String>`；Memory `save_dept` 原样保存；PG dept SQL 增加列读写（SELECT/INSERT/UPDATE）。

`users.rs`：
- `list_users`：增加 `State(scope): State<SharedTenantScope>`。**先过滤后分页**，否则 `total` 与页码会跨租户失真：

```rust
let tenant = actor_tenant(&user, &scope)?;
let page = crate::paging::parse(&params, LIST_PAGE);
let (list, total) = if let Some(tenant) = tenant.as_deref() {
    let mut all: Vec<_> = users.list().await.map_err(WebError::from)?
        .into_iter()
        .filter(|u| u.attrs.get("tenant").map(String::as_str) == Some(tenant))
        .collect();
    all.sort_by(|a, b| a.username.cmp(&b.username));
    let total = all.len() as u64;
    let list = all.into_iter().skip(page.start as usize).take(page.limit as usize).collect();
    (list, total)
} else {
    users.list_page(page.q.clone(), page.start, page.limit).await.map_err(WebError::from)?
};
```

- `create_user`：增加 `State(scope)`；required 时：

```rust
let tenant = actor_tenant(&user, &scope)?;
if let Some(t) = &tenant {
    attrs.insert("tenant", t.as_str());
}
```

  若客户端 `attrs` 携带不同 `tenant`，在 `reject_protected_attrs` 之前返回 `403 tenant_mismatch`。
- `update_user` / `delete_user`：增加 `State(scope)`；取目标账号后先做租户校验（跨租户直接 404，避免泄露目标存在性），再做内置/超管校验：

```rust
let tenant = actor_tenant(&user, &scope)?;
if !tenant_visible(&scope, tenant.as_deref(), account.attrs.get("tenant").map(String::as_str)) {
    return Err(WebError::NotFound);
}
```

`system.rs`（depts）：
- `list_depts`：加 `State(scope)`；`let tenant = actor_tenant(&user, &scope)?;` 后过滤 `d.tenant_id.as_deref() == tenant.as_deref()`（off 模式 `tenant` 为 None，全部可见）。
- `save_dept`：required 时 `dept.tenant_id = tenant.clone()`；若目标 id 已存在且 `existing.tenant_id != tenant` → `NotFound`。
- `delete_dept`：同样先取部门并校验租户；删除前 `let affected = catalog.remove_dept_from_roles(id.clone()).await?;`，删除后对每个 `role_id` 调用 `resync_role_holders(...)`；再执行既有 `refresh_dept_scopes`。
- 角色/菜单写 handler 开头调用 `require_platform_admin`（Task 8 已引用）。`menu_save` / `menu_put` / `menu_delete` / `menu_reorder` 四个 handler 都需要新增 `State(scope)` 并加该守卫。
- 用户更新/删除的租户校验必须排在 `builtin_user_protected` 之前（跨租户直接 404，避免泄露目标存在）。
- 性能：`super_admin_ids` 改为一次 `list_user_extras()` 构建 role→users，不再逐用户 `get_user_extra`；users 路由在目标当前不是超管时跳过“最后超管”检查。
- 口径：最后超管按**部署级**（跨租户）计算（R12），不按租户；在文档中写明。

- [ ] **Step 4: 运行测试**

Run: `cargo test -p forge-module-system --test tenant_scope -- --nocapture`
Expected: PASS；再跑 `cargo test -p forge-module-system` 修复构造点。

---

### Task 12: 种子与迁移 Seeder

**Files:**
- Modify: `apps/forge-admin/server/src/seed.rs`
- Modify: `apps/forge-admin/server/src/database/seeders/menus.rs`（version 11）
- Modify: `apps/forge-admin/server/src/database/seeders/admin.rs`（version 2、checksum）
- Create: `apps/forge-admin/server/src/database/seeders/rbac_v2.rs`
- Modify: `apps/forge-admin/server/src/database/seeders/mod.rs`

**Interfaces:**
- Consumes: Task 6 `migrate_rbac_v2`
- Produces: 幂等种子 + 一次性迁移

- [ ] **Step 1: 更新种子**

`seed.rs` 顶部补 `use forge_module_system::{DataScope, RoleStatus};` 与 `now_unix`：

```rust
fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
```

`role-admin`：

```rust
RoleRecord {
    id: role_id.clone(),
    name: "Administrator".into(),
    menu_ids: Vec::new(),
    remark: Some("seed".into()),
    data_scope: DataScope::All,
    dept_ids: Vec::new(),
    status: RoleStatus::Active,
    sort: 0,
    builtin: true,
    created_at: now_unix(),
    updated_at: now_unix(),
}
```

`admin` 用户 attrs：

```rust
let attrs = forge_kernel::core::AttrMap::new()
    .set(forge_module_system::dept_scope::DEPT_ATTR, "root")
    .set(forge_module_system::dept_scope::DEPT_SCOPE_ATTR, "root")
    .set("tenant", "default")
    .set(forge_module_system::SCOPE_ATTR, "all");
```

`root` 部门 `tenant_id: Some("default".into())`；tenant B 样例创建 `root-tenant-b`：

```rust
if catalog.get_dept("root-tenant-b".into()).await?.is_none() {
    catalog
        .save_dept(DeptRecord {
            id: "root-tenant-b".into(),
            parent_id: None,
            name: "Tenant B".into(),
            sort: 0,
            status: "active".into(),
            tenant_id: Some("tenant-b".into()),
        })
        .await?;
}
```

用户 extra 的 `dept_id: Some("root-tenant-b".into())`；tenant B 用户 attrs 同时补：

```rust
.set(forge_module_system::SCOPE_ATTR, "all")
```

存量修复（`AdminSeeder` 版本升到 2 后重跑时执行，全部幂等）：

```rust
// root 部门补租户
if let Some(mut root) = catalog.get_dept("root".into()).await? {
    if root.tenant_id.is_none() {
        root.tenant_id = Some("default".into());
        catalog.save_dept(root).await?;
    }
}
// admin 用户补 scope/tenant attrs（不覆盖其它 attrs）
if let Some(mut admin) = users.find_by_id("admin").await.map_err(|e| e.to_string())? {
    admin.attrs.insert(forge_module_system::SCOPE_ATTR, "all");
    admin.attrs.insert("tenant", "default");
    users.save(admin).await.map_err(|e| e.to_string())?;
}
// 既有 tenant_b_admin 指向本租户部门
if let Some(mut extra) = catalog.get_user_extra("tenant_b_admin".into()).await? {
    if extra.dept_id.as_deref() == Some("root") {
        extra.dept_id = Some("root-tenant-b".into());
        catalog.set_user_extra("tenant_b_admin".into(), extra).await?;
    }
}
```

- [ ] **Step 2: 新 Seeder**

`rbac_v2.rs`：

```rust
pub struct RbacV2Seeder {
    pub catalog: SharedCatalog,
}

impl Seeder for RbacV2Seeder {
    fn id(&self) -> &'static str { "forge.module.system.rbac_v2" }
    fn version(&self) -> u64 { 1 }
    fn order(&self) -> i32 { 15 }
    fn checksum(&self) -> &str { "v1-role-menu-nodes-datascope" }
    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            let out = self.catalog.migrate_rbac_v2().await.map_err(|e| SeedError::RunFailed {
                id: self.id().into(),
                message: e,
            })?;
            Ok(forge_seed::report(
                out.roles_migrated + u64::from(out.permissions_column_dropped),
                0,
            ))
        })
    }
}
```

在 `mod.rs` 注册并构造；`MenusSeeder.version() -> 11`、checksum `v11-rbac-buttons`。

用户回填接线：`wiring/seeds.rs` 的 `SeedRunInput` 增加 `invalidation: SharedInvalidation`，`run()` 在种子执行结束后调用一次：

```rust
forge_module_system::authz_sync::resync_all_users(
    catalog.as_ref(),
    users.as_ref(),
    invalidation.as_ref(),
)
.await
.map_err(|e| format!("rbac user backfill: {e}"))?;
```

该函数只在结果变化时写库（首次升级撤销一次会话），每次启动重复执行是幂等的。宿主构造 `SeedRunInput` 时传入现有 `SharedInvalidation`。

- [ ] **Step 3: 编译与种子测试**

Run: `cargo test -p forge-admin-server seed -- --nocapture`
Expected: PASS（若测试需要 DB，至少 `cargo build -p forge-admin-server` 通过）。

---

### Task 13: 按钮种子 helper + 系统模块按钮 + 覆盖测试

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/menu_seed.rs`（helper）
- Modify: `crates/modules/forge-module-system/src/lib.rs`（按钮种子 + 删除 scope 码）
- Modify: `crates/modules/forge-module-system/tests/menu_coverage.rs`
- Modify: `crates/modules/forge-module-orders/src/lib.rs`（删除 scope 码）

**Interfaces:**
- Produces:
  - `pub fn button_seed(...) -> MenuSeed`
  - `pub fn system_permission_codes() -> Vec<&'static str>`（把既有私有函数改为公开）
- 删除 `system.user.scope.*`（业务模块与 `orders.scope.*` 归 Task 13B）

- [ ] **Step 1: 写覆盖测试**

先修正会被按钮打碎的既有断言：`every_leaf_menu_has_component_key` 的过滤条件从 `menu_type != "dir"` 改为 `matches!(m.menu_type.as_str(), "menu" | "link")`（按钮没有组件键）。

在 `tests/menu_coverage.rs` 增加：

```rust
use forge_module_system::{system_menu_seeds, system_permission_codes};
use std::collections::BTreeSet;

#[test]
fn every_published_code_has_a_node() {
    let codes: BTreeSet<&str> = system_permission_codes().into_iter().filter(|c| *c != "*").collect();
    let nodes: BTreeSet<&str> = system_menu_seeds()
        .iter()
        .filter_map(|m| m.permission.as_deref())
        .collect();
    let missing: Vec<&&str> = codes.difference(&nodes).collect();
    assert!(missing.is_empty(), "permission codes without menu/button node: {missing:?}");
}

#[test]
fn no_scope_permission_codes_remain() {
    for code in system_permission_codes() {
        assert!(!code.ends_with(".scope.all") && !code.ends_with(".scope.dept"), "{code}");
    }
}

#[test]
fn directory_nodes_carry_no_permission() {
    for seed in system_menu_seeds() {
        if seed.menu_type == "dir" {
            assert!(seed.permission.is_none(), "dir {} carries permission", seed.id);
        }
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test -p forge-module-system --test menu_coverage -- --nocapture`
Expected: FAIL（缺节点/仍有 scope 码）。

- [ ] **Step 3: 实现 helper 与系统按钮**

先把 `fn system_permission_codes()` 改为 `pub fn system_permission_codes()`。

在 `forge-admin-runtime/src/lib.rs` 的 `pub use menu_seed::{i18n_map, MenuSeed, SharedAudit};` 追加 `button_seed`；系统模块 `use forge_admin_runtime::button_seed;`。

`menu_seed.rs`：

```rust
pub fn button_seed(
    parent_id: impl Into<String>,
    permission: impl Into<String>,
    title_zh: impl Into<String>,
    title_en: impl Into<String>,
    sort: i32,
    owner_id: impl Into<String>,
) -> MenuSeed {
    let parent_id = parent_id.into();
    let permission = permission.into();
    let title_zh = title_zh.into();
    MenuSeed {
        id: format!("button:{permission}"),
        parent_id: Some(parent_id),
        title: title_zh.clone(),
        title_i18n: i18n_map(title_zh, title_en.into()),
        menu_type: "button".into(),
        permission: Some(permission),
        sort,
        owner_id: owner_id.into(),
        visible: false,
        keep_alive: false,
        ..MenuSeed::default()
    }
}
```

`lib.rs`：删除 `system.user.scope.dept` / `system.user.scope.all`；把 `system` 与 `monitor` 两个 `dir` 种子上的 `permission` 置为 `None`（目录不携带权限码，页面码由叶子菜单承载）；把按钮种子集中声明并在 `default_menu_seeds()` 末尾追加：

```rust
const SYSTEM_BUTTONS: &[(&str, &str, &str, &str, i32)] = &[
    ("system.users", "system.user.create", "新增用户", "Create user", 1),
    ("system.users", "system.user.update", "编辑用户", "Update user", 2),
    ("system.users", "system.user.delete", "删除用户", "Delete user", 3),
    ("system.roles", "system.role.update", "保存角色", "Save role", 1),
    ("system.roles", "system.role.delete", "删除角色", "Delete role", 2),
    ("system.menus", "system.menu.update", "保存菜单", "Save menu", 1),
    ("system.menus", "system.menu.delete", "删除菜单", "Delete menu", 2),
    ("system.depts", "system.dept.update", "保存部门", "Save department", 1),
    ("system.depts", "system.dept.delete", "删除部门", "Delete department", 2),
    ("system.dicts", "system.dict.update", "保存字典", "Save dictionary", 1),
    ("system.dicts", "system.dict.delete", "删除字典", "Delete dictionary", 2),
    ("system.params", "system.param.update", "保存参数", "Save parameter", 1),
    ("system.params", "system.param.delete", "删除参数", "Delete parameter", 2),
    ("monitor.sessions", "system.session.kick", "强制下线", "Kick session", 1),
    ("capabilities", "system.apikey.manage", "管理 API 密钥", "Manage API keys", 1),
    ("capabilities", "admin.saved_views.share", "共享列表视图", "Share saved views", 2),
];

fn system_button_seeds() -> Vec<MenuSeed> {
    SYSTEM_BUTTONS
        .iter()
        .map(|(parent, code, zh, en, sort)| button_seed(*parent, *code, *zh, *en, *sort, MODULE_ID))
        .collect()
}
```

在 `default_menu_seeds()` 的 `vec![...]` 末尾（`profile` 之后）追加隐藏分组：

```rust
MenuSeed {
    id: "capabilities".into(),
    parent_id: None,
    title: "全局能力".into(),
    title_i18n: i18n_map("全局能力", "Global capabilities"),
    permission: None,
    menu_type: "dir".into(),
    sort: 99,
    enabled: true,
    visible: false,
    owner_id: MODULE_ID.into(),
    ..MenuSeed::default()
},
```

并在返回前：

```rust
let mut menus = vec![ /* 既有 dirs/menus/profile */ ];
menus.extend(system_button_seeds());
menus
```

`orders`：删除 scope 码与 `.scope(...)` 声明由 Task 13B 负责，本任务不修改。

- [ ] **Step 4: 运行测试**

Run: `cargo test -p forge-module-system --test menu_coverage -- --nocapture`
Expected: PASS。

---

### Task 13B: 清理 scope 语义与业务 audience 码

审查发现 `*.scope.*` 并非只有通用数据范围：CRM/Orders/AI 的 `AdminResourceSpec.scopes` 元数据、Messaging 的广播受众授权都在使用。必须分类处理，不能一刀切删除。

**Files:**
- Modify: `crates/modules/forge-module-orders/src/lib.rs`（删除 `.scope(...)` 与权限码，更新测试）
- Modify: `crates/modules/forge-module-crm/src/lib.rs`（同上；`crm_quality` 改用 attrs）
- Modify: `crates/modules/forge-module-ai/src/catalog.rs`（删除 `.scope(...)`）、`tests/module.rs`（删除 scopes 断言）
- Modify: `crates/modules/forge-module-messaging/{src/lib.rs,src/routes.rs,tests/campaign_flow.rs}`（受众码改名）

- [ ] **Step 1: 删除 AdminRuntime scope 元数据**

- orders：删除 `resource_definitions()` 中的 `.scope("dept", "orders.scope.dept").scope("all", "orders.scope.all")`；`permission_codes()` 删除两码；删除断言 `spec.scopes` 的测试段（约 341-348 行）。
- crm：删除 `crud_resource` 中的 `.scope(...)` 与 `permission_codes()` 中的 `{r}.scope.all|dept`；`crm_quality.rs` 中 `AdminPrincipal::new("admin", ["customers.access","customers.scope.all"])` 改为：

```rust
let mut attrs = AttrMap::new();
attrs.insert("data_scope", "all");
let principal = AdminPrincipal::new("admin", ["customers.access"]).with_attrs(attrs);
```

- ai：删除 `crud_resource` 的 `.scope("all", ...)` 以及 `ai_prompt` / `ai_invocation` / `ai_usage` 的 `.scope(...)`；`tests/module.rs` 删除 `connection.scopes` 断言。

- [ ] **Step 2: Messaging 受众码改名**

读者门禁是业务能力，不是数据范围：

- `messaging.campaign.scope.all` → `messaging.campaign.audience_all`
- `messaging.campaign.scope.dept` → `messaging.campaign.audience_dept`

更新 `permission_codes()`、`routes.rs::require_audience_scope`（含错误文案）、`tests/campaign_flow.rs` 中的用户权限。在 `contributed_menu_seeds()` 的 `ops.messaging.campaigns` 下补两个按钮（`button_seed`），并移除 `ops.messaging` dir 上的 `permission`。

- [ ] **Step 3: 全仓核对**

Run: `grep -rn "\.scope\.\(all\|dept\)" crates/modules --include="*.rs"`
Expected: 产品模块中无命中（`forge-contracts` 的 ScopeSpec 契约与测试样本可保留）。

核查每个可 dept/self 范围的业务资源在 `AdminResourceSpec` 中声明了 `dept_id` 与 `owner_id`：政策在字段未声明时返回 `None`（deny-all）。缺失的资源要么补声明，要么明确不接受这两种范围。

---

### Task 14: 各业务模块按钮种子 + 全仓覆盖

**Files:**
- Modify: 各模块 `src/lib.rs` 的 `contributed_menu_seeds()` 与 `permission_codes()`（删除 scope 码）
- Modify: `apps/forge-admin/server/src/wiring/menu_seeds_fixture.rs`（若需要聚合按钮）
- Test: 新建 `apps/forge-admin/server/tests/rbac_menu_coverage.rs`（跨模块覆盖）

**Interfaces:**
- Consumes: Task 13 `button_seed`

- [ ] **Step 1: 补齐模块公开访问器**

当前只有 `ai` 暴露了 `contributed_permission_codes`。为每个模块补：

```rust
pub fn contributed_permission_codes() -> Vec<String> {
    permission_codes().into_iter().map(str::to_string).collect()
}
```

- `assistant`：`pub fn contributed_permission_codes() -> Vec<String> { menus::permission_codes(true) }`（`menus::permission_codes` 改为 `pub(crate)`）。
- `orders`、`crm`、`member`、`mall`、`distribution`、`affiliate`、`case-analysis`、`task`、`storage`、`messaging`、`integrations`：包装既有私有 `permission_codes()`。
- 已导出同名函数的模块（`ai`）保持不变。

- [ ] **Step 2: 写失败测试**

```rust
// apps/forge-admin/server/tests/rbac_menu_coverage.rs
// 可选模块由 Cargo feature 裁剪；覆盖测试必须显式全开。
#![cfg(all(
    feature = "member",
    feature = "module-mall",
    feature = "module-distribution",
    feature = "module-affiliate",
    feature = "module-case-analysis",
    feature = "module-assistant",
    feature = "module-ai"
))]
use forge_admin_runtime::MenuSeed;
use std::collections::BTreeSet;

fn all_codes() -> Vec<String> {
    let mut v = Vec::new();
    v.extend(forge_module_orders::contributed_permission_codes());
    v.extend(forge_module_crm::contributed_permission_codes());
    v.extend(forge_module_member::contributed_permission_codes());
    v.extend(forge_module_mall::contributed_permission_codes());
    v.extend(forge_module_distribution::contributed_permission_codes());
    v.extend(forge_module_affiliate::contributed_permission_codes());
    v.extend(forge_module_case_analysis::contributed_permission_codes());
    v.extend(forge_module_ai::contributed_permission_codes());
    v.extend(forge_module_assistant::contributed_permission_codes());
    v.extend(forge_module_task::contributed_permission_codes());
    v.extend(forge_module_storage::contributed_permission_codes());
    v.extend(forge_module_messaging::contributed_permission_codes());
    v.extend(forge_module_integrations::contributed_permission_codes());
    v.into_iter().map(str::to_string).collect()
}

fn all_seeds() -> Vec<MenuSeed> {
    let mut v = Vec::new();
    v.extend(forge_module_orders::contributed_menu_seeds());
    v.extend(forge_module_crm::contributed_menu_seeds());
    v.extend(forge_module_member::contributed_menu_seeds());
    v.extend(forge_module_mall::contributed_menu_seeds());
    v.extend(forge_module_distribution::contributed_menu_seeds());
    v.extend(forge_module_affiliate::contributed_menu_seeds());
    v.extend(forge_module_case_analysis::contributed_menu_seeds());
    v.extend(forge_module_ai::contributed_menu_seeds());
    v.extend(forge_module_assistant::contributed_menu_seeds(true));
    v.extend(forge_module_task::contributed_menu_seeds());
    v.extend(forge_module_storage::contributed_menu_seeds());
    v.extend(forge_module_messaging::contributed_menu_seeds());
    v.extend(forge_module_integrations::contributed_menu_seeds());
    v
}

#[test]
fn every_business_permission_has_a_node() {
    let codes: BTreeSet<String> = all_codes().into_iter().filter(|c| c != "*").collect();
    let nodes: BTreeSet<String> = all_seeds()
        .iter()
        .filter(|m| m.menu_type != "dir")
        .filter_map(|m| m.permission.clone())
        .collect();
    let missing: Vec<&String> = codes.difference(&nodes).collect();
    assert!(missing.is_empty(), "missing nodes: {missing:?}");
}

#[test]
fn business_directories_carry_no_permission() {
    for seed in all_seeds() {
        if seed.menu_type == "dir" {
            assert!(seed.permission.is_none(), "dir {} carries permission", seed.id);
        }
    }
}
```

- [ ] **Step 3: 运行确认失败**

Run: `cargo test -p forge-admin-server --all-features --test rbac_menu_coverage -- --nocapture`
Expected: FAIL，输出缺失的权限码清单；该清单即 Step 4 的待补按钮集合。

- [ ] **Step 4: 为每个模块补按钮**

以 orders 为例（其余模块同构）：

```rust
pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    let owner = MODULE_ID;
    vec![
        MenuSeed { id: "biz.orders".into(), parent_id: Some("business".into()), title: "订单".into(), title_i18n: i18n_map("订单", "Orders"), path: Some("/biz/orders".into()), component_key: Some("biz.orders".into()), permission: Some("orders.access".into()), menu_type: "menu".into(), sort: 10, owner_id: owner.into(), icon: Some("ri:shopping-cart-line".into()), ..MenuSeed::default() },
        button_seed("biz.orders", "orders.create", "新建订单", "Create order", 1, owner),
        button_seed("biz.orders", "orders.update", "编辑订单", "Update order", 2, owner),
        button_seed("biz.orders", "orders.delete", "删除订单", "Delete order", 3, owner),
        button_seed("biz.orders", "orders.mark_paid", "标记已支付", "Mark paid", 4, owner),
        button_seed("biz.orders", "orders.cancel", "取消订单", "Cancel order", 5, owner),
    ]
}
```

依次为 CRM（customers/contacts/opportunities/activities/products 的 create/update/delete + 自定义动作）、member、mall、distribution、affiliate、case-analysis、ai（connection/model/route/rate_limit/budget/prompt 的 read/write/publish）、assistant（chat/share/kb）、task（enqueue/run/schedule）、storage（upload/delete/manage）、messaging（inbox/campaign/delivery 的 read/send/manage）、integrations（access/update/test/payment 等）补齐；删除所有 `*.scope.*` 码；任何 `dir` 种子上若带 `permission` 一并移除（改到叶子/按钮）。每个模块的 `contributed_menu_seeds` 保持原页面菜单不变，仅追加按钮。

- [ ] **Step 5: 运行测试**

Run: `cargo test -p forge-admin-server --all-features --test rbac_menu_coverage -- --nocapture`
Expected: PASS。

---

### Task 15: 前端角色编辑器/菜单按钮/超管保护/通配

**Files:**
- Modify: `apps/forge-admin/web/src/admin/resources/derive.ts`（EditorType）
- Modify: `apps/forge-admin/web/src/admin/resources/overrides.ts:140-160`
- Modify: `apps/forge-admin/web/src/pages/crud-page.tsx`（新增 `PermissionTreeField`、`DataScopeField`；删除 `PermissionCodesField`/`MenuTreeField`；新增 `isRowReadOnly` 支持）
- Modify: `apps/forge-admin/web/src/pages/roles.tsx`（内置角色只读）
- Modify: `apps/forge-admin/web/src/admin/shell/dialogs.ts`、`admin/shell/resources.ts`（编辑器类型更名）
- Modify: `apps/forge-admin/web/src/admin/shell/resources.ts`（`hasPermission` 通配）
- Modify: `apps/forge-admin/web/src/pages/menus/MenuFormDrawer.tsx`（button 类型）
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/{zh-CN,en-US}.ts`
- Test: `apps/forge-admin/web/src/pages/crud/__tests__/permission-tree.test.tsx`（新建）

**Interfaces:**
- Consumes: `GET /admin/permission-tree`
- Produces:
  - `crudResources["system.roles"]` 表单为 v2 字段
  - `hasPermission` 支持 `p.*`

- [ ] **Step 1: 写失败测试**

新建 vitest：

```tsx
import { describe, expect, it } from "vitest";
import { hasPermission } from "@/admin/shell/resources";
import { buildRoleTree } from "@/pages/crud/role-tree";

describe("hasPermission", () => {
  it("supports prefix wildcards", () => {
    expect(hasPermission(["system.*"], "system.user", "access")).toBe(true);
    expect(hasPermission(["*"], "orders", "delete")).toBe(true);
    expect(hasPermission(["system.user.*"], "system.user", "access")).toBe(true);
    expect(hasPermission(["system.*"], "sysuser", "access")).toBe(false);
  });
});

describe("buildRoleTree", () => {
  it("keeps buttons as checkable leaves and dirs as parents", () => {
    const rows = [
      { id: "orders", parent_id: null, menu_type: "menu", title: "Orders", permission: "orders.access", sort: 1 },
      { id: "button:orders.create", parent_id: "orders", menu_type: "button", title: "Create", permission: "orders.create", sort: 2 },
    ];
    const tree = buildRoleTree(rows as never, "zh-CN");
    expect(tree[0].key).toBe("orders");
    expect(tree[0].children?.[0].key).toBe("button:orders.create");
    expect(tree[0].children?.[0].title).toContain("orders.create");
  });
});
```

- [ ] **Step 2: 运行确认失败**

Run: `pnpm --filter forge-admin-web test -- permission-tree`
Expected: FAIL（函数不存在）。

- [ ] **Step 3: 实现**

`derive.ts`：`EditorType` 增加 `"permissionTree" | "dataScope"`；`EDITOR_TYPES` 同步；删除 `"permissionCodes" | "menuTree"`。

`admin-api.ts`：

```ts
permissionTree: () => client.get<{ data: MenuNode[] }>("/admin/permission-tree"),
```

`resources.ts`：

```ts
export function hasPermission(
  permissions: readonly string[] | null | undefined,
  prefix: string,
  action: string,
): boolean {
  const required = `${prefix}.${action}`;
  return (permissions ?? []).some((pattern) => {
    if (pattern === "*" || pattern === required) return true;
    if (!pattern.endsWith(".*")) return false;
    const head = pattern.slice(0, -2);
    return required.startsWith(`${head}.`);
  });
}
```

清理权限标签：`admin/shell/permissions.ts` 删除 `SCOPE_LABEL_KEYS`、`kind: "scope"` 分支与 `PermissionKind` 的 `scope`（scope 权限码已不存在），保留 action/field/wildcard 兜底。

新建 `apps/forge-admin/web/src/pages/crud/role-tree.tsx`：
```ts
import type { TreeDataNode } from "antd";

export type RoleNode = {
  id: string;
  parent_id: string | null;
  menu_type: string;
  title: string;
  title_i18n?: Record<string, string>;
  permission?: string | null;
  sort?: number;
  enabled?: boolean;
};

export function buildRoleTree(rows: RoleNode[], locale: "zh-CN" | "en-US"): TreeDataNode[] {
  const byParent = new Map<string | null, RoleNode[]>();
  for (const row of rows) {
    const key = row.parent_id ?? null;
    byParent.set(key, [...(byParent.get(key) ?? []), row]);
  }
  const build = (parent: string | null): TreeDataNode[] =>
    (byParent.get(parent) ?? [])
      .slice()
      .sort((a, b) => (a.sort ?? 0) - (b.sort ?? 0) || a.id.localeCompare(b.id))
      .map((row) => ({
        key: row.id,
        title: row.menu_type === "button" ? (
          <span className="fa-perm-label">
            <span>{row.title_i18n?.[locale] ?? row.title}</span>
            <code>{row.permission}</code>
          </span>
        ) : (
          row.title_i18n?.[locale] ?? row.title
        ),
        children: build(row.id),
      }));
  return build(null);
}
```

`crud-page.tsx` 删除 `PermissionCodesField` / `MenuTreeField`，新增：

```tsx
function PermissionTreeField({ value, onChange }: { value?: string[]; onChange?: (v: string[]) => void }) {
  const { i18n } = useTranslation();
  const locale = i18n.language === "en-US" ? "en-US" : "zh-CN";
  const { data: rows = [] } = useQuery({
    queryKey: ["admin", "permission-tree"],
    queryFn: async () => (await client.get<{ data: MenuNode[] }>("/admin/permission-tree")).data ?? [],
  });
  const treeData = useMemo(
    () => buildRoleTree(rows as unknown as RoleNode[], locale),
    [rows, locale],
  );
  return (
    <div className="fa-tree-box">
      <Tree checkable defaultExpandAll selectable={false} treeData={treeData}
        checkedKeys={value ?? []}
        onCheck={(checked) => onChange?.((Array.isArray(checked) ? checked : checked.checked).map(String))} />
    </div>
  );
}
```

并在 `crud-page.tsx` 顶部新增：

```ts
import { buildRoleTree, type RoleNode } from "./crud/role-tree";
```

同时更新编辑器判定：
- `admin/shell/dialogs.ts`：`menuTree`/`permissionCodes` → `permissionTree`。
- `admin/shell/resources.ts`：`isFilterableColumn` 中同样替换为 `permissionTree`。

function DataScopeField({ value, onChange }: { value?: string; onChange?: (v: string) => void }) {
  const { t } = useTranslation();
  const form = Form.useFormInstance();
  const current = (Form.useWatch("data_scope", form) as string | undefined) ?? value ?? "self";
  const { data: depts = [] } = useQuery({
    queryKey: ["admin", "depts", "form"],
    queryFn: async () => (await client.get<{ data: Array<{ id: string; parent_id: string | null; name: string; sort: number }> }>("/admin/depts?_limit=500")).data ?? [],
  });
  const options = (["all", "dept_and_sub", "dept", "custom", "self"] as const).map((v) => ({
    value: v,
    label: t(`roles.dataScope.${v}`),
  }));
  const deptTree = useMemo(() => buildDeptTree(depts), [depts]);
  return (
    <Space direction="vertical" style={{ width: "100%" }}>
      <Select value={current} options={options} onChange={onChange} style={{ width: "100%" }} />
      {current === "custom" && (
        <Form.Item
          name="dept_ids"
          noStyle
          getValueProps={(ids?: string[]) => ({ value: (ids ?? []).map((value) => ({ value })) })}
          normalize={(value?: Array<{ value: string }>) => (value ?? []).map((item) => item.value)}
        >
          <TreeSelect
            treeData={deptTree}
            treeCheckable
            treeCheckStrictly
            labelInValue
            showCheckedStrategy={TreeSelect.SHOW_ALL}
            treeDefaultExpandAll
            placeholder={t("roles.scopeDepts")}
            style={{ width: "100%" }}
          />
        </Form.Item>
      )}
    </Space>
  );
}

function buildDeptTree(rows: Array<{ id: string; parent_id: string | null; name: string; sort: number }>): TreeDataNode[] {
  const byParent = new Map<string | null, typeof rows>();
  for (const row of rows) {
    byParent.set(row.parent_id, [...(byParent.get(row.parent_id) ?? []), row]);
  }
  const build = (parent: string | null): TreeDataNode[] =>
    (byParent.get(parent) ?? [])
      .slice()
      .sort((a, b) => a.sort - b.sort || a.name.localeCompare(b.name))
      .map((row) => ({ key: row.id, value: row.id, title: row.name, children: build(row.id) }));
  return build(null);
}
```

`crud-page.tsx` 的 antd 导入补 `TreeSelect`；`Form.useFormInstance`/`Form.useWatch` 为 Ant Design v5 的 `Form` 静态方法。

`EditorField` 的 switch 增加 `permissionTree` / `dataScope` 分支。

`overrides.ts` roles：

```ts
"system.roles": {
  titleKey: "roles.title",
  untranslated: TECH_FIELDS,
  fields: {
    id: { hideInForm: true },
    name: { labelKey: "roles.name" },
    remark: { labelKey: "roles.remark" },
    status: {
      labelKey: "roles.status",
      format: "status",
      editor: { type: "select", options: [
        { labelKey: "roles.statusActive", value: "active" },
        { labelKey: "roles.statusDisabled", value: "disabled" },
      ]},
    },
    sort: { labelKey: "roles.sort", editor: { type: "number", min: 0 } },
    data_scope: { labelKey: "roles.dataScope", editor: { type: "dataScope" } },
    dept_ids: { labelKey: "roles.scopeDepts", hideInTable: true, hideInForm: true },
    menu_ids: { labelKey: "roles.grants", format: "number", display: (row) => `${asArray(row.menu_ids).length}`, editor: { type: "permissionTree" } },
    builtin: { labelKey: "roles.builtin", hideInForm: true, format: "boolean" },
  },
},
```

菜单表单：类型选项增加 `button`；当 `menu_type === "button"` 时隐藏 `path/component_key/redirect/link_url/icon/iframe/keep_alive/visible`，显示 `permission` 必填。

内置角色只读：

```tsx
// CrudPageProps
isRowReadOnly?: (row: Row) => boolean;

// roles.tsx
export function RolesPage() {
  return (
    <CrudDrawerPage
      resource={rolesResource}
      formWidth={DIALOG_WIDTHS.formDrawerWide}
      isRowReadOnly={(row) => row.builtin === true}
    />
  );
}
```

`crud-page.tsx` 中取 `const readOnly = isRowReadOnly?.(drawer.row ?? {}) ?? false;`，给抽屉 `<Form ... disabled={readOnly}>`（Ant Design Form 的 `disabled` 属性）。

用户页：`allowDelete = allowDelete && row.username !== "admin" && row.id !== identity?.id`；`allowEdit` 对 admin 行禁用（按钮禁用即可，最终由服务端 `builtin_user_protected` 兜底）。

i18n 增加：`roles.status`、`roles.statusActive`、`roles.statusDisabled`、`roles.sort`、`roles.dataScope`、`roles.dataScope.all|dept_and_sub|dept|custom|self`、`roles.scopeDepts`、`roles.grants`、`roles.builtin`。

- [ ] **Step 4: 生成 schema 并跑测试**

Run:
```powershell
cargo run -p forge-admin-server --bin export-admin-schema --features module-ai -- apps/forge-admin/web/src/spec/admin-schema.json
pnpm --filter forge-admin-web generate:admin-spec
node scripts/check-admin-frontends.mjs
pnpm --filter forge-admin-web test
```
Expected: 全 PASS。

---

### Task 16: 文档与最终验证

**Files:**
- Create: `docs/ADR/028-rbac-role-model.md`
- Modify: `docs/USER-GUIDE.md`、`docs/PLATFORM-CONTRACTS.md`、`docs/STANDARDS.md`、`docs/MODULE-AUTHORING.md`

- [ ] **Step 1: 写 ADR-028**

按 spec 的“决策记录”逐条写入，含：菜单/按钮事实源、角色级数据范围、内置超管、前缀通配、租户口径、迁移策略与回滚。

- [ ] **Step 2: 更新操作文档**

- `USER-GUIDE`：新增“角色与数据范围”“按钮权限”“租户管理员能力边界”。
- `PLATFORM-CONTRACTS`：授权事实源为菜单/按钮节点；`data_scope` attrs 语义。
- `STANDARDS`：模块必须为每个权限码声明菜单/按钮节点；覆盖测试要求。
- `MODULE-AUTHORING`：`button_seed` 用法示例。

- [ ] **Step 3: 全量验证**

```powershell
cargo fmt --all -- --check
cargo test -p forge-kernel -p forge-auth -p forge-admin-runtime -p forge-module-system
cargo test -p forge-admin-server --all-features --test rbac_menu_coverage
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
pnpm --filter forge-admin-web test
```

Expected: 全绿。若本机有 PostgreSQL：启动服务后用 `admin` 登录，按 spec 第 10 节手工验收（建角色→分配→验证导航/接口/范围→停用即时失效→超管保护拒绝）。

- [ ] **Step 4: 交付说明**

汇总改动清单与验证输出；按项目偏好**不自动 commit**，等待用户明确“commit push”。

---

## 自审记录（计划完成后）

- Spec 覆盖：3.1 菜单按钮 → Task 4/13；3.2 角色 v2 → Task 3/6；3.3 物化 → Task 7；3.4/3.5 租户 → Task 11；4.1/4.2 语义 → Task 2/3/8；4.3 防提权 → Task 8（`validate_scope_escalation`）+ Task 9（测试）；4.4 通配 → Task 1；5 不变量 → Task 8/9/10；6 种子覆盖 → Task 12/13/13B/14；7 接口 → Task 8/10/11；8 前端 → Task 15；9 迁移 → Task 6/12；10 测试 → 各任务；11 文档 → Task 16。
- 命名一致性：`DataScope`/`RoleStatus`/`ScopeAttrs`/`apply_user_authz`/`resync_role_holders`/`permission_pattern_covers` 在各任务中保持同名。
- 已删除占位：无 TBD；模块按钮补齐由覆盖测试输出的缺失码清单驱动，orders 给出完整示例。
