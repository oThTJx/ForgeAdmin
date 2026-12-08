use axum::response::IntoResponse;
use forge_admin_runtime::{
    export_fields, import_fields, project_for_view, validate_create, validate_filter,
    validate_search_field, validate_sort_field, validate_update, AdminError, AdminPrincipal,
    AdminResourceSpec, AdminRuntime, MemoryJsonStore, PermissionPolicy, Record, RecordId,
    ResourceDataProvider, ViewKind,
};
use forge_contracts::admin::{FieldSpec, FieldValidation, FieldVisibility};
use forge_data::{FilterExpr, FilterOperator, Value as DataValue};
use forge_web_axum::WebError;
use http::StatusCode;
use serde_json::json;
use std::sync::Arc;

fn sample_spec() -> AdminResourceSpec {
    AdminResourceSpec::new("notes", "notes.access")
        .field(FieldSpec::text("id").required())
        .field(FieldSpec::text("title"))
        .field(FieldSpec::text("body").form_only())
        .field(FieldSpec::text("created_at").read_only())
        .field(
            FieldSpec::text("secret_score")
                .hidden()
                .read_permission("notes.field.secret"),
        )
}

fn alice() -> AdminPrincipal {
    AdminPrincipal::new("alice", ["notes.access", "notes.create", "notes.update"])
}

fn validated_resource() -> AdminResourceSpec {
    let mut status = FieldSpec::text("status");
    status.default = Some(json!("draft"));
    AdminResourceSpec::new("items", "items.access")
        .named_action("create", "items.create")
        .named_action("update", "items.update")
        .field(FieldSpec::text("id").required())
        .field(FieldSpec::text("owner_id"))
        .field(FieldSpec::text("title").required())
        .field(status)
        .field(FieldSpec::text("code").with_validation(FieldValidation {
            max_length: Some(3),
            ..Default::default()
        }))
}

fn items_runtime(store: Arc<MemoryJsonStore>) -> AdminRuntime<PermissionPolicy> {
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    rt.register(validated_resource(), store).expect("register");
    rt
}

fn items_admin() -> AdminPrincipal {
    AdminPrincipal::new(
        "alice",
        [
            "items.access",
            "items.create",
            "items.update",
            "items.scope.all",
        ],
    )
}

#[test]
fn create_rejects_unknown_and_read_only_fields() {
    let spec = sample_spec();
    let principal = alice();

    let err = validate_create(&spec, &principal, &json!({ "title": "a", "extra": 1 }))
        .expect_err("unknown");
    assert!(err.to_string().contains("field_not_declared"), "{err}");

    let err = validate_create(
        &spec,
        &principal,
        &json!({ "title": "a", "created_at": "now" }),
    )
    .expect_err("read-only");
    assert!(err.to_string().contains("field_not_writable"), "{err}");

    let ok = validate_create(&spec, &principal, &json!({ "title": "a", "body": "x" })).unwrap();
    assert_eq!(ok["title"], "a");
    assert_eq!(ok["body"], "x");
}

#[test]
fn edit_preserves_hidden_fields_not_supplied_by_client() {
    let spec = sample_spec();
    let principal = alice();
    let before = json!({
        "id": "n1",
        "title": "old",
        "secret_score": 99,
        "created_at": "t0",
    });
    let merged = validate_update(
        &spec,
        &principal,
        &before,
        &json!({ "title": "new", "secret_score": 1 }),
    )
    .unwrap();
    assert_eq!(merged["title"], "new");
    assert_eq!(
        merged["secret_score"], 99,
        "hidden field must be preserved when client tries to overwrite"
    );

    let err = validate_update(&spec, &principal, &before, &json!({ "created_at": "t1" }))
        .expect_err("read-only");
    assert!(err.to_string().contains("field_not_writable"), "{err}");
}

#[test]
fn hidden_fields_blocked_from_filter_sort_search_export_import_and_detail() {
    let spec = sample_spec();
    let principal = alice();

    let filter = FilterExpr::Compare {
        field: "secret_score".into(),
        op: FilterOperator::Eq,
        value: DataValue::I64(1),
    };
    assert!(validate_filter(&spec, &principal, filter).is_err());
    assert!(validate_sort_field(&spec, &principal, "secret_score").is_err());
    assert!(validate_search_field(&spec, &principal, "secret_score").is_err());

    let export = export_fields(&spec, &principal);
    assert!(!export.iter().any(|f| f == "secret_score"));
    assert!(
        !export.iter().any(|f| f == "body"),
        "form-only stays out of export"
    );

    let import = import_fields(&spec, &principal);
    assert!(!import.iter().any(|f| f == "secret_score"));
    assert!(import.iter().any(|f| f == "body"));

    let record = Record {
        id: RecordId::new("n1"),
        data: json!({
            "id": "n1",
            "title": "t",
            "body": "hidden-from-detail",
            "secret_score": 7,
            "created_at": "t0",
        }),
    };
    let detail = project_for_view(&spec, &principal, record, ViewKind::Detail);
    assert!(detail.data.get("secret_score").is_none());
    assert!(detail.data.get("body").is_none());
    assert_eq!(detail.data["title"], "t");
    assert_eq!(detail.data["created_at"], "t0");
}

#[test]
fn form_only_fields_do_not_appear_in_list_export() {
    let spec = sample_spec();
    let principal = alice();
    let export = export_fields(&spec, &principal);
    assert!(export.iter().any(|f| f == "title"));
    assert!(!export.iter().any(|f| f == "body"));

    let list = project_for_view(
        &spec,
        &principal,
        Record {
            id: RecordId::new("n1"),
            data: json!({ "id": "n1", "title": "t", "body": "x" }),
        },
        ViewKind::List,
    );
    assert!(list.data.get("body").is_none());
    assert_eq!(list.data["title"], "t");
}

#[test]
fn field_visibility_helpers_match_expectations() {
    let hidden = FieldSpec::text("h").hidden();
    assert_eq!(hidden.list, FieldVisibility::Hidden);
    assert!(!hidden.filterable);
    assert!(!hidden.exportable);

    let form = FieldSpec::text("f").form_only();
    assert_eq!(form.list, FieldVisibility::Hidden);
    assert_eq!(form.form, FieldVisibility::ReadWrite);
    assert!(form.importable);
    assert!(!form.exportable);
}

#[tokio::test]
async fn create_applies_declared_default_before_validation() {
    let store = Arc::new(MemoryJsonStore::new());
    let rt = items_runtime(store);
    let created = rt
        .create(
            &items_admin(),
            "items",
            Record {
                id: RecordId::new("i1"),
                data: json!({ "id": "i1", "owner_id": "alice", "title": "Hello" }),
            },
        )
        .await
        .expect("create");
    assert_eq!(created.data["status"], json!("draft"));
}

#[tokio::test]
async fn create_rejects_missing_required_field() {
    let store = Arc::new(MemoryJsonStore::new());
    let rt = items_runtime(store.clone());
    let err = rt
        .create(
            &items_admin(),
            "items",
            Record {
                id: RecordId::new("i2"),
                data: json!({ "id": "i2", "owner_id": "alice" }),
            },
        )
        .await
        .expect_err("missing title");
    match err {
        AdminError::Validation(issues) => {
            assert!(
                issues
                    .iter()
                    .any(|i| i.field == "title" && i.code == "required"),
                "{issues:?}"
            );
        }
        other => panic!("expected Validation, got {other}"),
    }
    assert!(
        store.find(&RecordId::new("i2")).await.unwrap().is_none(),
        "provider must not be called on validation failure"
    );
}

#[tokio::test]
async fn patch_preserves_required_field_when_absent() {
    let store = Arc::new(MemoryJsonStore::new());
    store.insert_json(
        "i3",
        json!({
            "id": "i3",
            "owner_id": "alice",
            "title": "Keep",
            "status": "draft",
        }),
    );
    let rt = items_runtime(store);
    let updated = rt
        .patch(
            &items_admin(),
            "items",
            &RecordId::new("i3"),
            json!({ "status": "open" }),
        )
        .await
        .expect("patch");
    assert_eq!(updated.data["title"], json!("Keep"));
    assert_eq!(updated.data["status"], json!("open"));
}

#[tokio::test]
async fn patch_rejects_explicit_null_for_non_nullable() {
    let store = Arc::new(MemoryJsonStore::new());
    store.insert_json(
        "i4",
        json!({
            "id": "i4",
            "owner_id": "alice",
            "title": "Keep",
            "status": "draft",
        }),
    );
    let rt = items_runtime(store);
    let err = rt
        .patch(
            &items_admin(),
            "items",
            &RecordId::new("i4"),
            json!({ "title": null }),
        )
        .await
        .expect_err("null title");
    match err {
        AdminError::Validation(issues) => {
            assert!(
                issues
                    .iter()
                    .any(|i| i.field == "title" && i.code == "required"),
                "{issues:?}"
            );
        }
        other => panic!("expected Validation, got {other}"),
    }
}

#[tokio::test]
async fn validation_maps_to_structured_web_envelope() {
    let store = Arc::new(MemoryJsonStore::new());
    let rt = items_runtime(store);
    let err = rt
        .create(
            &items_admin(),
            "items",
            Record {
                id: RecordId::new("i5"),
                data: json!({ "id": "i5", "owner_id": "alice" }),
            },
        )
        .await
        .expect_err("missing title");
    let web: WebError = err.into();
    let response = web.into_response();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["code"], "validation_failed");
    assert_eq!(body["error"], "validation failed");
    assert_eq!(body["message"], "validation failed");
    assert_eq!(body["details"]["validation"][0]["field"], json!("title"));
    assert_eq!(body["details"]["validation"][0]["code"], json!("required"));
}
