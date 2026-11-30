use forge_web::{
    HandlerFn, HandlerFnBody, Json, OpenApiBuilder, OpenApiInfo, OperationDoc, Router,
};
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

#[test]
fn openapi_bearer_and_error_envelope_components() {
    let router = Router::new()
        .get("/health", HandlerFn::new(health))
        .get("/admin/notes", HandlerFn::new(health));
    let doc = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0"))
        .with_bearer_auth()
        .with_error_envelope()
        .operation(
            Method::GET,
            "/admin/notes",
            OperationDoc::new().summary("List").bearer_auth(),
        )
        .build(&router);

    assert_eq!(
        doc["components"]["securitySchemes"]["bearerAuth"]["scheme"],
        "bearer"
    );
    assert_eq!(
        doc["components"]["schemas"]["ErrorEnvelope"]["required"][1],
        "code"
    );
    assert_eq!(
        doc["paths"]["/admin/notes"]["get"]["security"][0]["bearerAuth"],
        serde_json::json!([])
    );
    assert_eq!(
        doc["paths"]["/admin/notes"]["get"]["responses"]["401"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/ErrorEnvelope"
    );
}

#[test]
fn openapi_registered_schemas_and_json_refs() {
    let router = Router::new()
        .post(
            "/auth/login",
            HandlerFnBody::new(|Json(_v): Json<serde_json::Value>| async {
                Json(serde_json::json!({}))
            }),
        )
        .get("/admin/users", HandlerFn::new(health));

    let doc = OpenApiBuilder::new(OpenApiInfo::new("demo", "0.1.0"))
        .with_error_envelope()
        .with_schema("LoginRequest", serde_json::json!({ "type": "object" }))
        .with_schema("LoginResponse", serde_json::json!({ "type": "object" }))
        .with_schema("ListEnvelope", serde_json::json!({ "type": "object" }))
        .operation(
            Method::POST,
            "/auth/login",
            OperationDoc::new()
                .json_request("LoginRequest")
                .json_response("200", "LoginResponse"),
        )
        .operation(
            Method::GET,
            "/admin/users",
            OperationDoc::new().json_response("200", "ListEnvelope"),
        )
        .build(&router);

    assert!(doc["components"]["schemas"]["LoginRequest"].is_object());
    assert!(doc["components"]["schemas"]["ListEnvelope"].is_object());
    assert!(doc["components"]["schemas"]["ErrorEnvelope"].is_object());
    assert_eq!(
        doc["paths"]["/auth/login"]["post"]["requestBody"]["content"]["application/json"]["schema"]
            ["$ref"],
        "#/components/schemas/LoginRequest"
    );
    assert_eq!(
        doc["paths"]["/auth/login"]["post"]["responses"]["200"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/LoginResponse"
    );
    assert_eq!(
        doc["paths"]["/admin/users"]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/ListEnvelope"
    );
}
