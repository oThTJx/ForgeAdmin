//! Spec-driven field / view / filter enforcement for AdminResourceSpec.

use crate::error::{AdminError, AdminResult};
use crate::policy::AdminPrincipal;
use crate::resource::Record;
use forge_contracts::admin::{AdminResourceSpec, FieldSpec, FieldVisibility, ViewKind};
use forge_data::FilterExpr;
use serde_json::{Map, Value};

fn field_map(spec: &AdminResourceSpec) -> std::collections::BTreeMap<&str, &FieldSpec> {
    spec.field_map()
}

fn visibility(field: &FieldSpec, view: ViewKind) -> FieldVisibility {
    match view {
        ViewKind::List => field.list,
        ViewKind::Create | ViewKind::Edit => field.form,
        ViewKind::Detail => field.detail,
        ViewKind::Export => {
            if field.exportable && field.list != FieldVisibility::Hidden {
                FieldVisibility::ReadOnly
            } else {
                FieldVisibility::Hidden
            }
        }
        ViewKind::Import => {
            if field.importable && field.form != FieldVisibility::Hidden {
                field.form
            } else {
                FieldVisibility::Hidden
            }
        }
    }
}

fn can_read_field(principal: &AdminPrincipal, field: &FieldSpec) -> bool {
    match &field.read_permission {
        Some(code) => principal.has_permission(code),
        None => true,
    }
}

fn can_write_field(principal: &AdminPrincipal, field: &FieldSpec) -> bool {
    match &field.write_permission {
        Some(code) => principal.has_permission(code),
        None => match &field.read_permission {
            Some(code) => principal.has_permission(code),
            None => true,
        },
    }
}

fn reject_unknown(spec: &AdminResourceSpec, key: &str) -> AdminResult<()> {
    if key == "id" || key == spec.identity.primary_key {
        return Ok(());
    }
    if field_map(spec).contains_key(key) {
        Ok(())
    } else {
        Err(AdminError::Forbidden("field_not_declared"))
    }
}

/// Validate a create payload: unknown and read-only / hidden form fields are rejected.
pub fn validate_create(
    spec: &AdminResourceSpec,
    principal: &AdminPrincipal,
    data: &Value,
) -> AdminResult<Value> {
    let Some(obj) = data.as_object() else {
        return Err(AdminError::BadRequest(
            "record data must be a JSON object".into(),
        ));
    };
    let fields = field_map(spec);
    let mut out = Map::new();
    for (key, value) in obj {
        reject_unknown(spec, key)?;
        if key == "id" || key.as_str() == spec.identity.primary_key {
            out.insert(key.clone(), value.clone());
            continue;
        }
        let field = fields.get(key.as_str()).expect("checked");
        match visibility(field, ViewKind::Create) {
            FieldVisibility::Hidden | FieldVisibility::ReadOnly => {
                return Err(AdminError::Forbidden("field_not_writable"));
            }
            FieldVisibility::ReadWrite => {
                if !can_write_field(principal, field) {
                    return Err(AdminError::Forbidden("field_denied"));
                }
                out.insert(key.clone(), value.clone());
            }
        }
    }
    Ok(Value::Object(out))
}

/// Validate an update/patch: unknown keys fail; read-only fails if supplied;
/// hidden keys are ignored so the caller can merge onto `before`.
pub fn validate_update(
    spec: &AdminResourceSpec,
    principal: &AdminPrincipal,
    before: &Value,
    patch: &Value,
) -> AdminResult<Value> {
    let patch = patch.get("data").unwrap_or(patch);
    let Some(obj) = patch.as_object() else {
        return Err(AdminError::BadRequest("patch must be a JSON object".into()));
    };
    let fields = field_map(spec);
    let mut merged = before.as_object().cloned().unwrap_or_default();
    for (key, value) in obj {
        reject_unknown(spec, key)?;
        if key == "id" || key.as_str() == spec.identity.primary_key {
            continue;
        }
        let field = fields.get(key.as_str()).expect("checked");
        match visibility(field, ViewKind::Edit) {
            FieldVisibility::Hidden => {
                // Client cannot touch hidden fields; preserve server value.
                continue;
            }
            FieldVisibility::ReadOnly => {
                return Err(AdminError::Forbidden("field_not_writable"));
            }
            FieldVisibility::ReadWrite => {
                if !can_write_field(principal, field) {
                    return Err(AdminError::Forbidden("field_denied"));
                }
                merged.insert(key.clone(), value.clone());
            }
        }
    }
    Ok(Value::Object(merged))
}

/// Project a record for a view: drop Hidden / unauthorized fields.
pub fn project_for_view(
    spec: &AdminResourceSpec,
    principal: &AdminPrincipal,
    record: Record,
    view: ViewKind,
) -> Record {
    let Some(obj) = record.data.as_object() else {
        return record;
    };
    let fields = field_map(spec);
    let mut out = Map::new();
    for (key, value) in obj {
        if key == "id" || key.as_str() == spec.identity.primary_key {
            out.insert(key.clone(), value.clone());
            continue;
        }
        let Some(field) = fields.get(key.as_str()) else {
            continue;
        };
        if visibility(field, view) == FieldVisibility::Hidden {
            continue;
        }
        if !can_read_field(principal, field) {
            continue;
        }
        out.insert(key.clone(), value.clone());
    }
    Record {
        id: record.id,
        data: Value::Object(out),
    }
}

fn walk_filter_fields(
    expr: &FilterExpr,
    visit: &mut dyn FnMut(&str) -> AdminResult<()>,
) -> AdminResult<()> {
    match expr {
        FilterExpr::Compare { field, .. } | FilterExpr::CompareMany { field, .. } => visit(field),
        FilterExpr::And(parts) | FilterExpr::Or(parts) => {
            for part in parts {
                walk_filter_fields(part, visit)?;
            }
            Ok(())
        }
        FilterExpr::Not(inner) => walk_filter_fields(inner, visit),
    }
}

/// Reject filters that target undeclared, hidden, or non-filterable fields.
pub fn validate_filter(
    spec: &AdminResourceSpec,
    principal: &AdminPrincipal,
    expr: FilterExpr,
) -> AdminResult<FilterExpr> {
    let fields = field_map(spec);
    walk_filter_fields(&expr, &mut |name| {
        let Some(field) = fields.get(name) else {
            return Err(AdminError::Forbidden("field_not_declared"));
        };
        if !field.filterable || field.list == FieldVisibility::Hidden {
            return Err(AdminError::Forbidden("field_not_filterable"));
        }
        if !can_read_field(principal, field) {
            return Err(AdminError::Forbidden("field_denied"));
        }
        Ok(())
    })?;
    Ok(expr)
}

/// Columns allowed in a list export (excludes hidden / form-only / non-exportable).
pub fn export_fields(spec: &AdminResourceSpec, principal: &AdminPrincipal) -> Vec<String> {
    spec.fields
        .iter()
        .filter(|f| {
            visibility(f, ViewKind::Export) != FieldVisibility::Hidden
                && can_read_field(principal, f)
        })
        .map(|f| f.key.clone())
        .collect()
}

/// Columns allowed on import (excludes hidden / non-importable).
pub fn import_fields(spec: &AdminResourceSpec, principal: &AdminPrincipal) -> Vec<String> {
    spec.fields
        .iter()
        .filter(|f| {
            visibility(f, ViewKind::Import) != FieldVisibility::Hidden
                && can_write_field(principal, f)
        })
        .map(|f| f.key.clone())
        .collect()
}

/// Reject sort on hidden / non-sortable fields.
pub fn validate_sort_field(
    spec: &AdminResourceSpec,
    principal: &AdminPrincipal,
    field: &str,
) -> AdminResult<()> {
    let Some(f) = field_map(spec).get(field).copied() else {
        return Err(AdminError::Forbidden("field_not_declared"));
    };
    if !f.sortable || f.list == FieldVisibility::Hidden {
        return Err(AdminError::Forbidden("field_not_sortable"));
    }
    if !can_read_field(principal, f) {
        return Err(AdminError::Forbidden("field_denied"));
    }
    Ok(())
}

/// Reject search on fields that are not searchable / are hidden.
pub fn validate_search_field(
    spec: &AdminResourceSpec,
    principal: &AdminPrincipal,
    field: &str,
) -> AdminResult<()> {
    let Some(f) = field_map(spec).get(field).copied() else {
        return Err(AdminError::Forbidden("field_not_declared"));
    };
    if !f.searchable || f.list == FieldVisibility::Hidden {
        return Err(AdminError::Forbidden("field_not_searchable"));
    }
    if !can_read_field(principal, f) {
        return Err(AdminError::Forbidden("field_denied"));
    }
    Ok(())
}
