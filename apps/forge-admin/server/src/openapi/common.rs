//! Shared OpenAPI helpers (STANDARDS / ROADMAP S4).

use forge_admin_runtime::AdminResourceSpec;
use forge_contracts::admin::{FieldKind, FieldSpec};
use forge_web_axum::OperationDoc;
use serde_json::{json, Value};

pub(crate) fn field_json_schema(field: &FieldSpec) -> Value {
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

pub(crate) fn schema_name_for(spec: &AdminResourceSpec) -> String {
    format!("{}Record", pascal_case(&spec.id))
}

pub(crate) fn tag_for(spec: &AdminResourceSpec) -> &'static str {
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

pub(crate) fn pascal_case(resource: &str) -> String {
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

pub(crate) fn protected(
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

pub(crate) fn public_op(
    operation_id: impl Into<String>,
    summary: impl Into<String>,
    tag: impl Into<String>,
) -> OperationDoc {
    OperationDoc::new()
        .operation_id(operation_id)
        .summary(summary)
        .tag(tag)
}
