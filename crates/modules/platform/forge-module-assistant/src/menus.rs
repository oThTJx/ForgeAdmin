//! Menu + permission seeds owned by `forge.module.assistant`.

use forge_admin_runtime::{button_seed, i18n_map, MenuSeed, MenuSurface};

use crate::http::kb::PERMISSION_KB;
use crate::http::{PERMISSION_APPROVAL_REVIEW, PERMISSION_CHAT};
use crate::MODULE_ID;

pub(crate) fn menu_seeds(include_kb: bool) -> Vec<MenuSeed> {
    let mut menus = vec![MenuSeed {
        id: "ops.assistant".into(),
        surface: Some(MenuSurface::Control),
        parent_id: Some("ops".into()),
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
    }];
    if include_kb {
        menus.push(MenuSeed {
            id: "ops.kb".into(),
            surface: Some(MenuSurface::Control),
            parent_id: Some("ops".into()),
            title: "知识库".into(),
            title_i18n: i18n_map("知识库", "Knowledge base"),
            path: Some("/ops/kb".into()),
            component_key: Some("ops.kb".into()),
            permission: Some(PERMISSION_KB.into()),
            menu_type: "menu".into(),
            sort: 37,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:book-open-line".into()),
            ..MenuSeed::default()
        });
    }
    menus.push(button_seed(
        "ops.assistant",
        PERMISSION_APPROVAL_REVIEW,
        "审批助手回复",
        "Review assistant replies",
        1,
        MODULE_ID,
        MenuSurface::Control,
    ));
    menus
}

pub(crate) fn permission_codes(include_kb: bool) -> Vec<String> {
    let mut codes = vec![PERMISSION_CHAT.into(), PERMISSION_APPROVAL_REVIEW.into()];
    if include_kb {
        codes.push(PERMISSION_KB.into());
    }
    codes
}
