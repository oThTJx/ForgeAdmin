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

    /// Read-side parse. An unknown stored value fails closed to
    /// [`RoleStatus::Disabled`]: a role whose state cannot be understood must
    /// never contribute permissions. The bad value is logged.
    pub fn parse_or_disabled(raw: &str) -> Self {
        Self::parse(raw).unwrap_or_else(|| {
            tracing::warn!(status = %raw, "unknown role status; failing closed to disabled");
            Self::Disabled
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DataScope {
    All,
    DeptAndSub,
    Dept,
    Custom,
    /// Own records only. Wire / serde value is `self` (`Self` is a Rust keyword).
    #[serde(rename = "self")]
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

    /// Read-side parse. An unknown stored value fails closed to
    /// [`DataScope::SelfOnly`] (the narrowest scope); the bad value is logged.
    pub fn parse_or_self(raw: &str) -> Self {
        Self::parse(raw).unwrap_or_else(|| {
            tracing::warn!(scope = %raw, "unknown data scope; failing closed to self");
            Self::SelfOnly
        })
    }
}

/// Legacy `permissions` entry that used to mean "everything".
pub const LEGACY_WILDCARD: &str = "*";

/// Legacy data-scope marker code suffix (`<resource>.scope.dept`).
pub const LEGACY_DEPT_SCOPE_SUFFIX: &str = ".scope.dept";

/// Seeded administrator role id; always `builtin` after the v2 migration.
pub const ADMIN_ROLE_ID: &str = "role-admin";

/// Outcome of mapping one legacy role onto v2 menu-node grants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyRolePlan {
    pub menu_ids: Vec<String>,
    pub data_scope: DataScope,
    pub builtin: bool,
}

/// Map a legacy `permissions` list onto menu node ids (one-shot RBAC v2
/// migration, invoked by a ledger-backed seeder).
///
/// - `*` grants **every** node, infers `data_scope = all` and makes the role
///   `builtin` (former wildcard roles are the super-admin roles);
/// - a `<resource>.scope.dept` marker infers `dept_and_sub`;
/// - anything else infers `self` (fail-closed: narrowest scope);
/// - a non-wildcard role keeps its existing `menu_ids` and gains every node
///   that carries one of its legacy codes (a code may hang off several nodes);
/// - [`ADMIN_ROLE_ID`] is always `builtin`.
///
/// `nodes` is `(menu node id, permission code)` for every menu row.
pub fn plan_legacy_role(
    role_id: &str,
    legacy_permissions: &[String],
    existing_menu_ids: &[String],
    nodes: &[(String, Option<String>)],
) -> LegacyRolePlan {
    let has_star = legacy_permissions
        .iter()
        .any(|code| code == LEGACY_WILDCARD);
    let mut menu_ids: Vec<String> = if has_star {
        nodes.iter().map(|(id, _)| id.clone()).collect()
    } else {
        let mut by_code: HashMap<&str, Vec<&str>> = HashMap::new();
        for (id, code) in nodes {
            if let Some(code) = code.as_deref() {
                by_code.entry(code).or_default().push(id);
            }
        }
        let mut out: Vec<String> = existing_menu_ids.to_vec();
        for code in legacy_permissions {
            if let Some(ids) = by_code.get(code.as_str()) {
                out.extend(ids.iter().map(|id| (*id).to_string()));
            }
        }
        out
    };
    menu_ids.sort();
    menu_ids.dedup();
    let data_scope = if has_star {
        DataScope::All
    } else if legacy_permissions
        .iter()
        .any(|code| code.ends_with(LEGACY_DEPT_SCOPE_SUFFIX))
    {
        DataScope::DeptAndSub
    } else {
        DataScope::SelfOnly
    };
    LegacyRolePlan {
        menu_ids,
        data_scope,
        builtin: role_id == ADMIN_ROLE_ID || has_star,
    }
}

/// Overwrite guard for the one-shot legacy -> v2 role migration.
///
/// The migration may only **derive** `menu_ids` / `data_scope` / `builtin` from
/// a legacy `permissions` list when the row is a genuine legacy row:
///
/// - the legacy list carries at least one non-blank entry (nothing to interpret
///   otherwise — a v2-authored role stores its grants in `menu_ids` only);
/// - the row was **never written by the v2 model** (`updated_at == 0`). The v2
///   **authoring** paths (`save_role` create/update, the admin seed) stamp
///   `updated_at > 0`, while the v1 binary never touched that column, so a
///   non-zero stamp is the discriminator between "authored after the cut-over"
///   and "authored by the legacy binary". Maintenance writes stay out of it:
///   [`crate::CatalogStore::grant_all_enabled_menus_to_empty_non_wildcard_roles`]
///   only sets `menu_ids` (it runs *before* this migration, so a stamp there
///   would preserve every pre-migration role and drop its legacy grants).
///
/// A stored `builtin` flag is preserved regardless of the stamp: the host seed
/// owns those rows.
///
/// Without this guard the migration would rewrite every role in the
/// mixed-version window (fresh `builtin` seeded rows reset to `builtin = false`,
/// an operator's `self`-scoped v2 role re-derived from a surviving legacy list —
/// revoking grants that were deliberately removed, or re-adding `*` as
/// builtin/all).
pub fn legacy_row_is_preserved(
    legacy_permissions: &[String],
    stored_updated_at: u64,
    stored_builtin: bool,
) -> bool {
    stored_builtin
        || stored_updated_at > 0
        || !legacy_permissions
            .iter()
            .any(|code| !code.trim().is_empty())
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

    fn role(
        id: &str,
        status: RoleStatus,
        scope: DataScope,
        menus: &[&str],
        depts: &[&str],
    ) -> RoleRecord {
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
        let menus = vec![
            menu("orders", Some("orders.access")),
            menu("orders.create", Some("orders.create")),
        ];
        let roles = vec![
            role(
                "a",
                RoleStatus::Active,
                DataScope::SelfOnly,
                &["orders", "orders.create"],
                &[],
            ),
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
        let roles = vec![role(
            "a",
            RoleStatus::Active,
            DataScope::SelfOnly,
            &["system"],
            &[],
        )];
        assert!(permissions_from_roles(&roles, &[dir, leaf]).is_empty());
    }

    #[test]
    fn builtin_role_is_wildcard() {
        let mut builtin = role("admin", RoleStatus::Active, DataScope::SelfOnly, &[], &[]);
        builtin.builtin = true;
        assert_eq!(
            permissions_from_roles(&[builtin], &[]),
            vec!["*".to_string()]
        );
        assert_eq!(
            effective_scope(&[role(
                "x",
                RoleStatus::Active,
                DataScope::Custom,
                &[],
                &["d1"]
            )])
            .0,
            DataScope::Custom
        );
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
            role(
                "a",
                RoleStatus::Active,
                DataScope::Custom,
                &[],
                &["d1", "d2"],
            ),
            role(
                "b",
                RoleStatus::Active,
                DataScope::Custom,
                &[],
                &["d2", "d3"],
            ),
        ]);
        assert_eq!(scope, DataScope::Custom);
        assert_eq!(depts, vec!["d1", "d2", "d3"]);
    }

    fn nodes(rows: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
        rows.iter()
            .map(|(id, permission)| (id.to_string(), permission.map(str::to_string)))
            .collect()
    }

    #[test]
    fn legacy_role_permissions_are_implicitly_derived_from_all_nodes() {
        // 迁移策略：旧 `*` 角色把 menu_ids 填满全部节点；旧 scope.dept 推断 dept_and_sub。
        let menus = vec![
            menu("orders", Some("orders.access")),
            menu("orders.create", Some("orders.create")),
        ];
        let ids: Vec<String> = menus.iter().map(|m| m.id.clone()).collect();
        let role = RoleRecord {
            id: "ops".into(),
            name: "ops".into(),
            menu_ids: ids,
            ..Default::default()
        };
        let derived = permissions_from_roles(&[role], &menus);
        assert!(derived.contains(&"orders.access".to_string()));
        assert!(derived.contains(&"orders.create".to_string()));
    }

    #[test]
    fn legacy_star_role_takes_every_node_and_becomes_builtin_all_scope() {
        let plan = plan_legacy_role(
            "legacy-ops",
            &["*".into()],
            &["stale".into()],
            &nodes(&[("orders", Some("orders.access")), ("orders.create", None)]),
        );
        assert_eq!(
            plan.menu_ids,
            vec!["orders".to_string(), "orders.create".to_string()]
        );
        assert_eq!(plan.data_scope, DataScope::All);
        assert!(plan.builtin);
    }

    #[test]
    fn legacy_dept_scope_marker_infers_dept_and_sub() {
        let plan = plan_legacy_role(
            "hq-ops",
            &["orders.access".into(), "orders.scope.dept".into()],
            &[],
            &nodes(&[
                ("orders", Some("orders.access")),
                ("orders.export", Some("orders.export")),
            ]),
        );
        assert_eq!(plan.menu_ids, vec!["orders".to_string()]);
        assert_eq!(plan.data_scope, DataScope::DeptAndSub);
        assert!(!plan.builtin);
    }

    #[test]
    fn legacy_codes_map_to_every_node_that_carries_them() {
        // A code can hang off several nodes (page + button); all must be granted.
        let plan = plan_legacy_role(
            "ops",
            &["orders.access".into()],
            &[],
            &nodes(&[
                ("orders", Some("orders.access")),
                ("orders.alias", Some("orders.access")),
                ("orders.create", Some("orders.create")),
            ]),
        );
        assert_eq!(
            plan.menu_ids,
            vec!["orders".to_string(), "orders.alias".to_string()]
        );
        assert_eq!(plan.data_scope, DataScope::SelfOnly);
    }

    #[test]
    fn legacy_plan_keeps_existing_nodes_and_dedupes() {
        let plan = plan_legacy_role(
            "ops",
            &["orders.access".into()],
            &["orders".into(), "crm".into()],
            &nodes(&[("orders", Some("orders.access"))]),
        );
        assert_eq!(plan.menu_ids, vec!["crm".to_string(), "orders".to_string()]);
    }

    #[test]
    fn admin_role_is_builtin_even_without_wildcard() {
        let plan = plan_legacy_role(
            "role-admin",
            &["system.role.access".into()],
            &[],
            &nodes(&[("system.roles", Some("system.role.access"))]),
        );
        assert!(plan.builtin);
        // Builtin grants stay as inferred: a builtin role is `*` at read time.
        assert_eq!(plan.data_scope, DataScope::SelfOnly);
    }

    #[test]
    fn v2_configured_rows_are_preserved_by_the_migration() {
        // Empty legacy list: nothing to interpret, the row owns its menu_ids.
        assert!(legacy_row_is_preserved(&[], 0, false));
        assert!(legacy_row_is_preserved(&["  ".into()], 0, false));
        // Any v2 write stamps `updated_at`: the row is not a legacy row anymore,
        // even when the legacy list survived and the scope is the default `self`.
        assert!(legacy_row_is_preserved(
            &["orders.access".into()],
            42,
            false
        ));
        assert!(legacy_row_is_preserved(&["*".into()], 42, false));
        // A seeded `builtin` row belongs to the host seed.
        assert!(legacy_row_is_preserved(&["*".into()], 42, true));
        assert!(legacy_row_is_preserved(&["*".into()], 0, true));
    }

    #[test]
    fn legacy_rows_are_migrated_still() {
        // Never touched (`updated_at == 0`) with a real legacy list: derive.
        assert!(!legacy_row_is_preserved(
            &["orders.access".into()],
            0,
            false
        ));
        assert!(!legacy_row_is_preserved(&["*".into()], 0, false));
        assert!(!legacy_row_is_preserved(
            &["orders.access".into(), "orders.scope.dept".into()],
            0,
            false
        ));
    }

    #[test]
    fn menu_grant_before_the_migration_does_not_hide_a_legacy_row() {
        // Seeder order: menus (10) grants every non-button node to empty,
        // non-builtin roles, then rbac_v2 (15) migrates. The grant is a
        // maintenance write: it must leave `updated_at` at 0 (the legacy
        // binary never stamped it), otherwise the guard below preserves the row
        // and the legacy grants are dropped with the `permissions` column.
        let nodes = nodes(&[
            ("orders", Some("orders.access")),
            ("orders.create", Some("orders.create")),
        ]);
        let granted = RoleRecord {
            id: "legacy-star".into(),
            menu_ids: vec!["orders".into()],
            ..Default::default()
        };
        assert_eq!(granted.updated_at, 0, "grant-all only writes menu_ids");
        let star_perms = vec![LEGACY_WILDCARD.to_string()];
        assert!(!legacy_row_is_preserved(
            &star_perms,
            granted.updated_at,
            granted.builtin
        ));
        let star = plan_legacy_role(&granted.id, &star_perms, &granted.menu_ids, &nodes);
        assert!(star.builtin);
        assert_eq!(star.data_scope, DataScope::All);

        // A code that only hangs off a button node survives the ordering too:
        // the grant skipped the node, the migration re-derives it from the
        // legacy code.
        let hq_perms = vec!["orders.create".into(), "orders.scope.dept".into()];
        assert!(!legacy_row_is_preserved(
            &hq_perms,
            granted.updated_at,
            granted.builtin
        ));
        let hq = plan_legacy_role("legacy-hq", &hq_perms, &granted.menu_ids, &nodes);
        assert_eq!(
            hq.menu_ids,
            vec!["orders".to_string(), "orders.create".to_string()]
        );
        assert_eq!(hq.data_scope, DataScope::DeptAndSub);
        assert!(!hq.builtin);
    }

    #[test]
    fn unknown_status_fails_closed_to_disabled() {
        assert_eq!(RoleStatus::parse_or_disabled("active"), RoleStatus::Active);
        assert_eq!(
            RoleStatus::parse_or_disabled("disabled"),
            RoleStatus::Disabled
        );
        assert_eq!(
            RoleStatus::parse_or_disabled("garbage"),
            RoleStatus::Disabled
        );
    }

    #[test]
    fn unknown_scope_fails_closed_to_self_only() {
        assert_eq!(DataScope::parse_or_self("all"), DataScope::All);
        assert_eq!(DataScope::parse_or_self("custom"), DataScope::Custom);
        assert_eq!(DataScope::parse_or_self("garbage"), DataScope::SelfOnly);
    }

    #[test]
    fn grants_cannot_exceed_actor() {
        let menus = vec![menu("orders.create", Some("orders.create"))];
        let published = vec!["orders.create".to_string()];
        assert!(validate_role_grants(
            &["orders.*".into()],
            &published,
            &menus,
            &["orders.create".into()]
        )
        .is_ok());
        assert!(validate_role_grants(
            &["orders.access".into()],
            &published,
            &menus,
            &["orders.create".into()]
        )
        .is_err());
        assert!(
            validate_role_grants(&["*".into()], &published, &menus, &["missing".into()]).is_err()
        );
    }
}
