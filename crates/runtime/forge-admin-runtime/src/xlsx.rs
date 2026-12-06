//! XLSX export/import for admin resources (generic over `AdminRuntime`).

use crate::error::{AdminError, AdminResult};
use crate::policy::{AdminPolicy, AdminPrincipal};
use crate::provider::AdminRuntime;
use crate::resource::{Record, RecordId, UserQuery};
use crate::validation::{export_fields, import_fields};
use calamine::{Data, Reader, Xlsx};
use forge_contracts::admin::{AdminResourceSpec, FieldKind};
use rust_xlsxwriter::Workbook;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

const EXPORT_LIMIT: u64 = 10_000;
const MAX_IMPORT_ROWS: usize = 5_000;

fn xlsx_err(e: impl std::fmt::Display) -> AdminError {
    AdminError::Message(format!("xlsx: {e}"))
}

/// All rows visible to the principal (respects resource access, scope, filters,
/// field projection) written as an `.xlsx` workbook with one header row.
pub async fn export_bytes<P: AdminPolicy>(
    admin: &AdminRuntime<P>,
    principal: &AdminPrincipal,
    mut query: UserQuery,
) -> AdminResult<Vec<u8>> {
    let fields = export_fields(admin.spec(&query.resource_id)?, principal);
    query.limit = Some(query.limit.unwrap_or(EXPORT_LIMIT).min(EXPORT_LIMIT));
    query.offset = None;
    let page = admin.list(principal, query).await?;

    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    for (c, field) in fields.iter().enumerate() {
        sheet.write_string(0, c as u16, field).map_err(xlsx_err)?;
    }
    for (r, record) in page.items.iter().enumerate() {
        for (c, field) in fields.iter().enumerate() {
            if let Some(value) = record.data.get(field) {
                write_cell(sheet, r as u32 + 1, c as u16, value)?;
            }
        }
    }
    workbook.save_to_buffer().map_err(xlsx_err)
}

fn write_cell(
    sheet: &mut rust_xlsxwriter::Worksheet,
    row: u32,
    col: u16,
    value: &Value,
) -> AdminResult<()> {
    match value {
        Value::Null => Ok(()),
        Value::Bool(b) => sheet
            .write_boolean(row, col, *b)
            .map(|_| ())
            .map_err(xlsx_err),
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0);
            sheet
                .write_number(row, col, f)
                .map(|_| ())
                .map_err(xlsx_err)
        }
        Value::String(s) => sheet
            .write_string(row, col, s)
            .map(|_| ())
            .map_err(xlsx_err),
        other => sheet
            .write_string(row, col, other.to_string())
            .map(|_| ())
            .map_err(xlsx_err),
    }
}

fn cell_to_string(cell: &Data) -> String {
    match cell {
        Data::String(s) => s.clone(),
        Data::Float(f) => f.to_string(),
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

fn cell_to_json(cell: &Data) -> Value {
    match cell {
        Data::Empty => Value::Null,
        Data::String(s) => json!(s),
        Data::Float(f) => json!(f),
        Data::Int(i) => json!(i),
        Data::Bool(b) => json!(b),
        Data::DateTimeIso(s) | Data::DurationIso(s) => json!(s),
        _ => Value::Null,
    }
}

/// Coerce spreadsheet cell JSON into the field's declared kind so Excel's
/// float-encoded integers/bools survive create validation.
fn coerce_import_value(kind: FieldKind, value: Value) -> Value {
    match kind {
        FieldKind::Int => match &value {
            Value::Number(n) => n
                .as_i64()
                .or_else(|| n.as_u64().map(|u| u as i64))
                .or_else(|| {
                    n.as_f64()
                        .filter(|f| f.is_finite() && f.fract() == 0.0)
                        .map(|f| f as i64)
                })
                .map(|i| json!(i))
                .unwrap_or(value),
            Value::String(s) => s.trim().parse::<i64>().map(|i| json!(i)).unwrap_or(value),
            _ => value,
        },
        FieldKind::Bool => match &value {
            Value::Bool(_) => value,
            Value::Number(n) => match n.as_i64().or_else(|| {
                n.as_f64()
                    .filter(|f| f.is_finite() && f.fract() == 0.0)
                    .map(|f| f as i64)
            }) {
                Some(0) => json!(false),
                Some(1) => json!(true),
                _ => value,
            },
            Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" => json!(true),
                "false" | "0" | "no" => json!(false),
                _ => value,
            },
            _ => value,
        },
        FieldKind::Float | FieldKind::Decimal => match &value {
            Value::String(s) => s
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|f| f.is_finite())
                .map(|f| json!(f))
                .unwrap_or(value),
            _ => value,
        },
        _ => value,
    }
}

fn field_kinds(spec: &AdminResourceSpec) -> HashMap<String, FieldKind> {
    spec.fields
        .iter()
        .map(|f| (f.key.clone(), f.kind))
        .collect()
}

/// Parse an `.xlsx` body: first row is the header (resource field names), each
/// following row is created through `admin.create` (per-row authz + audit).
/// Returns `(created, failures)`.
pub async fn import_rows<P: AdminPolicy>(
    admin: &AdminRuntime<P>,
    principal: &AdminPrincipal,
    resource_id: &str,
    bytes: &[u8],
) -> AdminResult<(usize, Vec<Value>)> {
    let spec = admin.spec(resource_id)?;
    let allowed: HashSet<String> = import_fields(spec, principal).into_iter().collect();
    let kinds = field_kinds(spec);
    let _ = admin.resource(resource_id)?;

    let mut workbook: Xlsx<_> =
        Xlsx::new(Cursor::new(bytes.to_vec())).map_err(|e| xlsx_err(e.to_string()))?;
    let range = workbook
        .worksheet_range_at(0)
        .ok_or_else(|| AdminError::Message("workbook has no sheets".into()))?
        .map_err(|e| xlsx_err(e.to_string()))?;

    let mut rows = range.rows();
    let header_row = rows
        .next()
        .ok_or_else(|| AdminError::Message("missing header row".into()))?;
    let headers: Vec<String> = header_row.iter().map(cell_to_string).collect();
    let declared: HashSet<String> = spec.fields.iter().map(|f| f.key.clone()).collect();
    for h in &headers {
        if h.is_empty() || h == "id" {
            continue;
        }
        if allowed.contains(h) {
            continue;
        }
        // Server-owned / read-only columns may appear on export; skip on re-import.
        if declared.contains(h) {
            continue;
        }
        return Err(AdminError::Message(format!("unknown column: {h}")));
    }

    let mut created = 0usize;
    let mut failed = Vec::new();
    for (idx, row) in rows.enumerate().take(MAX_IMPORT_ROWS) {
        let mut map = Map::new();
        for (h, cell) in headers.iter().zip(row.iter()) {
            if h.is_empty() || (h != "id" && !allowed.contains(h)) {
                continue;
            }
            let raw = cell_to_json(cell);
            if raw.is_null() {
                continue;
            }
            let value = match kinds.get(h) {
                Some(kind) => coerce_import_value(*kind, raw),
                None => raw,
            };
            map.insert(h.clone(), value);
        }
        if map.is_empty() {
            continue;
        }
        let id = map
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        map.insert("id".into(), json!(id));
        let record = Record {
            id: RecordId::new(id),
            data: Value::Object(map),
        };
        match admin.create(principal, resource_id, record).await {
            Ok(_) => created += 1,
            Err(e) => failed.push(json!({ "row": idx + 2, "error": e.to_string() })),
        }
    }
    Ok((created, failed))
}
