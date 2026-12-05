#![cfg(feature = "assistant")]

use forge_admin_server::assistant_store::PgConversationStore;
use forge_assistant::{ConversationStore, SessionId, Turn, TurnRole};
use forge_data_postgres::PgDatabase;

#[tokio::test(flavor = "multi_thread")]
async fn pg_conversation_store_survives_new_process_instance() {
    let Some(url) = std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
    else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return;
    };
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = PgConversationStore::new(&db);
    store.ensure_schema().await.expect("schema");
    let id = SessionId(format!(
        "assistant-pg-test:{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    store
        .append(
            &id,
            Turn {
                role: TurnRole::User,
                content: "persist me".into(),
            },
        )
        .expect("append");

    let restarted = PgConversationStore::new(&db);
    let state = restarted.load(&id).expect("load").expect("state");
    assert_eq!(state.turns.len(), 1);
    assert_eq!(state.turns[0].content, "persist me");
}
