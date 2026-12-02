use forge_admin_runtime::{
    export_bytes, import_rows, notes_resource, AdminPrincipal, AdminResourceSpec, AdminRuntime,
    MemoryJsonStore, MemoryNotesStore, PermissionPolicy, UserQuery,
};
use forge_contracts::admin::{FieldSpec, FieldValidation};
use std::sync::Arc;

fn runtime(store: Arc<MemoryNotesStore>) -> AdminRuntime<PermissionPolicy> {
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    rt.register(notes_resource(), store).expect("register");
    rt
}

fn seeded() -> (AdminRuntime<PermissionPolicy>, Arc<MemoryNotesStore>) {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "alice", "Alpha", false);
    store.insert("n2", "alice", "Beta", true);
    (runtime(store.clone()), store)
}

fn empty() -> (AdminRuntime<PermissionPolicy>, Arc<MemoryNotesStore>) {
    let store = Arc::new(MemoryNotesStore::new());
    (runtime(store.clone()), store)
}

fn admin() -> AdminPrincipal {
    AdminPrincipal::new(
        "alice",
        [
            "notes.access",
            "notes.scope.all",
            "notes.create",
            "notes.field.internal_score",
        ],
    )
}

#[tokio::test]
async fn export_then_import_round_trips_rows() {
    let (src, _) = seeded();
    let bytes = export_bytes(&src, &admin(), UserQuery::new("notes"))
        .await
        .expect("export");
    assert!(!bytes.is_empty());

    let (dst, _) = empty();
    let (created, failed) = import_rows(&dst, &admin(), "notes", &bytes)
        .await
        .expect("import");
    assert!(failed.is_empty(), "failures: {failed:?}");
    assert_eq!(created, 2);

    let page = dst
        .list(
            &admin(),
            UserQuery {
                resource_id: "notes".into(),
                sort: Some("title".into()),
                ..Default::default()
            },
        )
        .await
        .expect("list");
    assert_eq!(page.total, 2);
    assert_eq!(page.items[0].data["title"], "Alpha");
    assert_eq!(page.items[0].data["published"], false);
}

#[tokio::test]
async fn export_honours_filters() {
    let (rt, _) = seeded();
    let mut query = UserQuery::new("notes");
    query.filters.insert("title".into(), "Beta".into());
    let bytes = export_bytes(&rt, &admin(), query).await.expect("export");

    let (dst, _) = empty();
    let (created, failed) = import_rows(&dst, &admin(), "notes", &bytes)
        .await
        .expect("import");
    assert!(failed.is_empty(), "failures: {failed:?}");
    assert_eq!(created, 1);
}

#[tokio::test]
async fn import_rejects_unknown_column() {
    let (rt, _) = empty();
    let mut wb = rust_xlsxwriter::Workbook::new();
    let sheet = wb.add_worksheet();
    sheet.write_string(0, 0, "id").unwrap();
    sheet.write_string(0, 1, "not_a_field").unwrap();
    let bytes = wb.save_to_buffer().unwrap();

    let err = import_rows(&rt, &admin(), "notes", &bytes)
        .await
        .expect_err("unknown column must fail");
    assert!(err.to_string().contains("not_a_field"), "{err}");
}

#[tokio::test]
async fn import_rejects_invalid_field_value() {
    let store = Arc::new(MemoryJsonStore::new());
    let spec = AdminResourceSpec::new("codes", "codes.access")
        .named_action("create", "codes.create")
        .field(FieldSpec::text("id").required())
        .field(FieldSpec::text("owner_id"))
        .field(
            FieldSpec::text("code").with_validation(FieldValidation {
                max_length: Some(3),
                ..Default::default()
            }),
        );
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    rt.register(spec, store).expect("register");
    let principal = AdminPrincipal::new(
        "alice",
        ["codes.access", "codes.create", "codes.scope.all"],
    );

    let mut wb = rust_xlsxwriter::Workbook::new();
    let sheet = wb.add_worksheet();
    sheet.write_string(0, 0, "id").unwrap();
    sheet.write_string(0, 1, "owner_id").unwrap();
    sheet.write_string(0, 2, "code").unwrap();
    sheet.write_string(1, 0, "c1").unwrap();
    sheet.write_string(1, 1, "alice").unwrap();
    sheet.write_string(1, 2, "TOO_LONG").unwrap();
    let bytes = wb.save_to_buffer().unwrap();

    let (created, failed) = import_rows(&rt, &principal, "codes", &bytes)
        .await
        .expect("import returns per-row failures");
    assert_eq!(created, 0);
    assert_eq!(failed.len(), 1, "{failed:?}");
    let err = failed[0]["error"].as_str().unwrap_or_default();
    assert!(
        err.contains("validation") || err.contains("max_length") || err.contains("code"),
        "{err}"
    );
}
