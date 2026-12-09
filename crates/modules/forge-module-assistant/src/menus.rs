//! Menu + permission seeds owned by `forge.module.assistant`.

use forge_admin_runtime::{i18n_map, MenuSeed};

use crate::http::PERMISSION_CHAT;
use crate::MODULE_ID;

pub fn menu_seeds() -> Vec<MenuSeed> {
    vec![MenuSeed {
        id: "ops.assistant".into(),
        parent_id: None,
        title: "AI 助手".into(),
        title_i18n: i18n_map("AI 助手", "AI Assistant"),
        path: Some("/ops/assistant".into()),
        component_key: Some("ops.assistant".into()),
        permission: Some(PERMISSION_CHAT.into()),
        menu_type: "menu".into(),
        sort: 36,
        owner_id: MODULE_ID.into(),
        icon: Some("ri:robot-2-line".into()),
        visible: false,
        ..MenuSeed::default()
    }]
}

pub fn permission_codes() -> Vec<String> {
    vec![PERMISSION_CHAT.into()]
}
