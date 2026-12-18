//! Denormalized department subtree for record scope.
//!
//! `PermissionPolicy::scope_by_dept` reads the identity attr `dept_scope`
//! (comma-separated department ids, own dept included). The system plugin keeps
//! that attr in sync whenever a user's dept or the dept tree changes, so policy
//! evaluation stays sync and works across instances.

use crate::catalog::DeptRecord;
use std::collections::{BTreeSet, HashMap};

pub const DEPT_SCOPE_ATTR: &str = "dept_scope";
pub const DEPT_ATTR: &str = "dept_id";

/// `root` plus all of its descendants, sorted and de-duplicated.
pub fn subtree_ids(depts: &[DeptRecord], root: &str) -> Vec<String> {
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for dept in depts {
        if let Some(parent) = dept.parent_id.as_deref() {
            children.entry(parent).or_default().push(dept.id.as_str());
        }
    }
    let mut seen = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if id.is_empty() || !seen.insert(id.to_string()) {
            continue;
        }
        if let Some(kids) = children.get(id) {
            stack.extend(kids.iter().copied());
        }
    }
    seen.into_iter().collect()
}

pub fn encode(ids: &[String]) -> String {
    ids.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::RoleScope;

    fn dept(id: &str, parent: Option<&str>) -> DeptRecord {
        DeptRecord {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            name: id.into(),
            sort: 0,
            status: "active".into(),
            data_scope: RoleScope::Tenant,
            tenant_id: None,
        }
    }

    #[test]
    fn subtree_includes_descendants_once() {
        let depts = vec![
            dept("root", None),
            dept("a", Some("root")),
            dept("b", Some("root")),
            dept("a1", Some("a")),
            dept("a2", Some("a")),
        ];
        assert_eq!(
            subtree_ids(&depts, "root"),
            vec!["a", "a1", "a2", "b", "root"]
        );
        assert_eq!(subtree_ids(&depts, "a"), vec!["a", "a1", "a2"]);
        assert_eq!(subtree_ids(&depts, "missing"), vec!["missing"]);
    }

    #[test]
    fn cycles_terminate() {
        let depts = vec![dept("x", Some("y")), dept("y", Some("x"))];
        assert_eq!(subtree_ids(&depts, "x"), vec!["x", "y"]);
    }
}
