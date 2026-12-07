//! Deeper OpenAPI schemas + shared operation helpers (STANDARDS / ROADMAP S4).

use forge_admin_runtime::AdminResourceSpec;
use forge_contracts::admin::{FieldKind, FieldSpec};
use forge_web::{Method, OpenApiBuilder, OperationDoc};
use serde_json::{json, Value};

/// Register reusable component schemas used across the product host.
pub fn with_product_schemas(builder: OpenApiBuilder) -> OpenApiBuilder {
    let list_envelope = json!({
        "type": "object",
        "required": ["data", "total"],
        "properties": {
            "data": { "type": "array", "items": {} },
            "total": { "type": "integer" }
        }
    });

    builder
        .with_schema(
            "LoginRequest",
            json!({
                "type": "object",
                "required": ["username", "password"],
                "properties": {
                    "username": { "type": "string" },
                    "password": { "type": "string" },
                    "entry": { "type": "string", "description": "Entry id (default admin)" },
                    "captcha_id": { "type": "string" },
                    "captcha_code": { "type": "string" }
                }
            }),
        )
        .with_schema(
            "LoginResponse",
            json!({
                "type": "object",
                "properties": {
                    "token": { "type": "string", "description": "Session id (also HttpOnly cookie)" },
                    "expires_at": { "type": "integer", "nullable": true },
                    "mfa_required": { "type": "boolean" },
                    "pending_token": { "type": "string" },
                    "factors": {
                        "type": "array",
                        "items": { "type": "string" }
                    }
                }
            }),
        )
        .with_schema(
            "MfaChallengeRequest",
            json!({
                "type": "object",
                "required": ["pending_token"],
                "properties": {
                    "pending_token": { "type": "string" },
                    "code": { "type": "string", "description": "TOTP code" },
                    "recovery_code": { "type": "string" }
                }
            }),
        )
        .with_schema(
            "ApiKeyIssueRequest",
            json!({
                "type": "object",
                "required": ["scopes"],
                "properties": {
                    "scopes": { "type": "array", "items": { "type": "string" } },
                    "expires_at": { "type": "integer", "nullable": true },
                    "actor": { "type": "string", "description": "Requires system.apikey.manage" }
                }
            }),
        )
        .with_schema("ListEnvelope", list_envelope.clone())
        .with_schema(
            "RecordEnvelope",
            json!({
                "type": "object",
                "required": ["data"],
                "properties": { "data": { "type": "object" } }
            }),
        )
        .with_schema(
            "OkEnvelope",
            json!({
                "type": "object",
                "properties": { "ok": { "type": "boolean" } }
            }),
        )
        .with_schema(
            "AccessResponse",
            json!({
                "type": "object",
                "required": ["can"],
                "properties": { "can": { "type": "boolean" } }
            }),
        )
        .with_schema(
            "AuditEntry",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "at": { "type": "integer", "description": "Unix seconds" },
                    "actor_user_id": { "type": "string", "nullable": true },
                    "resource_id": { "type": "string" },
                    "record_id": { "type": "string", "nullable": true },
                    "action": { "type": "string" },
                    "before": {},
                    "after": {}
                }
            }),
        )
        .with_schema(
            "AuditListEnvelope",
            json!({
                "type": "object",
                "required": ["data", "total"],
                "properties": {
                    "data": { "type": "array", "items": { "$ref": "#/components/schemas/AuditEntry" } },
                    "total": { "type": "integer" }
                }
            }),
        )
        .with_schema(
            "MenuTree",
            json!({
                "type": "object",
                "required": ["data"],
                "properties": {
                    "data": {
                        "type": "array",
                        "items": { "$ref": "#/components/schemas/MenuNode" }
                    }
                }
            }),
        )
        .with_schema(
            "MenuNode",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "parent_id": { "type": "string", "nullable": true },
                    "title": { "type": "string" },
                    "title_i18n": { "type": "object", "additionalProperties": { "type": "string" } },
                    "path": { "type": "string", "nullable": true },
                    "component_key": { "type": "string", "nullable": true },
                    "permission": { "type": "string", "nullable": true },
                    "menu_type": { "type": "string", "enum": ["dir", "menu", "button"] },
                    "sort": { "type": "integer" },
                    "children": { "type": "array", "items": { "$ref": "#/components/schemas/MenuNode" } }
                }
            }),
        )
        .with_schema(
            "FileUploadRequest",
            json!({
                "type": "object",
                "required": ["filename", "content_base64"],
                "properties": {
                    "filename": { "type": "string" },
                    "content_base64": { "type": "string" }
                }
            }),
        )
        .with_schema(
            "FileUploadUrlRequest",
            json!({
                "type": "object",
                "required": ["filename", "content_type", "expected_size"],
                "properties": {
                    "filename": { "type": "string" },
                    "content_type": { "type": "string" },
                    "expected_size": { "type": "integer", "minimum": 1 }
                }
            }),
        )
        .with_schema(
            "XlsxImportRequest",
            json!({
                "type": "object",
                "required": ["content_base64"],
                "properties": { "content_base64": { "type": "string" } }
            }),
        )
        .with_schema(
            "JobEnqueueRequest",
            json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string" },
                    "payload": { "type": "object" }
                }
            }),
        )
        .with_schema(
            "JobSchedule",
            json!({
                "type": "object",
                "required": ["id", "job", "cron", "enabled"],
                "properties": {
                    "id": { "type": "string" },
                    "job": { "type": "string" },
                    "cron": { "type": "string" },
                    "payload": { "type": "object" },
                    "enabled": { "type": "boolean" }
                }
            }),
        )
}

/// Collect Admin specs from Module contributions (same path as host assembly).
///
/// Sample/business modules are registered into the ModuleApp (with a memory
/// Executor) so OpenAPI/schema export reads `AdminResourceContribution` only —
/// no dual `resource_definition()` bypass.
#[allow(dead_code)] // public for lib / export-admin-schema; host bin embeds this module too
pub fn collect_host_admin_resources() -> Vec<AdminResourceSpec> {
    use forge_admin_runtime::AdminResourceContribution;
    use forge_data::{Executor, MemoryDatabase, SharedExecutor};
    use forge_kernel::module::ModuleAppBuilder;
    use forge_module_storage::StorageModule;
    use forge_module_system::SystemModule;
    use forge_module_task::TaskModule;
    use std::sync::Arc;

    let db: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
    let mut builder = ModuleAppBuilder::new()
        .module(SystemModule)
        .module(TaskModule)
        .module(StorageModule)
        // Core messaging contributes AdminResource via Module::register — no
        // second `resource_definitions()` harvest path for OpenAPI/schema.
        .module(forge_module_messaging::MessagingModule::from_parts(
            Arc::new(forge_module_messaging::MemoryInboxStore::new()),
            Arc::new(forge_module_messaging::MemoryCampaignStore::new()),
            Arc::new(forge_module_messaging::StaticAudienceResolver {
                all_user_ids: Vec::new(),
            }),
            Arc::new(forge_module_messaging::EmptyRecipientDirectory),
            Arc::new(forge_module_messaging::MemorySuppressionStore::new()),
            Arc::new(forge_module_messaging::RealtimeHub::new()),
            None,
            Arc::new(forge_module_messaging::LogEmailTransport),
            Arc::new(forge_module_messaging::DisabledSmsTransport::default()),
        ));
    #[cfg(feature = "orders")]
    {
        builder = builder.module(forge_module_orders::OrdersModule::new(db.clone()));
    }
    #[cfg(feature = "crm")]
    {
        builder = builder.module(forge_module_crm::CrmModule::new(db.clone()));
    }
    #[cfg(feature = "module-distribution")]
    {
        builder = builder.module(forge_module_distribution::DistributionModule::memory());
    }
    #[cfg(feature = "module-mall")]
    {
        let distribution = forge_module_distribution::DistributionModule::memory().service();
        builder =
            builder.module(forge_module_mall::MallModule::new(distribution).with_db(db.clone()));
    }
    #[cfg(feature = "module-affiliate")]
    {
        builder =
            builder.module(forge_module_affiliate::AffiliateModule::new().with_db(db.clone()));
    }
    // SharedExecutor kept for parity with factory builds (unused in direct `.module`).
    let _ = SharedExecutor(db);

    let mut app = builder.build().expect("schema ModuleApp");
    app.contributions_mut()
        .take_required::<AdminResourceContribution>("admin.resource")
        .expect("core modules contribute AdminResource")
        .resources
}

/// UI slots contributed by linked Modules (empty for base strip).
pub fn collect_host_ui_slots() -> Vec<forge_admin_runtime::UiSlotSpec> {
    #[allow(unused_mut)]
    let mut slots = Vec::new();
    #[cfg(feature = "module-distribution")]
    {
        slots.extend(forge_module_distribution::DistributionModule::ui_slots());
    }
    slots
}

fn field_json_schema(field: &FieldSpec) -> Value {
    let mut schema = match field.kind {
        FieldKind::Int => json!({ "type": "integer" }),
        FieldKind::Float | FieldKind::Decimal => json!({ "type": "number" }),
        FieldKind::Bool => json!({ "type": "boolean" }),
        FieldKind::Json => json!({ "type": "object" }),
        FieldKind::Text
        | FieldKind::Uuid
        | FieldKind::Enum
        | FieldKind::Timestamp
        | FieldKind::Date => json!({ "type": "string" }),
    };
    if field.nullable {
        schema["nullable"] = Value::Bool(true);
    }
    if let Some(default) = &field.default {
        schema["default"] = default.clone();
    }

    let v = &field.validation;
    match field.kind {
        FieldKind::Text => {
            if let Some(min) = v.min_length {
                schema["minLength"] = json!(min);
            }
            if let Some(max) = v.max_length {
                schema["maxLength"] = json!(max);
            }
            if let Some(pattern) = &v.pattern {
                schema["pattern"] = json!(pattern);
            }
        }
        FieldKind::Int | FieldKind::Float | FieldKind::Decimal => {
            if let Some(min) = v.min {
                schema["minimum"] = json!(min);
            }
            if let Some(max) = v.max {
                schema["maximum"] = json!(max);
            }
        }
        FieldKind::Enum if !v.enum_values.is_empty() => {
            schema["enum"] = json!(v.enum_values);
        }
        FieldKind::Enum => {}
        _ => {}
    }
    schema
}

/// JSON Schema object derived from an [`AdminResourceSpec`].
pub fn record_schema_from_spec(spec: &AdminResourceSpec) -> Value {
    let mut required = Vec::new();
    let mut properties = serde_json::Map::new();
    for field in &spec.fields {
        if !field.nullable {
            required.push(field.key.clone());
        }
        properties.insert(field.key.clone(), field_json_schema(field));
    }
    json!({
        "type": "object",
        "required": required,
        "properties": properties,
    })
}

fn schema_name_for(spec: &AdminResourceSpec) -> String {
    format!("{}Record", pascal_case(&spec.id))
}

fn tag_for(spec: &AdminResourceSpec) -> &'static str {
    // Prefer owner_id / id prefixes — avoid hard-coded business resource id lists.
    if spec.owner_id.contains("orders") || spec.id == "orders" || spec.id.starts_with("orders.") {
        "orders"
    } else if spec.owner_id.contains("crm") || spec.id.starts_with("crm.") {
        "crm"
    } else if spec.id.starts_with("task.") {
        "task"
    } else if spec.id.starts_with("storage.") {
        "storage"
    } else {
        "system"
    }
}

/// Document Refine CRUD + component schemas from Admin specs (no hard-coded business ids).
pub fn document_admin_specs_crud(
    mut builder: OpenApiBuilder,
    specs: &[AdminResourceSpec],
) -> OpenApiBuilder {
    for spec in specs {
        let schema_name = schema_name_for(spec);
        builder = builder.with_schema(&schema_name, record_schema_from_spec(spec));
        builder = document_resource_crud(builder, &spec.id, tag_for(spec), &schema_name);
    }
    builder
}

fn pascal_case(resource: &str) -> String {
    resource
        .split(['-', '_', '.'])
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(c) => c.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

fn protected(
    operation_id: impl Into<String>,
    summary: impl Into<String>,
    tag: impl Into<String>,
    permission: impl Into<String>,
) -> OperationDoc {
    OperationDoc::new()
        .operation_id(operation_id)
        .summary(summary)
        .tag(tag)
        .bearer_auth()
        .permission(permission)
}

fn public_op(
    operation_id: impl Into<String>,
    summary: impl Into<String>,
    tag: impl Into<String>,
) -> OperationDoc {
    OperationDoc::new()
        .operation_id(operation_id)
        .summary(summary)
        .tag(tag)
}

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
        builder = builder.operation(
            Method::GET,
            "/docs",
            public_op("swaggerUi", "Swagger UI", "ops"),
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
    #[cfg(feature = "assistant")]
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

/// Document Refine-style CRUD under `/admin/{resource}` (mount_resource_crud + relations + actions).
pub fn document_resource_crud(
    builder: OpenApiBuilder,
    resource: &str,
    tag: &str,
    record_schema: &str,
) -> OpenApiBuilder {
    let base = format!("/admin/{resource}");
    let item = format!("/admin/{resource}/{{id}}");
    let relation_collection = format!("/admin/{resource}/{{id}}/{{relation}}");
    let relation_item = format!("/admin/{resource}/{{id}}/{{relation}}/{{related_id}}");
    let pascal = pascal_case(resource);
    let access = format!("{resource}.access");
    let create_perm = format!("{resource}.create");
    let update_perm = format!("{resource}.update");
    let delete_perm = format!("{resource}.delete");

    builder
        .operation(
            Method::GET,
            &base,
            protected(
                format!("list{pascal}"),
                format!("List {resource}"),
                tag,
                &access,
            )
            .refine_list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            &item,
            protected(
                format!("get{pascal}"),
                format!("Get {resource}"),
                tag,
                &access,
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            &base,
            protected(
                format!("create{pascal}"),
                format!("Create {resource}"),
                tag,
                &create_perm,
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope")
            .description(format!("Body `data` matches `{record_schema}` fields.")),
        )
        .operation(
            Method::PUT,
            &item,
            protected(
                format!("update{pascal}"),
                format!("Replace {resource}"),
                tag,
                &update_perm,
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PATCH,
            &item,
            protected(
                format!("patch{pascal}"),
                format!("Patch {resource}"),
                tag,
                &update_perm,
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope")
            .query_param("If-Match", "Optimistic lock version (also via header)"),
        )
        .operation(
            Method::DELETE,
            &item,
            protected(
                format!("delete{pascal}"),
                format!("Delete {resource}"),
                tag,
                &delete_perm,
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            format!("{base}/recycle"),
            protected(
                format!("list{pascal}Recycle"),
                format!("List deleted {resource}"),
                tag,
                &delete_perm,
            )
            .refine_list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            format!("{base}/recycle/{{id}}/restore"),
            protected(
                format!("restore{pascal}"),
                format!("Restore deleted {resource}"),
                tag,
                &delete_perm,
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::DELETE,
            format!("{base}/recycle/{{id}}"),
            protected(
                format!("purge{pascal}"),
                format!("Purge deleted {resource}"),
                tag,
                &delete_perm,
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            format!("{base}/batch-delete"),
            protected(
                format!("batchDelete{pascal}"),
                format!("Batch delete {resource}"),
                tag,
                &delete_perm,
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            format!("{base}/export.xlsx"),
            protected(
                format!("export{pascal}Xlsx"),
                format!("Export {resource} XLSX"),
                tag,
                &access,
            ),
        )
        .operation(
            Method::POST,
            format!("{base}/import"),
            protected(
                format!("import{pascal}Xlsx"),
                format!("Import {resource} XLSX"),
                tag,
                &create_perm,
            )
            .json_request("XlsxImportRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            &relation_collection,
            protected(
                format!("list{pascal}Relation"),
                format!("List {resource} relation"),
                tag,
                &access,
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            &relation_collection,
            protected(
                format!("create{pascal}Relation"),
                format!("Create {resource} related record"),
                tag,
                &update_perm,
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PATCH,
            &relation_item,
            protected(
                format!("patch{pascal}Relation"),
                format!("Patch {resource} related record"),
                tag,
                &update_perm,
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            &relation_item,
            protected(
                format!("delete{pascal}Relation"),
                format!("Delete {resource} related record"),
                tag,
                &update_perm,
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            format!("{base}/{{id}}/actions/{{action}}"),
            protected(
                format!("recordAction{pascal}"),
                format!("Invoke {resource} record action"),
                tag,
                &access,
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            format!("{base}/actions/{{action}}"),
            protected(
                format!("pageAction{pascal}"),
                format!("Invoke {resource} page action"),
                tag,
                &access,
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            format!("{base}/bulk-actions/{{action}}"),
            protected(
                format!("bulkAction{pascal}"),
                format!("Invoke {resource} bulk action"),
                tag,
                &access,
            )
            .json_response("200", "RecordEnvelope"),
        )
}

/// System plugin public + protected routes.
pub fn document_system_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/auth/login-config",
            public_op(
                "authLoginConfig",
                "Login form requirements (captcha)",
                "auth",
            ),
        )
        .operation(
            Method::GET,
            "/auth/captcha",
            public_op(
                "authCaptcha",
                "Issue a slider captcha challenge (background + piece PNG, single use)",
                "auth",
            ),
        )
        .operation(
            Method::POST,
            "/auth/captcha/verify",
            public_op(
                "authCaptchaVerify",
                "Verify slider offset and mint a one-time login ticket",
                "auth",
            ),
        )
        .operation(
            Method::POST,
            "/auth/login",
            public_op("authLogin", "Login", "auth")
                .json_request("LoginRequest")
                .json_response("200", "LoginResponse"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/challenge",
            public_op(
                "authMfaChallenge",
                "Complete MFA after password login (issues session)",
                "auth",
            )
            .json_request("MfaChallengeRequest")
            .json_response("200", "LoginResponse"),
        )
        .operation(
            Method::GET,
            "/auth/me",
            protected("authMe", "Current session user", "auth", "session")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/logout",
            protected("authLogout", "Logout", "auth", "session").json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/change-password",
            protected("authChangePassword", "Change password", "auth", "session")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/reauth",
            protected(
                "authReauth",
                "Re-verify password without rotating the session (lock screen)",
                "auth",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/locale",
            protected("authSetLocale", "Set UI locale", "auth", "session")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/auth/mfa/status",
            protected("authMfaStatus", "MFA enrollment status", "auth", "session")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/totp/enroll",
            protected("authTotpEnroll", "Start TOTP enrollment", "auth", "session")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/totp/confirm",
            protected(
                "authTotpConfirm",
                "Confirm TOTP with first code",
                "auth",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/totp/disable",
            protected("authTotpDisable", "Disable TOTP MFA", "auth", "session")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/webauthn/register/begin",
            protected(
                "authWebAuthnRegisterBegin",
                "Begin WebAuthn registration",
                "auth",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/webauthn/register/finish",
            protected(
                "authWebAuthnRegisterFinish",
                "Finish WebAuthn registration",
                "auth",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/webauthn/register/soft",
            protected(
                "authWebAuthnRegisterSoft",
                "Loopback-only soft WebAuthn enroll (demo ceremony)",
                "auth",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/auth/mfa/webauthn/{id}",
            protected(
                "authWebAuthnRevoke",
                "Revoke a WebAuthn credential",
                "auth",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/security/api-keys",
            protected(
                "listApiKeys",
                "List API keys for the current user",
                "system",
                "session",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/security/api-keys",
            protected(
                "issueApiKey",
                "Issue an API key (plaintext shown once)",
                "system",
                "session",
            )
            .json_request("ApiKeyIssueRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/security/api-keys/{id}",
            protected("revokeApiKey", "Revoke an API key", "system", "session")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/access",
            protected(
                "adminAccessCheck",
                "Authorize resource action for current user",
                "system",
                "session",
            )
            .query_param("resource", "Resource id")
            .query_param("action", "create|update|delete|list|…")
            .json_response("200", "AccessResponse"),
        )
        .operation(
            Method::GET,
            "/admin/menus/tree",
            protected("adminMenusTree", "Visible menu tree", "system", "session")
                .json_response("200", "MenuTree"),
        )
        .operation(
            Method::GET,
            "/admin/dashboard",
            protected(
                "adminDashboard",
                "Dashboard counters, exact login trend, role distribution, and recent logins",
                "system",
                "system.monitor.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/system/monitor",
            protected(
                "adminSystemMonitor",
                "Host and process telemetry",
                "system",
                "system.monitor.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/security/status",
            protected(
                "securityStatus",
                "Enterprise auth surface status (Beta grades)",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/users",
            protected("listUsers", "List users", "system", "system.user.access")
                .refine_list_query()
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/users",
            protected("createUser", "Create user", "system", "system.user.create")
                .json_request("RecordEnvelope")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/users/{id}",
            protected("updateUser", "Update user", "system", "system.user.update")
                .json_request("RecordEnvelope")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/users/{id}",
            protected("deleteUser", "Delete user", "system", "system.user.delete")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/users/{id}/reset-password",
            protected(
                "resetUserPassword",
                "Reset user password",
                "system",
                "system.user.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/roles",
            protected("listRoles", "List roles", "system", "system.role.access")
                .refine_list_query()
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/roles",
            protected("createRole", "Create role", "system", "system.role.update")
                .json_request("RecordEnvelope")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/roles/{id}",
            protected("updateRole", "Update role", "system", "system.role.update")
                .json_request("RecordEnvelope")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/roles/{id}",
            protected("deleteRole", "Delete role", "system", "system.role.delete")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/permission-codes",
            protected(
                "listPermissionCodes",
                "List permission codes",
                "system",
                "system.role.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/menus",
            protected(
                "listMenus",
                "List menus (admin)",
                "system",
                "system.menu.access",
            )
            .refine_list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/menus",
            protected("createMenu", "Create menu", "system", "system.menu.update")
                .json_request("RecordEnvelope")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/menus/{id}",
            protected("updateMenu", "Update menu", "system", "system.menu.update")
                .json_request("RecordEnvelope")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/menus/{id}",
            protected("deleteMenu", "Delete menu", "system", "system.menu.delete")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/depts",
            protected(
                "listDepts",
                "List departments",
                "system",
                "system.dept.access",
            )
            .refine_list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/depts",
            protected(
                "createDept",
                "Create department",
                "system",
                "system.dept.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/depts/{id}",
            protected(
                "updateDept",
                "Update department",
                "system",
                "system.dept.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/depts/{id}",
            protected(
                "deleteDept",
                "Delete department",
                "system",
                "system.dept.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/dict-types",
            protected(
                "listDictTypes",
                "List dict types",
                "system",
                "system.dict.access",
            )
            .refine_list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/dict-types",
            protected(
                "createDictType",
                "Create dict type",
                "system",
                "system.dict.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/dict-types/{id}",
            protected(
                "updateDictType",
                "Update dict type",
                "system",
                "system.dict.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/dict-types/{id}",
            protected(
                "deleteDictType",
                "Delete dict type",
                "system",
                "system.dict.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/dict-items",
            protected(
                "listDictItems",
                "List dict items",
                "system",
                "system.dict.access",
            )
            .refine_list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/dict-items",
            protected(
                "createDictItem",
                "Create dict item",
                "system",
                "system.dict.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/dict-items/{id}",
            protected(
                "updateDictItem",
                "Update dict item",
                "system",
                "system.dict.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/dict-items/{id}",
            protected(
                "deleteDictItem",
                "Delete dict item",
                "system",
                "system.dict.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/params",
            protected(
                "listParams",
                "List system params",
                "system",
                "system.param.access",
            )
            .refine_list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/params",
            protected(
                "createParam",
                "Create system param",
                "system",
                "system.param.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/params/{id}",
            protected(
                "updateParam",
                "Update system param",
                "system",
                "system.param.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/params/{id}",
            protected(
                "deleteParam",
                "Delete system param",
                "system",
                "system.param.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/login-logs",
            protected(
                "listLoginLogs",
                "Login logs",
                "system",
                "system.login_log.access",
            )
            .refine_list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/sessions",
            protected(
                "listSessions",
                "List sessions",
                "system",
                "system.session.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/sessions/{id}",
            protected(
                "kickSession",
                "Kick session",
                "system",
                "system.session.kick",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/audit",
            protected("listAuditLog", "Write audit log", "system", "audit.read")
                .query_param("resource_id", "Filter by resource id")
                .query_param("action", "Filter by action")
                .query_param("actor_user_id", "Filter by actor")
                .query_param("limit", "Page size (1-500)")
                .query_param("offset", "Page offset")
                .json_response("200", "AuditListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/audit/export",
            protected(
                "exportAuditLog",
                "Export filtered audit log (csv|json, up to 10000 rows)",
                "system",
                "audit.read",
            )
            .query_param("format", "csv or json")
            .query_param("resource_id", "Filter by resource id")
            .query_param("action", "Filter by action")
            .query_param("actor_user_id", "Filter by actor")
            .response("200", "CSV or JSON attachment"),
        )
        .operation(
            Method::GET,
            "/admin/meta",
            protected(
                "adminMetaDocument",
                "Authorized Admin metadata document",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/meta/resources",
            protected(
                "adminMetaResources",
                "Authorized Admin resource metadata list",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/meta/resources/{id}",
            protected(
                "adminMetaResource",
                "Authorized Admin resource metadata",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/saved-views",
            protected(
                "listSavedViews",
                "List saved views for a resource",
                "system",
                "session",
            )
            .query_param("resource", "Resource id")
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/saved-views",
            protected(
                "createSavedView",
                "Create a saved view",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PATCH,
            "/admin/saved-views/{id}",
            protected("patchSavedView", "Patch a saved view", "system", "session")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/saved-views/{id}",
            protected(
                "deleteSavedView",
                "Delete a saved view",
                "system",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
}

/// Admin AI policy (providers / models / purpose routing).
pub fn document_ai_policy_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/ai/policy",
            protected(
                "getAiPolicy",
                "Get effective AI policy",
                "ai",
                "integrations.ai.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/providers",
            protected(
                "putAiProviders",
                "Replace AI providers",
                "ai",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/models",
            protected(
                "putAiModels",
                "Replace AI model catalog",
                "ai",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/ai/routing",
            protected(
                "putAiRouting",
                "Update AI purpose routing",
                "ai",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/resolve",
            protected(
                "resolveAiPurpose",
                "Preview purpose → model resolution",
                "ai",
                "integrations.ai.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/reset",
            protected(
                "resetAiPolicy",
                "Clear AI overlay and restore profile",
                "ai",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/ai/providers/{id}/test",
            protected(
                "testAiProvider",
                "Probe AI provider credentials",
                "ai",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
}

/// Integrations vault Admin routes.
pub fn document_integrations_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/integrations",
            protected(
                "listIntegrations",
                "List integration providers",
                "integrations",
                "integrations.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/integrations/{provider_key}",
            protected(
                "getIntegration",
                "Get one integration provider",
                "integrations",
                "integrations.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/integrations/{provider_key}",
            protected(
                "putIntegration",
                "Upsert integration provider",
                "integrations",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/integrations/{provider_key}/disable",
            protected(
                "disableIntegration",
                "Disable integration provider",
                "integrations",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/integrations/{provider_key}/test",
            protected(
                "testIntegration",
                "Probe integration provider",
                "integrations",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-events",
            protected(
                "listPaymentEvents",
                "List payment webhook settlement events",
                "payments",
                "integrations.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/payment-events/{provider}/{event_id}",
            protected(
                "getPaymentEvent",
                "Get one payment webhook event",
                "payments",
                "integrations.access",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/payment-events/{provider}/{event_id}/redrive",
            protected(
                "redrivePaymentEvent",
                "Re-enqueue settlement for a failed payment event",
                "payments",
                "integrations.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/webhooks/payment/wechat_pay",
            public_op(
                "paymentWebhookWechat",
                "WeChat Pay notify webhook",
                "payments",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/webhooks/payment/alipay",
            public_op("paymentWebhookAlipay", "Alipay notify webhook", "payments")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/webhooks/payment/{provider}",
            public_op("paymentWebhookInfo", "Payment webhook info", "payments")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/payments/intent",
            public_op(
                "memberPaymentIntent",
                "Create C-end payment intent (dry-run by default)",
                "payments",
            )
            .json_response("200", "OkEnvelope"),
        )
}

/// C-end member auth + Admin member list.
#[cfg(feature = "member")]
pub fn document_member_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/member/auth/me",
            public_op("memberMe", "Current member profile", "member-auth")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/logout",
            public_op("memberLogout", "Member logout", "member-auth")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/profile",
            public_op("memberUpdateProfile", "Update member profile", "member-auth")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/sms/send",
            public_op("memberSmsSend", "Send member SMS login code", "member-auth")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/sms/login",
            public_op("memberSmsLogin", "Member SMS login", "member-auth")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/wechat/mnp/login",
            public_op(
                "memberWechatMnpLogin",
                "WeChat mini-program login",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/wechat/oa/login",
            public_op(
                "memberWechatOaLogin",
                "WeChat official-account / H5 login",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/bind/mobile",
            public_op(
                "memberBindMobile",
                "Bind mobile to current member",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/member/auth/oauth/{provider}/start",
            public_op(
                "memberOAuthStart",
                "Start member OAuth / OIDC login",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/member/auth/oauth/{provider}/callback",
            public_op(
                "memberOAuthCallback",
                "Complete member OAuth / OIDC login",
                "member-auth",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/members",
            protected("listMembers", "List members", "member", "member.read")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/members/{id}",
            protected("getMember", "Get member", "member", "member.read")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/members/{id}/disable",
            protected("disableMember", "Disable member", "member", "member.update")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/members/{id}/enable",
            protected("enableMember", "Enable member", "member", "member.update")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/members/{id}/revoke-sessions",
            protected(
                "revokeMemberSessions",
                "Revoke member sessions",
                "member",
                "member.update",
            )
            .json_response("200", "OkEnvelope"),
        )
}

/// Messaging inbox / campaign / delivery routes (core module).
pub fn document_messaging_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/messaging/inbox",
            protected(
                "listMessagingInbox",
                "List messaging inbox",
                "messaging",
                "messaging.inbox.read",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/inbox/read",
            protected(
                "markMessagingInboxRead",
                "Mark messaging inbox read",
                "messaging",
                "messaging.inbox.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/inbox/unread",
            protected(
                "markMessagingInboxUnread",
                "Mark messaging inbox unread",
                "messaging",
                "messaging.inbox.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/inbox/assign",
            protected(
                "assignMessagingInbox",
                "Assign messaging inbox items",
                "messaging",
                "messaging.inbox.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/inbox/read-all",
            protected(
                "markMessagingInboxReadAll",
                "Mark all messaging inbox read",
                "messaging",
                "messaging.inbox.read",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/channels",
            protected(
                "listMessagingChannels",
                "List messaging channel capabilities",
                "messaging",
                "messaging.campaign.read",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/suppressions",
            protected(
                "listMessagingSuppressions",
                "List messaging suppressions",
                "messaging",
                "messaging.suppression.manage",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/suppressions",
            protected(
                "createMessagingSuppression",
                "Create messaging suppression",
                "messaging",
                "messaging.suppression.manage",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/suppressions/{id}/delete",
            protected(
                "deleteMessagingSuppression",
                "Delete messaging suppression",
                "messaging",
                "messaging.suppression.manage",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/campaigns",
            protected(
                "listMessagingCampaigns",
                "List messaging campaigns",
                "messaging",
                "messaging.campaign.read",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/campaigns",
            protected(
                "saveMessagingCampaignDraft",
                "Save messaging campaign draft",
                "messaging",
                "messaging.campaign.create",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/campaigns/{id}",
            protected(
                "getMessagingCampaign",
                "Get messaging campaign",
                "messaging",
                "messaging.campaign.read",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/campaigns/preview",
            protected(
                "previewMessagingCampaign",
                "Preview messaging campaign audience",
                "messaging",
                "messaging.campaign.create",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/campaigns/send",
            protected(
                "sendMessagingCampaign",
                "Send messaging campaign",
                "messaging",
                "messaging.campaign.send",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/messaging/campaigns/{id}/cancel",
            protected(
                "cancelMessagingCampaign",
                "Cancel messaging campaign",
                "messaging",
                "messaging.campaign.send",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/deliveries",
            protected(
                "listMessagingDeliveries",
                "List messaging deliveries",
                "messaging",
                "messaging.delivery.read",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/messaging/deliveries/export",
            protected(
                "exportMessagingDeliveries",
                "Export messaging deliveries CSV",
                "messaging",
                "messaging.delivery.read",
            ),
        )
        .operation(
            Method::POST,
            "/admin/messaging/notify",
            protected(
                "notifyMessagingUser",
                "Notify a single user",
                "messaging",
                "messaging.campaign.send",
            )
            .json_response("200", "RecordEnvelope"),
        )
}

/// Task plugin queue + schedule routes.
pub fn document_task_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/jobs",
            protected("listJobs", "List jobs / dead letters", "ops", "task.access")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/jobs",
            protected(
                "enqueueJob",
                "Enqueue a registered job",
                "ops",
                "task.enqueue",
            )
            .json_request("JobEnqueueRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/jobs/dead/{id}/requeue",
            protected(
                "requeueDeadJob",
                "Requeue a dead letter",
                "ops",
                "task.enqueue",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/jobs/dead/{id}",
            protected(
                "discardDeadJob",
                "Discard a dead letter",
                "ops",
                "task.enqueue",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/jobs/dead/purge",
            protected(
                "purgeDeadJobs",
                "Purge dead letters older than retention",
                "ops",
                "task.enqueue",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/job-schedules",
            protected(
                "listJobSchedules",
                "List job schedules",
                "ops",
                "task.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/job-schedules",
            protected(
                "createJobSchedule",
                "Create job schedule",
                "ops",
                "task.schedule",
            )
            .json_request("JobSchedule")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/job-schedules/preview",
            protected(
                "previewJobSchedule",
                "Preview next cron firings for a schedule",
                "ops",
                "task.schedule",
            )
            .json_request("JobSchedule")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/job-schedules/{id}",
            protected(
                "updateJobSchedule",
                "Update job schedule",
                "ops",
                "task.schedule",
            )
            .json_request("JobSchedule")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/job-schedules/{id}",
            protected(
                "deleteJobSchedule",
                "Delete job schedule",
                "ops",
                "task.schedule",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/job-schedules/{id}/pause",
            protected(
                "pauseJobSchedule",
                "Pause a job schedule",
                "ops",
                "task.schedule",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/job-schedules/{id}/resume",
            protected(
                "resumeJobSchedule",
                "Resume a paused job schedule",
                "ops",
                "task.schedule",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/job-schedules/{id}/run-now",
            protected(
                "runJobScheduleNow",
                "Enqueue a schedule's job immediately",
                "ops",
                "task.enqueue",
            )
            .json_response("200", "RecordEnvelope"),
        )
}

/// Storage plugin file routes.
pub fn document_storage_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/files",
            protected("listFiles", "List files", "ops", "storage.access")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/files/capabilities",
            protected(
                "storageCapabilities",
                "Storage driver capabilities (direct upload, etc.)",
                "ops",
                "storage.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files",
            protected(
                "uploadFile",
                "Upload file (base64)",
                "ops",
                "storage.upload",
            )
            .json_request("FileUploadRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files/upload-url",
            protected(
                "createUploadUrl",
                "Create direct-upload intent and signed URL",
                "ops",
                "storage.upload",
            )
            .json_request("FileUploadUrlRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files/reaper",
            protected(
                "reaperExpiredIntents",
                "Purge expired upload intents",
                "ops",
                "storage.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/files/{intent_id}/complete",
            protected(
                "completeUploadIntent",
                "Complete a direct-upload intent",
                "ops",
                "storage.upload",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/files/{id}/download",
            protected("downloadFile", "Download file", "ops", "storage.access"),
        )
        .operation(
            Method::DELETE,
            "/admin/files/{id}",
            protected("deleteFile", "Delete file", "ops", "storage.delete")
                .json_response("200", "OkEnvelope"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::{mount_resource_crud, PermissionPolicy};
    use forge_kernel::module::ModuleAppBuilder;
    use forge_module_storage::StorageModule;
    use forge_module_system::SystemModule;
    use forge_module_task::TaskModule;
    use forge_web::{
        HandlerFn, Json, OpenApiInfo, PublicRouterContribution, Router, RouterContribution,
    };
    use serde_json::json;

    async fn ok() -> Json<serde_json::Value> {
        Json(json!({ "ok": true }))
    }

    fn module_routers() -> (Router, Router) {
        let mut app = ModuleAppBuilder::new()
            .module(SystemModule)
            .module(TaskModule)
            .module(StorageModule)
            .build()
            .expect("module routers");
        let public = app
            .contributions_mut()
            .take::<PublicRouterContribution>()
            .unwrap_or_default()
            .router;
        let protected = app
            .contributions_mut()
            .take::<RouterContribution>()
            .unwrap_or_default()
            .router;
        (public, protected)
    }

    fn messaging_route_stubs() -> Router {
        Router::new()
            .get("/admin/messaging/inbox", HandlerFn::new(ok))
            .post("/admin/messaging/inbox/read", HandlerFn::new(ok))
            .post("/admin/messaging/inbox/unread", HandlerFn::new(ok))
            .post("/admin/messaging/inbox/assign", HandlerFn::new(ok))
            .post("/admin/messaging/inbox/read-all", HandlerFn::new(ok))
            .get("/admin/messaging/channels", HandlerFn::new(ok))
            .get("/admin/messaging/suppressions", HandlerFn::new(ok))
            .post("/admin/messaging/suppressions", HandlerFn::new(ok))
            .post(
                "/admin/messaging/suppressions/{id}/delete",
                HandlerFn::new(ok),
            )
            .get("/admin/messaging/campaigns", HandlerFn::new(ok))
            .post("/admin/messaging/campaigns", HandlerFn::new(ok))
            .get("/admin/messaging/campaigns/{id}", HandlerFn::new(ok))
            .post("/admin/messaging/campaigns/preview", HandlerFn::new(ok))
            .post("/admin/messaging/campaigns/send", HandlerFn::new(ok))
            .post(
                "/admin/messaging/campaigns/{id}/cancel",
                HandlerFn::new(ok),
            )
            .get("/admin/messaging/deliveries", HandlerFn::new(ok))
            .get("/admin/messaging/deliveries/export", HandlerFn::new(ok))
            .post("/admin/messaging/notify", HandlerFn::new(ok))
    }

    fn integrations_route_stubs() -> Router {
        Router::new()
            .get("/admin/integrations", HandlerFn::new(ok))
            .get("/admin/integrations/{provider_key}", HandlerFn::new(ok))
            .put("/admin/integrations/{provider_key}", HandlerFn::new(ok))
            .post(
                "/admin/integrations/{provider_key}/disable",
                HandlerFn::new(ok),
            )
            .post(
                "/admin/integrations/{provider_key}/test",
                HandlerFn::new(ok),
            )
            .get("/admin/payment-events", HandlerFn::new(ok))
            .get(
                "/admin/payment-events/{provider}/{event_id}",
                HandlerFn::new(ok),
            )
            .post(
                "/admin/payment-events/{provider}/{event_id}/redrive",
                HandlerFn::new(ok),
            )
            .post("/webhooks/payment/wechat_pay", HandlerFn::new(ok))
            .post("/webhooks/payment/alipay", HandlerFn::new(ok))
            .get("/webhooks/payment/{provider}", HandlerFn::new(ok))
            .post("/member/payments/intent", HandlerFn::new(ok))
    }

    fn ai_policy_route_stubs() -> Router {
        Router::new()
            .get("/admin/ai/policy", HandlerFn::new(ok))
            .put("/admin/ai/providers", HandlerFn::new(ok))
            .put("/admin/ai/models", HandlerFn::new(ok))
            .put("/admin/ai/routing", HandlerFn::new(ok))
            .post("/admin/ai/resolve", HandlerFn::new(ok))
            .post("/admin/ai/reset", HandlerFn::new(ok))
            .post("/admin/ai/providers/{id}/test", HandlerFn::new(ok))
    }

    #[cfg(feature = "member")]
    fn member_route_stubs() -> (Router, Router) {
        let public = Router::new()
            .get("/member/auth/me", HandlerFn::new(ok))
            .post("/member/auth/logout", HandlerFn::new(ok))
            .post("/member/auth/profile", HandlerFn::new(ok))
            .post("/member/auth/sms/send", HandlerFn::new(ok))
            .post("/member/auth/sms/login", HandlerFn::new(ok))
            .post("/member/auth/wechat/mnp/login", HandlerFn::new(ok))
            .post("/member/auth/wechat/oa/login", HandlerFn::new(ok))
            .post("/member/auth/bind/mobile", HandlerFn::new(ok))
            .get("/member/auth/oauth/{provider}/start", HandlerFn::new(ok))
            .post("/member/auth/oauth/{provider}/callback", HandlerFn::new(ok));
        let protected = Router::new()
            .get("/admin/members", HandlerFn::new(ok))
            .get("/admin/members/{id}", HandlerFn::new(ok))
            .post("/admin/members/{id}/disable", HandlerFn::new(ok))
            .post("/admin/members/{id}/enable", HandlerFn::new(ok))
            .post("/admin/members/{id}/revoke-sessions", HandlerFn::new(ok));
        (public, protected)
    }

    fn host_ops(expose_docs: bool) -> Router {
        let mut api = Router::new()
            .get("/health", HandlerFn::new(ok))
            .get("/ready", HandlerFn::new(ok))
            .get("/metrics", HandlerFn::new(ok))
            .get("/realtime/ws", HandlerFn::new(ok))
            .nest("", messaging_route_stubs())
            .nest("", integrations_route_stubs())
            .nest("", ai_policy_route_stubs());
        #[cfg(feature = "member")]
        {
            let (member_public, member_protected) = member_route_stubs();
            api = api.nest("", member_public).nest("", member_protected);
        }
        if expose_docs {
            api = api.get("/docs", HandlerFn::new(ok));
        }
        #[cfg(feature = "mcp-http")]
        {
            api = api
                .post("/mcp", HandlerFn::new(ok))
                .get("/admin/mcp/tools", HandlerFn::new(ok))
                .get("/admin/mcp/audit", HandlerFn::new(ok));
        }
        #[cfg(feature = "assistant")]
        {
            api = api
                .post("/admin/assistant/chat", HandlerFn::new(ok))
                .get("/admin/kb/status", HandlerFn::new(ok))
                .post("/admin/kb/rebuild", HandlerFn::new(ok))
                .get("/admin/kb/search", HandlerFn::new(ok))
                .post("/assistant/chat", HandlerFn::new(ok))
                .post("/assistant/escalate", HandlerFn::new(ok));
        }
        #[cfg(feature = "agent-run")]
        {
            api = api
                .get("/admin/runs", HandlerFn::new(ok))
                .get("/admin/runs/kinds", HandlerFn::new(ok))
                .post("/admin/runs", HandlerFn::new(ok))
                .get("/admin/runs/{id}", HandlerFn::new(ok))
                .get("/admin/runs/{id}/steps", HandlerFn::new(ok))
                .get("/admin/runs/{id}/artifacts", HandlerFn::new(ok))
                .post("/admin/runs/{id}/review", HandlerFn::new(ok))
                .post("/admin/runs/{id}/restart", HandlerFn::new(ok));
        }
        api
    }

    fn assemble_api(expose_docs: bool) -> Router {
        let (public_routes, protected_routes) = module_routers();
        let mut api = host_ops(expose_docs)
            .nest("", public_routes)
            .nest("", protected_routes);
        #[cfg(feature = "orders")]
        {
            api = api.merge(mount_resource_crud::<PermissionPolicy>(
                "/admin/orders",
                "orders",
            ));
        }
        #[cfg(feature = "crm")]
        {
            api = api
                .merge(mount_resource_crud::<PermissionPolicy>(
                    "/admin/customers",
                    "customers",
                ))
                .merge(mount_resource_crud::<PermissionPolicy>(
                    "/admin/contacts",
                    "contacts",
                ))
                .merge(mount_resource_crud::<PermissionPolicy>(
                    "/admin/opportunities",
                    "opportunities",
                ))
                .merge(mount_resource_crud::<PermissionPolicy>(
                    "/admin/activities",
                    "activities",
                ))
                .merge(mount_resource_crud::<PermissionPolicy>(
                    "/admin/products",
                    "products",
                ));
        }
        api
    }

    fn catalog(expose_docs: bool) -> OpenApiBuilder {
        let mut docs = with_product_schemas(
            OpenApiBuilder::new(OpenApiInfo::new("forge-admin", "0.1.0"))
                .with_bearer_auth()
                .with_error_envelope(),
        );
        docs = document_host_ops(docs, expose_docs);
        docs = document_system_routes(docs);
        docs = document_messaging_routes(docs);
        docs = document_integrations_routes(docs);
        docs = document_ai_policy_routes(docs);
        #[cfg(feature = "member")]
        {
            docs = document_member_routes(docs);
        }
        docs = document_task_routes(docs);
        docs = document_storage_routes(docs);
        let business: Vec<_> = collect_host_admin_resources()
            .into_iter()
            .filter(|spec| {
                matches!(
                    spec.owner_id.as_str(),
                    "forge.module.orders"
                        | "forge.module.crm"
                        | "forge.module.mall"
                        | "forge.module.distribution"
                        | "forge.module.affiliate"
                )
            })
            .collect();
        document_admin_specs_crud(docs, &business)
    }

    #[test]
    fn build_checked_matches_default_product_routes() {
        let api = assemble_api(true);
        catalog(true)
            .build_checked(&api)
            .expect("openapi must cover every assembled route");
    }

    #[test]
    fn build_checked_omits_docs_when_disabled() {
        let api = assemble_api(false);
        catalog(false)
            .build_checked(&api)
            .expect("openapi without /docs");
    }
}
