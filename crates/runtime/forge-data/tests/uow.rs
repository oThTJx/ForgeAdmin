use forge_data::{run_in_transaction, DataError, Executor, MemoryDatabase, Statement, Value};

#[tokio::test]
async fn unit_of_work_commits_on_ok() {
    let db = MemoryDatabase::new();
    db.transaction(async |tx| {
        tx.execute(Statement::new(
            "INSERT",
            vec![
                Value::String("row-1".into()),
                Value::Json(serde_json::json!({"title": "ok"})),
            ],
        ))
        .await?;
        Ok(())
    })
    .await
    .expect("commit");

    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String("row-1".into())]))
        .await
        .unwrap();
    assert!(row.is_some());
}

#[tokio::test]
async fn unit_of_work_rolls_back_when_work_errors() {
    let db = MemoryDatabase::new();
    let err = db
        .transaction(async |tx| {
            tx.execute(Statement::new(
                "INSERT",
                vec![
                    Value::String("row-1".into()),
                    Value::Json(serde_json::json!({"title": "temp"})),
                ],
            ))
            .await?;
            Err::<(), _>(DataError::Message("forced audit failure".into()))
        })
        .await
        .expect_err("must fail");
    assert!(err.to_string().contains("forced audit failure"));

    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String("row-1".into())]))
        .await
        .unwrap();
    assert!(row.is_none(), "business row must not remain after rollback");
}

#[tokio::test]
async fn run_in_transaction_helper_matches_trait() {
    let db = MemoryDatabase::new();
    let tx = db.begin();
    let n = run_in_transaction(tx, async |tx| {
        tx.execute(Statement::new(
            "INSERT",
            vec![
                Value::String("a".into()),
                Value::Json(serde_json::json!({"n": 1})),
            ],
        ))
        .await?;
        Ok(7_u32)
    })
    .await
    .expect("ok");
    assert_eq!(n, 7);
}
