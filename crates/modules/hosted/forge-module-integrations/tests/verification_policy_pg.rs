#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_module_integrations::verification_policy::{
    VerificationPolicy, VerificationPolicyStore, VerificationTestInbox,
};
use forge_module_integrations::{
    PgVerificationPolicyStore, PgVerificationTestInbox, SCHEMA_BASELINE,
};
use forge_module_messaging_api::VerificationChannel;
use sqlx::Row;

#[tokio::test]
async fn postgres_policy_and_test_inbox_round_trip() {
    let Ok(database_url) = std::env::var("FORGE_TEST_DATABASE_URL") else {
        return;
    };
    let db = PgDatabase::connect(&database_url).await.unwrap();
    // The baseline uses plain CREATE TABLE; a shared database already carrying
    // the schema must not fail the test (the TRUNCATE below is the real setup).
    let _ = sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_BASELINE))
        .execute(db.pool())
        .await;
    sqlx::raw_sql("TRUNCATE forge_verification_policies, forge_verification_test_messages")
        .execute(db.pool())
        .await
        .unwrap();

    let policies = PgVerificationPolicyStore::new(db.clone());
    policies
        .put(
            VerificationPolicy::try_new(
                VerificationChannel::Email,
                false,
                vec![" Member@Example.COM ".into(), "tester@example.com".into()],
            )
            .unwrap(),
        )
        .await
        .unwrap();
    let policy = policies.get(VerificationChannel::Email).await.unwrap();
    assert_eq!(
        policy.test_recipients,
        vec!["member@example.com", "tester@example.com"]
    );

    let inbox = PgVerificationTestInbox::with_pepper(db.clone(), b"test-inbox-pg").unwrap();
    let id = inbox
        .create(
            "challenge-pg",
            VerificationChannel::Email,
            "member@example.com",
            "123456",
            300,
            2_000,
        )
        .await
        .unwrap();
    let row = sqlx::query(
        "SELECT code_ciphertext, destination_masked FROM forge_verification_test_messages WHERE id = $1",
    )
    .bind(&id)
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert_ne!(row.get::<Vec<u8>, _>("code_ciphertext"), b"123456");
    assert_eq!(
        row.get::<String, _>("destination_masked"),
        "m***@example.com"
    );
    assert_eq!(inbox.reveal(&id, 2_001, "admin-1").await.unwrap(), "123456");
    assert_eq!(inbox.list(2_002).await.unwrap().len(), 1);
    inbox.delete_by_challenge("challenge-pg").await.unwrap();
    assert!(inbox.list(2_003).await.unwrap().is_empty());
}
