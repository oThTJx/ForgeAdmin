use forge_contracts::admin::{
    ActionSpec, AdminResourceSpec, AdminSpecError, FieldSpec, RelationSpec,
};
use std::collections::BTreeSet;

#[test]
fn rejects_duplicate_field_keys() {
    let spec = AdminResourceSpec::new("orders", "orders.access")
        .field(FieldSpec::text("title"))
        .field(FieldSpec::text("title"));
    assert!(matches!(
        spec.validate(),
        Err(AdminSpecError::DuplicateField(key)) if key == "title"
    ));
}

#[test]
fn rejects_relation_to_unknown_resource() {
    let spec = AdminResourceSpec::new("orders", "orders.access")
        .relation(RelationSpec::belongs_to("customer_id", "customers", "id"));
    assert!(matches!(
        spec.validate_in(&BTreeSet::from(["orders".to_string()])),
        Err(AdminSpecError::UnknownResource(resource)) if resource == "customers"
    ));
}

#[test]
fn action_requires_permission_and_scope_rule() {
    let action = ActionSpec::record("refund");
    assert!(matches!(
        action.validate(),
        Err(AdminSpecError::MissingActionPermission(_))
    ));
}

#[test]
fn rejects_unsafe_field_keys() {
    let spec =
        AdminResourceSpec::new("orders", "orders.access").field(FieldSpec::text("title;drop"));
    assert!(matches!(
        spec.validate(),
        Err(AdminSpecError::UnsafeFieldKey(_))
    ));
}

#[test]
fn valid_spec_passes() {
    let spec = AdminResourceSpec::new("orders", "orders.access")
        .owner("forge.extension.orders")
        .field(FieldSpec::text("id").required())
        .field(FieldSpec::text("title"))
        .action(ActionSpec::record("refund").permission("orders.refund"))
        .relation(RelationSpec::belongs_to("customer_id", "customers", "id"));
    let known = BTreeSet::from(["orders".to_string(), "customers".to_string()]);
    assert!(spec.validate_in(&known).is_ok());
    assert_eq!(spec.version, forge_contracts::admin::ADMIN_SPEC_VERSION);
}
