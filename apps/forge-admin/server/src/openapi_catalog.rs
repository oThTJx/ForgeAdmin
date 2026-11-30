//! Deeper OpenAPI schemas + shared operation helpers (STANDARDS / ROADMAP S4).

use forge_web::{Method, OpenApiBuilder, OperationDoc};
use serde_json::json;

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
                    "expires_at": { "type": "integer", "nullable": true }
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
        .with_schema(
            "CrmCustomer",
            json!({
                "type": "object",
                "required": ["id", "name"],
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "industry": { "type": "string", "nullable": true },
                    "owner_id": { "type": "string", "nullable": true },
                    "dept_id": { "type": "string", "nullable": true },
                    "status": { "type": "string" },
                    "deleted": { "type": "boolean" },
                    "version": { "type": "integer" }
                }
            }),
        )
        .with_schema(
            "CrmContact",
            json!({
                "type": "object",
                "required": ["id", "customer_id", "name"],
                "properties": {
                    "id": { "type": "string" },
                    "customer_id": { "type": "string" },
                    "name": { "type": "string" },
                    "phone": { "type": "string", "nullable": true },
                    "email": { "type": "string", "nullable": true },
                    "deleted": { "type": "boolean" },
                    "version": { "type": "integer" }
                }
            }),
        )
        .with_schema(
            "CrmOpportunity",
            json!({
                "type": "object",
                "required": ["id", "customer_id", "title"],
                "properties": {
                    "id": { "type": "string" },
                    "customer_id": { "type": "string" },
                    "title": { "type": "string" },
                    "amount": { "type": "integer" },
                    "stage": { "type": "string" },
                    "owner_id": { "type": "string", "nullable": true },
                    "dept_id": { "type": "string", "nullable": true },
                    "deleted": { "type": "boolean" },
                    "version": { "type": "integer" }
                }
            }),
        )
        .with_schema(
            "CrmActivity",
            json!({
                "type": "object",
                "required": ["id", "subject"],
                "properties": {
                    "id": { "type": "string" },
                    "customer_id": { "type": "string", "nullable": true },
                    "opportunity_id": { "type": "string", "nullable": true },
                    "kind": { "type": "string" },
                    "subject": { "type": "string" },
                    "due_at": { "type": "string", "nullable": true },
                    "owner_id": { "type": "string", "nullable": true },
                    "deleted": { "type": "boolean" },
                    "version": { "type": "integer" }
                }
            }),
        )
        .with_schema(
            "CrmProduct",
            json!({
                "type": "object",
                "required": ["id", "sku", "name"],
                "properties": {
                    "id": { "type": "string" },
                    "sku": { "type": "string" },
                    "name": { "type": "string" },
                    "price": { "type": "integer" },
                    "unit": { "type": "string" },
                    "deleted": { "type": "boolean" },
                    "version": { "type": "integer" }
                }
            }),
        )
}

/// Document Refine-style CRUD under `/admin/{resource}` with shared envelopes.
pub fn document_resource_crud(
    mut builder: OpenApiBuilder,
    resource: &str,
    tag: &str,
    record_schema: &str,
) -> OpenApiBuilder {
    let base = format!("/admin/{resource}");
    let item = format!("/admin/{resource}/{{id}}");
    let list = OperationDoc::new()
        .summary(format!("List {resource}"))
        .tag(tag)
        .bearer_auth()
        .refine_list_query()
        .json_response("200", "ListEnvelope");
    let get = OperationDoc::new()
        .summary(format!("Get {resource}"))
        .tag(tag)
        .bearer_auth()
        .json_response("200", "RecordEnvelope");
    let create = OperationDoc::new()
        .summary(format!("Create {resource}"))
        .tag(tag)
        .bearer_auth()
        .json_request("RecordEnvelope")
        .json_response("200", "RecordEnvelope")
        .description(format!("Body `data` matches `{record_schema}` fields."));
    let patch = OperationDoc::new()
        .summary(format!("Patch {resource}"))
        .tag(tag)
        .bearer_auth()
        .json_request("RecordEnvelope")
        .json_response("200", "RecordEnvelope")
        .query_param("If-Match", "Optimistic lock version (also via header)");
    let delete = OperationDoc::new()
        .summary(format!("Delete {resource}"))
        .tag(tag)
        .bearer_auth()
        .json_response("200", "RecordEnvelope");

    builder = builder
        .operation(Method::GET, &base, list)
        .operation(Method::GET, &item, get)
        .operation(Method::POST, &base, create)
        .operation(Method::PATCH, &item, patch)
        .operation(Method::DELETE, &item, delete);

    // Soft-delete / Excel routes exist when the resource opts in.
    builder
        .operation(
            Method::GET,
            format!("{base}/recycle"),
            OperationDoc::new()
                .summary(format!("List deleted {resource}"))
                .tag(tag)
                .bearer_auth()
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            format!("{base}/export.xlsx"),
            OperationDoc::new()
                .summary(format!("Export {resource} XLSX"))
                .tag(tag)
                .bearer_auth(),
        )
        .operation(
            Method::POST,
            format!("{base}/import"),
            OperationDoc::new()
                .summary(format!("Import {resource} XLSX"))
                .tag(tag)
                .bearer_auth()
                .json_request("XlsxImportRequest")
                .json_response("200", "RecordEnvelope"),
        )
}
