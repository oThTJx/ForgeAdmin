//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-data-postgres --test pg_uow -- --ignored`

use forge_data::{DataError, Executor, Statement, Value};
use forge_data_postgres::PgDatabase;

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn audit_failure_rolls_back_business_row() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");

    db.execute(Statement::new(
        "DROP TABLE IF EXISTS forge_uow_smoke",
        vec![],
    ))
    .await
    .unwrap();
    db.execute(Statement::new(
        "CREATE TABLE forge_uow_smoke (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL
        )",
        vec![],
    ))
    .await
    .unwrap();
    db.execute(Statement::new(
        "CREATE TABLE IF NOT EXISTS forge_uow_audit (
            id TEXT PRIMARY KEY,
            body TEXT NOT NULL
        )",
        vec![],
    ))
    .await
    .unwrap();
    db.execute(Statement::new("DELETE FROM forge_uow_audit", vec![]))
        .await
        .unwrap();

    let err = db
        .transaction(async |tx| {
            tx.execute(Statement::new(
                "INSERT INTO forge_uow_smoke (id, title) VALUES ($1, $2)",
                vec![
                    Value::String("n1".into()),
                    Value::String("should-roll-back".into()),
                ],
            ))
            .await?;
            // Force audit failure with a bad statement shape.
            tx.execute(Statement::new(
                "INSERT INTO forge_uow_audit (id, body, missing_col) VALUES ($1, $2, $3)",
                vec![
                    Value::String("a1".into()),
                    Value::String("x".into()),
                    Value::String("y".into()),
                ],
            ))
            .await
            .map_err(|e| DataError::Message(format!("audit failed: {e}")))?;
            Ok(())
        })
        .await
        .expect_err("audit failure must abort the unit of work");
    assert!(err.to_string().contains("audit failed"), "{err}");

    let row = db
        .fetch_one(Statement::new(
            "SELECT id FROM forge_uow_smoke WHERE id = $1",
            vec![Value::String("n1".into())],
        ))
        .await
        .unwrap();
    assert!(row.is_none(), "business row must be absent after rollback");

    db.execute(Statement::new("DROP TABLE forge_uow_smoke", vec![]))
        .await
        .unwrap();
}
