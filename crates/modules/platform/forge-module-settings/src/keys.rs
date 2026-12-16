//! Typed settings keys owned by this module.

use forge_contracts::settings::{SettingsKey, SettingsScope};

/// Product runtime switches. Deployment facts stay in profile / environment /
/// Cargo features, never here.
pub fn settings_keys() -> Vec<SettingsKey> {
    vec![multi_app_enabled()]
}

/// ADR-030 W3 consumes this key; the settings module owns it.
pub fn multi_app_enabled() -> SettingsKey {
    SettingsKey::bool("ui.multi_app.enabled", SettingsScope::Deployment, false)
        .group("ui")
        .title_i18n("多应用入口", "Multi-application access")
        .description("Show the application picker and switcher after login.")
}
