use forge_data::{Condition, Executor, MemoryDatabase, SelectQuery, Statement, Transaction, Value};

#[tokio::test]
async fn insert_and_get() {
    let db = MemoryDatabase::new();
    db.execute(Statement::new(
        "INSERT",
        vec![
            Value::String("u1".into()),
            Value::Json(serde_json::json!({"name": "ada"})),
        ],
    ))
    .await
    .unwrap();

    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String("u1".into())]))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.get("name"), Some(&Value::String("ada".into())));
}

#[tokio::test]
async fn transaction_rollback_discards_writes() {
    let db = MemoryDatabase::new();
    let mut tx = db.begin();
    tx.execute(Statement::new(
        "INSERT",
        vec![
            Value::String("u1".into()),
            Value::Json(serde_json::json!({"name": "temp"})),
        ],
    ))
    .await
    .unwrap();
    tx.rollback().await.unwrap();

    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String("u1".into())]))
        .await
        .unwrap();
    assert!(row.is_none());
}

#[tokio::test]
async fn transaction_commit_persists() {
    let db = MemoryDatabase::new();
    let mut tx = db.begin();
    tx.execute(Statement::new(
        "INSERT",
        vec![
            Value::String("u1".into()),
            Value::Json(serde_json::json!({"name": "bob"})),
        ],
    ))
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String("u1".into())]))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.get("name"), Some(&Value::String("bob".into())));
}

#[tokio::test]
async fn concurrent_commit_loses_loser_via_generation() {
    let db = MemoryDatabase::new();
    let mut tx_a = db.begin();
    let mut tx_b = db.begin();

    tx_a.execute(Statement::new(
        "INSERT",
        vec![
            Value::String("a".into()),
            Value::Json(serde_json::json!({"n": 1})),
        ],
    ))
    .await
    .unwrap();
    tx_b.execute(Statement::new(
        "INSERT",
        vec![
            Value::String("b".into()),
            Value::Json(serde_json::json!({"n": 2})),
        ],
    ))
    .await
    .unwrap();

    tx_a.commit().await.expect("first commit wins");
    let err = tx_b.commit().await.expect_err("second must fail");
    assert!(
        err.to_string().contains("generation conflict"),
        "unexpected: {err}"
    );

    let a = db
        .fetch_one(Statement::new("GET", vec![Value::String("a".into())]))
        .await
        .unwrap();
    let b = db
        .fetch_one(Statement::new("GET", vec![Value::String("b".into())]))
        .await
        .unwrap();
    assert!(a.is_some(), "winner's write kept");
    assert!(b.is_none(), "loser's write must not clobber");
}

#[test]
fn query_ast_compiles_placeholder() {
    let q = SelectQuery::from("users")
        .columns(["id", "name"])
        .filter(Condition::eq("status", Value::String("active".into())));
    let stmt = q.compile_placeholder();
    assert!(stmt.sql.contains("FROM users"));
    assert!(stmt.sql.contains("status = $1"));
    assert_eq!(stmt.parameters.len(), 1);
}

#[test]
fn query_ast_compiles_nested_and_or_not() {
    let q = SelectQuery::from("notes")
        .filter(Condition::And(vec![
            Condition::eq("site", Value::String("east".into())),
            Condition::eq("owner_id", Value::String("alice".into())),
        ]))
        .filter(Condition::Or(vec![
            Condition::eq("published", Value::Bool(true)),
            Condition::eq("draft", Value::Bool(true)),
        ]))
        .filter(Condition::Not(Box::new(Condition::eq(
            "deleted",
            Value::Bool(true),
        ))));
    let stmt = q.compile_placeholder();
    assert!(stmt.sql.contains("(site = $1 AND owner_id = $2)"));
    assert!(stmt.sql.contains("(published = $3 OR draft = $4)"));
    assert!(stmt.sql.contains("NOT (deleted = $5)"));
    assert_eq!(stmt.parameters.len(), 5);
}
