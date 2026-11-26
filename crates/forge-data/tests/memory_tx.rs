use forge_data::{
    Condition, Executor, MemoryDatabase, SelectQuery, Statement, Transaction, Value,
};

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
    assert_eq!(
        row.get("name"),
        Some(&Value::String("ada".into()))
    );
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
