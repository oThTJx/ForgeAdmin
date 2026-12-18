//! Product schemas and AdminResource CRUD OpenAPI docs.

use forge_admin_runtime::AdminResourceSpec;
use forge_web_axum::OpenApiBuilder;
use http::Method;
use serde_json::json;

use super::common::{pascal_case, protected, record_schema_from_spec, schema_name_for, tag_for};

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
                    "scope": { "type": "string", "enum": ["control", "tenant_base", "product"] },
                    "identity_domain": { "type": "string", "enum": ["deployment", "tenant"] },
                    "product_id": { "type": "string", "nullable": true },
                    "tenant_id": { "type": "string", "nullable": true },
                    "must_change_password": { "type": "boolean" },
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
                    "menu_type": { "type": "string", "enum": ["dir", "menu", "link"] },
                    "path": { "type": "string", "nullable": true },
                    "component_key": { "type": "string", "nullable": true },
                    "permission": { "type": "string", "nullable": true },
                    "icon": { "type": "string", "nullable": true },
                    "redirect": { "type": "string", "nullable": true },
                    "active_path": { "type": "string", "nullable": true },
                    "link_url": { "type": "string", "nullable": true },
                    "iframe": { "type": "boolean" },
                    "enabled": { "type": "boolean" },
                    "visible": { "type": "boolean" },
                    "keep_alive": { "type": "boolean" },
                    "fixed_tab": { "type": "boolean" },
                    "hide_tab": { "type": "boolean" },
                    "always_show": { "type": "boolean" },
                    "badge_dot": { "type": "boolean" },
                    "badge_text": { "type": "string", "nullable": true },
                    "query_params": { "type": "object", "additionalProperties": { "type": "string" } },
                    "description": { "type": "string", "nullable": true },
                    "sort": { "type": "integer" },
                    "owner_id": { "type": "string", "nullable": true },
                    "surface": { "type": "string", "enum": ["control", "base", "capability"] },
                    "children": { "type": "array", "items": { "$ref": "#/components/schemas/MenuNode" } }
                }
            }),
        )
        .with_schema(
            "MenuWrite",
            json!({
                "type": "object",
                "required": ["title", "menu_type", "surface"],
                "properties": {
                    "parent_id": { "type": "string", "nullable": true },
                    "title": { "type": "string" },
                    "title_i18n": { "type": "object", "additionalProperties": { "type": "string" } },
                    "menu_type": { "type": "string", "enum": ["dir", "menu", "link"] },
                    "surface": { "type": "string", "enum": ["control", "base", "capability"] },
                    "path": { "type": "string", "nullable": true },
                    "component_key": { "type": "string", "nullable": true },
                    "permission": { "type": "string", "nullable": true },
                    "icon": { "type": "string", "nullable": true },
                    "redirect": { "type": "string", "nullable": true },
                    "active_path": { "type": "string", "nullable": true },
                    "link_url": { "type": "string", "nullable": true },
                    "iframe": { "type": "boolean" },
                    "enabled": { "type": "boolean" },
                    "visible": { "type": "boolean" },
                    "keep_alive": { "type": "boolean" },
                    "fixed_tab": { "type": "boolean" },
                    "hide_tab": { "type": "boolean" },
                    "always_show": { "type": "boolean" },
                    "badge_dot": { "type": "boolean" },
                    "badge_text": { "type": "string", "nullable": true },
                    "query_params": { "type": "object", "additionalProperties": { "type": "string" } },
                    "description": { "type": "string", "nullable": true },
                    "sort": { "type": "integer" }
                }
            }),
        )
        .with_schema(
            "MenuReorderRequest",
            json!({
                "type": "object",
                "required": ["ordered_ids"],
                "properties": {
                    "parent_id": { "type": "string", "nullable": true },
                    "ordered_ids": { "type": "array", "items": { "type": "string" } }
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
                    "expected_size": { "type": "integer", "minimum": 1 },
                    "expected_sha256": { "type": "string", "nullable": true }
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
pub fn collect_host_admin_resources() -> Vec<AdminResourceSpec> {
    use forge_assembly::{ContributedModule, ModuleContributions};
    use forge_data::{Executor, MemoryDatabase};
    use forge_module_storage::StorageModule;
    use forge_module_system::SystemModule;
    use forge_module_task::TaskModule;
    use std::sync::Arc;

    let db: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
    let mut contributions = ModuleContributions::default();
    let mut merge = |next: ModuleContributions| {
        contributions
            .merge(next)
            .expect("unique module contributions")
    };
    merge(SystemModule.contribute().expect("system contributions"));
    merge(TaskModule.contribute().expect("task contributions"));
    merge(StorageModule.contribute().expect("storage contributions"));
    merge(
        forge_module_messaging::MessagingModule::from_parts(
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
        )
        .contribute()
        .expect("messaging contributions"),
    );
    #[cfg(feature = "crm")]
    {
        merge(
            forge_module_crm::CrmModule::new(db.clone())
                .contribute()
                .expect("crm contributions"),
        );
    }
    #[cfg(feature = "module-distribution")]
    {
        let audit: forge_admin_runtime::SharedAudit =
            Arc::new(forge_admin_runtime::MemoryAuditLog::new());
        let network = forge_module_distribution::api::SharedMemberDistribution(Arc::new(
            forge_module_distribution::MemoryMemberDistribution::new(),
        ));
        merge(
            forge_module_distribution::DistributionModule::new(network, audit, false, false, None)
                .contribute()
                .expect("distribution contributions"),
        );
    }
    #[cfg(feature = "module-mall")]
    {
        let audit: forge_admin_runtime::SharedAudit =
            Arc::new(forge_admin_runtime::MemoryAuditLog::new());
        merge(
            forge_module_mall::MallModule::new(
                forge_module_mall::MemoryCommerceStore::shared(),
                forge_module_mall::MallMode::Single,
                "default".into(),
                audit,
                false,
                false,
                None,
                None,
            )
            .contribute()
            .expect("mall contributions"),
        );
    }
    #[cfg(feature = "module-cms")]
    {
        merge(ModuleContributions {
            resources: forge_admin_runtime::AdminResourceContribution::from_resources(vec![
                forge_module_cms::CmsModule::resource_definition(),
            ]),
            ..ModuleContributions::default()
        });
    }
    #[cfg(feature = "module-ai")]
    {
        // Resource specs only — full AiModule::contribute needs HTTP state.
        merge(ModuleContributions {
            resources: forge_admin_runtime::AdminResourceContribution::from_resources(
                forge_module_ai::resource_definitions(),
            ),
            ..ModuleContributions::default()
        });
    }
    contributions.validate().expect("valid contributions");
    contributions.resources.resources
}

/// UI slots contributed by linked Modules (empty for base strip).
pub fn collect_host_ui_slots() -> Vec<forge_admin_runtime::UiSlotSpec> {
    #[allow(unused_mut)]
    let mut slots = Vec::new();
    slots
}

/// Document resource CRUD + component schemas from Admin specs (no hard-coded business ids).
pub fn document_admin_specs_crud(
    mut builder: OpenApiBuilder,
    specs: &[AdminResourceSpec],
) -> OpenApiBuilder {
    for spec in specs {
        let schema_name = schema_name_for(spec);
        builder = builder.with_schema(&schema_name, record_schema_from_spec(spec));
        builder = document_resource_crud(
            builder,
            &spec.admin_route_prefix(),
            &spec.id,
            tag_for(spec),
            &schema_name,
            spec,
        );
    }
    builder
}

/// AdminResourceSpec CRUD pages use the runtime template "/admin/{resource}" and
/// concrete resource paths when exported by the host.
/// (`mount_resource_crud` + relations + actions).
pub fn document_resource_crud(
    builder: OpenApiBuilder,
    base: &str,
    resource: &str,
    tag: &str,
    record_schema: &str,
    spec: &AdminResourceSpec,
) -> OpenApiBuilder {
    let item = format!("{base}/{{id}}");
    let relation_collection = format!("{base}/{{id}}/{{relation}}");
    let relation_item = format!("{base}/{{id}}/{{relation}}/{{related_id}}");
    let pascal = pascal_case(resource);
    let action_permission = |name: &str| {
        spec.actions
            .iter()
            .find(|action| action.name == name)
            .and_then(|action| action.permission.clone())
    };
    let access = spec.permissions.access.clone();
    let create_perm = action_permission("create")
        .or_else(|| spec.permissions.create.clone())
        .unwrap_or_else(|| format!("{resource}.create"));
    let update_perm = action_permission("update")
        .or_else(|| spec.permissions.update.clone())
        .unwrap_or_else(|| format!("{resource}.update"));
    let delete_perm = action_permission("delete")
        .or_else(|| spec.permissions.delete.clone())
        .unwrap_or_else(|| format!("{resource}.delete"));

    builder
        .operation(
            Method::GET,
            base,
            protected(
                format!("list{pascal}"),
                format!("List {resource}"),
                tag,
                &access,
            )
            .list_query()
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
            base,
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
            .list_query()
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
