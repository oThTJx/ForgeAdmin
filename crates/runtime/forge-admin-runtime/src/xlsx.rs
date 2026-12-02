//! XLSX export/import for admin resources (generic over `AdminRuntime`).

use crate::error::{AdminError, AdminResult};
use crate::policy::{AdminPolicy, AdminPrincipal};
use crate::provider::AdminRuntime;
use crate::resource::{Record, RecordId, UserQuery};
use crate::validation::{export_fields, import_fields};
use calamine::{Data, Reader, Xlsx};
use rust_xlsxwriter::Workbook;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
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
    let fields = match admin.spec(&query.resource_id) {
        Ok(spec) => export_fields(spec, principal),
        Err(_) => admin.resource(&query.resource_id)?.fields.clone(),
    };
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

/// Parse an `.xlsx` body: first row is the header (resource field names), each
/// following row is created through `admin.create` (per-row authz + audit).
/// Returns `(created, failures)`.
pub async fn import_rows<P: AdminPolicy>(
    admin: &AdminRuntime<P>,
    principal: &AdminPrincipal,
    resource_id: &str,
    bytes: &[u8],
) -> AdminResult<(usize, Vec<Value>)> {
    let allowed: HashSet<String> = match admin.spec(resource_id) {
        Ok(spec) => import_fields(spec, principal).into_iter().collect(),
        Err(_) => admin
            .resource(resource_id)?
            .fields
            .iter()
            .cloned()
            .collect(),
    };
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
    for h in &headers {
        if h.is_empty() || h == "id" {
            continue;
        }
        if !allowed.contains(h) {
            return Err(AdminError::Message(format!("unknown column: {h}")));
        }
    }

    let mut created = 0usize;
    let mut failed = Vec::new();
    for (idx, row) in rows.enumerate().take(MAX_IMPORT_ROWS) {
        let mut map = Map::new();
        for (h, cell) in headers.iter().zip(row.iter()) {
            if h.is_empty() {
                continue;
            }
            let value = cell_to_json(cell);
            if !value.is_null() {
                map.insert(h.clone(), value);
            }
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
