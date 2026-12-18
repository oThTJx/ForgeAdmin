//! Postgres CatalogStore round-trip. Ignored without `FORGE_DATABASE_URL`.
//!
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-module-system --features postgres --test pg_catalog -- --ignored`
#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_module_system::{
    DataScope, DeptRecord, DictItemRecord, DictTypeRecord, LoginLogRecord, MenuRecord, PgCatalog,
    RoleRecord, RoleScope, RoleStatus,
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

/// Isolated scratch schema (`search_path`) so catalog tests never race the
/// shared-schema suites. Dropped (`CASCADE`) at the end of every test.
async fn scratch_catalog(label: &str) -> Option<(PgDatabase, PgCatalog, String)> {
    let base = std::env::var("FORGE_DATABASE_URL").ok()?;
    let schema = format!("catalog_{label}_{}", uuid::Uuid::new_v4().simple());
    let admin = PgDatabase::connect(&base).await.expect("connect");
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(admin.pool())
        .await
        .expect("create scratch schema");
    let sep = if base.contains('?') { '&' } else { '?' };
    let scoped = format!("{base}{sep}options=-csearch_path%3D{schema}");
    let db = PgDatabase::connect(&scoped).await.expect("connect scoped");
    let cat = PgCatalog::new(db.clone());
    cat.ensure_schema().await.expect("scratch schema DDL");
    Some((db, cat, schema))
}

async fn drop_scratch(db: &PgDatabase, schema: &str) {
    let _ = sqlx::query(sqlx::AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .execute(db.pool())
        .await;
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
    let _ = cat
        .delete_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "t-role".into())
        .await;
    let _ = cat.delete_menu("t-menu".into()).await;
    let _ = cat.delete_dept("t-dept".into()).await;
    let _ = cat.delete_dict_type("t-dtype".into()).await;
    let _ = cat.delete_dict_item("t-ditem".into()).await;

    cat.save_role(RoleRecord {
        tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
        id: "t-role".into(),
        name: "T role".into(),
        menu_ids: vec!["t-menu".into()],
        remark: None,
        ..RoleRecord::default()
    })
    .await
    .expect("save role");
    assert!(cat
        .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "t-role".into())
        .await
        .unwrap()
        .is_some());

    // Seeds refresh a non-edited row of the same owner (`admin_edited = false`),
    // which is how menu seeds evolve schema-side copy between releases.
    cat.upsert_menu_seed(MenuRecord {
        title: "seed refresh".into(),
        ..menu()
    })
    .await
    .expect("seed refresh");
    // v2: permissions derive from the role's menu nodes.
    assert_eq!(
        cat.permissions_for_roles(
            forge_kernel::core::SINGLE_TENANT_ID.into(),
            vec!["t-role".into()]
        )
        .await
        .unwrap(),
        vec!["t.access".to_string()]
    );
    let refreshed = cat.get_menu("t-menu".into()).await.unwrap().unwrap();
    assert_eq!(refreshed.title, "seed refresh");
    assert_eq!(
        refreshed.title_i18n.get("en-US").map(String::as_str),
        Some("T menu EN")
    );
    // An admin-edited row is never clobbered by a later seed.
    cat.save_menu(MenuRecord {
        title: "edited".into(),
        ..menu()
    })
    .await
    .expect("admin edit");
    cat.upsert_menu_seed(MenuRecord {
        title: "changed".into(),
        ..menu()
    })
    .await
    .expect("seed menu again");
    let seeded = cat.get_menu("t-menu".into()).await.unwrap().unwrap();
    assert_eq!(seeded.title, "edited");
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
        data_scope: RoleScope::Tenant,
        tenant_id: Some("tenant-a".into()),
    })
    .await
    .expect("save dept");
    assert_eq!(
        cat.get_dept("t-dept".into())
            .await
            .unwrap()
            .expect("dept")
            .tenant_id
            .as_deref(),
        Some("tenant-a"),
        "dept tenant must round-trip through postgres"
    );
    assert!(cat.get_dept("t-dept".into()).await.unwrap().is_some());

    cat.save_dict_type(DictTypeRecord {
        id: "t-dtype".into(),
        code: "t_dict".into(),
        name: "T dict".into(),
        data_scope: RoleScope::Tenant,
        tenant_id: Some("tenant-a".into()),
    })
    .await
    .expect("dict type");
    cat.save_dict_item(DictItemRecord {
        id: "t-ditem".into(),
        type_code: "t_dict".into(),
        label: "One".into(),
        value: "1".into(),
        sort: 0,
        data_scope: RoleScope::Tenant,
        tenant_id: Some("tenant-a".into()),
        ..Default::default()
    })
    .await
    .expect("dict item");
    let items = cat
        .list_dict_items(Some("t_dict".into()))
        .await
        .expect("list items");
    assert_eq!(items.len(), 1);

    cat.save_membership(forge_module_system::active_membership(
        "t-user",
        forge_kernel::core::SINGLE_TENANT_ID,
        vec!["t-role".into()],
        Some("t-dept".into()),
    ))
    .await
    .expect("extra");
    assert_eq!(
        cat.get_membership("t-user".into(), forge_kernel::core::SINGLE_TENANT_ID.into())
            .await
            .unwrap()
            .unwrap()
            .role_ids,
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
        data_scope: RoleScope::Tenant,
        tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
    })
    .await
    .expect("login log");
    assert!(cat
        .list_login_logs()
        .await
        .unwrap()
        .iter()
        .any(|l| l.id == log_id));

    let stats = cat.dashboard_stats(3, 2, None).await.unwrap();
    assert_eq!(stats["users"], 3);
    assert_eq!(stats["sessions"], 2);

    // Cleanup (login logs are append-only; left as audit trail).
    cat.delete_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "t-role".into())
        .await
        .unwrap();
    cat.delete_menu("t-menu".into()).await.unwrap();
    cat.delete_dept("t-dept".into()).await.unwrap();
    cat.delete_dict_type("t-dtype".into()).await.unwrap();
    cat.delete_dict_item("t-ditem".into()).await.unwrap();
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn unknown_role_status_and_scope_fail_closed_on_read() {
    let Some((db, cat, schema)) = scratch_catalog("badvalues").await else {
        return;
    };
    sqlx::query(
        "INSERT INTO forge_menus (id, title, menu_type, permission, sort, enabled, visible)
         VALUES ('orders', 'Orders', 'menu', 'orders.access', 1, TRUE, TRUE)",
    )
    .execute(db.pool())
    .await
    .expect("seed menu");
    sqlx::query(
        "INSERT INTO forge_roles (id, name, menu_ids, status, data_scope) VALUES
         ('bad-status', 'Bad', '[\"orders\"]'::jsonb, 'weird', 'nonsense')",
    )
    .execute(db.pool())
    .await
    .expect("seed bad role");

    let role = cat
        .get_role(
            forge_kernel::core::SINGLE_TENANT_ID.into(),
            "bad-status".into(),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        role.status,
        RoleStatus::Disabled,
        "unknown status must fail closed"
    );
    assert_eq!(
        role.data_scope,
        DataScope::SelfOnly,
        "unknown scope must fail closed"
    );
    // A disabled role contributes nothing, so the bad status cannot leak grants.
    assert!(cat
        .permissions_for_roles(
            forge_kernel::core::SINGLE_TENANT_ID.into(),
            vec!["bad-status".into()]
        )
        .await
        .unwrap()
        .is_empty());

    drop_scratch(&db, &schema).await;
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn remove_dept_from_roles_preserves_option_order_and_clears_every_scope() {
    let Some((db, cat, schema)) = scratch_catalog("depts").await else {
        return;
    };
    sqlx::query(
        "INSERT INTO forge_roles (id, name, data_scope, dept_ids) VALUES
         ('custom-role', 'Custom', 'custom', '[\"d1\", \"d2\", \"d3\", \"d4\"]'::jsonb),
         ('dept-role', 'Dept', 'dept', '[\"d2\", \"d9\"]'::jsonb),
         ('only-role', 'Only', 'custom', '[\"d2\"]'::jsonb)",
    )
    .execute(db.pool())
    .await
    .expect("seed roles");

    assert_eq!(
        cat.remove_dept_from_roles("d2".into()).await.unwrap(),
        vec![
            "custom-role".to_string(),
            "dept-role".to_string(),
            "only-role".to_string()
        ]
    );
    let custom = cat
        .get_role(
            forge_kernel::core::SINGLE_TENANT_ID.into(),
            "custom-role".into(),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        custom.dept_ids,
        vec!["d1".to_string(), "d3".to_string(), "d4".to_string()],
        "surviving dept ids must keep their stored order"
    );
    // The id is stripped for every scope, not only `custom` (other ids survive).
    let dept = cat
        .get_role(
            forge_kernel::core::SINGLE_TENANT_ID.into(),
            "dept-role".into(),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        dept.dept_ids,
        vec!["d9".to_string()],
        "non-custom roles must also lose the deleted dept"
    );
    assert_eq!(dept.data_scope, DataScope::Dept);
    // Emptied custom scope is deny-all: the scope itself is not rewritten.
    let only = cat
        .get_role(
            forge_kernel::core::SINGLE_TENANT_ID.into(),
            "only-role".into(),
        )
        .await
        .unwrap()
        .unwrap();
    assert!(only.dept_ids.is_empty());
    assert_eq!(only.data_scope, DataScope::Custom);

    drop_scratch(&db, &schema).await;
}

use forge_module_system::*;
