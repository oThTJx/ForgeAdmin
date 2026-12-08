//! Host-owned assistant menu + permission (feature `assistant`).

use forge_admin_runtime::{i18n_map, MenuSeed};

const OWNER: &str = "forge.host.assistant";
pub const PERMISSION_CHAT: &str = "assistant.chat";

/// Append operator-assistant seeds when the host binary includes `assistant`.
pub fn append(menus: &mut Vec<MenuSeed>, permission_codes: &mut Vec<String>) {
    if !permission_codes.iter().any(|c| c == PERMISSION_CHAT) {
        permission_codes.push(PERMISSION_CHAT.into());
    }
    if menus.iter().any(|m| m.id == "ops.assistant") {
        return;
    }
    menus.push(MenuSeed {
        id: "ops.assistant".into(),
        parent_id: None,
        title: "AI 助手".into(),
        title_i18n: i18n_map("AI 助手", "AI Assistant"),
        path: Some("/ops/assistant".into()),
        component_key: Some("ops.assistant".into()),
        permission: Some(PERMISSION_CHAT.into()),
        menu_type: "menu".into(),
        sort: 36,
        owner_id: OWNER.into(),
        icon: Some("ri:robot-2-line".into()),
        visible: false,
        ..MenuSeed::default()
    });
}
