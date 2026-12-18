//! Host-owned durable runs menu + permissions (feature `agent-run`).

use forge_admin_runtime::{i18n_map, MenuSeed, MenuSurface};

const OWNER: &str = "forge.host.runs";
pub const PERMISSION_CREATE: &str = "runs.create";
pub const PERMISSION_REVIEW: &str = "runs.review";

/// Append operator runs seeds when the host binary includes `agent-run`.
pub fn append(menus: &mut Vec<MenuSeed>, permission_codes: &mut Vec<String>) {
    for code in [PERMISSION_CREATE, PERMISSION_REVIEW] {
        if !permission_codes.iter().any(|c| c == code) {
            permission_codes.push(code.into());
        }
    }
    if menus.iter().any(|m| m.id == "ops.runs") {
        return;
    }
    menus.push(MenuSeed {
        id: "ops.runs".into(),
        surface: Some(MenuSurface::Control),
        parent_id: None,
        title: "运行".into(),
        title_i18n: i18n_map("运行", "Runs"),
        path: Some("/ops/runs".into()),
        component_key: Some("ops.runs".into()),
        permission: Some(PERMISSION_CREATE.into()),
        menu_type: "menu".into(),
        sort: 37,
        owner_id: OWNER.into(),
        icon: Some("ri:play-circle-line".into()),
        ..MenuSeed::default()
    });
}
