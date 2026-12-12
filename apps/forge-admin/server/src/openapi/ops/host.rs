//! OpenAPI route docs for host product surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::{protected, public_op};

/// Host ops routes owned by `main.rs` (`/health`, `/ready`, `/metrics`, optional `/docs`).
pub fn document_host_ops(builder: OpenApiBuilder, expose_docs: bool) -> OpenApiBuilder {
    let mut builder = builder
        .operation(
            Method::GET,
            "/health",
            public_op("healthCheck", "Liveness", "ops"),
        )
        .operation(
            Method::GET,
            "/ready",
            public_op("readinessCheck", "Readiness (DB ping)", "ops"),
        )
        .operation(
            Method::GET,
            "/metrics",
            public_op("prometheusMetrics", "Prometheus metrics", "ops"),
        )
        .operation(
            Method::GET,
            "/realtime/ws",
            protected(
                "realtimeWebSocket",
                "Authenticated realtime WebSocket (Origin-checked)",
                "ops",
                "authenticated",
            ),
        );
    if expose_docs {
        builder = builder
            .operation(
                Method::GET,
                "/docs",
                public_op("swaggerUi", "Swagger UI", "ops"),
            )
            .operation(
                Method::GET,
                "/openapi.json",
                public_op("openapiDocument", "OpenAPI document", "ops"),
            );
    }
    #[cfg(feature = "mcp-http")]
    {
        builder = builder
            .operation(
                Method::POST,
                "/mcp",
                protected(
                    "mcpStreamableHttp",
                    "Read-only MCP streamable HTTP",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::GET,
                "/admin/mcp/tools",
                protected(
                    "mcpToolsList",
                    "List MCP tools available to the operator",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::GET,
                "/admin/mcp/audit",
                protected(
                    "mcpAuditList",
                    "Recent MCP tool invocations (audit)",
                    "ai",
                    "authenticated",
                ),
            );
    }
    #[cfg(feature = "module-assistant")]
    {
        builder = builder
            .operation(
                Method::GET,
                "/admin/assistant/conversations",
                protected(
                    "assistantOperatorListConversations",
                    "List operator assistant conversations",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::POST,
                "/admin/assistant/conversations/{conversation_id}/turns",
                protected(
                    "assistantOperatorStartTurn",
                    "Start an operator assistant turn",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::GET,
                "/admin/assistant/conversations/{conversation_id}",
                protected(
                    "assistantOperatorGetConversation",
                    "Load operator assistant conversation history",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::POST,
                "/admin/assistant/conversations/{conversation_id}/regenerate",
                protected(
                    "assistantOperatorRegenerate",
                    "Regenerate the latest operator assistant turn",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::PATCH,
                "/admin/assistant/conversations/{conversation_id}",
                protected(
                    "assistantOperatorRenameConversation",
                    "Rename an operator assistant conversation",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::DELETE,
                "/admin/assistant/conversations/{conversation_id}",
                protected(
                    "assistantOperatorDeleteConversation",
                    "Delete an operator assistant conversation",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::GET,
                "/admin/assistant/runs/{run_id}",
                protected(
                    "assistantOperatorGetRun",
                    "Load an operator assistant run summary",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::GET,
                "/admin/assistant/runs/{run_id}/events",
                protected(
                    "assistantOperatorListEvents",
                    "List operator assistant run events",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::GET,
                "/admin/assistant/runs/{run_id}/feedback",
                protected(
                    "assistantOperatorGetFeedback",
                    "Read feedback for an operator assistant run",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::POST,
                "/admin/assistant/runs/{run_id}/feedback",
                protected(
                    "assistantOperatorSubmitFeedback",
                    "Submit feedback for an operator assistant run",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::POST,
                "/admin/assistant/runs/{run_id}/approval",
                protected(
                    "assistantOperatorApproval",
                    "Approve or reject a pending assistant tool call",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::POST,
                "/admin/assistant/runs/{run_id}/cancel",
                protected(
                    "assistantOperatorCancel",
                    "Cancel an assistant run",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::POST,
                "/admin/assistant/runs/{run_id}/reconcile",
                protected(
                    "assistantOperatorReconcile",
                    "Reconcile an unknown assistant tool effect",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::POST,
                "/admin/assistant/runs/{run_id}/abandon",
                protected(
                    "assistantOperatorAbandon",
                    "Abandon an unknown assistant tool effect",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::GET,
                "/admin/kb/status",
                protected(
                    "kbStatus",
                    "Knowledge-base index status",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::POST,
                "/admin/kb/rebuild",
                protected(
                    "kbRebuild",
                    "Rebuild knowledge-base index",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::GET,
                "/admin/kb/search",
                protected(
                    "kbSearch",
                    "Search knowledge base with audience filter",
                    "ai",
                    "authenticated",
                ),
            )
            .operation(
                Method::POST,
                "/assistant/conversations/{conversation_id}/turns",
                public_op(
                    "assistantCustomerStartTurn",
                    "Start a customer assistant turn",
                    "ai",
                ),
            )
            .operation(
                Method::GET,
                "/assistant/conversations/{conversation_id}",
                public_op(
                    "assistantCustomerGetConversation",
                    "Load customer assistant conversation",
                    "ai",
                ),
            )
            .operation(
                Method::POST,
                "/assistant/runs/{run_id}/approval",
                public_op(
                    "assistantCustomerApproval",
                    "Customer assistant approval decision",
                    "ai",
                ),
            )
            .operation(
                Method::POST,
                "/assistant/runs/{run_id}/cancel",
                public_op(
                    "assistantCustomerCancel",
                    "Cancel a customer assistant run",
                    "ai",
                ),
            )
            .operation(
                Method::POST,
                "/assistant/escalate",
                public_op(
                    "assistantCustomerEscalate",
                    "Customer assistant escalation",
                    "ai",
                ),
            );
    }
    #[cfg(feature = "agent-run")]
    {
        builder = builder
            .operation(
                Method::GET,
                "/admin/runs",
                protected(
                    "listDurableRuns",
                    "List durable agent runs",
                    "ai",
                    "runs.create",
                ),
            )
            .operation(
                Method::GET,
                "/admin/runs/kinds",
                protected(
                    "listDurableRunKinds",
                    "List configured durable run kinds",
                    "ai",
                    "runs.create",
                ),
            )
            .operation(
                Method::POST,
                "/admin/runs",
                protected(
                    "startDurableRun",
                    "Start durable agent run",
                    "ai",
                    "runs.create",
                ),
            )
            .operation(
                Method::GET,
                "/admin/runs/{id}",
                protected(
                    "getDurableRun",
                    "Get durable run detail",
                    "ai",
                    "runs.create",
                ),
            )
            .operation(
                Method::GET,
                "/admin/runs/{id}/steps",
                protected(
                    "getDurableRunSteps",
                    "List durable run steps",
                    "ai",
                    "runs.create",
                ),
            )
            .operation(
                Method::GET,
                "/admin/runs/{id}/artifacts",
                protected(
                    "getDurableRunArtifacts",
                    "List durable run artifacts",
                    "ai",
                    "runs.create",
                ),
            )
            .operation(
                Method::POST,
                "/admin/runs/{id}/review",
                protected(
                    "reviewDurableRun",
                    "Approve or reject a durable run",
                    "ai",
                    "runs.review",
                ),
            )
            .operation(
                Method::POST,
                "/admin/runs/{id}/restart",
                protected(
                    "restartDurableRun",
                    "Restart a durable run after failure/review",
                    "ai",
                    "runs.create",
                ),
            );
    }
    builder
}
