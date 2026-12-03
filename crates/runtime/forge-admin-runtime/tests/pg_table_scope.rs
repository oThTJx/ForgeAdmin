//! Scope   SQL on Postgres. Ignored without `FORGE_DATABASE_URL`.
//!
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-admin-runtime --test pg_table_scope -- --ignored`

use forge_admin_runtime::{
    notes_resource, secure_query, AdminPrincipal, AdminRuntime, ColumnType, PermissionPolicy,
    Record, RecordId, ResourceDataProvider, TableResourceProvider, UserQuery,
};
use forge_data::{Executor, Statement, Transaction, Value};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::AttrMap;
use serde_json::json;
use std::sync::Arc;

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn scope_filter_runs_in_sql_not_only_memory() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = Arc::new(PgDatabase::connect(&url).await.expect("connect"));

    db.execute(Statement::new(
        "DROP TABLE IF EXISTS forge_admin_notes_scope",
        vec![],
    ))
    .await
    .unwrap();
    db.execute(Statement::new(
        "CREATE TABLE forge_admin_notes_scope (
            id TEXT PRIMARY KEY,
            owner_id TEXT NOT NULL,
            title TEXT NOT NULL,
            published BOOLEAN NOT NULL DEFAULT false,
            site TEXT NOT NULL,
            internal_score INT NOT NULL DEFAULT 0
        )",
        vec![],
    ))
    .await
    .unwrap();

    for (id, owner, title, site) in [
        ("n1", "alice", "East", "east"),
        ("n2", "bob", "West", "west"),
        ("n3", "x", "Central", "central"),
    ] {
        db.execute(Statement::new(
            "INSERT INTO forge_admin_notes_scope
             (id, owner_id, title, published, site, internal_score)
             VALUES ($1, $2, $3, false, $4, 0)",
            vec![
                Value::String(id.into()),
                Value::String(owner.into()),
                Value::String(title.into()),
                Value::String(site.into()),
            ],
        ))
        .await
        .unwrap();
    }

    let provider: Arc<dyn forge_admin_runtime::ResourceDataProvider> = Arc::new(
        TableResourceProvider::new(
            db.clone(),
            "forge_admin_notes_scope",
            "id",
            [
                "id",
                "owner_id",
                "title",
                "published",
                "site",
                "internal_score",
            ],
        )
        .with_column_types([
            ("published", ColumnType::Bool),
            ("internal_score", ColumnType::Int),
        ]),
    );

    let mut runtime = AdminRuntime::new(PermissionPolicy::new().scope_by_attr("site"));
    runtime
        .register(notes_resource(), provider)
        .expect("register");

    let alice = AdminPrincipal::new(
        "alice",
        [
            "notes.access",
            "notes.create",
            "notes.update",
            "notes.delete",
            "notes.field.internal_score",
        ],
    )
    .with_attrs(AttrMap::new().set("site", "east"));

    let page = runtime
        .list(&alice, UserQuery::new("notes"))
        .await
        .expect("list");
    assert_eq!(page.items.len(), 1, "west/central must not leak");
    assert_eq!(page.items[0].id.0, "n1");

    // View pushes scope into SQL via find_scoped.
    assert!(
        runtime
            .view(&alice, "notes", &RecordId::new("n2"))
            .await
            .expect("view west")
            .is_none(),
        "out-of-scope view must not fetch a row"
    );
    assert!(
        runtime
            .view(&alice, "notes", &RecordId::new("n1"))
            .await
            .expect("view east")
            .is_some(),
        "in-scope view must fetch"
    );

    // BOOLEAN filters bind as bool, not TEXT (would be a PG type error).
    let mut bool_q = UserQuery::new("notes");
    bool_q.filters.insert("published".into(), "false".into());
    let filtered = runtime.list(&alice, bool_q).await.expect("bool filter");
    assert_eq!(filtered.items.len(), 1, "bool filter must run in SQL");
    assert_eq!(filtered.items[0].id.0, "n1");

    // Prove the SQL statement itself embeds the scope predicate.
    let policy = PermissionPolicy::new().scope_by_attr("site");
    let secured = secure_query(
        &policy,
        &alice,
        &forge_admin_runtime::notes_resource(),
        UserQuery::new("notes"),
    )
    .unwrap();
    let table = TableResourceProvider::new(
        db.clone(),
        "forge_admin_notes_scope",
        "id",
        [
            "id",
            "owner_id",
            "title",
            "published",
            "site",
            "internal_score",
        ],
    );
    let stmt = table.list_statement(&secured);
    assert!(stmt.sql.contains("site = $1"));
    assert_eq!(stmt.parameters, vec![Value::String("east".into())]);

    // Create inside scope + out of scope denial.
    let created = runtime
        .create(
            &alice,
            "notes",
            Record {
                id: RecordId::new("n-new"),
                data: json!({
                    "id": "n-new",
                    "owner_id": "alice",
                    "title": "fresh",
                    "published": false,
                    "site": "east",
                    "internal_score": 0
                }),
            },
        )
        .await
        .expect("create");
    assert_eq!(created.data["title"], json!("fresh"));

    let denied = runtime
        .create(
            &alice,
            "notes",
            Record {
                id: RecordId::new("n-steal"),
                data: json!({
                    "id": "n-steal",
                    "owner_id": "alice",
                    "title": "nope",
                    "published": false,
                    "site": "west",
                    "internal_score": 0
                }),
            },
        )
        .await
        .expect_err("out of scope");
    assert!(denied.to_string().contains("record_out_of_scope"));
}

#[tokio::test]
async fn transactional_table_writes_roll_back_or_skip() {
    let Some(url) = database_url() else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return;
    };
    let db = Arc::new(PgDatabase::connect(&url).await.expect("connect"));
    db.execute(Statement::new(
        "DROP TABLE IF EXISTS forge_admin_notes_tx",
        vec![],
    ))
    .await
    .unwrap();
    db.execute(Statement::new(
        "CREATE TABLE forge_admin_notes_tx (
            id TEXT PRIMARY KEY,
            owner_id TEXT NOT NULL,
            title TEXT NOT NULL,
            published BOOLEAN NOT NULL DEFAULT false
        )",
        vec![],
    ))
    .await
    .unwrap();

    let provider = TableResourceProvider::new(
        db.clone(),
        "forge_admin_notes_tx",
        "id",
        ["id", "owner_id", "title", "published"],
    );
    let record = Record {
        id: RecordId::new("tx1"),
        data: json!({
            "id": "tx1",
            "owner_id": "bob",
            "title": "temp",
            "published": false
        }),
    };

    let mut tx = db.begin().await.expect("begin");
    provider
        .create_in(&tx, record.clone())
        .await
        .expect("create_in");
    provider
        .update_in(
            &tx,
            &Record {
                id: RecordId::new("tx1"),
                data: json!({
                    "id": "tx1",
                    "owner_id": "bob",
                    "title": "updated",
                    "published": true
                }),
            },
        )
        .await
        .expect("update_in");
    tx.rollback().await.expect("rollback");

    let found = provider.find(&RecordId::new("tx1")).await.expect("find");
    assert!(found.is_none(), "rolled-back create_in must leave no row");

    // Commit path: create then delete_in inside one transaction.
    let mut tx = db.begin().await.expect("begin2");
    provider
        .create_in(&tx, record)
        .await
        .expect("create_in commit");
    tx.commit().await.expect("commit");
    assert!(provider
        .find(&RecordId::new("tx1"))
        .await
        .unwrap()
        .is_some());

    let mut tx = db.begin().await.expect("begin3");
    provider
        .delete_in(&tx, &RecordId::new("tx1"))
        .await
        .expect("delete_in");
    tx.commit().await.expect("commit delete");
    assert!(provider
        .find(&RecordId::new("tx1"))
        .await
        .unwrap()
        .is_none());
}
