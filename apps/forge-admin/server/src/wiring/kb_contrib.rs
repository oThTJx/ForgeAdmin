//! Host-owned KB menu + permission (feature `assistant`).

use forge_admin_runtime::{i18n_map, MenuSeed};

const OWNER: &str = "forge.host.kb";
pub const PERMISSION_KB: &str = "kb.manage";

/// Append knowledge-base operator menu when the host includes the assistant KB.
pub fn append(menus: &mut Vec<MenuSeed>, permission_codes: &mut Vec<String>) {
    if !permission_codes.iter().any(|c| c == PERMISSION_KB) {
        permission_codes.push(PERMISSION_KB.into());
    }
    if menus.iter().any(|m| m.id == "ops.kb") {
        return;
    }
    menus.push(MenuSeed {
        id: "ops.kb".into(),
        parent_id: None,
        title: "知识库".into(),
        title_i18n: i18n_map("知识库", "Knowledge base"),
        path: Some("/ops/kb".into()),
        component_key: Some("ops.kb".into()),
        permission: Some(PERMISSION_KB.into()),
        menu_type: "menu".into(),
        sort: 37,
        owner_id: OWNER.into(),
    icon: Some("ri:book-open-line".into()),
    ..MenuSeed::default()
    });
}
