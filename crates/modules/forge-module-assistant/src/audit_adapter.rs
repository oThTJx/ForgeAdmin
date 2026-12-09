//! Adapt Admin `AuditSink` to the narrow assistant audit trait.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_admin_runtime::{AuditEntry, AuditSink};
use forge_assistant::{AssistantAuditRow, AssistantAuditSink};
use serde_json::json;

/// Persists assistant tool attempts through the host Admin audit log (hashes only).
pub struct AdminAssistantAuditAdapter {
    sink: Arc<dyn AuditSink>,
}

impl AdminAssistantAuditAdapter {
    pub fn new(sink: Arc<dyn AuditSink>) -> Self {
        Self { sink }
    }
}

impl AssistantAuditSink for AdminAssistantAuditAdapter {
    fn tool_attempt<'a>(
        &'a self,
        row: AssistantAuditRow,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            // Never persist raw argument bodies — only hashes / codes.
            let entry = AuditEntry::new(
                Some(row.actor_user_id.clone()),
                "assistant.tool",
                Some(row.run_id.clone()),
                format!("{:?}", row.decision).to_ascii_lowercase(),
                None,
                Some(json!({
                    "conversation_id": row.conversation_id,
                    "profile_id": row.profile_id,
                    "tenant": row.tenant,
                    "tool": row.tool,
                    "tool_call_key": row.tool_call_key.as_str(),
                    "arguments_hash": row.arguments_hash,
                    "result_hash": row.result_hash,
                    "error_code": row.error_code,
                    "duration_ms": row.duration_ms,
                })),
            );
            self.sink
                .append(entry)
                .await
                .map_err(|e| e.to_string())?;
            Ok(())
        })
    }
}
