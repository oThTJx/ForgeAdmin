//! Module contribution slots for HTTP routes (ADR-021 / ADR-025).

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
