use forge_admin_runtime::{
    project_saved_view, AdminFieldSpec, AdminPrincipal, AdminRuntime, MemoryJsonStore,
    MemorySavedViewStore, PermissionPolicy, ResourceDefinition, SavedViewCreate,
    SavedViewVisibility, SAVED_VIEW_SHARE_PERMISSION,
};
use forge_admin_system::SharedSavedViews;
use serde_json::json;
use std::sync::Arc;

fn notes_spec() -> forge_admin_runtime::AdminResourceSpec {
    ResourceDefinition::new("notes", "notes.access")
        .action("create", "notes.create")
        .fields(["id", "owner_id", "title", "internal_score"])
        .field_permission("internal_score", "notes.field.internal_score")
        .into_admin_spec()
}

fn alice() -> AdminPrincipal {
    AdminPrincipal::new(
        "alice",
        [
            "notes.access",
            "notes.create",
            "notes.field.internal_score",
            SAVED_VIEW_SHARE_PERMISSION,
        ],
    )
}

fn bob() -> AdminPrincipal {
    AdminPrincipal::new("bob", ["notes.access", "notes.create"])
}

fn runtime_and_store() -> (AdminRuntime<PermissionPolicy>, SharedSavedViews) {
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime
        .register(notes_spec(), Arc::new(MemoryJsonStore::new()))
        .expect("register");
    (runtime, MemorySavedViewStore::shared() as SharedSavedViews)
}

#[tokio::test]
async fn private_views_are_isolated_by_actor() {
    let (runtime, store) = runtime_and_store();
    let alice_view = runtime
        .create_saved_view(
            store.as_ref(),
            &alice(),
            SavedViewCreate {
                resource_id: "notes".into(),
                name: "Alice private".into(),
                visibility: Some(SavedViewVisibility::Private),
                columns: vec!["title".into()],
                filters: json!({}),
                sort: vec!["title".into()],
            },
        )
        .await
        .expect("create");

    let bob_list = runtime
        .list_saved_views(store.as_ref(), &bob(), "notes")
        .await
        .expect("list");
    assert!(
        !bob_list.iter().any(|v| v.id == alice_view.id),
        "bob must not see alice private view"
    );

    let alice_list = runtime
        .list_saved_views(store.as_ref(), &alice(), "notes")
        .await
        .expect("list");
    assert!(alice_list.iter().any(|v| v.id == alice_view.id));
}

#[tokio::test]
async fn shared_views_require_explicit_share_permission() {
    let (runtime, store) = runtime_and_store();
    let denied = runtime
        .create_saved_view(
            store.as_ref(),
            &bob(),
            SavedViewCreate {
                resource_id: "notes".into(),
                name: "Shared attempt".into(),
                visibility: Some(SavedViewVisibility::Shared),
                columns: vec!["title".into()],
                filters: json!({}),
                sort: vec![],
            },
        )
        .await;
    assert!(denied.is_err(), "bob lacks share permission");

    let shared = runtime
        .create_saved_view(
            store.as_ref(),
            &alice(),
            SavedViewCreate {
                resource_id: "notes".into(),
                name: "Team inbox".into(),
                visibility: Some(SavedViewVisibility::Shared),
                columns: vec!["title".into()],
                filters: json!({ "title": "hello" }),
                sort: vec!["-title".into()],
            },
        )
        .await
        .expect("shared create");

    let bob_list = runtime
        .list_saved_views(store.as_ref(), &bob(), "notes")
        .await
        .expect("list");
    assert!(bob_list.iter().any(|v| v.id == shared.id));
}

#[tokio::test]
async fn filter_and_sort_fields_revalidated() {
    let (runtime, store) = runtime_and_store();
    let err = runtime
        .create_saved_view(
            store.as_ref(),
            &alice(),
            SavedViewCreate {
                resource_id: "notes".into(),
                name: "bad filter".into(),
                visibility: None,
                columns: vec!["title".into()],
                filters: json!({ "internal_score": 1 }),
                sort: vec![],
            },
        )
        .await;
    // alice can read internal_score; create should succeed
    assert!(err.is_ok());

    let denied = runtime
        .create_saved_view(
            store.as_ref(),
            &bob(),
            SavedViewCreate {
                resource_id: "notes".into(),
                name: "denied filter".into(),
                visibility: None,
                columns: vec!["title".into()],
                filters: json!({ "internal_score": 1 }),
                sort: vec![],
            },
        )
        .await;
    assert!(denied.is_err(), "bob cannot filter on denied field");

    let bad_sort = runtime
        .create_saved_view(
            store.as_ref(),
            &bob(),
            SavedViewCreate {
                resource_id: "notes".into(),
                name: "denied sort".into(),
                visibility: None,
                columns: vec!["title".into()],
                filters: json!({}),
                sort: vec!["internal_score".into()],
            },
        )
        .await;
    assert!(bad_sort.is_err(), "bob cannot sort on denied field");
}

#[tokio::test]
async fn hidden_field_fails_projection_safely() {
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime
        .register(notes_spec(), Arc::new(MemoryJsonStore::new()))
        .expect("register");
    let store = MemorySavedViewStore::shared();

    let view = runtime
        .create_saved_view(
            store.as_ref(),
            &alice(),
            SavedViewCreate {
                resource_id: "notes".into(),
                name: "with title".into(),
                visibility: Some(SavedViewVisibility::Private),
                columns: vec!["title".into()],
                filters: json!({}),
                sort: vec![],
            },
        )
        .await
        .expect("create");

    let hidden = ResourceDefinition::new("notes", "notes.access")
        .action("create", "notes.create")
        .fields(["id", "owner_id", "internal_score"])
        .field_permission("internal_score", "notes.field.internal_score")
        .into_admin_spec()
        .field(AdminFieldSpec::text("title").hidden());
    let mut runtime2 = AdminRuntime::new(PermissionPolicy::new());
    runtime2
        .register(hidden.clone(), Arc::new(MemoryJsonStore::new()))
        .expect("register");

    let projected = project_saved_view(&hidden, &alice(), &view);
    assert!(
        projected.is_err(),
        "projection must fail closed when a column became hidden"
    );

    let listed = runtime2
        .list_saved_views(store.as_ref(), &alice(), "notes")
        .await
        .expect("list");
    assert!(listed.is_empty());
}

#[tokio::test]
async fn deleting_resource_invalidates_saved_views() {
    let (runtime, store) = runtime_and_store();
    runtime
        .create_saved_view(
            store.as_ref(),
            &alice(),
            SavedViewCreate {
                resource_id: "notes".into(),
                name: "to drop".into(),
                visibility: None,
                columns: vec!["title".into()],
                filters: json!({}),
                sort: vec![],
            },
        )
        .await
        .expect("create");

    let n = runtime
        .invalidate_saved_views_for_resource(store.as_ref(), "notes")
        .await
        .expect("invalidate");
    assert_eq!(n, 1);

    let listed = runtime
        .list_saved_views(store.as_ref(), &alice(), "notes")
        .await
        .expect("list");
    assert!(listed.is_empty());
}
