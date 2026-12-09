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
                Method::POST,
                "/admin/assistant/chat",
                protected(
                    "assistantOperatorChat",
                    "Operator assistant chat",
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
                "/assistant/chat",
                public_op("assistantCustomerChat", "Customer assistant chat", "ai"),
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
