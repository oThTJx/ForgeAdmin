use forge_admin_runtime::{
    AdminFieldSpec, AdminPolicy, AdminPrincipal, AdminResourceSpec, PermissionPolicy,
};
use forge_kernel::core::AttrMap;

fn resource() -> AdminResourceSpec {
    let mut r = AdminResourceSpec::new("orders", "orders.access")
        .field(AdminFieldSpec::text("id"))
        .field(AdminFieldSpec::text("dept_id"))
        .field(AdminFieldSpec::text("owner_id"));
    r.owner_id = "test".into();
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

    let dept = principal(
        &[("data_scope", "dept"), ("dept_id", "d1")],
        &["orders.access"],
    );
    assert!(matches!(
        policy.record_scope(&dept, &r),
        RecordScope::DeptTree { .. }
    ));

    let self_only = principal(&[("data_scope", "self")], &["orders.access"]);
    assert!(matches!(
        policy.record_scope(&self_only, &r),
        RecordScope::AttrBound { .. }
    ));

    let missing_attr = principal(&[], &["orders.access"]);
    assert!(matches!(
        policy.record_scope(&missing_attr, &r),
        RecordScope::AttrBound { .. }
    ));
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
    r = r.field(AdminFieldSpec::text("id"));
    let p = principal(
        &[("data_scope", "dept"), ("dept_id", "d1")],
        &["notes.access"],
    );
    assert!(matches!(policy.record_scope(&p, &r), RecordScope::None));
}
