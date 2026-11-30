//! Default CatalogStore::login_logs_page slices + searches (newest first).

use forge_plugin_system::{CatalogStore, LoginLogRecord, MemoryCatalog, MenuRecord};

fn log(id: &str, username: &str, message: &str) -> LoginLogRecord {
    LoginLogRecord {
        id: id.into(),
        username: username.into(),
        user_id: Some(username.into()),
        success: true,
        message: message.into(),
        at_unix: 1,
        entry: Some("admin".into()),
    }
}

#[tokio::test]
async fn login_logs_page_search_and_slice() {
    let cat = MemoryCatalog::new();
    cat.append_login_log(log("1", "alice", "ok")).await.unwrap();
    cat.append_login_log(log("2", "bob", "denied"))
        .await
        .unwrap();
    cat.append_login_log(log("3", "alice", "bad password"))
        .await
        .unwrap();

    let (items, total) = cat
        .login_logs_page(Some("alice".into()), 0, 1)
        .await
        .expect("page");
    assert_eq!(total, 2);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "3"); // newest alice row first

    let (all, total_all) = cat.login_logs_page(None, 0, 10).await.expect("all");
    assert_eq!(total_all, 3);
    assert_eq!(all[0].id, "3");
}

#[tokio::test]
async fn menu_backfill_only_fills_empty_map() {
    let cat = MemoryCatalog::new();
    cat.upsert_menu_seed(MenuRecord {
        id: "dashboard".into(),
        parent_id: None,
        title: "工作台".into(),
        title_i18n: Default::default(),
        path: Some("/dashboard".into()),
        component_key: Some("dashboard".into()),
        permission: None,
        menu_type: "menu".into(),
        sort: 0,
        visible: true,
        plugin_id: None,
    })
    .await
    .unwrap();

    cat.backfill_menu_i18n(
        "dashboard".into(),
        forge_plugin_system::i18n_map("工作台", "Dashboard"),
    )
    .await
    .unwrap();
    assert_eq!(
        cat.get_menu("dashboard".into())
            .await
            .unwrap()
            .unwrap()
            .title_i18n["en-US"],
        "Dashboard"
    );

    // Must not overwrite a non-empty map.
    cat.backfill_menu_i18n("dashboard".into(), forge_plugin_system::i18n_map("x", "y"))
        .await
        .unwrap();
    assert_eq!(
        cat.get_menu("dashboard".into())
            .await
            .unwrap()
            .unwrap()
            .title_i18n["en-US"],
        "Dashboard"
    );
}
