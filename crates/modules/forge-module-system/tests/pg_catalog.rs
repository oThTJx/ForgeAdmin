//! Postgres CatalogStore round-trip. Ignored without `FORGE_DATABASE_URL`.
//!
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-module-system --features postgres --test pg_catalog -- --ignored`
#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_module_system::{
    CatalogStore, DataScope, DeptRecord, DictItemRecord, DictTypeRecord, LoginLogRecord,
    MenuRecord, ParamRecord, PgCatalog, RoleRecord, RoleStatus, UserProfileExtra,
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
        menu_ids: vec!["t-menu".into()],
        remark: None,
        ..RoleRecord::default()
    })
    .await
    .expect("save role");
    assert!(cat.get_role("t-role".into()).await.unwrap().is_some());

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
        cat.permissions_for_roles(vec!["t-role".into()])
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

/// Isolated scratch schema (`search_path`) so migration tests never race the
/// shared-schema suites. Dropped (`CASCADE`) at the end of every test.
async fn scratch_catalog(label: &str) -> Option<(PgDatabase, PgCatalog, String)> {
    let base = std::env::var("FORGE_DATABASE_URL").ok()?;
    let schema = format!("rbac_v2_{label}_{}", uuid::Uuid::new_v4().simple());
    let admin = PgDatabase::connect(&base).await.expect("connect");
    sqlx::query(&format!("CREATE SCHEMA {schema}"))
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
    let _ = sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
        .execute(db.pool())
        .await;
}

async fn column_exists(db: &PgDatabase, column: &str) -> bool {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.columns
         WHERE table_schema = current_schema()
           AND table_name = 'forge_roles' AND column_name = $1)",
    )
    .bind(column)
    .fetch_one(db.pool())
    .await
    .expect("information_schema probe")
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn rbac_v2_migration_maps_legacy_permissions_and_is_one_shot() {
    let Some((db, cat, schema)) = scratch_catalog("migrate").await else {
        return;
    };
    sqlx::query(
        "INSERT INTO forge_menus (id, title, menu_type, permission, sort, enabled, visible)
         VALUES ('orders', 'Orders', 'menu', 'orders.access', 1, TRUE, TRUE),
                ('orders.create', 'Create', 'button', 'orders.create', 2, TRUE, FALSE),
                ('orders.export', 'Export', 'button', 'orders.export', 3, TRUE, FALSE)",
    )
    .execute(db.pool())
    .await
    .expect("seed menus");
    sqlx::query(
        "INSERT INTO forge_roles (id, name, permissions) VALUES
         ('legacy-star', 'Star', '[\"*\"]'::jsonb),
         ('legacy-ops', 'Ops', '[\"orders.access\", \"orders.export\"]'::jsonb),
         ('legacy-hq', 'HQ', '[\"orders.access\", \"orders.scope.dept\"]'::jsonb),
         ('legacy-none', 'None', '[]'::jsonb)",
    )
    .execute(db.pool())
    .await
    .expect("seed legacy roles");
    assert!(column_exists(&db, "permissions").await);

    let report = cat.migrate_rbac_v2().await.expect("migrate");
    // `legacy-none` carries no legacy grants: the overwrite guard keeps it as-is.
    assert_eq!(report.roles_migrated, 3);
    assert_eq!(report.roles_preserved, 1);
    assert!(report.permissions_column_dropped);
    assert!(!column_exists(&db, "permissions").await);
    // Host migration 24 index (also created by `ensure_schema`).
    let indexed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_indexes
         WHERE schemaname = current_schema() AND indexname = 'forge_roles_menu_ids_gin')",
    )
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert!(indexed, "forge_roles_menu_ids_gin is missing");

    let star = cat.get_role("legacy-star".into()).await.unwrap().unwrap();
    assert_eq!(
        star.menu_ids,
        vec![
            "orders".to_string(),
            "orders.create".to_string(),
            "orders.export".to_string()
        ]
    );
    assert_eq!(star.data_scope, DataScope::All);
    assert!(star.builtin);
    assert!(star.created_at > 0);

    let ops = cat.get_role("legacy-ops".into()).await.unwrap().unwrap();
    assert_eq!(
        ops.menu_ids,
        vec!["orders".to_string(), "orders.export".to_string()]
    );
    assert_eq!(ops.data_scope, DataScope::SelfOnly);
    assert!(!ops.builtin);
    assert_eq!(
        cat.permissions_for_roles(vec!["legacy-ops".into()])
            .await
            .unwrap(),
        vec!["orders.access".to_string(), "orders.export".to_string()]
    );

    let hq = cat.get_role("legacy-hq".into()).await.unwrap().unwrap();
    assert_eq!(hq.menu_ids, vec!["orders".to_string()]);
    assert_eq!(hq.data_scope, DataScope::DeptAndSub);

    let none = cat.get_role("legacy-none".into()).await.unwrap().unwrap();
    assert!(none.menu_ids.is_empty());
    assert_eq!(none.data_scope, DataScope::SelfOnly);

    // Second run is a no-op: the gate is the (now dropped) legacy column.
    let again = cat.migrate_rbac_v2().await.expect("second migrate");
    assert_eq!(again.roles_migrated, 0);
    assert_eq!(again.roles_preserved, 0);
    assert!(!again.permissions_column_dropped);

    drop_scratch(&db, &schema).await;
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn rbac_v2_migration_leaves_v2_configured_roles_untouched() {
    let Some((db, cat, schema)) = scratch_catalog("guard").await else {
        return;
    };
    sqlx::query(
        "INSERT INTO forge_menus (id, title, menu_type, permission, sort, enabled, visible)
         VALUES ('orders', 'Orders', 'menu', 'orders.access', 1, TRUE, TRUE),
                ('orders.create', 'Create', 'button', 'orders.create', 2, TRUE, FALSE)",
    )
    .execute(db.pool())
    .await
    .expect("seed menus");
    // Mixed-version window: the v2 role editor already wrote grants / scope /
    // builtin while the legacy column still exists. Every v2 write stamps
    // `updated_at`, which is the discriminator the migration relies on.
    sqlx::query(
        "INSERT INTO forge_roles
            (id, name, permissions, menu_ids, data_scope, dept_ids, builtin, created_at,
             updated_at)
         VALUES
           ('v2-custom', 'Custom', '[\"orders.access\"]'::jsonb,
            '[\"orders.create\"]'::jsonb, 'custom', '[\"d1\"]'::jsonb, FALSE, 123, 500),
           ('v2-dept', 'Dept', '[]'::jsonb, '[]'::jsonb, 'dept', '[]'::jsonb, FALSE, 456,
            500),
           ('v2-star-self', 'StarSelf', '[\"*\"]'::jsonb, '[\"orders\"]'::jsonb, 'self',
            '[]'::jsonb, FALSE, 0, 500),
           ('v2-seeded', 'Seeded', '[\"*\"]'::jsonb, '[]'::jsonb, 'all', '[]'::jsonb, TRUE,
            789, 500)",
    )
    .execute(db.pool())
    .await
    .expect("seed v2 roles");

    let report = cat.migrate_rbac_v2().await.expect("migrate");
    assert_eq!(report.roles_migrated, 0);
    assert_eq!(report.roles_preserved, 4);
    assert!(report.permissions_column_dropped);
    assert!(!column_exists(&db, "permissions").await);

    let custom = cat.get_role("v2-custom".into()).await.unwrap().unwrap();
    assert_eq!(custom.menu_ids, vec!["orders.create".to_string()]);
    assert_eq!(custom.data_scope, DataScope::Custom);
    assert_eq!(custom.dept_ids, vec!["d1".to_string()]);
    assert!(!custom.builtin);
    assert_eq!(custom.created_at, 123);

    let dept = cat.get_role("v2-dept".into()).await.unwrap().unwrap();
    assert_eq!(dept.data_scope, DataScope::Dept);
    assert!(dept.menu_ids.is_empty());

    // A v2 row that kept the default `self` scope while the legacy list survived
    // must not be re-derived: revoked grants stay revoked and legacy `*` does not
    // turn it into a builtin/all super-admin.
    let star_self = cat.get_role("v2-star-self".into()).await.unwrap().unwrap();
    assert_eq!(star_self.menu_ids, vec!["orders".to_string()]);
    assert_eq!(star_self.data_scope, DataScope::SelfOnly);
    assert!(!star_self.builtin, "legacy `*` must not escalate a v2 row");
    assert!(
        star_self.created_at > 0,
        "creation stamp is backfilled once"
    );
    assert!(star_self.updated_at > 0, "the v2 stamp is kept as-is");

    let seeded = cat.get_role("v2-seeded".into()).await.unwrap().unwrap();
    assert!(seeded.builtin);
    assert_eq!(seeded.data_scope, DataScope::All);
    assert!(
        seeded.menu_ids.is_empty(),
        "seeded grants are not re-derived"
    );

    drop_scratch(&db, &schema).await;
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn rbac_v2_migration_after_menu_grant_still_migrates_legacy_roles() {
    // Upgrade ordering regression: the menu seeder (order 10) grants every
    // non-button node to `menu_ids = '[]'` non-builtin roles **before** the
    // rbac_v2 seeder (order 15) migrates. That maintenance grant must not stamp
    // `updated_at`, or the migration misreads genuine legacy roles as
    // v2-authored and preserves them (legacy `*` never becomes builtin/all,
    // `*.scope.dept` never dept_and_sub, button-node grants are lost when the
    // `permissions` column is dropped).
    let Some((db, cat, schema)) = scratch_catalog("order").await else {
        return;
    };
    sqlx::query(
        "INSERT INTO forge_menus (id, title, menu_type, permission, sort, enabled, visible)
         VALUES ('orders', 'Orders', 'menu', 'orders.access', 1, TRUE, TRUE),
                ('orders.create', 'Create', 'button', 'orders.create', 2, TRUE, FALSE)",
    )
    .execute(db.pool())
    .await
    .expect("seed menus");
    // Genuine legacy rows: `permissions` set, grants empty, never v2-written.
    sqlx::query(
        "INSERT INTO forge_roles (id, name, permissions, menu_ids, builtin, created_at, updated_at)
         VALUES
           ('legacy-star', 'Star', '[\"*\"]'::jsonb, '[]'::jsonb, FALSE, 0, 0),
           ('legacy-hq', 'HQ', '[\"orders.access\", \"orders.scope.dept\"]'::jsonb,
            '[]'::jsonb, FALSE, 0, 0),
           ('legacy-button', 'Button', '[\"orders.create\"]'::jsonb, '[]'::jsonb, FALSE, 0, 0)",
    )
    .execute(db.pool())
    .await
    .expect("seed legacy roles");

    // Order 10: menu seeder maintenance grant.
    let granted = cat
        .grant_all_enabled_menus_to_empty_non_wildcard_roles()
        .await
        .expect("grant all");
    assert_eq!(granted, 3, "every empty non-builtin role is granted");
    for id in ["legacy-star", "legacy-hq", "legacy-button"] {
        let role = cat.get_role(id.into()).await.unwrap().unwrap();
        assert_eq!(
            role.menu_ids,
            vec!["orders".to_string()],
            "{id}: only non-button nodes are granted"
        );
        assert_eq!(
            role.updated_at, 0,
            "{id}: the maintenance grant must not stamp the role model"
        );
    }

    // Order 15: one-shot migration, driven by `updated_at == 0`.
    let report = cat.migrate_rbac_v2().await.expect("migrate");
    assert_eq!(
        report.roles_migrated, 3,
        "granted legacy roles are still migrated, not preserved"
    );
    assert_eq!(report.roles_preserved, 0);
    assert!(report.permissions_column_dropped);

    let star = cat.get_role("legacy-star".into()).await.unwrap().unwrap();
    assert_eq!(
        star.menu_ids,
        vec!["orders".to_string(), "orders.create".to_string()]
    );
    assert_eq!(star.data_scope, DataScope::All);
    assert!(
        star.builtin,
        "legacy `*` must become the builtin/wildcard role"
    );

    let hq = cat.get_role("legacy-hq".into()).await.unwrap().unwrap();
    assert_eq!(hq.data_scope, DataScope::DeptAndSub);
    assert!(!hq.builtin);

    // The button-mapped code survives the grant-then-migrate order even though
    // the maintenance grant skipped button nodes.
    let button = cat.get_role("legacy-button".into()).await.unwrap().unwrap();
    assert_eq!(
        button.menu_ids,
        vec!["orders".to_string(), "orders.create".to_string()]
    );
    assert_eq!(
        cat.permissions_for_roles(vec!["legacy-button".into()])
            .await
            .unwrap(),
        vec!["orders.access".to_string(), "orders.create".to_string()]
    );

    drop_scratch(&db, &schema).await;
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

    let role = cat.get_role("bad-status".into()).await.unwrap().unwrap();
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
        .permissions_for_roles(vec!["bad-status".into()])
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
    let custom = cat.get_role("custom-role".into()).await.unwrap().unwrap();
    assert_eq!(
        custom.dept_ids,
        vec!["d1".to_string(), "d3".to_string(), "d4".to_string()],
        "surviving dept ids must keep their stored order"
    );
    // The id is stripped for every scope, not only `custom` (other ids survive).
    let dept = cat.get_role("dept-role".into()).await.unwrap().unwrap();
    assert_eq!(
        dept.dept_ids,
        vec!["d9".to_string()],
        "non-custom roles must also lose the deleted dept"
    );
    assert_eq!(dept.data_scope, DataScope::Dept);
    // Emptied custom scope is deny-all: the scope itself is not rewritten.
    let only = cat.get_role("only-role".into()).await.unwrap().unwrap();
    assert!(only.dept_ids.is_empty());
    assert_eq!(only.data_scope, DataScope::Custom);

    drop_scratch(&db, &schema).await;
}
