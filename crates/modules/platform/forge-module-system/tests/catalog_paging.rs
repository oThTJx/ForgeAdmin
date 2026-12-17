//! Default CatalogStore::login_logs_page slices + searches (newest first).

use forge_module_system::{
    CatalogStore, LoginLogRecord, MemoryCatalog, MenuRecord, Product, ProductMenuMode,
    ProductMenuScope, ProductStore, RoleRecord, RoleScope,
};
use std::sync::Arc;

fn explicit_product(id: &str, menu_ids: &[&str]) -> Product {
    Product {
        id: id.into(),
        title: id.into(),
        apps: vec!["forge.app.test".into()],
        menu_mode: ProductMenuMode::Explicit,
        menu_scope: vec![ProductMenuScope {
            app_key: "forge.app.test".into(),
            menu_ids: menu_ids.iter().map(|id| (*id).into()).collect(),
        }],
        ..Product::default()
    }
}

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
        .login_logs_page(Some("alice".into()), 0, 1, None)
        .await
        .expect("page");
    assert_eq!(total, 2);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "3"); // newest alice row first

    let (all, total_all) = cat.login_logs_page(None, 0, 10, None).await.expect("all");
    assert_eq!(total_all, 3);
    assert_eq!(all[0].id, "3");
}

#[tokio::test]
async fn seed_sync_keeps_admin_edited_row_same_id_but_removes_stale_id() {
    let cat = Arc::new(MemoryCatalog::new());
    let store: &dyn CatalogStore = cat.as_ref();

    let mut keep = page_menu("keep", None, 0);
    keep.owner_id = Some("forge.module.test".into());
    keep.icon = Some("ri:old-line".into());
    let mut stale = page_menu("stale", None, 1);
    stale.owner_id = Some("forge.module.test".into());
    store.upsert_menu_seed(keep.clone()).await.unwrap();
    store.upsert_menu_seed(stale).await.unwrap();

    let mut edited = store.get_menu("keep".into()).await.unwrap().unwrap();
    edited.title = "admin-title".into();
    store.save_menu(edited).await.unwrap();

    store
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r".into(),
            name: "R".into(),
            menu_ids: vec!["keep".into(), "stale".into()],
            remark: None,
            ..RoleRecord::default()
        })
        .await
        .unwrap();

    let mut seed_keep = keep.clone();
    seed_keep.title = "seed-title".into();
    seed_keep.icon = Some("ri:new-line".into());
    store
        .sync_menu_seeds(&["forge.module.test".into()], vec![seed_keep])
        .await
        .unwrap();

    let row = store.get_menu("keep".into()).await.unwrap().unwrap();
    assert_eq!(row.title, "admin-title");
    assert_eq!(row.icon.as_deref(), Some("ri:old-line"));
    assert!(row.admin_edited);
    assert!(store.get_menu("stale".into()).await.unwrap().is_none());
    let role = store.get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r".into()).await.unwrap().unwrap();
    assert_eq!(role.menu_ids, vec!["keep".to_string()]);
}

#[tokio::test]
async fn dashboard_aggregates_beyond_detail_page_limits() {
    let cat = MemoryCatalog::new();
    cat.save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
        id: "ops".into(),
        name: "Operations".into(),
        menu_ids: Vec::new(),
        remark: None,
        ..RoleRecord::default()
    })
    .await
    .unwrap();
    cat.save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
        id: "sales".into(),
        name: "Sales".into(),
        menu_ids: Vec::new(),
        remark: None,
        ..RoleRecord::default()
    })
    .await
    .unwrap();

    for index in 0..205 {
        cat.save_membership(forge_module_system::active_membership(&format!("u-{index}"), forge_kernel::core::SINGLE_TENANT_ID, vec![if index < 200 { "ops" } else { "sales" }.into()], None))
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

    let dashboard = cat.dashboard_stats(205, 9, None).await.unwrap();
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

fn page_menu(id: &str, parent: Option<&str>, sort: i32) -> MenuRecord {
    MenuRecord {
        id: id.into(),
        parent_id: parent.map(str::to_string),
        title: id.into(),
        path: Some(format!("/{id}")),
        component_key: Some(id.into()),
        menu_type: "menu".into(),
        sort,
        ..MenuRecord::default()
    }
}

#[tokio::test]
async fn reorder_menus_rewrites_sibling_sort() {
    let cat = Arc::new(MemoryCatalog::new());
    let store: &dyn CatalogStore = cat.as_ref();
    store.save_menu(page_menu("a", None, 0)).await.unwrap();
    store.save_menu(page_menu("b", None, 1)).await.unwrap();
    store
        .reorder_menus(None, vec!["b".into(), "a".into()])
        .await
        .unwrap();
    let menus = store.list_menus().await.unwrap();
    assert_eq!(menus.iter().find(|m| m.id == "b").unwrap().sort, 0);
    assert_eq!(menus.iter().find(|m| m.id == "a").unwrap().sort, 1);
    assert!(store.reorder_menus(None, vec!["a".into()]).await.is_err());
}

#[tokio::test]
async fn delete_menu_removes_role_references() {
    let cat = Arc::new(MemoryCatalog::new());
    let store: &dyn CatalogStore = cat.as_ref();
    store.save_menu(page_menu("m", None, 0)).await.unwrap();
    store
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r".into(),
            name: "R".into(),
            menu_ids: vec!["m".into(), "other".into()],
            remark: None,
            ..RoleRecord::default()
        })
        .await
        .unwrap();
    store.delete_menu("m".into()).await.unwrap();
    let role = store.get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r".into()).await.unwrap().unwrap();
    assert_eq!(role.menu_ids, vec!["other".to_string()]);
}

#[tokio::test]
async fn seed_sync_deletes_stale_owner_rows_and_role_refs() {
    let cat = Arc::new(MemoryCatalog::new());
    let store: &dyn CatalogStore = cat.as_ref();
    let mut keep = page_menu("keep", None, 0);
    keep.owner_id = Some("forge.module.test".into());
    let mut stale = page_menu("stale", None, 1);
    stale.owner_id = Some("forge.module.test".into());
    store.upsert_menu_seed(keep.clone()).await.unwrap();
    store.upsert_menu_seed(stale).await.unwrap();
    store
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r".into(),
            name: "R".into(),
            menu_ids: vec!["keep".into(), "stale".into()],
            remark: None,
            ..RoleRecord::default()
        })
        .await
        .unwrap();

    let report = store
        .sync_menu_seeds(&["forge.module.test".into()], vec![keep])
        .await
        .unwrap();
    assert!(report.deleted >= 1);
    assert!(store.get_menu("stale".into()).await.unwrap().is_none());
    let role = store.get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r".into()).await.unwrap().unwrap();
    assert!(!role.menu_ids.iter().any(|id| id == "stale"));
}

#[tokio::test]
async fn v9_backfill_runs_after_new_seeds_exist() {
    let cat = Arc::new(MemoryCatalog::new());
    let store: &dyn CatalogStore = cat.as_ref();
    store
        .upsert_product(explicit_product("suite", &["biz.new"]))
        .await
        .unwrap();
    store
        .save_role(RoleRecord {
            scope: RoleScope::Deployment,
            tenant_id: None,
            id: "ops".into(),
            name: "Ops".into(),
            product_id: Some("suite".into()),
            menu_ids: vec![],
            remark: None,
            ..RoleRecord::default()
        })
        .await
        .unwrap();
    let mut seed = page_menu("biz.new", None, 0);
    seed.owner_id = Some("forge.module.test".into());
    seed.permission = Some("biz.new.access".into());
    store
        .sync_menu_seeds(&["forge.module.test".into()], vec![seed])
        .await
        .unwrap();
    let granted = store
        .grant_all_enabled_menus_to_empty_roles()
        .await
        .unwrap();
    assert!(granted >= 1);

    let ops = store
        .get_platform_role("ops".into())
        .await
        .unwrap()
        .unwrap();
    assert!(ops.menu_ids.iter().any(|id| id == "biz.new"));
}

#[tokio::test]
async fn menu_grant_leaves_role_timestamps_untouched() {
    // The grant is a maintenance write (`menu_ids` only), not an operator edit,
    // so role timestamps stay untouched.
    let store = MemoryCatalog::new();
    store
        .upsert_product(explicit_product("suite", &["biz.new"]))
        .await
        .unwrap();
    store
        .save_role(RoleRecord {
            scope: RoleScope::Deployment,
            tenant_id: None,
            id: "ops-without-grants".into(),
            name: "Ops without grants".into(),
            product_id: Some("suite".into()),
            menu_ids: Vec::new(),
            created_at: 7,
            updated_at: 0,
            ..RoleRecord::default()
        })
        .await
        .unwrap();
    let mut seed = page_menu("biz.new", None, 0);
    seed.owner_id = Some("forge.module.test".into());
    seed.permission = Some("biz.new.access".into());
    store
        .sync_menu_seeds(&["forge.module.test".into()], vec![seed])
        .await
        .unwrap();

    assert_eq!(
        store
            .grant_all_enabled_menus_to_empty_roles()
            .await
            .unwrap(),
        1
    );
    let role = store
        .get_platform_role("ops-without-grants".into())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(role.menu_ids, vec!["biz.new".to_string()]);
    assert_eq!(role.created_at, 7, "the maintenance grant touches no stamp");
    assert_eq!(
        role.updated_at, 0,
        "the maintenance grant must not stamp `updated_at`"
    );
}

#[tokio::test]
async fn menu_grant_never_touches_tenant_roles() {
    // Tenant roles receive grants from system-role sync; the maintenance
    // backfill is deployment-scope only.
    let store = MemoryCatalog::new();
    store
        .upsert_product(explicit_product("suite", &["biz.new"]))
        .await
        .unwrap();
    store
        .save_role(RoleRecord {
            scope: RoleScope::Tenant,
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "tenant-role".into(),
            name: "Tenant role".into(),
            product_id: Some("suite".into()),
            menu_ids: Vec::new(),
            ..RoleRecord::default()
        })
        .await
        .unwrap();
    let mut seed = page_menu("biz.new", None, 0);
    seed.owner_id = Some("forge.module.test".into());
    seed.permission = Some("biz.new.access".into());
    store
        .sync_menu_seeds(&["forge.module.test".into()], vec![seed])
        .await
        .unwrap();

    assert_eq!(
        store
            .grant_all_enabled_menus_to_empty_roles()
            .await
            .unwrap(),
        0,
        "no eligible deployment role exists, so nothing is granted"
    );
    let role = store
        .get_role(
            forge_kernel::core::SINGLE_TENANT_ID.into(),
            "tenant-role".into(),
        )
        .await
        .unwrap()
        .unwrap();
    assert!(
        role.menu_ids.is_empty(),
        "tenant roles are never auto-granted"
    );
}

#[tokio::test]
async fn menu_grant_skips_system_roles_and_roles_without_product() {
    let store = MemoryCatalog::new();
    store
        .upsert_product(explicit_product("suite", &["biz.new"]))
        .await
        .unwrap();
    let mut seed = page_menu("biz.new", None, 0);
    seed.owner_id = Some("forge.module.test".into());
    seed.permission = Some("biz.new.access".into());
    store
        .sync_menu_seeds(&["forge.module.test".into()], vec![seed])
        .await
        .unwrap();
    store
        .save_role(RoleRecord {
            scope: RoleScope::Deployment,
            id: "sys:suite".into(),
            name: "System".into(),
            product_id: Some("suite".into()),
            system: true,
            menu_ids: Vec::new(),
            ..RoleRecord::default()
        })
        .await
        .unwrap();
    store
        .save_role(RoleRecord {
            scope: RoleScope::Deployment,
            id: "orphan".into(),
            name: "Orphan".into(),
            product_id: None,
            menu_ids: Vec::new(),
            ..RoleRecord::default()
        })
        .await
        .unwrap();

    assert_eq!(
        store
            .grant_all_enabled_menus_to_empty_roles()
            .await
            .unwrap(),
        0
    );
    assert!(store
        .get_platform_role("sys:suite".into())
        .await
        .unwrap()
        .unwrap()
        .menu_ids
        .is_empty());
    assert!(store
        .get_platform_role("orphan".into())
        .await
        .unwrap()
        .unwrap()
        .menu_ids
        .is_empty());
}

#[tokio::test]
async fn seed_sync_deletes_admin_edited_stale_owner_row() {
    let cat = Arc::new(MemoryCatalog::new());
    let store: &dyn CatalogStore = cat.as_ref();
    let mut keep = page_menu("keep", None, 0);
    keep.owner_id = Some("forge.module.test".into());
    let mut stale = page_menu("stale", None, 1);
    stale.owner_id = Some("forge.module.test".into());
    store.upsert_menu_seed(keep.clone()).await.unwrap();
    store.upsert_menu_seed(stale).await.unwrap();

    let mut edited = store.get_menu("stale".into()).await.unwrap().unwrap();
    edited.title = "admin-kept-title".into();
    store.save_menu(edited).await.unwrap();
    assert!(
        store
            .get_menu("stale".into())
            .await
            .unwrap()
            .unwrap()
            .admin_edited
    );

    store
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r".into(),
            name: "R".into(),
            menu_ids: vec!["keep".into(), "stale".into()],
            remark: None,
            ..RoleRecord::default()
        })
        .await
        .unwrap();

    store
        .sync_menu_seeds(&["forge.module.test".into()], vec![keep])
        .await
        .unwrap();

    assert!(store.get_menu("stale".into()).await.unwrap().is_none());
    let role = store.get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r".into()).await.unwrap().unwrap();
    assert_eq!(role.menu_ids, vec!["keep".to_string()]);
}

#[tokio::test]
async fn admin_edit_blocks_seed_overwrite() {
    let cat = Arc::new(MemoryCatalog::new());
    let store: &dyn CatalogStore = cat.as_ref();
    let mut seed = page_menu("m", None, 0);
    seed.owner_id = Some("forge.module.test".into());
    seed.icon = Some("ri:old-line".into());
    store.upsert_menu_seed(seed.clone()).await.unwrap();

    let mut edited = store.get_menu("m".into()).await.unwrap().unwrap();
    edited.title = "edited".into();
    store.save_menu(edited).await.unwrap();

    let mut newer = seed.clone();
    newer.title = "seed-new".into();
    newer.icon = Some("ri:new-line".into());
    store.upsert_menu_seed(newer).await.unwrap();

    let row = store.get_menu("m".into()).await.unwrap().unwrap();
    assert_eq!(row.title, "edited");
    assert_eq!(row.icon.as_deref(), Some("ri:old-line"));
    assert!(row.admin_edited);
}

use forge_module_system::*;
