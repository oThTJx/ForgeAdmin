//! Cross-backend contract tests for `ScheduleStore`.
//!
//! Runs against `MemoryScheduleStore` and, when `FORGE_TEST_DATABASE_URL` is
//! set, against `PgScheduleStore`. A behavior only one backend satisfies is a
//! defect (STANDARDS §2.7, I4).

use forge_jobs::ScheduleSpec;
use forge_module_task::{MemoryScheduleStore, ScheduleStore};
use serde_json::json;

fn spec(id: &str) -> ScheduleSpec {
    ScheduleSpec {
        id: id.into(),
        job: "test.echo".into(),
        cron: "* * * * *".into(),
        payload: json!({}),
        enabled: true,
        timezone: "UTC".into(),
        priority: 0,
        misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
        next_fire_at_unix: None,
        last_fire_at_unix: None,
        last_error: None,
        enqueued_by: None,
    }
}

async fn contract(store: &dyn ScheduleStore, tag: &str) {
    let id = format!("{tag}-schedule");
    store.save(spec(&id)).await.expect("save");

    let saved = store.get(id.clone()).await.expect("get").expect("exists");
    assert_eq!(saved.cron, "* * * * *", "{tag}: cron");
    let fire_at = saved
        .next_fire_at_unix
        .unwrap_or_else(|| panic!("{tag}: next fire"));

    let due = store.claim_due(fire_at + 1, 10).await.expect("claim");
    let first = due
        .iter()
        .find(|row| row.spec.id == id)
        .unwrap_or_else(|| panic!("{tag}: schedule is due"));
    assert_eq!(first.fire_at_unix, fire_at, "{tag}: fire time");
    let token = first.lease_token.clone();

    let again = store.claim_due(fire_at + 1, 10).await.expect("claim again");
    assert!(
        !again.iter().any(|row| row.spec.id == id),
        "{tag}: leased schedule is not claimable"
    );

    store.record_error(&id, "boom").await.expect("record error");
    assert_eq!(
        store
            .get(id.clone())
            .await
            .unwrap()
            .unwrap()
            .last_error
            .as_deref(),
        Some("boom"),
        "{tag}: error recorded"
    );

    store.release_due(&id, &token).await.expect("release");
    let reclaimed = store.claim_due(fire_at + 1, 10).await.expect("reclaim");
    let second = reclaimed
        .iter()
        .find(|row| row.spec.id == id)
        .unwrap_or_else(|| panic!("{tag}: released schedule is claimable"));
    let next_fire = fire_at + 300;
    store
        .mark_fired(&id, &second.lease_token, fire_at, next_fire)
        .await
        .expect("mark fired");

    let after = store.get(id.clone()).await.unwrap().unwrap();
    assert_eq!(
        after.next_fire_at_unix,
        Some(next_fire),
        "{tag}: next fire advanced"
    );
    assert_eq!(
        after.last_fire_at_unix,
        Some(fire_at),
        "{tag}: last fire recorded"
    );
    assert_eq!(after.last_error, None, "{tag}: error cleared");

    store.delete(id.clone()).await.expect("delete");
    assert!(
        store.get(id.clone()).await.unwrap().is_none(),
        "{tag}: deleted"
    );
}

#[tokio::test]
async fn schedule_store_contract() {
    let memory = MemoryScheduleStore::new();
    contract(&memory, "memory").await;

    #[cfg(feature = "postgres")]
    if let Some(url) = test_pg_url() {
        let admin = sqlx::PgPool::connect(&url)
            .await
            .expect("connect FORGE_TEST_DATABASE_URL");
        let db = forge_data_postgres::PgDatabase::connect(&url)
            .await
            .expect("connect FORGE_TEST_DATABASE_URL");
        let store = forge_module_task::PgScheduleStore::new(db);
        store.ensure_schema().await.expect("ensure schema");
        sqlx::raw_sql("TRUNCATE forge_job_schedules")
            .execute(&admin)
            .await
            .expect("truncate schedules");
        contract(&store, "postgres").await;
    }
}

#[cfg(feature = "postgres")]
fn test_pg_url() -> Option<String> {
    match std::env::var("FORGE_TEST_DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => Some(url),
        _ => {
            assert!(
                std::env::var("FORGE_REQUIRE_PG_TESTS").is_err(),
                "FORGE_REQUIRE_PG_TESTS=1 but FORGE_TEST_DATABASE_URL is unset"
            );
            None
        }
    }
}
