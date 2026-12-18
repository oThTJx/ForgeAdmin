//! W8-3: row predicates and field masking for tenant data.

use forge_module_system::data_authz::{
    expand_dept_subtree, mask_fields, mask_user_attrs, membership_visible, scope_from_attrs,
    visible_rows, Actor, ActorScope, SensitiveField,
};
use forge_module_system::role_model::DataScope;
use std::collections::BTreeSet;

fn actor() -> Actor {
    Actor {
        user_id: "u-1".into(),
        tenant_id: "acme".into(),
        dept_ids: vec!["d-1".into(), "d-2".into()],
    }
}

#[test]
fn every_predicate_starts_with_tenant_isolation() {
    for scope in [
        DataScope::All,
        DataScope::Dept,
        DataScope::DeptAndSub,
        DataScope::Custom,
        DataScope::SelfOnly,
    ] {
        let predicate = visible_rows(&actor(), scope, &BTreeSet::from(["c-1".to_string()]));
        assert!(
            predicate.sql.starts_with("tenant_id = $1"),
            "{scope:?} escaped tenant isolation: {}",
            predicate.sql
        );
        assert_eq!(predicate.params.first().map(String::as_str), Some("acme"));
    }
}

#[test]
fn scopes_narrow_rows_without_widening() {
    let all = visible_rows(&actor(), DataScope::All, &BTreeSet::new());
    assert_eq!(all.sql, "tenant_id = $1");

    let own = visible_rows(&actor(), DataScope::SelfOnly, &BTreeSet::new());
    assert!(own.sql.contains("user_id = $2"));
    assert_eq!(own.params.get(1).map(String::as_str), Some("u-1"));

    let dept = visible_rows(&actor(), DataScope::Dept, &BTreeSet::new());
    assert!(dept.sql.contains("dept_id = ANY($2)"));
    assert_eq!(dept.params.get(1).map(String::as_str), Some("d-1"));

    // Custom with an empty set matches nothing rather than everything.
    let custom = visible_rows(&actor(), DataScope::Custom, &BTreeSet::new());
    assert!(custom.sql.contains("FALSE"), "{}", custom.sql);
}

#[test]
fn masking_is_scope_ranked_and_idempotent() {
    let row = serde_json::json!({
        "id": "u-9",
        "email": "ada@acme.test",
        "phone": "+86 138 0000 1111",
        "id_card": "110101199001011234",
    });
    let fields = [
        SensitiveField::Email,
        SensitiveField::Phone,
        SensitiveField::IdCard,
    ];

    let masked = mask_fields(row.clone(), DataScope::SelfOnly, &fields);
    assert_eq!(masked["id"], "u-9");
    assert!(!masked["email"].as_str().unwrap().contains('@') || masked["email"] == "***");
    assert_eq!(masked["phone"], "***");
    assert_eq!(masked["id_card"], "***");
    // Masking again changes nothing.
    assert_eq!(
        mask_fields(masked.clone(), DataScope::SelfOnly, &fields),
        masked
    );

    let visible = mask_fields(row, DataScope::All, &fields);
    assert_eq!(visible["email"], "ada@acme.test");
}

fn member(user: &str, dept: Option<&str>) -> forge_module_system::UserTenantMembership {
    forge_module_system::UserTenantMembership {
        user_id: user.into(),
        scope: forge_module_system::RoleScope::Tenant,
        tenant_id: Some("acme".into()),
        role_ids: vec![],
        dept_id: dept.map(str::to_string),
        permissions: vec![],
        status: forge_module_system::MembershipStatus::Active,
        created_at_unix_ms: 0,
    }
}

#[test]
fn membership_visibility_follows_the_materialized_scope() {
    let rows = [
        member("u-self", Some("d-2")),
        member("u-dept", Some("d-1")),
        member("u-other", Some("d-9")),
    ];
    let all = ActorScope {
        scope: DataScope::All,
        dept_ids: vec![],
    };
    assert_eq!(
        rows.iter()
            .filter(|row| membership_visible(&all, "u-self", row))
            .count(),
        3
    );

    let own = ActorScope {
        scope: DataScope::SelfOnly,
        dept_ids: vec![],
    };
    let visible: Vec<_> = rows
        .iter()
        .filter(|row| membership_visible(&own, "u-self", row))
        .map(|row| row.user_id.as_str())
        .collect();
    assert_eq!(visible, vec!["u-self"]);

    let dept = ActorScope {
        scope: DataScope::Dept,
        dept_ids: vec!["d-1".into()],
    };
    let visible: Vec<_> = rows
        .iter()
        .filter(|row| membership_visible(&dept, "u-self", row))
        .map(|row| row.user_id.as_str())
        .collect();
    assert_eq!(visible, vec!["u-self", "u-dept"]);
}

#[test]
fn scope_attrs_default_open_but_unknown_values_fail_closed() {
    use forge_kernel::core::AttrMap;
    assert_eq!(
        scope_from_attrs(&AttrMap::new()).scope,
        DataScope::All
    );

    let mut attrs = AttrMap::new();
    attrs.insert("data_scope", "dept");
    attrs.insert("data_scope_depts", "d-1,d-2");
    let scope = scope_from_attrs(&attrs);
    assert_eq!(scope.scope, DataScope::Dept);
    assert_eq!(scope.dept_ids, vec!["d-1".to_string(), "d-2".into()]);

    let mut broken = AttrMap::new();
    broken.insert("data_scope", "nonsense");
    assert_eq!(scope_from_attrs(&broken).scope, DataScope::SelfOnly);
}

#[test]
fn user_attrs_masking_is_scope_ranked_and_idempotent() {
    let user = serde_json::json!({
        "id": "u-1",
        "username": "ada",
        "attrs": { "email": "ada@acme.test", "phone": "+86 1", "id_card": "1101" },
    });
    let masked = mask_user_attrs(user.clone(), DataScope::SelfOnly);
    assert_eq!(masked["attrs"]["email"], "***");
    assert_eq!(masked["attrs"]["phone"], "***");
    assert_eq!(masked["attrs"]["id_card"], "***");
    assert_eq!(masked["username"], "ada");
    assert_eq!(
        mask_user_attrs(masked.clone(), DataScope::SelfOnly),
        masked
    );
    assert_eq!(mask_user_attrs(user, DataScope::All)["attrs"]["email"], "ada@acme.test");
}

#[test]
fn dept_and_sub_expands_the_descendant_tree() {
    fn dept(id: &str, parent: Option<&str>) -> forge_module_system::DeptRecord {
        forge_module_system::DeptRecord {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            name: id.into(),
            sort: 0,
            status: "active".into(),
            data_scope: forge_module_system::RoleScope::Tenant,
            tenant_id: Some("acme".into()),
        }
    }
    let tree = vec![
        dept("d1", None),
        dept("d2", Some("d1")),
        dept("d3", Some("d2")),
        dept("x9", None),
    ];
    let mut expanded = expand_dept_subtree(&["d1".to_string()], &tree);
    expanded.sort();
    assert_eq!(expanded, vec!["d1", "d2", "d3"]);
    // A leaf expands to itself only.
    assert_eq!(
        expand_dept_subtree(&["d3".to_string()], &tree),
        vec!["d3".to_string()]
    );
}
