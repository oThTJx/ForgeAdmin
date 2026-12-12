//! Cross-family route collision checks for member_routes (ADR-029).

use axum::http::Method;
use axum::Router;
use forge_assembly::ModuleContributions;
use forge_web_axum::{
    normalize_route_path, MemberRouterContribution, PublicRouterContribution, RouteCatalog,
    RouterContribution,
};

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
    let contrib = ModuleContributions {
        public_routes: PublicRouterContribution::new(
            Router::new(),
            RouteCatalog::new().route(Method::GET, "/a/{x}"),
        ),
        member_routes: MemberRouterContribution::new(
            Router::new(),
            RouteCatalog::new().route(Method::GET, "/a/{y}"),
        ),
        ..ModuleContributions::default()
    };
    let err = contrib.validate().expect_err("public ∩ member must fail");
    assert!(
        err.to_string().contains("route collision") || err.to_string().contains("/a/{}"),
        "{err}"
    );

    let contrib = ModuleContributions {
        protected_routes: RouterContribution::new(
            Router::new(),
            RouteCatalog::new().route(Method::POST, "/b/{id}"),
        ),
        member_routes: MemberRouterContribution::new(
            Router::new(),
            RouteCatalog::new().route(Method::POST, "/b/{other}"),
        ),
        ..ModuleContributions::default()
    };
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
    let contrib = ModuleContributions {
        public_routes: PublicRouterContribution::new(
            Router::new(),
            RouteCatalog::new().route(Method::GET, "/member/auth/login"),
        ),
        member_routes: MemberRouterContribution::new(
            Router::new(),
            RouteCatalog::new().route(Method::POST, "/member/auth/login"),
        ),
        ..ModuleContributions::default()
    };
    contrib.validate().expect("different methods ok");
}

#[test]
fn merge_rejects_duplicate_routes_in_same_family() {
    let mut left = ModuleContributions {
        protected_routes: RouterContribution::new(
            Router::new(),
            RouteCatalog::new().route(Method::GET, "/a/{x}"),
        ),
        ..ModuleContributions::default()
    };
    let right = ModuleContributions {
        protected_routes: RouterContribution::new(
            Router::new(),
            RouteCatalog::new().route(Method::GET, "/a/{y}"),
        ),
        ..ModuleContributions::default()
    };
    let err = left
        .merge(right)
        .expect_err("same-family duplicate must fail");
    assert!(
        err.to_string().contains("duplicate protected route"),
        "{err}"
    );
}

#[test]
fn validate_rejects_ambiguous_parameter_names_inside_one_catalog() {
    let contrib = ModuleContributions {
        public_routes: PublicRouterContribution::new(
            Router::new(),
            RouteCatalog::new()
                .route(Method::GET, "/a/{x}")
                .route(Method::GET, "/a/{y}"),
        ),
        ..ModuleContributions::default()
    };
    let err = contrib.validate().expect_err("ambiguous route must fail");
    assert!(err.to_string().contains("ambiguous public route"), "{err}");
}
