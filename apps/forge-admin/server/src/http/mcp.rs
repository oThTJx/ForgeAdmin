//! `POST /mcp` — streamable HTTP MCP transport (Plan 3B Task 8, feature `mcp-http`).
//! Admin surfaces: `GET /admin/mcp/tools`, `GET /admin/mcp/audit` (Task 28).

use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_admin_runtime::AdminPrincipal;
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_mcp::{handle_rpc_as, FixtureServer};
use forge_module_system::PeerAddr;
use forge_web_axum::{OriginPolicy, RouteCatalog, RouterContribution, WebError};
use http::{HeaderMap, Method};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const PERMISSION_MCP_VIEW: &str = "mcp.view";

/// Process-local MCP gateway bound into DI when `mcp-http` is enabled.
#[derive(Clone)]
pub struct McpHttpGateway {
    pub server: std::sync::Arc<FixtureServer>,
    rate: std::sync::Arc<SessionRateLimit>,
}

impl McpHttpGateway {
    pub fn new(server: FixtureServer) -> Self {
        Self {
            server: std::sync::Arc::new(server),
            rate: std::sync::Arc::new(SessionRateLimit::new(60, Duration::from_secs(60))),
        }
    }

    pub fn from_admin(
        runtime: std::sync::Arc<
            forge_admin_runtime::AdminRuntime<forge_admin_runtime::PermissionPolicy>,
        >,
        audit: std::sync::Arc<dyn forge_admin_runtime::AuditSink>,
    ) -> Self {
        // Default fixture actor is deny-all; HTTP uses the session principal via
        // `handle_rpc_as` / `tools_call_with` on each request.
        Self::new(FixtureServer::from_admin(runtime, audit))
    }
}

struct SessionRateLimit {
    limit: u32,
    window: Duration,
    state: Mutex<HashMap<String, (Instant, u32)>>,
}

impl SessionRateLimit {
    fn new(limit: u32, window: Duration) -> Self {
        Self {
            limit,
            window,
            state: Mutex::new(HashMap::new()),
        }
    }

    fn check(&self, session_id: &str) -> Result<(), WebError> {
        let now = Instant::now();
        let mut guard = self.state.lock().expect("mcp rate");
        if guard.len() > 4096 {
            guard.retain(|_, (start, _)| now.duration_since(*start) < self.window);
        }
        let entry = guard.entry(session_id.to_string()).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            entry.0 = now;
            entry.1 = 0;
        }
        if entry.1 >= self.limit {
            return Err(WebError::TooManyRequests("rate_limited".into()));
        }
        entry.1 += 1;
        Ok(())
    }
}

/// `POST /mcp` — session cookie auth (middleware), same-origin, per-session rate limit.
pub async fn mcp_http(
    user: CurrentUser,
    headers: HeaderMap,
    peer: PeerAddr,
    State(policy): State<std::sync::Arc<OriginPolicy>>,
    State(gateway): State<McpHttpGateway>,
    Json(req): Json<Value>,
) -> Result<Json<Value>, WebError> {
    policy.check(
        headers.get(http::header::ORIGIN),
        headers.get(http::header::HOST),
    )?;
    gateway.rate.check(&user.session_id)?;

    let actor = AdminPrincipal::from_identity(user.identity.clone(), user.user.permissions.clone());
    let client_ip = peer.0.map(|a| a.to_string());
    let user_agent = headers
        .get(http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    match handle_rpc_as(
        &gateway.server,
        &actor,
        req,
        client_ip.as_deref(),
        user_agent.as_deref(),
    )
    .await
    {
        Some(resp) => Ok(Json(resp)),
        None => Err(WebError::BadRequest(
            "MCP notification has no HTTP body".into(),
        )),
    }
}

fn require_mcp_view(user: &CurrentUser) -> Result<(), WebError> {
    if permissions_grant(
        user.user.permissions.iter().map(String::as_str),
        PERMISSION_MCP_VIEW,
    ) {
        Ok(())
    } else {
        Err(WebError::Forbidden("mcp.view required".into()))
    }
}

/// `GET /admin/mcp/tools` — allowlisted tool list for operators.
pub async fn mcp_tools(
    user: CurrentUser,
    State(gateway): State<McpHttpGateway>,
) -> Result<Json<Value>, WebError> {
    require_mcp_view(&user)?;
    let listed = gateway.server.tools_list();
    Ok(Json(json!({
        "allowlist": gateway.server.allowlist(),
        "tools": listed.get("tools").cloned().unwrap_or(json!([])),
    })))
}

/// `GET /admin/mcp/audit` — recent MCP tool calls (newest first).
pub async fn mcp_audit(
    user: CurrentUser,
    State(gateway): State<McpHttpGateway>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_mcp_view(&user)?;
    let page = forge_admin_runtime::parse_page_request(&params, 50, 200)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let calls: Vec<Value> = gateway
        .server
        .recent_calls(page.page_size as usize)
        .into_iter()
        .map(|c| {
            json!({
                "at": c.at_unix,
                "actor_user_id": c.actor_user_id,
                "tool": c.tool,
                "resource": c.resource,
                "decision": c.decision,
                "client_ip": c.client_ip,
            })
        })
        .collect();
    Ok(Json(json!({
        "data": calls,
        "total": calls.len(),
        "page": page.page,
        "pageSize": page.page_size,
    })))
}

#[derive(Clone)]
pub struct McpHttpState {
    pub gateway: McpHttpGateway,
    pub policy: Arc<OriginPolicy>,
}

impl axum::extract::FromRef<McpHttpState> for McpHttpGateway {
    fn from_ref(state: &McpHttpState) -> Self {
        state.gateway.clone()
    }
}

impl axum::extract::FromRef<McpHttpState> for Arc<OriginPolicy> {
    fn from_ref(state: &McpHttpState) -> Self {
        state.policy.clone()
    }
}

/// MCP public POST + admin tools/audit (state already applied).
/// `POST /mcp` is mounted on the protected (session) router by the host.
pub fn protected_routes(state: McpHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::POST, "/mcp")
        .route(Method::GET, "/admin/mcp/tools")
        .route(Method::GET, "/admin/mcp/audit");
    let router = Router::new()
        .route("/mcp", post(mcp_http))
        .route("/admin/mcp/tools", get(mcp_tools))
        .route("/admin/mcp/audit", get(mcp_audit))
        .with_state(state);
    RouterContribution::new(router, catalog)
}
