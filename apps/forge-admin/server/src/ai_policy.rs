//! Admin-editable AI policy overlay (profile `[ai]` is the boot baseline).

use forge_data::{Executor, Statement, Value as DataValue};
use forge_data_postgres::PgDatabase;
use forge_kernel::HotSwap;
use forge_model::{
    ai_config_from_document, ai_config_to_document, AiConfig, AiPolicyDocument, ConfigError,
};
use std::sync::Arc;

pub const AI_POLICY_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_ai_policy (
    id SMALLINT PRIMARY KEY CHECK (id = 1),
    body JSONB NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
"#;

pub type SharedAiConfig = Arc<HotSwap<AiConfig>>;

/// Live ModelGateway swapped when Admin AI policy changes (assistant feature).
pub type SharedModelGateway = Arc<HotSwap<forge_model::ModelGateway>>;

#[derive(Clone)]
pub struct AiPolicyStore {
    db: PgDatabase,
}

impl AiPolicyStore {
    pub fn new(db: &PgDatabase) -> Self {
        Self { db: db.clone() }
    }

    pub async fn ensure_schema(&self) -> Result<(), String> {
        self.db
            .execute(Statement::new(AI_POLICY_SCHEMA_SQL, Vec::new()))
            .await
            .map(|_| ())
            .map_err(|e| format!("ai policy schema: {e}"))
    }

    pub async fn load_overlay(&self) -> Result<Option<AiPolicyDocument>, String> {
        let row = self
            .db
            .fetch_one(Statement::new(
                "SELECT body FROM forge_ai_policy WHERE id = 1",
                Vec::new(),
            ))
            .await
            .map_err(|e| format!("ai policy load: {e}"))?;
        let Some(row) = row else {
            return Ok(None);
        };
        let body = match row.get("body") {
            Some(DataValue::Json(value)) => value.clone(),
            _ => return Ok(None),
        };
        let doc: AiPolicyDocument =
            serde_json::from_value(body).map_err(|e| format!("ai policy decode: {e}"))?;
        Ok(Some(doc))
    }

    pub async fn save_overlay(&self, doc: &AiPolicyDocument) -> Result<(), String> {
        let body = serde_json::to_value(doc).map_err(|e| format!("ai policy encode: {e}"))?;
        self.db
            .execute(Statement::new(
                r#"
INSERT INTO forge_ai_policy (id, body, updated_at)
VALUES (1, $1, NOW())
ON CONFLICT (id) DO UPDATE SET body = EXCLUDED.body, updated_at = NOW()
"#,
                vec![DataValue::Json(body)],
            ))
            .await
            .map(|_| ())
            .map_err(|e| format!("ai policy save: {e}"))
    }

    pub async fn clear_overlay(&self) -> Result<(), String> {
        self.db
            .execute(Statement::new(
                "DELETE FROM forge_ai_policy WHERE id = 1",
                Vec::new(),
            ))
            .await
            .map(|_| ())
            .map_err(|e| format!("ai policy clear: {e}"))
    }
}

pub fn shared_ai_config(initial: AiConfig) -> SharedAiConfig {
    HotSwap::shared(Arc::new(initial))
}

pub fn apply_overlay(
    baseline: &AiConfig,
    overlay: Option<AiPolicyDocument>,
) -> Result<(AiConfig, &'static str), ConfigError> {
    match overlay {
        Some(doc) => Ok((ai_config_from_document(doc)?, "overlay")),
        None => Ok((baseline.clone(), "profile")),
    }
}

pub fn document_from_live(cfg: &AiConfig) -> AiPolicyDocument {
    ai_config_to_document(cfg)
}

pub fn vault_key_for_provider(provider: &str) -> String {
    format!("ai.{provider}")
}
