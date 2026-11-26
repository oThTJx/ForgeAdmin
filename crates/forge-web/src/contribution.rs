use crate::router::Router;

/// Module contribution type — Capability-side only (ADR-004/005).
#[derive(Clone, Default)]
pub struct WebContribution {
    pub router: Router,
}

impl WebContribution {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn router(mut self, router: Router) -> Self {
        self.router = router;
        self
    }

    pub fn merge(mut self, other: WebContribution) -> Self {
        self.router = self.router.merge(other.router);
        self
    }
}
