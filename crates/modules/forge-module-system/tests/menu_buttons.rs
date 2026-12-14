use forge_module_system::{validate_menu, MenuRecord, MenuWrite};

fn base(id: &str, kind: &str) -> MenuRecord {
    MenuRecord {
        id: id.into(),
        title: id.into(),
        menu_type: kind.into(),
        ..MenuRecord::default()
    }
}

fn button(id: &str, parent: &str, permission: &str) -> MenuRecord {
    MenuRecord {
        parent_id: Some(parent.into()),
        permission: Some(permission.into()),
        ..base(id, "button")
    }
}

#[test]
fn button_requires_parent_and_permission() {
    let parent = base("orders", "menu");
    let mut button = base("orders.create", "button");
    button.parent_id = Some("orders".into());
    button.permission = Some("orders.create".into());
    assert!(validate_menu(&button, &[parent.clone(), button.clone()]).is_ok());

    let mut no_parent = button.clone();
    no_parent.parent_id = None;
    assert_eq!(
        validate_menu(&no_parent, std::slice::from_ref(&parent))
            .unwrap_err()
            .code(),
        "menu.button.parent_required"
    );

    let mut no_perm = button.clone();
    no_perm.permission = None;
    assert_eq!(
        validate_menu(&no_perm, &[parent.clone(), no_perm.clone()])
            .unwrap_err()
            .code(),
        "menu.button.permission_required"
    );
}

#[test]
fn button_cannot_carry_route_fields() {
    let parent = base("orders", "menu");
    let mut button = base("orders.create", "button");
    button.parent_id = Some("orders".into());
    button.permission = Some("orders.create".into());
    button.path = Some("/biz/orders".into());
    assert_eq!(
        validate_menu(&button, &[parent, button.clone()])
            .unwrap_err()
            .code(),
        "menu.button.route_forbidden"
    );
}

#[test]
fn buttons_are_hidden_from_navigation_tree() {
    use forge_module_system::authorized_menu_tree;
    use std::collections::BTreeSet;
    let menus = vec![
        MenuRecord {
            id: "orders".into(),
            title: "Orders".into(),
            menu_type: "menu".into(),
            path: Some("/orders".into()),
            component_key: Some("orders".into()),
            permission: Some("orders.access".into()),
            ..Default::default()
        },
        MenuRecord {
            id: "orders.create".into(),
            title: "Create".into(),
            menu_type: "button".into(),
            parent_id: Some("orders".into()),
            permission: Some("orders.create".into()),
            visible: false,
            ..Default::default()
        },
    ];
    let tree = authorized_menu_tree(&["*".into()], &BTreeSet::new(), true, menus);
    assert_eq!(tree.len(), 1);
    assert!(tree[0].children.is_empty());
}

#[test]
fn button_parent_must_be_dir_or_menu() {
    // A `link` parent cannot host buttons.
    let link = MenuRecord {
        link_url: Some("https://example.com".into()),
        ..base("ext", "link")
    };
    let under_link = button("ext.open", "ext", "ext.open");
    assert_eq!(
        validate_menu(&under_link, &[link, under_link.clone()])
            .unwrap_err()
            .code(),
        "menu.button.parent_invalid"
    );

    // A `button` parent cannot host buttons either.
    let menu = MenuRecord {
        path: Some("/orders".into()),
        component_key: Some("orders".into()),
        ..base("orders", "menu")
    };
    let parent_button = button("orders.create", "orders", "orders.create");
    let nested = button("orders.create.deep", "orders.create", "orders.create.deep");
    assert_eq!(
        validate_menu(
            &nested,
            &[menu.clone(), parent_button.clone(), nested.clone()]
        )
        .unwrap_err()
        .code(),
        "menu.button.parent_invalid"
    );

    // `dir` and `menu` parents are both accepted.
    let dir = base("biz", "dir");
    let under_dir = button("biz.open", "biz", "biz.open");
    assert!(validate_menu(&under_dir, &[dir, under_dir.clone()]).is_ok());
    assert!(validate_menu(&parent_button, &[menu, parent_button.clone()]).is_ok());
}

#[test]
fn dirs_cannot_carry_permission() {
    let mut dir = base("biz", "dir");
    dir.permission = Some("biz.access".into());
    assert_eq!(
        validate_menu(&dir, &[dir.clone()]).unwrap_err().code(),
        "menu.dir.permission_forbidden"
    );
}

#[test]
fn menu_may_own_button_children() {
    let menu = MenuRecord {
        path: Some("/orders".into()),
        component_key: Some("orders".into()),
        ..base("orders", "menu")
    };
    let btn = button("orders.create", "orders", "orders.create");
    assert!(validate_menu(&btn, &[menu.clone(), btn.clone()]).is_ok());
    assert!(validate_menu(&menu, &[menu.clone(), btn.clone()]).is_ok());
}

#[test]
fn menu_with_non_button_child_is_rejected() {
    let menu = MenuRecord {
        path: Some("/orders".into()),
        component_key: Some("orders".into()),
        ..base("orders", "menu")
    };
    let child = MenuRecord {
        parent_id: Some("orders".into()),
        path: Some("/orders/detail".into()),
        component_key: Some("orders-detail".into()),
        ..base("orders.detail", "menu")
    };
    assert_eq!(
        validate_menu(&menu, &[menu.clone(), child.clone()])
            .unwrap_err()
            .code(),
        "menu.type.has_children"
    );
}

#[test]
fn unknown_menu_type_is_rejected() {
    let weird = base("x", "widget");
    assert_eq!(
        validate_menu(&weird, std::slice::from_ref(&weird))
            .unwrap_err()
            .code(),
        "menu.type.invalid"
    );
}

fn assert_quiet_button(menu: &MenuRecord) {
    assert!(!menu.visible, "buttons are never visible");
    assert!(!menu.keep_alive, "buttons are not cached tabs");
    assert!(!menu.always_show);
    assert!(!menu.badge_dot);
    assert!(menu.badge_text.is_none());
    assert!(menu.path.is_none());
    assert!(menu.component_key.is_none());
    assert!(menu.redirect.is_none());
    assert!(menu.active_path.is_none());
    assert!(menu.link_url.is_none());
    assert!(!menu.iframe);
    assert!(menu.query_params.is_empty());
    assert!(!menu.fixed_tab);
    assert!(!menu.hide_tab);
}

#[test]
fn api_button_write_is_normalized_before_validation() {
    let parent = MenuRecord {
        path: Some("/orders".into()),
        component_key: Some("orders".into()),
        ..base("orders", "menu")
    };

    // Minimal payload: the wire shape defaults visible/keep_alive/always_show
    // to true, which must not make a button unsavable.
    let write: MenuWrite = serde_json::from_value(serde_json::json!({
        "title": "Create",
        "menu_type": "button",
        "parent_id": "orders",
        "permission": "orders.create"
    }))
    .expect("minimal button payload");
    let menu = write.into_record("orders.create".into(), None, true);
    assert_quiet_button(&menu);
    assert!(validate_menu(&menu, &[parent.clone(), menu.clone()]).is_ok());

    // Noisy payload: route/presentation fields are normalized away, not
    // rejected, while the permission carrier survives.
    let noisy: MenuWrite = serde_json::from_value(serde_json::json!({
        "title": "Create",
        "menu_type": "button",
        "parent_id": "orders",
        "permission": "orders.create",
        "path": "/orders",
        "component_key": "orders",
        "redirect": "/orders",
        "active_path": "/orders",
        "link_url": "https://example.com",
        "iframe": true,
        "query_params": { "a": "b" },
        "fixed_tab": true,
        "hide_tab": true,
        "badge_dot": true,
        "badge_text": "new"
    }))
    .expect("noisy button payload");
    let menu = noisy.into_record("orders.create".into(), None, true);
    assert_quiet_button(&menu);
    assert_eq!(menu.permission.as_deref(), Some("orders.create"));
    assert!(validate_menu(&menu, &[parent, menu.clone()]).is_ok());
}

