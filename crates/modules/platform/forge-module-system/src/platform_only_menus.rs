//! Menu grantability by surface (design 2026-12-17 §3).
//!
//! `MenuRecord.surface == Control` is the sole authority: control-plane menus
//! must never be granted to a tenant role. There is no parallel id blacklist.

use crate::catalog::MenuRecord;
use crate::MenuSurface;
use std::collections::HashMap;

/// Reject a tenant-role grant list that names a `control`-surface menu.
pub fn validate_tenant_menu_grants(
    menus: &[MenuRecord],
    menu_ids: &[String],
) -> Result<(), String> {
    let by_id: HashMap<&str, &MenuRecord> = menus
        .iter()
        .map(|menu| (menu.id.as_str(), menu))
        .collect();
    if let Some(id) = menu_ids.iter().find(|id| {
        by_id
            .get(id.as_str())
            .is_some_and(|menu| menu.surface == MenuSurface::Control)
    }) {
        return Err(format!("platform_only_menu: {id}"));
    }
    Ok(())
}
