//! `POST /mcp` — streamable HTTP MCP transport (Plan 3B Task 8, feature `mcp-http`).

use forge_admin_runtime::AdminPrincipal;
use forge_auth::CurrentUser;
use forge_mcp::{handle_rpc_as, FixtureServer};
use forge_web::{Headers, Inject, Json, OriginPolicy, PeerAddr, WebError};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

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
    Headers(headers): Headers,
    peer: PeerAddr,
    Inject(policy): Inject<std::sync::Arc<OriginPolicy>>,
    Inject(gateway): Inject<McpHttpGateway>,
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
