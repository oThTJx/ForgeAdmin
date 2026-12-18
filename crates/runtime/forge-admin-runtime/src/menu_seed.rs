//! Menu seed records contributed by capability modules and host extensions.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::AuditSink;

fn default_true() -> bool {
    true
}

/// Menu seed persisted by the system catalog (public fields only; no `admin_edited`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuSeed {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    /// Per-locale titles; falls back to `title` when the locale is missing.
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    /// `dir` | `menu` | `button` | `link`
    pub menu_type: String,
    /// Menu surface classification (`control` | `base` | `capability`).
    #[serde(default)]
    pub surface: Option<crate::MenuSurface>,
    /// Route path for menu/link items (optional for dirs).
    pub path: Option<String>,
    /// Frontend component registry key (authority for page wiring).
    pub component_key: Option<String>,
    pub permission: Option<String>,
    /// Iconify id (`ri:…` / `lucide:…`).
    pub icon: Option<String>,
    pub redirect: Option<String>,
    pub active_path: Option<String>,
    pub link_url: Option<String>,
    #[serde(default)]
    pub iframe: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default = "default_true")]
    pub keep_alive: bool,
    #[serde(default)]
    pub fixed_tab: bool,
    #[serde(default)]
    pub hide_tab: bool,
    #[serde(default = "default_true")]
    pub always_show: bool,
    #[serde(default)]
    pub badge_dot: bool,
    pub badge_text: Option<String>,
    #[serde(default)]
    pub query_params: BTreeMap<String, String>,
    pub description: Option<String>,
    pub sort: i32,
    /// Stable owner module/host id (`forge.module.*` / `forge.host.*`).
    pub owner_id: String,
}

impl Default for MenuSeed {
    fn default() -> Self {
        Self {
            id: String::new(),
            parent_id: None,
            title: String::new(),
            title_i18n: BTreeMap::new(),
            menu_type: "menu".into(),
            surface: None,
            path: None,
            component_key: None,
            permission: None,
            icon: None,
            redirect: None,
            active_path: None,
            link_url: None,
            iframe: false,
            enabled: true,
            visible: true,
            keep_alive: true,
            fixed_tab: false,
            hide_tab: false,
            always_show: true,
            badge_dot: false,
            badge_text: None,
            query_params: BTreeMap::new(),
            description: None,
            sort: 0,
            owner_id: String::new(),
        }
    }
}

/// Picker / login metadata for one application (not a navigation menu node).
///
/// `includes` declares shell packs projected into this app's sidebar / allowlist.
#[derive(Debug, Clone)]
pub struct ApplicationSurface {
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub icon: Option<String>,
    pub sort: i32,
    /// Landing path after login / pick / switch (must be non-empty).
    pub home_path: String,
    pub includes: crate::ShellIncludes,
}

/// Build a per-locale title map (`zh-CN`, `en-US`).
pub fn i18n_map(zh: impl Into<String>, en: impl Into<String>) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("zh-CN".into(), zh.into());
    m.insert("en-US".into(), en.into());
    m
}

/// Build a hidden `button` node carrying one permission code.
///
/// Buttons are grant targets only: they never route and never mount a page, so
/// `path` / `component_key` stay empty and `visible` / `keep_alive` /
/// `always_show` are off (the same normalization `MenuWrite` / the migration
/// apply to `button` rows).
pub fn button_seed(
    parent_id: impl Into<String>,
    permission: impl Into<String>,
    title_zh: impl Into<String>,
    title_en: impl Into<String>,
    sort: i32,
    owner_id: impl Into<String>,
    surface: crate::MenuSurface,
) -> MenuSeed {
    let parent_id = parent_id.into();
    let permission = permission.into();
    let title_zh = title_zh.into();
    MenuSeed {
        id: format!("button:{permission}"),
        parent_id: Some(parent_id),
        title: title_zh.clone(),
        title_i18n: i18n_map(title_zh, title_en.into()),
        menu_type: "button".into(),
        surface: Some(surface),
        permission: Some(permission),
        sort,
        owner_id: owner_id.into(),
        visible: false,
        keep_alive: false,
        always_show: false,
        ..MenuSeed::default()
    }
}

/// Audit sink bound in host DI so write routes can record entries.
pub type SharedAudit = Arc<dyn AuditSink>;

/// Append one audit row from a route; a failure fails the request.
#[cfg(feature = "web")]
pub async fn append_audit(
    sink: &dyn AuditSink,
    actor_user_id: Option<&str>,
    resource_id: &str,
    record_id: Option<&str>,
    action: &str,
    before: Option<serde_json::Value>,
    after: Option<serde_json::Value>,
) -> Result<(), forge_web_axum::WebError> {
    use crate::AuditEntry;
    sink.append(AuditEntry::new(
        actor_user_id.map(str::to_string),
        resource_id,
        record_id.map(str::to_string),
        action,
        before,
        after,
    ))
    .await
    .map_err(forge_web_axum::WebError::Internal)
}
