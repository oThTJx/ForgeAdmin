//! Template migration registry (empty — product hosts own frozen SQL).

/// Ordered host migrations. Starts empty in the scaffold.
pub fn all() -> &'static [()] {
    &[]
}
