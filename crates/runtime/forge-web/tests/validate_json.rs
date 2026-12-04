use forge_contracts::web::ValidationIssue;
use forge_kernel::di::ContainerBuilder;
use forge_web::{
    execute_request, rules, HandlerFnBody, Json, RequestParts, RequestValidate, Router,
    ValidatedJson, ValidationError, WebError, WebResponse,
};
use http::{Method, StatusCode};
use serde::Deserialize;
use serde_json::json;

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
            peer: None,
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

#[test]
fn validation_error_envelope_includes_field_details() {
    let err = WebError::Validation(vec![ValidationIssue::new(
        "title",
        "required",
        "must not be null",
    )]);
    let response = WebResponse::from_error(&err);
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
    let forge_web::ResponseBody::Bytes(bytes) = response.body else {
        panic!("expected JSON body");
    };
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        body,
        json!({
            "error": "validation failed",
            "code": "validation_failed",
            "message": "validation failed",
            "details": {
                "validation": [
                    {"field": "title", "code": "required", "message": "must not be null"}
                ]
            }
        })
    );
}

#[test]
fn non_validation_envelopes_omit_details_validation() {
    for err in [
        WebError::Unauthorized("missing".into()),
        WebError::Forbidden("nope".into()),
        WebError::Internal("secret".into()),
    ] {
        let response = WebResponse::from_error(&err);
        let forge_web::ResponseBody::Bytes(bytes) = response.body else {
            panic!("expected JSON body");
        };
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(
            body.get("details")
                .and_then(|d| d.get("validation"))
                .is_none(),
            "unexpected details.validation for {}: {body}",
            err.code()
        );
    }
}
