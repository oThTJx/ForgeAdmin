use forge_admin_runtime::field_validation::CompiledFieldValidator;
use forge_contracts::admin::{FieldKind, FieldSpec, FieldValidation};
use serde_json::json;

fn assert_issue(field: FieldSpec, value: serde_json::Value, code: &str) {
    let validator = CompiledFieldValidator::compile(&field).expect("compile");
    let err = validator.validate(&value).expect_err("expected issue");
    assert_eq!(err.len(), 1, "exactly one issue: {err:?}");
    assert_eq!(err[0].field, field.key);
    assert_eq!(err[0].code, code, "issue={:?}", err[0]);
}

fn assert_ok(field: FieldSpec, value: serde_json::Value) {
    let validator = CompiledFieldValidator::compile(&field).expect("compile");
    validator.validate(&value).expect("ok");
}

fn text_max(n: u64) -> FieldSpec {
    FieldSpec::text("name").with_validation(FieldValidation {
        max_length: Some(n),
        ..Default::default()
    })
}

fn enum_field(values: Vec<&str>) -> FieldSpec {
    FieldSpec::new("status", FieldKind::Enum).with_validation(FieldValidation {
        enum_values: values.into_iter().map(str::to_string).collect(),
        ..Default::default()
    })
}

#[test]
fn required_rejects_null() {
    assert_issue(FieldSpec::text("name").required(), serde_json::Value::Null, "required");
}

#[test]
fn max_length_counts_unicode_scalars() {
    assert_issue(text_max(3), json!("你好世界"), "max_length");
    assert_ok(text_max(4), json!("你好世界"));
}

#[test]
fn min_length_and_pattern() {
    let field = FieldSpec::text("code").with_validation(FieldValidation {
        min_length: Some(3),
        pattern: Some(r"^[A-Z]+$".into()),
        ..Default::default()
    });
    assert_issue(field.clone(), json!("AB"), "min_length");
    assert_issue(field.clone(), json!("abc"), "pattern");
    assert_ok(field, json!("ABC"));
}

#[test]
fn int_rejects_float_and_enforces_range() {
    assert_issue(FieldSpec::int("qty"), json!(2.5), "type");
    let ranged = FieldSpec::int("qty").with_validation(FieldValidation {
        min: Some(1.0),
        max: Some(3.0),
        ..Default::default()
    });
    assert_issue(ranged.clone(), json!(0), "min");
    assert_issue(ranged.clone(), json!(4), "max");
    assert_ok(ranged, json!(2));
}

#[test]
fn float_requires_number() {
    let field = FieldSpec::new("score", FieldKind::Float);
    assert_ok(field.clone(), json!(1.5));
    // serde_json cannot represent NaN/Infinity; non-numbers are type errors.
    assert_issue(field, json!("1.5"), "type");
}

#[test]
fn decimal_accepts_number_or_string() {
    let field = FieldSpec::new("amount", FieldKind::Decimal).with_validation(FieldValidation {
        min: Some(0.0),
        max: Some(10.0),
        ..Default::default()
    });
    assert_ok(field.clone(), json!(1.25));
    assert_ok(field.clone(), json!("1.25"));
    assert_issue(field.clone(), json!("nope"), "type");
    assert_issue(field, json!("11"), "max");
}

#[test]
fn bool_uuid_date_timestamp_enum_json() {
    assert_ok(FieldSpec::bool("ok"), json!(true));
    assert_issue(FieldSpec::bool("ok"), json!("true"), "type");

    let uuid = FieldSpec::new("id", FieldKind::Uuid);
    assert_ok(
        uuid.clone(),
        json!("550e8400-e29b-41d4-a716-446655440000"),
    );
    assert_issue(uuid, json!("not-a-uuid"), "type");

    let date = FieldSpec::new("day", FieldKind::Date);
    assert_ok(date.clone(), json!("2024-02-29"));
    assert_issue(date.clone(), json!("2024-02-30"), "type");
    assert_issue(date, json!("02/29/2024"), "type");

    let ts = FieldSpec::timestamp("at");
    assert_ok(ts.clone(), json!("2024-01-02T03:04:05Z"));
    assert_ok(ts.clone(), json!(1_700_000_000_i64));
    assert_issue(ts, json!("yesterday"), "type");

    assert_issue(
        enum_field(vec!["open", "closed"]),
        json!("other"),
        "enum",
    );
    assert_ok(enum_field(vec!["open", "closed"]), json!("open"));

    let json_field = FieldSpec::json("payload");
    assert_ok(json_field.clone(), json!({"a": 1}));
    assert_ok(json_field.clone(), json!([1, 2]));
    assert_ok(json_field, json!("x"));
}

#[test]
fn null_ok_when_nullable() {
    assert_ok(FieldSpec::text("name"), serde_json::Value::Null);
}

#[test]
fn compile_rejects_invalid_definition() {
    let field = FieldSpec::text("name").with_validation(FieldValidation {
        min_length: Some(5),
        max_length: Some(1),
        ..Default::default()
    });
    assert!(CompiledFieldValidator::compile(&field).is_err());
}
