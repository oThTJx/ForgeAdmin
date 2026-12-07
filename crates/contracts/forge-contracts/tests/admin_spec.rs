use forge_contracts::admin::{
    ActionSpec, AdminResourceSpec, AdminSpecError, FieldKind, FieldSpec, FieldValidation,
    RelationSpec,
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
        .owner("forge.module.orders")
        .field(FieldSpec::text("id").required())
        .field(FieldSpec::text("title"))
        .action(ActionSpec::record("refund").permission("orders.refund"))
        .relation(RelationSpec::belongs_to("customer_id", "customers", "id"));
    let known = BTreeSet::from(["orders".to_string(), "customers".to_string()]);
    assert!(spec.validate_in(&known).is_ok());
    assert_eq!(spec.version, forge_contracts::admin::ADMIN_SPEC_VERSION);
}

#[test]
fn rejects_invalid_admin_route_prefix() {
    let spec = AdminResourceSpec::new("affiliate.settlement", "affiliate.settlement.access")
        .route_prefix("/admin/affiliate/");
    assert_eq!(
        spec.validate().unwrap_err(),
        AdminSpecError::InvalidRoutePrefix("/admin/affiliate/".into())
    );
}

#[test]
fn rejects_invalid_length_range() {
    assert_eq!(
        FieldSpec::text("name")
            .with_validation(FieldValidation {
                min_length: Some(10),
                max_length: Some(2),
                ..Default::default()
            })
            .validate_definition("name")
            .unwrap_err(),
        AdminSpecError::InvalidLengthRange("name".into())
    );
}

#[test]
fn rejects_invalid_numeric_range() {
    assert_eq!(
        FieldSpec::int("qty")
            .with_validation(FieldValidation {
                min: Some(10.0),
                max: Some(2.0),
                ..Default::default()
            })
            .validate_definition("qty")
            .unwrap_err(),
        AdminSpecError::InvalidNumericRange("qty".into())
    );
}

#[test]
fn rejects_invalid_pattern() {
    assert_eq!(
        FieldSpec::text("code")
            .with_validation(FieldValidation {
                pattern: Some("(".into()),
                ..Default::default()
            })
            .validate_definition("code")
            .unwrap_err(),
        AdminSpecError::InvalidPattern("code".into())
    );
}

#[test]
fn rejects_enum_without_values() {
    assert_eq!(
        FieldSpec::new("status", FieldKind::Enum)
            .validate_definition("status")
            .unwrap_err(),
        AdminSpecError::EnumValuesRequired("status".into())
    );
}

#[test]
fn rejects_pattern_on_int() {
    assert_eq!(
        FieldSpec::int("qty")
            .with_validation(FieldValidation {
                pattern: Some(r"^\d+$".into()),
                ..Default::default()
            })
            .validate_definition("qty")
            .unwrap_err(),
        AdminSpecError::ValidationKindMismatch("qty".into())
    );
}

#[test]
fn rejects_null_default_on_non_nullable_field() {
    let mut field = FieldSpec::text("title").required();
    field.default = Some(serde_json::Value::Null);
    let spec = AdminResourceSpec::new("orders", "orders.access").field(field);
    assert!(matches!(
        spec.validate(),
        Err(AdminSpecError::InvalidDefault(key)) if key == "title"
    ));
}

#[test]
fn resource_validate_runs_field_definition_checks() {
    let spec = AdminResourceSpec::new("orders", "orders.access").field(
        FieldSpec::text("name").with_validation(FieldValidation {
            min_length: Some(5),
            max_length: Some(1),
            ..Default::default()
        }),
    );
    assert_eq!(
        spec.validate().unwrap_err(),
        AdminSpecError::InvalidLengthRange("name".into())
    );
}
