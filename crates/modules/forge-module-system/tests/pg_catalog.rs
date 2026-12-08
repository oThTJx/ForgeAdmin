//! Postgres CatalogStore round-trip. Ignored without `FORGE_DATABASE_URL`.
//!
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-module-system --features postgres --test pg_catalog -- --ignored`
#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_module_system::{
    CatalogStore, DeptRecord, DictItemRecord, DictTypeRecord, LoginLogRecord, MenuRecord,
    ParamRecord, PgCatalog, RoleRecord, UserProfileExtra,
};

fn menu() -> MenuRecord {
    MenuRecord {
        id: "t-menu".into(),
        title: "T menu".into(),
        title_i18n: forge_module_system::i18n_map("T menu", "T menu EN"),
        path: Some("/t".into()),
        component_key: Some("t".into()),
        permission: Some("t.access".into()),
        menu_type: "menu".into(),
        sort: 1,
        owner_id: Some("test".into()),
        ..MenuRecord::default()
    }
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_catalog_roundtrip() {
    let url = match std::env::var("FORGE_DATABASE_URL") {
        Ok(u) => u,
        Err(_) => return,
    };
    let db = PgDatabase::connect(&url).await.expect("connect");
    let cat = PgCatalog::new(db);
    cat.ensure_schema().await.expect("schema");

    // Best-effort clean slate (previous crashed run).
    let _ = cat.delete_role("t-role".into()).await;
    let _ = cat.delete_menu("t-menu".into()).await;
    let _ = cat.delete_dept("t-dept".into()).await;
    let _ = cat.delete_dict_type("t-dtype".into()).await;
    let _ = cat.delete_dict_item("t-ditem".into()).await;
    let _ = cat.delete_param("t-param".into()).await;

    cat.save_role(RoleRecord {
        id: "t-role".into(),
        name: "T role".into(),
        permissions: vec!["a.read".into(), "b.write".into()],
        menu_ids: vec!["t-menu".into()],
        remark: None,
    })
    .await
    .expect("save role");
    assert!(cat.get_role("t-role".into()).await.unwrap().is_some());
    assert_eq!(
        cat.permissions_for_roles(vec!["t-role".into()])
            .await
            .unwrap(),
        vec!["a.read".to_string(), "b.write".to_string()]
    );

    // Menu seed must not overwrite an existing row.
    cat.upsert_menu_seed(menu()).await.expect("seed menu");
    cat.upsert_menu_seed(MenuRecord {
        title: "changed".into(),
        ..menu()
    })
    .await
    .expect("seed menu again");
    let seeded = cat.get_menu("t-menu".into()).await.unwrap().unwrap();
    assert_eq!(seeded.title, "T menu");
    assert_eq!(
        seeded.title_i18n.get("en-US").map(String::as_str),
        Some("T menu EN")
    );

    cat.save_dept(DeptRecord {
        id: "t-dept".into(),
        parent_id: None,
        name: "T dept".into(),
        sort: 0,
        status: "active".into(),
    })
    .await
    .expect("save dept");
    assert!(cat.get_dept("t-dept".into()).await.unwrap().is_some());

    cat.save_dict_type(DictTypeRecord {
        id: "t-dtype".into(),
        code: "t_dict".into(),
        name: "T dict".into(),
    })
    .await
    .expect("dict type");
    cat.save_dict_item(DictItemRecord {
        id: "t-ditem".into(),
        type_code: "t_dict".into(),
        label: "One".into(),
        label_i18n: Default::default(),
        value: "1".into(),
        sort: 0,
    })
    .await
    .expect("dict item");
    let items = cat
        .list_dict_items(Some("t_dict".into()))
        .await
        .expect("list items");
    assert_eq!(items.len(), 1);

    cat.save_param(ParamRecord {
        id: "t-param".into(),
        key: "t.key".into(),
        value: "v".into(),
        remark: None,
    })
    .await
    .expect("param");
    assert_eq!(cat.list_params().await.unwrap().len(), 1);

    cat.set_user_extra(
        "t-user".into(),
        UserProfileExtra {
            role_ids: vec!["t-role".into()],
            dept_id: Some("t-dept".into()),
        },
    )
    .await
    .expect("extra");
    assert_eq!(
        cat.get_user_extra("t-user".into()).await.unwrap().role_ids,
        vec!["t-role".to_string()]
    );

    let log_id = format!("t-log-{}", uuid::Uuid::new_v4());
    cat.append_login_log(LoginLogRecord {
        id: log_id.clone(),
        username: "t-user".into(),
        user_id: Some("t-user".into()),
        success: true,
        message: "ok".into(),
        at_unix: forge_auth::unix_now(),
        entry: Some("admin".into()),
    })
    .await
    .expect("login log");
    assert!(cat
        .list_login_logs()
        .await
        .unwrap()
        .iter()
        .any(|l| l.id == log_id));

    let stats = cat.dashboard_stats(3, 2).await.unwrap();
    assert_eq!(stats["users"], 3);
    assert_eq!(stats["sessions"], 2);

    // Cleanup (login logs are append-only; left as audit trail).
    cat.delete_role("t-role".into()).await.unwrap();
    cat.delete_menu("t-menu".into()).await.unwrap();
    cat.delete_dept("t-dept".into()).await.unwrap();
    cat.delete_dict_type("t-dtype".into()).await.unwrap();
    cat.delete_dict_item("t-ditem".into()).await.unwrap();
    cat.delete_param("t-param".into()).await.unwrap();
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn presentation_sql_rejects_parent_cycle() {
    let url = match std::env::var("FORGE_DATABASE_URL") {
        Ok(u) => u,
        Err(_) => return,
    };
    let db = PgDatabase::connect(&url).await.expect("connect");
    let cat = PgCatalog::new(db.clone());
    cat.ensure_schema().await.expect("schema");

    let _ = sqlx::query("DELETE FROM forge_menus WHERE id IN ('cycle-a', 'cycle-b')")
        .execute(db.pool())
        .await;
    sqlx::query(
        "INSERT INTO forge_menus (id, parent_id, title, menu_type, sort, enabled, visible)
         VALUES ('cycle-a', 'cycle-b', 'A', 'dir', 0, TRUE, TRUE),
                ('cycle-b', 'cycle-a', 'B', 'dir', 1, TRUE, TRUE)",
    )
    .execute(db.pool())
    .await
    .expect("insert cycle");

    let err = cat
        .ensure_schema()
        .await
        .expect_err("cycle must fail closed");
    assert!(
        err.contains("menu parent cycle"),
        "unexpected ensure_schema error: {err}"
    );

    let _ = sqlx::query("DELETE FROM forge_menus WHERE id IN ('cycle-a', 'cycle-b')")
        .execute(db.pool())
        .await;
}
