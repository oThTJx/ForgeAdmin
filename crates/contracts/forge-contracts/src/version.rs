use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;

/// Semver-like platform API version (major.minor.patch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlatformVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl PlatformVersion {
    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Compatible when major matches and `(minor, patch) >= required`.
    pub fn is_compatible_with(&self, required: &Self) -> bool {
        self.major == required.major && (*self) >= *required
    }
}

impl fmt::Display for PlatformVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl PartialOrd for PlatformVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PlatformVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch))
    }
}

/// Stability classification for public platform contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompatibilityLevel {
    Stable,
    Beta,
    Experimental,
    Internal,
}

/// Current Forge platform API version published by this crate.
pub const PLATFORM_API_VERSION: PlatformVersion = PlatformVersion::new(1, 0, 0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_ord() {
        let a = PlatformVersion::new(1, 0, 0);
        let b = PlatformVersion::new(1, 2, 0);
        assert_eq!(a.to_string(), "1.0.0");
        assert!(b > a);
        assert!(b.is_compatible_with(&a));
        assert!(!a.is_compatible_with(&PlatformVersion::new(2, 0, 0)));
    }
}
