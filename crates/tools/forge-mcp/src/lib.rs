//! Read-only Admin MCP surface (Plan 3B Task 7 / 0.2).
//!
//! Speaks MCP over stdio as Content-Length framed JSON-RPC 2.0:
//! `initialize`, `tools/list`, `tools/call`. Every tool call goes through
//! [`AdminPolicy`] + [`AuditSink`] — no Capability catalog.

use forge_admin_runtime::{
    build_admin_schema, mcp_admin_tools, notes_resource, AdminError, AdminPrincipal,
    AdminResourceSpec, AdminRuntime, AdminSchemaArtifact, AuditEntry, AuditSink, MemoryAuditLog,
    MemoryJsonStore, MemoryNotesStore, PermissionPolicy, RecordId, UserQuery, MCP_ADMIN_TOOL_NAMES,
};
use serde_json::{json, Value};
use std::sync::Arc;

/// In-memory fixture used by tests and `--fixture` mode (notes resource only).
pub struct FixtureServer {
    pub runtime: AdminRuntime<PermissionPolicy>,
    pub schema: AdminSchemaArtifact,
    pub audit: Arc<MemoryAuditLog>,
    pub actor: AdminPrincipal,
}

impl FixtureServer {
    /// Build a notes fixture. `permissions` are granted to `actor_id`.
    pub fn notes(actor_id: impl Into<String>, permissions: &[&str]) -> Self {
        let store = Arc::new(MemoryNotesStore::new());
        store.insert("n1", "alice", "Alice note", false);
        store.insert("o1", "ops", "Ops note", false);
        let audit = Arc::new(MemoryAuditLog::default());
        let mut runtime = AdminRuntime::new(PermissionPolicy::new()).with_audit(audit.clone());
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
            runtime,
            schema,
            audit,
            actor,
        }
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
        if !MCP_ADMIN_TOOL_NAMES.contains(&name) {
            self.audit_decision(name, None, "deny_unknown_tool").await;
            return Err(CallError::invalid_params(format!("unknown tool: {name}")));
        }

        match name {
            "admin.list_resources" => {
                self.audit_decision(name, None, "allow").await;
                let resources: Vec<Value> = self
                    .schema
                    .resources
                    .iter()
                    .map(|r| {
                        json!({
                            "id": r.id,
                            "access_permission": r.permissions.access,
                            "fields": r.fields.iter().map(|f| &f.key).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                Ok(tool_text(json!({ "resources": resources })))
            }
            "admin.describe_resource" => {
                let resource = required_str(&arguments, "resource")?;
                let spec = self
                    .schema
                    .resources
                    .iter()
                    .find(|r| r.id == resource)
                    .ok_or_else(|| CallError::invalid_params(format!("unknown resource: {resource}")))?;
                self.audit_decision(name, Some(resource.as_str()), "allow").await;
                Ok(tool_text(serde_json::to_value(spec).unwrap_or(json!({}))))
            }
            "admin.query_records" => {
                let resource = required_str(&arguments, "resource")?;
                match self
                    .runtime
                    .list(&self.actor, UserQuery::new(&resource))
                    .await
                {
                    Ok(page) => {
                        self.audit_decision(name, Some(resource.as_str()), "allow").await;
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
                        self.audit_decision(name, Some(resource.as_str()), "deny")
                            .await;
                        Err(CallError::forbidden(reason))
                    }
                    Err(e) => {
                        self.audit_decision(name, Some(resource.as_str()), "error").await;
                        Err(CallError::failed(e.to_string()))
                    }
                }
            }
            "admin.get_record" => {
                let resource = required_str(&arguments, "resource")?;
                let id = required_str(&arguments, "id")?;
                match self
                    .runtime
                    .view(&self.actor, &resource, &RecordId::new(&id))
                    .await
                {
                    Ok(Some(record)) => {
                        self.audit_decision(name, Some(resource.as_str()), "allow").await;
                        Ok(tool_text(json!({
                            "id": record.id.0,
                            "data": record.data,
                        })))
                    }
                    Ok(None) => {
                        self.audit_decision(name, Some(resource.as_str()), "not_found")
                            .await;
                        Err(CallError::invalid_params("record not found"))
                    }
                    Err(AdminError::Forbidden(reason)) => {
                        self.audit_decision(name, Some(resource.as_str()), "deny")
                            .await;
                        Err(CallError::forbidden(reason))
                    }
                    Err(e) => {
                        self.audit_decision(name, Some(resource.as_str()), "error").await;
                        Err(CallError::failed(e.to_string()))
                    }
                }
            }
            _ => unreachable!("checked against MCP_ADMIN_TOOL_NAMES"),
        }
    }

    async fn audit_decision(&self, tool: &str, resource: Option<&str>, decision: &str) {
        let entry = AuditEntry::new(
            self.actor.identity.user_id.clone(),
            resource.unwrap_or("mcp"),
            None,
            "mcp.tool_call",
            None,
            Some(json!({
                "tool": tool,
                "resource": resource,
                "decision": decision,
            })),
        );
        let _ = self.audit.append(entry).await;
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
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(json!({}));

    // Notifications have no id.
    if id.is_none() {
        return None;
    }

    let value = match method {
        "initialize" => json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "forge-mcp", "version": env!("CARGO_PKG_VERSION") },
        }),
        "tools/list" => server.tools_list(),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
            match server.tools_call(name, arguments).await {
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
