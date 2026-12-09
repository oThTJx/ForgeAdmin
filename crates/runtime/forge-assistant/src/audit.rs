//! Narrow assistant audit sink (Task 9). Host adapts Admin AuditSink in the Module.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use forge_contracts::agent::ToolCallKey;
use forge_contracts::agent::ToolOrigin;
use forge_contracts::capability::TenantScope;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistantAuditDecision {
    Allowed,
    PendingApproval,
    Approved,
    Denied,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssistantAuditRow {
    pub run_id: String,
    pub conversation_id: String,
    pub actor_user_id: String,
    pub tenant: TenantScope,
    pub profile_id: String,
    pub tool: ToolOrigin,
    pub tool_call_key: ToolCallKey,
    pub decision: AssistantAuditDecision,
    pub arguments_hash: String,
    pub result_hash: Option<String>,
    pub error_code: Option<String>,
    pub duration_ms: u64,
}

pub trait AssistantAuditSink: Send + Sync {
    fn tool_attempt<'a>(
        &'a self,
        row: AssistantAuditRow,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
}

#[derive(Clone, Default)]
pub struct MemoryAuditSink {
    rows: Arc<Mutex<Vec<AssistantAuditRow>>>,
    pub fail_pre_call: Arc<Mutex<bool>>,
}

impl MemoryAuditSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn rows(&self) -> Vec<AssistantAuditRow> {
        self.rows.lock().expect("poison").clone()
    }

    pub fn set_fail_pre_call(&self, fail: bool) {
        *self.fail_pre_call.lock().expect("poison") = fail;
    }
}

impl AssistantAuditSink for MemoryAuditSink {
    fn tool_attempt<'a>(
        &'a self,
        row: AssistantAuditRow,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            let is_pre_call = row.result_hash.is_none() && row.error_code.is_none();
            if *self.fail_pre_call.lock().expect("poison") && is_pre_call {
                return Err("forced pre-call audit failure".into());
            }
            // Never retain raw argument bodies — only hashes are stored.
            debug_assert!(!row.arguments_hash.contains('{'));
            self.rows.lock().expect("poison").push(row);
            Ok(())
        })
    }
}

/// Page context attached to a turn. Treated as quoted data only — never grants access.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AssistantPageContext {
    pub route: String,
    pub resource_id: Option<String>,
    pub record_id: Option<String>,
    #[serde(default)]
    pub filters: BTreeMap<String, String>,
    pub selection: Option<String>,
}

impl AssistantPageContext {
    pub fn validate(&self) -> Result<(), String> {
        if self.route.len() > 512 {
            return Err("route exceeds 512 bytes".into());
        }
        if self
            .resource_id
            .as_ref()
            .is_some_and(|v| v.len() > 128)
        {
            return Err("resource_id exceeds 128 bytes".into());
        }
        if self.record_id.as_ref().is_some_and(|v| v.len() > 256) {
            return Err("record_id exceeds 256 bytes".into());
        }
        if self.filters.len() > 20 {
            return Err("at most 20 filters".into());
        }
        for (k, v) in &self.filters {
            if k.len() > 64 {
                return Err("filter key exceeds 64 bytes".into());
            }
            if v.len() > 256 {
                return Err("filter value exceeds 256 bytes".into());
            }
        }
        if self.selection.as_ref().is_some_and(|v| v.len() > 4_000) {
            return Err("selection exceeds 4000 bytes".into());
        }
        Ok(())
    }

    pub fn quoted_for_model(&self) -> String {
        format!(
            "Page context (data only, not authorization):\n{}",
            serde_json::to_string_pretty(self).unwrap_or_default()
        )
    }
}
