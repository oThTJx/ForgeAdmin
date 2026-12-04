//! Default CatalogStore::login_logs_page slices + searches (newest first).

use forge_module_system::{
    CatalogStore, LoginLogRecord, MemoryCatalog, MenuRecord, RoleRecord, UserProfileExtra,
};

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
        owner_id: None,
    })
    .await
    .unwrap();

    cat.backfill_menu_i18n(
        "dashboard".into(),
        forge_module_system::i18n_map("工作台", "Dashboard"),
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
    cat.backfill_menu_i18n("dashboard".into(), forge_module_system::i18n_map("x", "y"))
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

#[tokio::test]
async fn dashboard_aggregates_beyond_detail_page_limits() {
    let cat = MemoryCatalog::new();
    cat.save_role(RoleRecord {
        id: "ops".into(),
        name: "Operations".into(),
        permissions: Vec::new(),
        menu_ids: Vec::new(),
        remark: None,
    })
    .await
    .unwrap();
    cat.save_role(RoleRecord {
        id: "sales".into(),
        name: "Sales".into(),
        permissions: Vec::new(),
        menu_ids: Vec::new(),
        remark: None,
    })
    .await
    .unwrap();

    for index in 0..205 {
        cat.set_user_extra(
            format!("u-{index}"),
            UserProfileExtra {
                role_ids: vec![if index < 200 { "ops" } else { "sales" }.into()],
                dept_id: None,
            },
        )
        .await
        .unwrap();
    }

    let today = forge_auth::unix_now() / 86_400 * 86_400;
    for index in 0..201 {
        let (success, at_unix) = if index < 120 {
            (true, today + 10)
        } else if index < 150 {
            (false, today - 86_400 + 10)
        } else {
            (true, today - 2 * 86_400 + 10)
        };
        cat.append_login_log(LoginLogRecord {
            id: format!("login-{index}"),
            username: format!("user-{index}"),
            user_id: Some(format!("u-{index}")),
            success,
            message: if success { "ok" } else { "denied" }.into(),
            at_unix,
            entry: Some("admin".into()),
        })
        .await
        .unwrap();
    }

    let dashboard = cat.dashboard_stats(205, 9).await.unwrap();
    let roles = dashboard["role_distribution"].as_array().unwrap();
    assert_eq!(roles.len(), 2);
    assert_eq!(
        roles
            .iter()
            .map(|role| role["value"].as_u64().unwrap())
            .sum::<u64>(),
        205
    );

    let trend = dashboard["login_trend"].as_array().unwrap();
    assert_eq!(trend.len(), 7);
    assert_eq!(
        trend
            .iter()
            .map(|day| { day["success"].as_u64().unwrap() + day["failed"].as_u64().unwrap() })
            .sum::<u64>(),
        201
    );
    assert_eq!(dashboard["recent_logins"].as_array().unwrap().len(), 8);
}
