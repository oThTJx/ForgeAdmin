//! Read-only Admin MCP surface (Plan 3B Task 7 / 0.2).
//!
//! Speaks MCP over stdio as Content-Length framed JSON-RPC 2.0:
//! `initialize`, `tools/list`, `tools/call`. Every tool call goes through
//! [`AdminPolicy`] + [`AuditSink`] — no Capability catalog.

use forge_admin_runtime::{
    build_admin_schema, mcp_admin_tools, notes_resource, AdminError, AdminPrincipal,
    AdminResourceSpec, AdminRuntime, AdminSchemaArtifact, AuditEntry, AuditSink, MemoryAuditLog,
    MemoryJsonStore, MemoryNotesStore, McpListQueryArgs, PermissionPolicy, RecordId,
    MCP_ADMIN_TOOL_NAMES,
};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Recent MCP tool invocation for the operator admin surface.
#[derive(Debug, Clone)]
pub struct McpCallRecord {
    pub at_unix: u64,
    pub actor_user_id: Option<String>,
    pub tool: String,
    pub resource: Option<String>,
    pub decision: String,
    pub client_ip: Option<String>,
}

const MCP_RECENT_CAP: usize = 200;

#[derive(Clone)]
pub struct HttpMcpProxy {
    client: reqwest::Client,
    endpoint: String,
    session_token: String,
}

impl HttpMcpProxy {
    pub fn new(
        endpoint: impl Into<String>,
        session_token: impl Into<String>,
    ) -> Result<Self, String> {
        let endpoint = endpoint.into();
        if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
            return Err("MCP host URL must use http:// or https://".into());
        }
        let session_token = session_token.into();
        if session_token.trim().is_empty() {
            return Err("MCP session token must not be empty".into());
        }
        Ok(Self {
            client: reqwest::Client::new(),
            endpoint,
            session_token,
        })
    }

    pub async fn request(&self, request: Value) -> Result<Value, String> {
        let response = self
            .client
            .post(&self.endpoint)
            .bearer_auth(&self.session_token)
            .json(&request)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = response.status();
        let body = response.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("MCP host returned {status}: {body}"));
        }
        serde_json::from_str(&body).map_err(|e| format!("invalid MCP host JSON: {e}"))
    }
}

/// In-memory fixture used by tests and `--fixture` mode (notes resource only).
pub struct FixtureServer {
    pub runtime: Arc<AdminRuntime<PermissionPolicy>>,
    pub schema: AdminSchemaArtifact,
    pub audit: Arc<MemoryAuditLog>,
    sink: Arc<dyn AuditSink>,
    pub actor: AdminPrincipal,
    recent: Mutex<VecDeque<McpCallRecord>>,
}

impl FixtureServer {
    /// Build a notes fixture. `permissions` are granted to `actor_id`.
    pub fn notes(actor_id: impl Into<String>, permissions: &[&str]) -> Self {
        let store = Arc::new(MemoryNotesStore::new());
        store.insert("n1", "alice", "Alice note", false);
        store.insert("o1", "ops", "Ops note", false);
        Self::from_notes_runtime(store, actor_id, permissions, PermissionPolicy::new())
    }

    /// Notes fixture with a caller-supplied store and policy (pagination / tenant tests).
    pub fn from_notes_runtime(
        store: Arc<MemoryNotesStore>,
        actor_id: impl Into<String>,
        permissions: &[&str],
        policy: PermissionPolicy,
    ) -> Self {
        let audit = Arc::new(MemoryAuditLog::default());
        let mut runtime = AdminRuntime::new(policy).with_audit(audit.clone());
        let notes = notes_resource();
        let orders = AdminResourceSpec::new("orders", "orders.access").text_fields(["id", "title"]);
        runtime
            .register(notes.clone(), store)
            .expect("register notes");
        runtime
            .register(orders.clone(), Arc::new(MemoryJsonStore::new()))
            .expect("register orders");
        let schema = build_admin_schema(&[notes, orders]);
        let actor = AdminPrincipal::new(actor_id, permissions.iter().copied());
        Self {
            runtime: Arc::new(runtime),
            schema,
            audit: audit.clone(),
            sink: audit,
            actor,
            recent: Mutex::new(VecDeque::new()),
        }
    }

    /// Build an MCP surface directly from the product AdminRuntime.
    ///
    /// The stored `actor` is a deny-all placeholder. Product HTTP / proxied stdio
    /// must pass the authenticated principal through [`Self::tools_call_with`]
    /// (or `handle_rpc_as`); never treat the placeholder as a privilege grant.
    pub fn from_admin(
        runtime: Arc<AdminRuntime<PermissionPolicy>>,
        audit: Arc<dyn AuditSink>,
    ) -> Self {
        let resources: Vec<AdminResourceSpec> = runtime.resources().cloned().collect();
        Self {
            runtime,
            schema: build_admin_schema(&resources),
            audit: Arc::new(MemoryAuditLog::default()),
            sink: audit,
            actor: AdminPrincipal::new("mcp-unbound", std::iter::empty::<&str>()),
            recent: Mutex::new(VecDeque::new()),
        }
    }

    /// Newest-first recent MCP tool calls (allowlist decisions included).
    pub fn recent_calls(&self, limit: usize) -> Vec<McpCallRecord> {
        let guard = self.recent.lock().expect("mcp recent");
        guard.iter().take(limit).cloned().collect()
    }

    /// Frozen allowlist of read-only Admin MCP tools.
    pub fn allowlist(&self) -> &'static [&'static str] {
        &MCP_ADMIN_TOOL_NAMES
    }

    pub fn tools_list(&self) -> Value {
        let tools = mcp_admin_tools(&self.schema);
        json!({
            "tools": tools.iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": t.input_schema,
                "annotations": { "readOnlyHint": t.read_only },
            })).collect::<Vec<_>>()
        })
    }

    pub async fn tools_call(&self, name: &str, arguments: Value) -> Result<Value, CallError> {
        self.tools_call_with(&self.actor, name, arguments, None, None)
            .await
    }

    /// Tool call with an explicit actor (HTTP session principal) and request meta.
    pub async fn tools_call_with(
        &self,
        actor: &AdminPrincipal,
        name: &str,
        arguments: Value,
        client_ip: Option<&str>,
        user_agent: Option<&str>,
    ) -> Result<Value, CallError> {
        if !MCP_ADMIN_TOOL_NAMES.contains(&name) {
            self.audit_decision(
                actor,
                name,
                None,
                "deny_unknown_tool",
                client_ip,
                user_agent,
            )
            .await;
            return Err(CallError::invalid_params(format!("unknown tool: {name}")));
        }

        match name {
            "admin.list_resources" => {
                self.audit_decision(actor, name, None, "allow", client_ip, user_agent)
                    .await;
                let meta = self.runtime.meta_document(actor);
                Ok(tool_text(json!({ "resources": meta.resources })))
            }
            "admin.describe_resource" => {
                let resource = required_str(&arguments, "resource")?;
                let projected = self.runtime.meta_resource(actor, &resource).map_err(|_| {
                    CallError::invalid_params(format!("unknown resource: {resource}"))
                })?;
                self.audit_decision(
                    actor,
                    name,
                    Some(resource.as_str()),
                    "allow",
                    client_ip,
                    user_agent,
                )
                .await;
                Ok(tool_text(
                    serde_json::to_value(projected).unwrap_or(json!({})),
                ))
            }
            "admin.query_records" => {
                let args = McpListQueryArgs::parse(&arguments).map_err(|e| match e {
                    AdminError::BadRequest(msg) => CallError::invalid_params(msg),
                    other => CallError::failed(other.to_string()),
                })?;
                let resource = args.resource.clone();
                let query = args.into_user_query();
                match self.runtime.list(actor, query).await {
                    Ok(page) => {
                        self.audit_decision(
                            actor,
                            name,
                            Some(resource.as_str()),
                            "allow",
                            client_ip,
                            user_agent,
                        )
                        .await;
                        // `list` already ran AdminPolicy::project_record — expose
                        // projected fields only (never a raw unprojected row).
                        let items: Vec<Value> = page
                            .items
                            .iter()
                            .map(|r| {
                                json!({
                                    "id": r.id.0,
                                    "data": r.data,
                                })
                            })
                            .collect();
                        Ok(tool_text(json!({
                            "items": items,
                            "total": page.total,
                        })))
                    }
                    Err(AdminError::Forbidden(reason)) => {
                        self.audit_decision(
                            actor,
                            name,
                            Some(resource.as_str()),
                            "deny",
                            client_ip,
                            user_agent,
                        )
                        .await;
                        Err(CallError::forbidden(reason))
                    }
                    Err(e) => {
                        self.audit_decision(
                            actor,
                            name,
                            Some(resource.as_str()),
                            "error",
                            client_ip,
                            user_agent,
                        )
                        .await;
                        Err(CallError::failed(e.to_string()))
                    }
                }
            }
            "admin.get_record" => {
                let resource = required_str(&arguments, "resource")?;
                let id = required_str(&arguments, "id")?;
                match self
                    .runtime
                    .view(actor, &resource, &RecordId::new(&id))
                    .await
                {
                    Ok(Some(record)) => {
                        self.audit_decision(
                            actor,
                            name,
                            Some(resource.as_str()),
                            "allow",
                            client_ip,
                            user_agent,
                        )
                        .await;
                        Ok(tool_text(json!({
                            "id": record.id.0,
                            "data": record.data,
                        })))
                    }
                    Ok(None) => {
                        self.audit_decision(
                            actor,
                            name,
                            Some(resource.as_str()),
                            "not_found",
                            client_ip,
                            user_agent,
                        )
                        .await;
                        Err(CallError::invalid_params("record not found"))
                    }
                    Err(AdminError::Forbidden(reason)) => {
                        self.audit_decision(
                            actor,
                            name,
                            Some(resource.as_str()),
                            "deny",
                            client_ip,
                            user_agent,
                        )
                        .await;
                        Err(CallError::forbidden(reason))
                    }
                    Err(e) => {
                        self.audit_decision(
                            actor,
                            name,
                            Some(resource.as_str()),
                            "error",
                            client_ip,
                            user_agent,
                        )
                        .await;
                        Err(CallError::failed(e.to_string()))
                    }
                }
            }
            _ => unreachable!("checked against MCP_ADMIN_TOOL_NAMES"),
        }
    }

    async fn audit_decision(
        &self,
        actor: &AdminPrincipal,
        tool: &str,
        resource: Option<&str>,
        decision: &str,
        client_ip: Option<&str>,
        user_agent: Option<&str>,
    ) {
        let at_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        {
            let mut guard = self.recent.lock().expect("mcp recent");
            guard.push_front(McpCallRecord {
                at_unix,
                actor_user_id: actor.identity.user_id.clone(),
                tool: tool.to_string(),
                resource: resource.map(str::to_string),
                decision: decision.to_string(),
                client_ip: client_ip.map(str::to_string),
            });
            while guard.len() > MCP_RECENT_CAP {
                guard.pop_back();
            }
        }
        let entry = AuditEntry::new(
            actor.identity.user_id.clone(),
            resource.unwrap_or("mcp"),
            None,
            "mcp.tool_call",
            None,
            Some(json!({
                "tool": tool,
                "resource": resource,
                "decision": decision,
                "client_ip": client_ip,
                "user_agent": user_agent,
            })),
        );
        let _ = self.sink.append(entry).await;
    }
}

fn tool_text(value: Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": value.to_string() }],
        "isError": false,
    })
}

fn required_str(args: &Value, key: &str) -> Result<String, CallError> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| CallError::invalid_params(format!("missing string field: {key}")))
}

#[derive(Debug, Clone)]
pub struct CallError {
    pub code: i64,
    pub message: String,
}

impl CallError {
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self {
            code: -32602,
            message: message.into(),
        }
    }
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self {
            code: -32001,
            message: format!("forbidden: {}", message.into()),
        }
    }
    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            code: -32000,
            message: message.into(),
        }
    }
}

/// Handle one JSON-RPC request object; returns a response object (or None for notifications).
pub async fn handle_rpc(server: &FixtureServer, req: Value) -> Option<Value> {
    handle_rpc_as(server, &server.actor, req, None, None).await
}

/// HTTP / multi-principal entry: same tool registry and policy path as stdio.
pub async fn handle_rpc_as(
    server: &FixtureServer,
    actor: &AdminPrincipal,
    req: Value,
    client_ip: Option<&str>,
    user_agent: Option<&str>,
) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(json!({}));

    // Notifications have no id.
    id.as_ref()?;

    let value = match method {
        "initialize" => json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "forge-mcp", "version": env!("CARGO_PKG_VERSION") },
        }),
        "tools/list" => server.tools_list(),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
            match server
                .tools_call_with(actor, name, arguments, client_ip, user_agent)
                .await
            {
                Ok(v) => v,
                Err(e) => {
                    return Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": e.code, "message": e.message },
                    }));
                }
            }
        }
        "ping" => json!({}),
        other => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("method not found: {other}") },
            }));
        }
    };

    Some(json!({ "jsonrpc": "2.0", "id": id, "result": value }))
}

/// Encode a JSON-RPC message with MCP Content-Length framing.
pub fn encode_message(value: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(value).expect("json");
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    let mut out = header.into_bytes();
    out.extend_from_slice(&body);
    out
}

/// Decode one Content-Length framed message from a byte buffer; returns (value, consumed).
pub fn try_decode_message(buf: &[u8]) -> Result<Option<(Value, usize)>, String> {
    let header_end = match find_header_end(buf) {
        Some(i) => i,
        None => return Ok(None),
    };
    let header = std::str::from_utf8(&buf[..header_end]).map_err(|e| e.to_string())?;
    let mut content_length = None;
    for line in header.split("\r\n") {
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("content-length:") {
            content_length = Some(
                rest.trim()
                    .parse::<usize>()
                    .map_err(|e| format!("bad content-length: {e}"))?,
            );
        }
    }
    let len = content_length.ok_or_else(|| "missing Content-Length".to_string())?;
    let body_start = header_end + 4; // \r\n\r\n
    if buf.len() < body_start + len {
        return Ok(None);
    }
    let body = &buf[body_start..body_start + len];
    let value: Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    Ok(Some((value, body_start + len)))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}
