use forge_web::{HandlerFn, Json, OpenApiBuilder, OpenApiInfo, OperationDoc, Router};
use http::Method;

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

async fn get_item() -> Json<serde_json::Value> {
    Json(serde_json::json!({}))
}

#[test]
fn openapi_lists_routes_and_path_params() {
    let router = Router::new()
        .get("/health", HandlerFn::new(health))
        .get("/items/{id}", HandlerFn::new(get_item));

    let doc = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0").description("slice"))
        .operation(
            Method::GET,
            "/health",
            OperationDoc::new().summary("Health").tag("ops"),
        )
        .build(&router);

    assert_eq!(doc["openapi"], "3.0.3");
    assert_eq!(doc["info"]["title"], "demo");
    assert!(doc["paths"]["/health"]["get"]["summary"]
        .as_str()
        .unwrap()
        .contains("Health"));
    assert_eq!(
        doc["paths"]["/items/{id}"]["get"]["parameters"][0]["name"],
        "id"
    );
}

#[test]
fn openapi_includes_refine_list_query_params() {
    let router = Router::new().get("/admin/notes", HandlerFn::new(health));
    let doc = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0"))
        .operation(
            Method::GET,
            "/admin/notes",
            OperationDoc::new()
                .summary("List")
                .refine_list_query()
                .query_param("title", "eq filter"),
        )
        .build(&router);
    let params = doc["paths"]["/admin/notes"]["get"]["parameters"]
        .as_array()
        .expect("params");
    let names: Vec<_> = params.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"_start"));
    assert!(names.contains(&"_sort"));
    assert!(names.contains(&"title"));
}
