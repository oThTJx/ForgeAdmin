//! Postgres-backed assistant conversation persistence.

use forge_assistant::{ConversationState, ConversationStore, SessionId, StoreError, Turn};
use forge_data::{Executor, Statement, Value as DataValue};
use forge_data_postgres::PgDatabase;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS assistant_conversation (
  session_id TEXT PRIMARY KEY,
  summary TEXT NOT NULL DEFAULT '',
  turns JSONB NOT NULL DEFAULT '[]'::jsonb,
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
)
"#;

#[derive(Clone)]
pub struct PgConversationStore {
    db: PgDatabase,
}

impl PgConversationStore {
    pub fn new(db: &PgDatabase) -> Self {
        Self { db: db.clone() }
    }

    pub async fn ensure_schema(&self) -> Result<(), StoreError> {
        self.db
            .execute(Statement::new(SCHEMA_SQL, Vec::new()))
            .await
            .map(|_| ())
            .map_err(|e| StoreError::Unavailable(e.to_string()))
    }

    fn load_state(&self, id: &SessionId) -> Result<Option<ConversationState>, StoreError> {
        block_on(async {
            let row = self
                .db
                .fetch_one(Statement::new(
                    "SELECT summary, turns FROM assistant_conversation WHERE session_id = $1",
                    vec![DataValue::String(id.0.clone())],
                ))
                .await
                .map_err(|e| StoreError::Unavailable(e.to_string()))?;
            let Some(row) = row else {
                return Ok(None);
            };
            let summary = match row.get("summary") {
                Some(DataValue::String(value)) => value.clone(),
                _ => String::new(),
            };
            let turns = match row.get("turns") {
                Some(DataValue::Json(value)) => serde_json::from_value(value.clone())
                    .map_err(|e| StoreError::Unavailable(format!("decode turns: {e}")))?,
                _ => Vec::new(),
            };
            Ok(Some(ConversationState { summary, turns }))
        })
    }
}

impl ConversationStore for PgConversationStore {
    fn load(&self, id: &SessionId) -> Result<Option<ConversationState>, StoreError> {
        self.load_state(id)
    }

    fn append(&self, id: &SessionId, turn: Turn) -> Result<(), StoreError> {
        let encoded = serde_json::to_value(vec![turn])
            .map_err(|e| StoreError::Unavailable(format!("encode turn: {e}")))?;
        block_on(async {
            self.db
                .execute(Statement::new(
                    r#"
                    INSERT INTO assistant_conversation (session_id, summary, turns)
                    VALUES ($1, '', $2)
                    ON CONFLICT (session_id) DO UPDATE
                    SET turns = assistant_conversation.turns || EXCLUDED.turns,
                        updated_at = now()
                    "#,
                    vec![DataValue::String(id.0.clone()), DataValue::Json(encoded)],
                ))
                .await
                .map(|_| ())
                .map_err(|e| StoreError::Unavailable(e.to_string()))
        })
    }

    fn summarize(&self, id: &SessionId, keep: usize) -> Result<(), StoreError> {
        let Some(mut state) = self.load_state(id)? else {
            return Err(StoreError::NotFound);
        };
        if state.turns.len() <= keep {
            return Ok(());
        }
        let dropped: Vec<Turn> = state.turns.drain(0..state.turns.len() - keep).collect();
        let summary: Vec<String> = dropped
            .iter()
            .map(|turn| format!("{:?}: {}", turn.role, turn.content))
            .collect();
        if !state.summary.is_empty() {
            state.summary.push('\n');
        }
        state.summary.push_str(&summary.join("\n"));
        let turns = serde_json::to_value(state.turns)
            .map_err(|e| StoreError::Unavailable(format!("encode turns: {e}")))?;
        block_on(async {
            self.db
                .execute(Statement::new(
                    "UPDATE assistant_conversation SET summary = $2, turns = $3, updated_at = now() WHERE session_id = $1",
                    vec![
                        DataValue::String(id.0.clone()),
                        DataValue::String(state.summary),
                        DataValue::Json(turns),
                    ],
                ))
                .await
                .map(|_| ())
                .map_err(|e| StoreError::Unavailable(e.to_string()))
        })
    }
}

fn block_on<T>(fut: impl std::future::Future<Output = T>) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(fut)),
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("assistant store runtime")
            .block_on(fut),
    }
}
