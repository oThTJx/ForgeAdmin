//! Host-owned MCP operator menu + permission (feature `mcp-http`).

use forge_admin_runtime::{i18n_map, MenuSeed, MenuSurface};

const OWNER: &str = "forge.host.mcp";
pub const PERMISSION_VIEW: &str = "mcp.view";

/// Append MCP tools/audit menu when the host includes `mcp-http`.
pub fn append(menus: &mut Vec<MenuSeed>, permission_codes: &mut Vec<String>) {
    if !permission_codes.iter().any(|c| c == PERMISSION_VIEW) {
        permission_codes.push(PERMISSION_VIEW.into());
    }
    if menus.iter().any(|m| m.id == "ops.mcp") {
        return;
    }
    menus.push(MenuSeed {
        id: "ops.mcp".into(),
        surface: Some(MenuSurface::Control),
        parent_id: None,
        title: "MCP".into(),
        title_i18n: i18n_map("MCP", "MCP"),
        path: Some("/ops/mcp".into()),
        component_key: Some("ops.mcp".into()),
        permission: Some(PERMISSION_VIEW.into()),
        menu_type: "menu".into(),
        sort: 38,
        owner_id: OWNER.into(),
        icon: Some("ri:plug-line".into()),
        ..MenuSeed::default()
    });
}
