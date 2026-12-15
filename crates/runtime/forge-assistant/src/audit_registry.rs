//! Audited tool registry wrapper (design §16, A13/A31).
//!
//! Pre-call: persist the attempt and block the handler if the audit write fails.
//! Post-call: persist the outcome; a post-write failure surfaces as
//! `AgentError::AuditFailed` so the driver records an unknown outcome.

use std::sync::Arc;
use std::time::Instant;

use forge_agent::{AgentError, ToolContext, ToolFuture, ToolHandler, ToolRegistry};
use forge_contracts::agent::ToolCallKey;
use forge_contracts::canonical::canonical_json_sha256;

use crate::audit::{AssistantAuditDecision, AssistantAuditRow, AssistantAuditSink};

/// Wrap every registered tool with pre/post audit writes.
pub fn with_audit(registry: &ToolRegistry, sink: Arc<dyn AssistantAuditSink>) -> ToolRegistry {
    let mut out = ToolRegistry::new();
    for schema in registry.schemas() {
        if let Some(reg) = registry.get(&schema.name) {
            let def = reg.def.clone();
            let handler: Arc<dyn ToolHandler> = Arc::new(AuditedHandler {
                inner: Arc::clone(&reg.handler),
                sink: Arc::clone(&sink),
                def: def.clone(),
            });
            out.register(def, handler);
        }
    }
    out
}

struct AuditedHandler {
    inner: Arc<dyn ToolHandler>,
    sink: Arc<dyn AssistantAuditSink>,
    def: forge_agent::ToolDefinition,
}

impl ToolHandler for AuditedHandler {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
        Box::pin(async move {
            let row = self.base_row(&ctx)?;
            let decision =
                if self.def.schema.approval == forge_contracts::agent::AgentApprovalPolicy::None {
                    AssistantAuditDecision::Allowed
                } else {
                    AssistantAuditDecision::Approved
                };
            let pre = AssistantAuditRow {
                decision,
                result_hash: None,
                error_code: None,
                duration_ms: 0,
                ..row.clone()
            };
            self.sink
                .tool_attempt(pre)
                .await
                .map_err(|e| AgentError::Message(format!("pre_call_audit_failed: {e}")))?;

            let started = Instant::now();
            let result = self.inner.invoke(ctx).await;
            let duration_ms = started.elapsed().as_millis() as u64;
            let post = match &result {
                Ok(value) => AssistantAuditRow {
                    decision,
                    result_hash: Some(canonical_json_sha256(value)),
                    error_code: None,
                    duration_ms,
                    ..row
                },
                Err(err) => AssistantAuditRow {
                    decision: AssistantAuditDecision::Failed,
                    result_hash: None,
                    error_code: Some(err.to_string()),
                    duration_ms,
                    ..row
                },
            };
            self.sink
                .tool_attempt(post)
                .await
                .map_err(|e| AgentError::AuditFailed(e.to_string()))?;
            result
        })
    }
}

impl AuditedHandler {
    fn base_row(&self, ctx: &ToolContext<'_>) -> Result<AssistantAuditRow, AgentError> {
        let attrs = &ctx.principal.identity.attrs;
        let attr = |key: &str| attrs.get(key).map(str::to_string).unwrap_or_default();
        let mode = if forge_kernel::core::identity_tenant(&ctx.principal.identity).is_some() {
            crate::TenantMode::Multi
        } else {
            crate::TenantMode::Single
        };
        let tenant = crate::read_tenant_scope_from_identity(&ctx.principal.identity, mode)
            .map_err(AgentError::Message)?;
        Ok(AssistantAuditRow {
            run_id: attr("assistant.run_id"),
            conversation_id: attr("assistant.conversation_id"),
            actor_user_id: ctx.principal.identity.user_id.clone().unwrap_or_default(),
            tenant,
            profile_id: attr("assistant.profile_id"),
            tool: self.def.schema.fingerprint.origin.clone(),
            tool_call_key: ToolCallKey(
                ctx.tool_call_key
                    .unwrap_or("turn:0:call:missing")
                    .to_string(),
            ),
            decision: AssistantAuditDecision::Allowed,
            arguments_hash: canonical_json_sha256(&ctx.input),
            result_hash: None,
            error_code: None,
            duration_ms: 0,
        })
    }
}
