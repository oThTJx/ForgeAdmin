//! Module contribution slots for HTTP routes (ADR-021 / ADR-025 / ADR-029).

use crate::catalog::RouteCatalog;
use axum::Router;

/// Authenticated / protected routes merged by the host behind auth middleware.
#[derive(Default, Clone)]
pub struct RouterContribution {
    pub router: Router,
    pub catalog: RouteCatalog,
}

impl RouterContribution {
    pub fn new(router: Router, catalog: RouteCatalog) -> Self {
        Self { router, catalog }
    }

    pub fn merge(&mut self, other: Self) {
        self.router = self.router.clone().merge(other.router);
        self.catalog.merge(other.catalog);
    }
}

/// Unauthenticated routes (login, captcha, …) merged by the host without auth.
#[derive(Default, Clone)]
pub struct PublicRouterContribution {
    pub router: Router,
    pub catalog: RouteCatalog,
}

impl PublicRouterContribution {
    pub fn new(router: Router, catalog: RouteCatalog) -> Self {
        Self { router, catalog }
    }

    pub fn merge(&mut self, other: Self) {
        self.router = self.router.clone().merge(other.router);
        self.catalog.merge(other.catalog);
    }
}

/// Member-authenticated routes (Bearer-only; ADR-029).
#[derive(Default, Clone)]
pub struct MemberRouterContribution {
    pub router: Router,
    pub catalog: RouteCatalog,
}

impl MemberRouterContribution {
    pub fn new(router: Router, catalog: RouteCatalog) -> Self {
        Self { router, catalog }
    }

    pub fn merge(&mut self, other: Self) {
        self.router = self.router.clone().merge(other.router);
        self.catalog.merge(other.catalog);
    }
}

/// Collapse `{param}` path segments to `{}` so `/a/{x}` and `/a/{y}` collide.
pub fn normalize_route_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut chars = path.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            while chars.peek().is_some_and(|x| *x != '}') {
                let _ = chars.next();
            }
            let _ = chars.next(); // closing `}`
            out.push_str("{}");
        } else {
            out.push(c);
        }
    }
    out
}
