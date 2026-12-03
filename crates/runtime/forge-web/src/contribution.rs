//! Module contribution slots for HTTP routes (ADR-021).

use crate::Router;

/// Authenticated / protected routes merged by the host behind auth middleware.
#[derive(Default, Clone)]
pub struct RouterContribution {
    pub router: Router,
}

impl RouterContribution {
    pub fn from_router(router: Router) -> Self {
        Self { router }
    }

    pub fn merge(&mut self, other: Self) {
        self.router = self.router.clone().merge(other.router);
    }
}

/// Unauthenticated routes (login, captcha, …) merged by the host without auth.
#[derive(Default, Clone)]
pub struct PublicRouterContribution {
    pub router: Router,
}

impl PublicRouterContribution {
    pub fn from_router(router: Router) -> Self {
        Self { router }
    }

    pub fn merge(&mut self, other: Self) {
        self.router = self.router.clone().merge(other.router);
    }
}
