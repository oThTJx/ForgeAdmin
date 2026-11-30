use forge_kernel::di::ContainerBuilder;
use forge_web::{
    execute_request, rules, HandlerFnBody, Json, RequestParts, RequestValidate, Router,
    ValidatedJson, ValidationError,
};
use http::{Method, StatusCode};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct CreateUser {
    name: String,
}

impl RequestValidate for CreateUser {
    fn validate(&self) -> Result<(), Vec<ValidationError>> {
        rules::collect([
            rules::required_str("name", &self.name),
            rules::max_len("name", &self.name, 8),
        ])
    }
}

async fn create(ValidatedJson(input): ValidatedJson<CreateUser>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "name": input.name }))
}

fn env_post(container: &forge_kernel::di::Container, body: &str) -> forge_web::RequestEnv {
    let scope = container.create_scope().unwrap();
    forge_web::RequestEnv::new(
        RequestParts {
            method: Method::POST,
            uri: "/users".parse().unwrap(),
            headers: Default::default(),
            path_params: Default::default(),
        },
        bytes::Bytes::from(body.to_string()),
        container.clone(),
        scope,
    )
}

#[tokio::test]
async fn validated_json_rejects_empty_name() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new().post("/users", HandlerFnBody::new(create));
    let response =
        execute_request(&container, &router, env_post(&container, r#"{"name":""}"#)).await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn validated_json_accepts_ok_name() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new().post("/users", HandlerFnBody::new(create));
    let response = execute_request(
        &container,
        &router,
        env_post(&container, r#"{"name":"ada"}"#),
    )
    .await;
    assert_eq!(response.status, StatusCode::OK);
}
