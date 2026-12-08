//! Menu seed records contributed by capability modules and host extensions.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::AuditSink;

/// Menu / button seed persisted by the system catalog.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuSeed {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    /// Per-locale titles; falls back to `title` when the locale is missing.
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    /// Route path for menu items (optional for dirs/buttons).
    pub path: Option<String>,
    /// Frontend component registry key (authority for page wiring).
    pub component_key: Option<String>,
    pub permission: Option<String>,
    /// `dir` | `menu` | `button`
    pub menu_type: String,
    pub sort: i32,
    /// Stable owner module/extension id (`forge.module.*` / `forge.extension.*`).
    pub owner_id: String,
}

/// Build a per-locale title map (`zh-CN`, `en-US`).
pub fn i18n_map(zh: impl Into<String>, en: impl Into<String>) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("zh-CN".into(), zh.into());
    m.insert("en-US".into(), en.into());
    m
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
