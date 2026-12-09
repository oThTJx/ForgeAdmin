//! Slim `[ai]` profile section for the unified model gateway.

use forge_compose::ProfileManifest;
use serde::Deserialize;

/// Product `[ai]` table after unified-gateway cutover.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AiProfileSection {
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Named bootstrap seed id (`default` / empty / `none`).
    #[serde(default = "default_bootstrap_seed")]
    pub bootstrap_seed: String,
}

fn default_enabled() -> bool {
    true
}

fn default_bootstrap_seed() -> String {
    "default".into()
}

impl Default for AiProfileSection {
    fn default() -> Self {
        Self {
            enabled: true,
            bootstrap_seed: default_bootstrap_seed(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiProfileError {
    #[error("invalid [ai] profile: {0}")]
    Invalid(String),
}

/// Parse optional `[ai]` from a raw TOML value (e.g. `ResolvedProfile.ai`).
///
/// Absent value → `Ok(None)`.
pub fn load_ai_profile_value(
    raw: Option<&toml::Value>,
) -> Result<Option<AiProfileSection>, AiProfileError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let section: AiProfileSection = raw
        .clone()
        .try_into()
        .map_err(|e| AiProfileError::Invalid(format!("{e}")))?;
    validate_bootstrap_seed(&section.bootstrap_seed)?;
    // Reject leftover single-policy keys if present as sibling tables under [ai].
    if let Some(table) = raw.as_table() {
        for banned in [
            "purposes",
            "providers",
            "models",
            "limits",
            "default",
            "gateway_url",
        ] {
            if table.contains_key(banned) {
                return Err(AiProfileError::Invalid(format!(
                    "legacy key `[ai].{banned}` is no longer supported; use enabled/bootstrap_seed only"
                )));
            }
        }
    }
    Ok(Some(section))
}

/// Parse optional `[ai]` from a profile manifest. Absent section → `Ok(None)`.
pub fn load_ai_profile(
    manifest: &ProfileManifest,
) -> Result<Option<AiProfileSection>, AiProfileError> {
    load_ai_profile_value(manifest.ai.as_ref())
}

fn validate_bootstrap_seed(seed: &str) -> Result<(), AiProfileError> {
    match seed {
        "default" | "none" | "" => Ok(()),
        other => Err(AiProfileError::Invalid(format!(
            "unknown bootstrap_seed `{other}` (expected default|none)"
        ))),
    }
}

impl AiProfileSection {
    pub fn bootstrap_seed_id(&self) -> Option<&str> {
        match self.bootstrap_seed.as_str() {
            "default" => Some("default"),
            "none" | "" => None,
            other => Some(other),
        }
    }
}
