//! Read-only MCP meta-tool projection from [`AdminSchemaArtifact`] (0.2).
//!
//! Exactly four frozen tool names — no per-resource tools, no Capability ids.

use std::collections::BTreeMap;

use crate::resource::{UserQuery, MAX_LIST_PAGE_SIZE};
use crate::schema_export::AdminSchemaArtifact;
use crate::AdminError;
use forge_contracts::admin::{AdminResourceSpec, FieldKind, FieldSpec};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Frozen MCP tool names for the 0.2 AdminResourceSpec projection.
pub const MCP_ADMIN_TOOL_NAMES: [&str; 4] = [
    "admin.list_resources",
    "admin.describe_resource",
    "admin.query_records",
    "admin.get_record",
];

/// Accepted arguments for `admin.query_records` (single source of truth for
/// `tools/list` schema and the handler).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpListQueryArgs {
    pub resource: String,
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub page: Option<u64>,
    #[serde(default)]
    pub page_size: Option<u64>,
    #[serde(default)]
    pub filters: BTreeMap<String, String>,
    #[serde(default)]
    pub sort: Option<Vec<McpSortArg>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpSortArg {
    pub field: String,
    #[serde(default)]
    pub dir: Option<String>,
}

impl McpListQueryArgs {
    pub fn parse(value: &Value) -> Result<Self, AdminError> {
        serde_json::from_value(value.clone())
            .map_err(|e| AdminError::BadRequest(format!("invalid query args: {e}")))
    }

    pub fn into_user_query(self) -> UserQuery {
        let page = self.page.unwrap_or(1);
        let page_size = self.page_size.unwrap_or(20);
        let mut query = UserQuery::new(self.resource).with_page(page, page_size);
        query.search = self
            .q
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        query.filters = self.filters;
        if let Some(sorts) = self.sort {
            if let Some(first) = sorts.into_iter().next() {
                query.sort = Some(first.field);
                query.sort_desc = first
                    .dir
                    .as_deref()
                    .is_some_and(|d| d.eq_ignore_ascii_case("desc"));
            }
        }
        query
    }
}

/// One MCP tool descriptor projected from the Admin schema.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct McpToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    /// Always `true` in 0.2 (read-only meta tools).
    pub read_only: bool,
}

/// Project exactly four frozen read-only MCP meta tools from the Admin schema.
///
/// Schemas for `admin.query_records` / `admin.get_record` enumerate resource ids
/// and expose filter/field keys from each [`AdminResourceSpec`].
pub fn mcp_admin_tools(schema: &AdminSchemaArtifact) -> Vec<McpToolSpec> {
    let resource_ids: Vec<String> = schema.resources.iter().map(|r| r.id.clone()).collect();
    let resource_enum = Value::Array(
        resource_ids
            .iter()
            .map(|id| Value::String(id.clone()))
            .collect(),
    );

    let list = McpToolSpec {
        name: MCP_ADMIN_TOOL_NAMES[0].into(),
        description:
            "List Admin resources available in the current schema (id, permissions, field keys)."
                .into(),
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {},
        }),
        read_only: true,
    };

    let describe = McpToolSpec {
        name: MCP_ADMIN_TOOL_NAMES[1].into(),
        description: "Describe one Admin resource: fields, filters, permissions, and views.".into(),
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["resource"],
            "properties": {
                "resource": {
                    "type": "string",
                    "enum": resource_enum.clone(),
                    "description": "Admin resource id",
                }
            },
        }),
        read_only: true,
    };

    let filterable = collect_filter_keys(schema);
    let sortable = collect_sortable_keys(schema);

    let query = McpToolSpec {
        name: MCP_ADMIN_TOOL_NAMES[2].into(),
        description: "Query records for a named Admin resource (read-only). Filters and sort keys must exist on that resource.".into(),
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["resource"],
            "properties": {
                "resource": {
                    "type": "string",
                    "enum": resource_enum.clone(),
                    "description": "Admin resource id",
                },
                "filters": {
                    "type": "object",
                    "description": "Field filters; keys must be filterable on the resource",
                    "additionalProperties": true,
                    "properties": filterable,
                },
                "sort": {
                    "type": "array",
                    "description": "Sort keys; must be sortable on the resource",
                    "items": {
                        "type": "object",
                        "required": ["field"],
                        "properties": {
                            "field": { "type": "string", "enum": sortable },
                            "dir": { "type": "string", "enum": ["asc", "desc"] }
                        }
                    }
                },
                "page": { "type": "integer", "minimum": 1 },
                "page_size": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_LIST_PAGE_SIZE,
                },
                "q": {
                    "type": "string",
                    "description": "Full-text / search query when the resource supports it"
                },
            },
        }),
        read_only: true,
    };

    let get = McpToolSpec {
        name: MCP_ADMIN_TOOL_NAMES[3].into(),
        description: "Fetch one record by id for a named Admin resource (read-only).".into(),
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["resource", "id"],
            "properties": {
                "resource": {
                    "type": "string",
                    "enum": resource_enum,
                    "description": "Admin resource id",
                },
                "id": {
                    "type": "string",
                    "description": "Record identity value",
                },
            },
        }),
        read_only: true,
    };

    vec![list, describe, query, get]
}

fn collect_filter_keys(schema: &AdminSchemaArtifact) -> Value {
    let mut props = serde_json::Map::new();
    for resource in &schema.resources {
        for key in resource_filter_keys(resource) {
            props
                .entry(key.clone())
                .or_insert_with(|| field_schema_for_key(resource, &key));
        }
    }
    Value::Object(props)
}

fn collect_sortable_keys(schema: &AdminSchemaArtifact) -> Value {
    let mut keys = Vec::new();
    for resource in &schema.resources {
        for field in &resource.fields {
            if field.sortable && !keys.iter().any(|k: &String| k == &field.key) {
                keys.push(field.key.clone());
            }
        }
    }
    Value::Array(keys.into_iter().map(Value::String).collect())
}

fn resource_filter_keys(resource: &AdminResourceSpec) -> Vec<String> {
    let mut keys: Vec<String> = resource.filters.iter().map(|f| f.key.clone()).collect();
    for field in &resource.fields {
        if field.filterable && !keys.iter().any(|k| k == &field.key) {
            keys.push(field.key.clone());
        }
    }
    keys
}

fn field_schema_for_key(resource: &AdminResourceSpec, key: &str) -> Value {
    if let Some(field) = resource.fields.iter().find(|f| f.key == key) {
        return json_schema_for_field(field);
    }
    json!({ "type": ["string", "number", "boolean", "null"] })
}

fn json_schema_for_field(field: &FieldSpec) -> Value {
    let ty = match field.kind {
        FieldKind::Text
        | FieldKind::Uuid
        | FieldKind::Date
        | FieldKind::Timestamp
        | FieldKind::Enum => "string",
        FieldKind::Int => "integer",
        FieldKind::Float | FieldKind::Decimal => "number",
        FieldKind::Bool => "boolean",
        FieldKind::Json => "object",
    };
    let mut schema = json!({ "type": ty });
    if !field.validation.enum_values.is_empty() {
        schema["enum"] = Value::Array(
            field
                .validation
                .enum_values
                .iter()
                .map(|v| Value::String(v.clone()))
                .collect(),
        );
    }
    if field.nullable {
        schema["type"] = json!([ty, "null"]);
    }
    schema
}
