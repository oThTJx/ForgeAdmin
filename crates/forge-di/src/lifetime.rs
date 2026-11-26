/// Service instance lifetime relative to the container / scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceLifetime {
    /// One instance per container.
    Singleton,
    /// One instance per scope.
    Scoped,
    /// New instance on every resolve.
    Transient,
}

impl ServiceLifetime {
    /// Returns true if `consumer` may depend on `dependency` (direct edge).
    pub fn allows_dependency(self, dependency: Self) -> bool {
        !matches!(
            (self, dependency),
            (ServiceLifetime::Singleton, ServiceLifetime::Scoped)
        )
    }
}
