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
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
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

    #[test]
    fn role_permissions_are_derived_from_all_granted_nodes() {
        // 迁移策略：旧 `*` 角色把 menu_ids 填满全部节点；旧 scope.dept 推断 dept_and_sub。
        let menus = vec![
            menu("orders", Some("orders.access")),
            menu("orders.create", Some("orders.create")),
        ];
        let ids: Vec<String> = menus.iter().map(|m| m.id.clone()).collect();
        let role = RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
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
