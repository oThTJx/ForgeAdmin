#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_module_member::verification::{
    ChallengeVerification, VerificationChallengeStore, VerificationChannel,
    VerificationRateLimitStore,
};
use forge_module_member::{
    PgVerificationChallengeStore, PgVerificationRateLimitStore, MEMBERS_V2_SQL,
    MEMBERS_V3_SQL, MEMBERS_V4_SQL, SCHEMA_SQL,
};
use forge_module_messaging_api::VerificationDeliveryMode;

#[tokio::test]
async fn postgres_rate_limit_is_shared_and_challenge_is_single_use() {
    let Ok(database_url) = std::env::var("FORGE_TEST_DATABASE_URL") else {
        return;
    };
    let db = PgDatabase::connect(&database_url).await.unwrap();
    sqlx::raw_sql(SCHEMA_SQL)
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::raw_sql(MEMBERS_V2_SQL)
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::raw_sql(MEMBERS_V3_SQL)
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::raw_sql(MEMBERS_V4_SQL)
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::raw_sql(
        "TRUNCATE forge_verification_challenges, forge_verification_rate_limits",
    )
    .execute(db.pool())
    .await
    .unwrap();

    let first = PgVerificationRateLimitStore::new(db.clone());
    let second = PgVerificationRateLimitStore::new(db.clone());
    first.hit("send:sms:member", 2, 600, 1_000).await.unwrap();
    second.hit("send:sms:member", 2, 600, 1_001).await.unwrap();
    assert!(second
        .hit("send:sms:member", 2, 600, 1_002)
        .await
        .is_err());
    first.hit("send:sms:member", 2, 600, 1_601).await.unwrap();

    let challenges = PgVerificationChallengeStore::new(db.clone());
    challenges
        .issue(
            VerificationChannel::Sms,
            "destination-key".into(),
            "correct-hash".into(),
            VerificationDeliveryMode::Live,
            2_000,
        )
        .await
        .unwrap();
    assert_eq!(
        challenges
            .verify_and_consume(
                VerificationChannel::Sms,
                "destination-key",
                "correct-hash",
                2_001,
            )
            .await
            .unwrap(),
        ChallengeVerification::Verified {
            mode: VerificationDeliveryMode::Live
        }
    );
    assert_eq!(
        challenges
            .verify_and_consume(
                VerificationChannel::Sms,
                "destination-key",
                "correct-hash",
                2_002,
            )
            .await
            .unwrap(),
        ChallengeVerification::NotFound
    );
}
