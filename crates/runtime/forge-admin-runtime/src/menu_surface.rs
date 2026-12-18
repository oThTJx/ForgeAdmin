use serde::{Deserialize, Deserializer, Serialize};

/// Identity-domain classification carried by every menu row (ADR-030 amendment).
///
/// Read-side parsing fails closed: an unknown or absent value is `Control`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MenuSurface {
    /// Control plane only; never product capability or tenant grantable.
    #[default]
    Control,
    /// Shared tenant/platform foundation; locked into every tenant shell.
    Base,
    /// Product capability; selected per product and granted through roles.
    Capability,
}

impl<'de> Deserialize<'de> for MenuSurface {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = Option::<String>::deserialize(deserializer)?;
        Ok(raw
            .as_deref()
            .map(Self::parse_or_control)
            .unwrap_or(Self::Control))
    }
}

impl MenuSurface {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Control => "control",
            Self::Base => "base",
            Self::Capability => "capability",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "control" => Some(Self::Control),
            "base" => Some(Self::Base),
            "capability" => Some(Self::Capability),
            _ => None,
        }
    }

    pub fn parse_or_control(raw: &str) -> Self {
        Self::parse(raw).unwrap_or(Self::Control)
    }
}

impl std::fmt::Display for MenuSurface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
