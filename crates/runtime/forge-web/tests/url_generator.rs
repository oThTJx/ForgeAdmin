use forge_web::{HandlerFn, Json, Method, Router, UrlError, UrlGenerator};
use serde_json::json;

async fn ok() -> Json<serde_json::Value> {
    Json(json!({ "ok": true }))
}

fn sample_router() -> Router {
    Router::new()
        .named(
            "user.show",
            Method::GET,
            "/users/{id}",
            HandlerFn::new(ok),
        )
        .named("health", Method::GET, "/health", HandlerFn::new(ok))
}

#[test]
fn relative_encodes_path_parameters() {
    let generator = UrlGenerator::try_from_router(&sample_router()).unwrap();
    assert_eq!(
        generator.relative("user.show", &[("id", "a b/c")]).unwrap(),
        "/users/a%20b%2Fc"
    );
}

#[test]
fn duplicate_names_fail_at_generator_build() {
    let router = Router::new()
        .named("dup", Method::GET, "/a", HandlerFn::new(ok))
        .named("dup", Method::GET, "/b", HandlerFn::new(ok));
    let err = UrlGenerator::try_from_router(&router).unwrap_err();
    assert_eq!(err, UrlError::DuplicateName("dup".into()));
}

#[test]
fn unknown_route_and_param_errors() {
    let generator = UrlGenerator::try_from_router(&sample_router()).unwrap();
    assert_eq!(
        generator.relative("missing", &[]).unwrap_err(),
        UrlError::UnknownRoute("missing".into())
    );
    assert_eq!(
        generator.relative("user.show", &[]).unwrap_err(),
        UrlError::MissingParameter("id".into())
    );
    assert_eq!(
        generator
            .relative("user.show", &[("id", "1"), ("extra", "x")])
            .unwrap_err(),
        UrlError::UnusedParameter("extra".into())
    );
}

#[test]
fn nested_route_paths_and_query_patterns() {
    let nested = Router::new().named(
        "users.show",
        Method::GET,
        "/{id}",
        HandlerFn::new(ok),
    );
    let router = Router::new().nest("/api", nested);
    let generator = UrlGenerator::try_from_router(&router).unwrap();
    assert_eq!(
        generator.relative("users.show", &[("id", "42")]).unwrap(),
        "/api/42"
    );

    let bad = Router::new().named(
        "search",
        Method::GET,
        "/search?q={q}",
        HandlerFn::new(ok),
    );
    assert_eq!(
        UrlGenerator::try_from_router(&bad).unwrap_err(),
        UrlError::InvalidPattern("/search?q={q}".into())
    );
}

#[test]
fn absolute_joins_validated_base() {
    let generator = UrlGenerator::try_from_router(&sample_router())
        .unwrap()
        .with_base("https://example.com/base/")
        .unwrap();
    assert_eq!(
        generator.absolute("user.show", &[("id", "42")]).unwrap(),
        "https://example.com/base/users/42"
    );
}

#[test]
fn invalid_base_url_rejected() {
    let generator = UrlGenerator::try_from_router(&sample_router()).unwrap();
    assert_eq!(
        generator.clone().with_base("not a url").unwrap_err(),
        UrlError::InvalidBaseUrl
    );
    assert_eq!(
        generator.with_base("/relative").unwrap_err(),
        UrlError::InvalidBaseUrl
    );
}
