use forge_contracts::web::{RouteDoc, RouteDocBuilder};
use forge_web::{
    HandlerFn, Json, Method, OpenApiBuilder, OpenApiError, OpenApiInfo, OperationDoc, Router,
};
use serde_json::json;

async fn ok() -> Json<serde_json::Value> {
    Json(json!({ "ok": true }))
}

#[test]
fn named_preserves_method_and_pattern() {
    let router = Router::new().named(
        "items.list",
        Method::GET,
        "/items",
        HandlerFn::new(ok),
    );
    let route = &router.routes()[0];
    assert_eq!(route.name.as_deref(), Some("items.list"));
    assert_eq!(route.method, Method::GET);
    assert_eq!(route.pattern.as_ref(), "/items");
}

#[test]
fn duplicate_route_paths_fail_checked_build() {
    let router = Router::new()
        .get("/items", HandlerFn::new(ok))
        .get("/items", HandlerFn::new(ok));
    let err = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0"))
        .operation(
            Method::GET,
            "/items",
            OperationDoc::new()
                .operation_id("listItems")
                .summary("List"),
        )
        .build_checked(&router)
        .expect_err("duplicate routes");
    assert!(matches!(err, OpenApiError::DuplicateRoute { .. }));
}

#[test]
fn missing_operation_metadata_fails() {
    let router = Router::new().get("/health", HandlerFn::new(ok));
    let err = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0"))
        .build_checked(&router)
        .expect_err("missing op");
    assert!(matches!(err, OpenApiError::MissingOperation { .. }));
}

#[test]
fn orphan_operation_docs_fail() {
    let router = Router::new().get("/health", HandlerFn::new(ok));
    let err = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0"))
        .operation(
            Method::GET,
            "/health",
            OperationDoc::new().operation_id("health").summary("Health"),
        )
        .operation(
            Method::GET,
            "/missing",
            OperationDoc::new().operation_id("missing").summary("Gone"),
        )
        .build_checked(&router)
        .expect_err("orphan op");
    assert!(matches!(err, OpenApiError::OrphanOperation { .. }));
}

#[test]
fn unregistered_response_schema_fails() {
    let router = Router::new().get("/items", HandlerFn::new(ok));
    let err = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0"))
        .operation(
            Method::GET,
            "/items",
            OperationDoc::new()
                .operation_id("listItems")
                .json_response("200", "ItemList"),
        )
        .build_checked(&router)
        .expect_err("unknown schema");
    assert!(matches!(err, OpenApiError::UnregisteredSchema { .. }));
}

#[test]
fn bearer_auth_requires_permission() {
    let router = Router::new().get("/admin/notes", HandlerFn::new(ok));
    let err = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0"))
        .operation(
            Method::GET,
            "/admin/notes",
            OperationDoc::new()
                .operation_id("listNotes")
                .bearer_auth()
                .summary("List"),
        )
        .build_checked(&router)
        .expect_err("permission required");
    assert!(matches!(err, OpenApiError::MissingPermission { .. }));
}

#[test]
fn documented_route_roundtrip_passes() {
    let doc = RouteDocBuilder::new("GET", "/health")
        .operation_id("healthCheck")
        .summary("Liveness")
        .tag("ops")
        .build()
        .expect("route doc");
    let router = Router::new().documented_route(doc, HandlerFn::new(ok));
    let value = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0"))
        .build_checked(&router)
        .expect("checked build");
    assert_eq!(
        value["paths"]["/health"]["get"]["operationId"],
        "healthCheck"
    );
}

#[test]
fn route_doc_builder_enforces_permission_for_bearer() {
    let err = RouteDocBuilder::new("GET", "/admin/x")
        .operation_id("getX")
        .bearer_auth()
        .build()
        .expect_err("permission");
    assert!(matches!(
        err,
        forge_contracts::web::RouteDocError::MissingPermission { .. }
    ));
}

#[test]
fn checked_build_accepts_complete_catalog() {
    let router = Router::new()
        .get("/health", HandlerFn::new(ok))
        .get("/admin/notes", HandlerFn::new(ok));
    let doc = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0"))
        .with_schema("NoteList", json!({ "type": "object" }))
        .operation(
            Method::GET,
            "/health",
            OperationDoc::new()
                .operation_id("health")
                .summary("Health")
                .tag("ops"),
        )
        .operation(
            Method::GET,
            "/admin/notes",
            OperationDoc::new()
                .operation_id("listNotes")
                .summary("List")
                .bearer_auth()
                .permission("notes.access")
                .json_response("200", "NoteList"),
        )
        .build_checked(&router)
        .expect("ok");
    assert_eq!(
        doc["paths"]["/admin/notes"]["get"]["operationId"],
        "listNotes"
    );
    let _keep: RouteDoc = RouteDocBuilder::new("GET", "/health")
        .operation_id("health")
        .build()
        .unwrap();
}
