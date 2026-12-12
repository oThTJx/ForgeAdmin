//! Cross-family route collision checks for member_routes (ADR-029).

use axum::Router;
use forge_assembly::ModuleContributions;
use forge_web_axum::{
    normalize_route_path, MemberRouterContribution, PublicRouterContribution, RouteCatalog,
    RouterContribution,
};
use axum::http::Method;

#[test]
fn normalize_collapses_parameter_names() {
    assert_eq!(
        normalize_route_path("/a/{x}"),
        normalize_route_path("/a/{y}")
    );
    assert_eq!(normalize_route_path("/a/{id}/b/{name}"), "/a/{}/b/{}");
}

#[test]
fn validate_rejects_cross_family_path_collision() {
    let mut contrib = ModuleContributions::default();
    contrib.public_routes = PublicRouterContribution::new(
        Router::new(),
        RouteCatalog::new().route(Method::GET, "/a/{x}"),
    );
    contrib.member_routes = MemberRouterContribution::new(
        Router::new(),
        RouteCatalog::new().route(Method::GET, "/a/{y}"),
    );
    let err = contrib.validate().expect_err("public ∩ member must fail");
    assert!(
        err.to_string().contains("route collision") || err.to_string().contains("/a/{}"),
        "{err}"
    );

    let mut contrib = ModuleContributions::default();
    contrib.protected_routes = RouterContribution::new(
        Router::new(),
        RouteCatalog::new().route(Method::POST, "/b/{id}"),
    );
    contrib.member_routes = MemberRouterContribution::new(
        Router::new(),
        RouteCatalog::new().route(Method::POST, "/b/{other}"),
    );
    let err = contrib
        .validate()
        .expect_err("protected ∩ member must fail");
    assert!(
        err.to_string().contains("route collision") || err.to_string().contains("/b/{}"),
        "{err}"
    );
}

#[test]
fn validate_allows_same_path_different_method() {
    let mut contrib = ModuleContributions::default();
    contrib.public_routes = PublicRouterContribution::new(
        Router::new(),
        RouteCatalog::new().route(Method::GET, "/member/auth/login"),
    );
    contrib.member_routes = MemberRouterContribution::new(
        Router::new(),
        RouteCatalog::new().route(Method::POST, "/member/auth/login"),
    );
    contrib.validate().expect("different methods ok");
}
