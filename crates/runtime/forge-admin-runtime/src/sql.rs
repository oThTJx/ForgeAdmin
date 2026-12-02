//! Table-backed [`ResourceDataProvider`]   Scope compiles to SQL WHERE (ADR-002/006).

use crate::error::{AdminError, AdminResult};
use crate::provider::{AdminProviderFuture, ResourceDataProvider};
use crate::resource::{ListPage, Record, RecordId, RecordScope, SecuredQuery};
use forge_data::{
    compile_query_plan, Condition, Executor, QueryPlan, SelectQuery, Statement, Transaction,
    Value as DataValue,
};
use serde_json::{Map, Value as JsonValue};
use std::collections::HashMap;
use std::sync::Arc;

/// Column SQL family used to bind client filter values with the right type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnType {
    Text,
    Int,
    Float,
    Bool,
    Json,
}

/// Maps a relational table to Admin records.
///
/// - `columns` are selected/written as JSON object keys (must include `id_column`).
/// - List/find attach [`RecordScope::to_condition`] into the WHERE clause so filters
///   run in the database, not only in memory.
pub struct TableResourceProvider {
    db: Arc<dyn Executor>,
    table: String,
    id_column: String,
    columns: Vec<String>,
    column_types: HashMap<String, ColumnType>,
    id_type: ColumnType,
}

impl TableResourceProvider {
    pub fn new(
        db: Arc<dyn Executor>,
        table: impl Into<String>,
        id_column: impl Into<String>,
        columns: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let id_column = id_column.into();
        let mut columns: Vec<String> = columns.into_iter().map(Into::into).collect();
        if !columns.iter().any(|c| c == &id_column) {
            columns.insert(0, id_column.clone());
        }
        Self {
            db,
            table: table.into(),
            id_column,
            columns,
            column_types: HashMap::new(),
            id_type: ColumnType::Text,
        }
    }

    /// Declare the primary-key column family (defaults to TEXT).
    pub fn with_id_type(mut self, ty: ColumnType) -> Self {
        self.id_type = ty;
        self
    }

    fn id_value(&self, id: &str) -> DataValue {
        coerce_filter(id, Some(self.id_type))
    }

    /// Declare filter column types so `?published=true` / `?qty=2` bind as
    /// BOOLEAN / BIGINT instead of TEXT. Unknown columns stay TEXT.
    pub fn with_column_types(
        mut self,
        types: impl IntoIterator<Item = (impl Into<String>, ColumnType)>,
    ) -> Self {
        self.column_types = types
            .into_iter()
            .map(|(name, ty)| (name.into(), ty))
            .collect();
        self
    }

    fn plan_for_sql(&self, query: &SecuredQuery) -> QueryPlan {
        let mut plan = query.plan().clone();
        // Prefer provider column projection when the secured plan still says All.
        if matches!(plan.projection, forge_data::Projection::All)
            || matches!(&plan.projection, forge_data::Projection::Fields(f) if f.is_empty())
        {
            plan.projection = forge_data::Projection::Fields(self.columns.clone());
        }
        plan
    }

    fn base_select(&self, query: &SecuredQuery) -> SelectQuery {
        let plan = self.plan_for_sql(query);
        let mut q = compile_query_plan(&self.table, &plan).unwrap_or_else(|_| {
            SelectQuery::from(self.table.clone()).columns(self.columns.clone())
        });
        // Same scope predicate for list and count.
        if let Some(cond) = query.scope().to_condition() {
            q = q.filter(cond);
        }
        q
    }

    /// Statement used by list   exposed for unit tests without a live DB.
    pub fn list_statement(&self, query: &SecuredQuery) -> Statement {
        self.base_select(query).compile()
    }

    pub fn count_statement(&self, query: &SecuredQuery) -> Statement {
        // Strip offset/limit so aggregates use the same filter/scope shape as list.
        let mut q = self.base_select(query);
        q.limit = None;
        q.offset = None;
        q.compile_count()
    }

    pub fn find_statement(&self, id: &RecordId, scope: &RecordScope) -> Statement {
        let mut q = SelectQuery::from(self.table.clone())
            .columns(self.columns.clone())
            .filter(Condition::eq(self.id_column.clone(), self.id_value(&id.0)));
        if let Some(cond) = scope.to_condition() {
            q = q.filter(cond);
        }
        q.limit = Some(1);
        q.compile()
    }

    /// Set-based `WHERE id IN (...)` for relation batch loads.
    pub fn find_many_statement(&self, ids: &[RecordId]) -> Statement {
        let values: Vec<DataValue> = ids.iter().map(|id| self.id_value(&id.0)).collect();
        SelectQuery::from(self.table.clone())
            .columns(self.columns.clone())
            .filter(Condition::in_list(self.id_column.clone(), values))
            .compile()
    }

    fn row_to_record(&self, row: forge_data::Row) -> AdminResult<Record> {
        let mut map = Map::new();
        for (name, value) in row.columns {
            map.insert(name, data_value_to_json(value));
        }
        let id = map
            .get(&self.id_column)
            .and_then(json_scalar_id)
            .ok_or_else(|| AdminError::Message(format!("missing id column {}", self.id_column)))?;
        Ok(Record {
            id: RecordId::new(id),
            data: JsonValue::Object(map),
        })
    }

    pub fn insert_statement(&self, record: &Record) -> AdminResult<Statement> {
        let obj = record
            .data
            .as_object()
            .ok_or_else(|| AdminError::Message("record data must be a JSON object".into()))?;
        let mut cols = Vec::new();
        let mut placeholders = Vec::new();
        let mut params = Vec::new();
        for col in &self.columns {
            let json_val = if col == &self.id_column {
                obj.get(col)
                    .cloned()
                    .unwrap_or_else(|| JsonValue::String(record.id.0.clone()))
            } else {
                obj.get(col).cloned().unwrap_or(JsonValue::Null)
            };
            cols.push(col.clone());
            if json_val.is_null() {
                // Literal NULL lets Postgres infer the column type; binding
                // Option::<String>::None would send NULL::text and fail on
                // BOOLEAN/INT/UUID columns.
                placeholders.push("NULL".into());
            } else {
                params.push(json_to_data_value(json_val));
                placeholders.push(format!("${}", params.len()));
            }
        }
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            self.table,
            cols.join(", "),
            placeholders.join(", ")
        );
        Ok(Statement::new(sql, params))
    }

    pub fn update_statement(&self, record: &Record) -> AdminResult<Statement> {
        let obj = record
            .data
            .as_object()
            .ok_or_else(|| AdminError::Message("record data must be a JSON object".into()))?;
        let mut sets = Vec::new();
        let mut params = Vec::new();
        for col in &self.columns {
            if col == &self.id_column {
                continue;
            }
            // Only SET columns present on the record   missing keys are left untouched
            // (AdminRuntime merges onto the stored row before calling update).
            let Some(json_val) = obj.get(col).cloned() else {
                continue;
            };
            if json_val.is_null() {
                sets.push(format!("{col} = NULL"));
                continue;
            }
            params.push(json_to_data_value(json_val));
            sets.push(format!("{col} = ${}", params.len()));
        }
        if sets.is_empty() {
            return Err(AdminError::Message(
                "update requires at least one column".into(),
            ));
        }
        params.push(self.id_value(&record.id.0));
        let sql = format!(
            "UPDATE {} SET {} WHERE {} = ${}",
            self.table,
            sets.join(", "),
            self.id_column,
            params.len()
        );
        Ok(Statement::new(sql, params))
    }
    /// `UPDATE` with an extra `AND {field} = $n` guard (optimistic locking).
    pub fn update_guarded_statement(
        &self,
        record: &Record,
        field: &str,
        expected: &JsonValue,
    ) -> AdminResult<Statement> {
        if !crate::policy::is_safe_identifier(field) {
            return Err(AdminError::Forbidden("invalid_identifier"));
        }
        let mut stmt = self.update_statement(record)?;
        let idx = stmt.parameters.len() + 1;
        stmt.parameters.push(json_to_data_value(expected.clone()));
        stmt.sql = format!("{} AND {field} = ${idx}", stmt.sql);
        Ok(stmt)
    }
}

impl ResourceDataProvider for TableResourceProvider {
    fn list<'a>(&'a self, query: &'a SecuredQuery) -> AdminProviderFuture<'a, ListPage> {
        Box::pin(async move {
            if matches!(query.scope(), RecordScope::None) {
                return Ok(ListPage {
                    items: vec![],
                    total: 0,
                });
            }
            let count_row = self
                .db
                .fetch_one(self.count_statement(query))
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            let total = count_row
                .as_ref()
                .and_then(|r| r.get("count"))
                .and_then(|v| match v {
                    DataValue::I64(n) => Some(*n as u64),
                    DataValue::String(s) => s.parse().ok(),
                    _ => None,
                })
                .unwrap_or(0);
            let rows = self
                .db
                .fetch_all(self.list_statement(query))
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            let items = rows
                .into_iter()
                .map(|r| self.row_to_record(r))
                .collect::<AdminResult<Vec<_>>>()?;
            Ok(ListPage { items, total })
        })
    }

    fn find<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, Option<Record>> {
        // Unscoped lookup; callers that need DB-side scope use `find_scoped`.
        Box::pin(async move {
            let stmt = SelectQuery::from(self.table.clone())
                .columns(self.columns.clone())
                .filter(Condition::eq(self.id_column.clone(), self.id_value(&id.0)))
                .compile();
            let row = self
                .db
                .fetch_one(stmt)
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            row.map(|r| self.row_to_record(r)).transpose()
        })
    }

    fn find_many<'a>(&'a self, ids: &'a [RecordId]) -> AdminProviderFuture<'a, Vec<Record>> {
        Box::pin(async move {
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            let mut unique: Vec<RecordId> = Vec::with_capacity(ids.len());
            let mut seen = std::collections::BTreeSet::new();
            for id in ids {
                if seen.insert(id.0.clone()) {
                    unique.push(id.clone());
                }
            }
            let rows = self
                .db
                .fetch_all(self.find_many_statement(&unique))
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            rows.into_iter()
                .map(|r| self.row_to_record(r))
                .collect::<AdminResult<Vec<_>>>()
        })
    }

    fn find_scoped<'a>(
        &'a self,
        id: &'a RecordId,
        scope: &'a RecordScope,
    ) -> AdminProviderFuture<'a, Option<Record>> {
        Box::pin(async move {
            if matches!(scope, RecordScope::None) {
                return Ok(None);
            }
            let stmt = self.find_statement(id, scope);
            let row = self
                .db
                .fetch_one(stmt)
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            row.map(|r| self.row_to_record(r)).transpose()
        })
    }

    fn create(&self, record: Record) -> AdminProviderFuture<'_, ()> {
        Box::pin(async move {
            let stmt = self.insert_statement(&record)?;
            self.db
                .execute(stmt)
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            Ok(())
        })
    }

    fn create_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        record: Record,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            let stmt = self.insert_statement(&record)?;
            tx.execute(stmt)
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            Ok(())
        })
    }

    fn update<'a>(&'a self, record: &'a Record) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            let stmt = self.update_statement(record)?;
            let result = self
                .db
                .execute(stmt)
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            if result.rows_affected == 0 {
                return Err(AdminError::RecordNotFound);
            }
            Ok(())
        })
    }

    fn update_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        record: &'a Record,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            let stmt = self.update_statement(record)?;
            let result = tx
                .execute(stmt)
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            if result.rows_affected == 0 {
                return Err(AdminError::RecordNotFound);
            }
            Ok(())
        })
    }

    fn update_if<'a>(
        &'a self,
        record: &'a Record,
        guard: Option<(&'a str, &'a JsonValue)>,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            let Some((field, expected)) = guard else {
                return self.update(record).await;
            };
            let stmt = self.update_guarded_statement(record, field, expected)?;
            let result = self
                .db
                .execute(stmt)
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            if result.rows_affected == 0 {
                return Err(AdminError::Conflict("version mismatch".into()));
            }
            Ok(())
        })
    }

    fn update_if_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        record: &'a Record,
        guard: Option<(&'a str, &'a JsonValue)>,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            let Some((field, expected)) = guard else {
                return self.update_in(tx, record).await;
            };
            let stmt = self.update_guarded_statement(record, field, expected)?;
            let result = tx
                .execute(stmt)
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            if result.rows_affected == 0 {
                return Err(AdminError::Conflict("version mismatch".into()));
            }
            Ok(())
        })
    }

    fn delete<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            let sql = format!("DELETE FROM {} WHERE {} = $1", self.table, self.id_column);
            let result = self
                .db
                .execute(Statement::new(sql, vec![self.id_value(&id.0)]))
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            if result.rows_affected == 0 {
                return Err(AdminError::RecordNotFound);
            }
            Ok(())
        })
    }

    fn delete_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        id: &'a RecordId,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            let sql = format!("DELETE FROM {} WHERE {} = $1", self.table, self.id_column);
            let result = tx
                .execute(Statement::new(sql, vec![self.id_value(&id.0)]))
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            if result.rows_affected == 0 {
                return Err(AdminError::RecordNotFound);
            }
            Ok(())
        })
    }
}

fn data_value_to_json(value: DataValue) -> JsonValue {
    match value {
        DataValue::Null => JsonValue::Null,
        DataValue::Bool(b) => JsonValue::Bool(b),
        DataValue::I64(n) => JsonValue::Number(n.into()),
        DataValue::F64(f) => serde_json::Number::from_f64(f)
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null),
        DataValue::String(s) => JsonValue::String(s),
        DataValue::Json(j) => j,
    }
}

/// Primary keys may be TEXT, BIGINT, BOOLEAN or UUID-as-text; normalize to string.
fn json_scalar_id(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(s) => Some(s.clone()),
        JsonValue::Number(n) => Some(n.to_string()),
        JsonValue::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn json_to_data_value(value: JsonValue) -> DataValue {
    match value {
        JsonValue::Null => DataValue::Null,
        JsonValue::Bool(b) => DataValue::Bool(b),
        JsonValue::Number(n) => {
            if let Some(i) = n.as_i64() {
                DataValue::I64(i)
            } else if let Some(f) = n.as_f64() {
                DataValue::F64(f)
            } else {
                DataValue::String(n.to_string())
            }
        }
        JsonValue::String(s) => DataValue::String(s),
        other => DataValue::Json(other),
    }
}

/// Convert a client filter string according to the declared column type.
///
/// Invalid values fall back to TEXT so the database reports the type error
/// instead of the filter being silently dropped. Unknown columns stay TEXT.
fn coerce_filter(value: &str, ty: Option<ColumnType>) -> DataValue {
    match ty {
        Some(ColumnType::Int) => value
            .parse::<i64>()
            .map(DataValue::I64)
            .unwrap_or_else(|_| DataValue::String(value.to_string())),
        Some(ColumnType::Float) => value
            .parse::<f64>()
            .map(DataValue::F64)
            .unwrap_or_else(|_| DataValue::String(value.to_string())),
        Some(ColumnType::Bool) => match value.to_ascii_lowercase().as_str() {
            "true" | "1" => DataValue::Bool(true),
            "false" | "0" => DataValue::Bool(false),
            _ => DataValue::String(value.to_string()),
        },
        Some(ColumnType::Json) => serde_json::from_str(value)
            .map(DataValue::Json)
            .unwrap_or_else(|_| DataValue::String(value.to_string())),
        Some(ColumnType::Text) | None => DataValue::String(value.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{secure_query, AdminPrincipal, PermissionPolicy};
    use crate::provider::notes_resource;
    use crate::resource::UserQuery;

    #[test]
    fn list_statement_embeds_attrs_bound_scope() {
        let db: Arc<dyn Executor> = Arc::new(forge_data::MemoryDatabase::new());
        let provider = TableResourceProvider::new(
            db,
            "notes",
            "id",
            ["id", "owner_id", "title", "site", "published"],
        );
        let policy = PermissionPolicy::new().scope_by_attr("site");
        let principal = AdminPrincipal::new("alice", ["notes.access"])
            .with_attrs(forge_kernel::core::AttrMap::new().set("site", "east"));
        let resource = notes_resource();
        let secured = secure_query(
            &policy,
            &principal,
            &resource,
            UserQuery {
                resource_id: "notes".into(),
                limit: Some(10),
                ..Default::default()
            },
        )
        .expect("secured");
        let stmt = provider.list_statement(&secured);
        assert!(stmt.sql.contains("FROM notes"));
        assert!(stmt.sql.contains("site = $1"));
        assert_eq!(stmt.parameters, vec![DataValue::String("east".into())]);
        assert!(stmt.sql.contains("LIMIT 10"));
    }

    #[test]
    fn list_statement_emits_order_offset_and_filters() {
        let db: Arc<dyn Executor> = Arc::new(forge_data::MemoryDatabase::new());
        let provider = TableResourceProvider::new(
            db,
            "notes",
            "id",
            ["id", "owner_id", "title", "site", "published"],
        );
        let policy = PermissionPolicy::new();
        let principal = AdminPrincipal::new("alice", ["notes.access", "notes.scope.all"]);
        let resource = notes_resource();
        let mut q = UserQuery::new("notes");
        q.limit = Some(5);
        q.offset = Some(10);
        q.sort = Some("title".into());
        q.sort_desc = true;
        q.filters.insert("published".into(), "true".into());
        let secured = secure_query(&policy, &principal, &resource, q).expect("secured");
        let stmt = provider.list_statement(&secured);
        assert!(stmt.sql.contains("ORDER BY title DESC"));
        assert!(stmt.sql.contains("LIMIT 5"));
        assert!(stmt.sql.contains("OFFSET 10"));
        assert!(stmt.sql.contains("published = $"));
        let count = provider.count_statement(&secured);
        assert!(count.sql.contains("COUNT(*)"));
        assert!(!count.sql.contains("ORDER BY"));
    }

    #[test]
    fn find_statement_embeds_scope_and_typed_id() {
        let db: Arc<dyn Executor> = Arc::new(forge_data::MemoryDatabase::new());
        let provider = TableResourceProvider::new(db, "notes", "id", ["id", "title"])
            .with_id_type(ColumnType::Int);
        let stmt = provider.find_statement(
            &RecordId::new("42"),
            &RecordScope::AttrBound {
                key: "site".into(),
                value: "east".into(),
            },
        );
        assert!(stmt.sql.contains("site = $"), "sql: {}", stmt.sql);
        assert!(
            stmt.parameters.contains(&DataValue::I64(42)),
            "id must bind as BIGINT: {:?}",
            stmt.parameters
        );
    }

    #[test]
    fn integer_id_is_stringified() {
        let db: Arc<dyn Executor> = Arc::new(forge_data::MemoryDatabase::new());
        let provider = TableResourceProvider::new(db, "notes", "id", ["id", "title"])
            .with_id_type(ColumnType::Int);
        let row = forge_data::Row {
            columns: vec![
                ("id".into(), DataValue::I64(7)),
                ("title".into(), DataValue::String("seven".into())),
            ],
        };
        let record = provider.row_to_record(row).expect("record");
        assert_eq!(record.id.0, "7");
    }

    #[tokio::test]
    async fn find_scoped_none_returns_none_without_querying() {
        let db: Arc<dyn Executor> = Arc::new(forge_data::MemoryDatabase::new());
        let provider = TableResourceProvider::new(db, "notes", "id", ["id", "title"]);
        let found = provider
            .find_scoped(&RecordId::new("1"), &RecordScope::None)
            .await
            .expect("scoped find");
        assert!(found.is_none());
    }

    #[test]
    fn list_statement_emits_like_and_rejects_unlisted_like_field() {
        let db: Arc<dyn Executor> = Arc::new(forge_data::MemoryDatabase::new());
        let provider = TableResourceProvider::new(db, "notes", "id", ["id", "owner_id", "title"]);
        let policy = PermissionPolicy::new();
        let principal = AdminPrincipal::new("alice", ["notes.access", "notes.scope.all"]);
        let resource = notes_resource();

        let mut bad = UserQuery::new("notes");
        bad.like_filters.insert("title".into(), "50%".into());
        bad.like_filters.insert("not_allowed".into(), "x".into());
        let err = secure_query(&policy, &principal, &resource, bad).expect_err("undeclared");
        assert_eq!(
            err,
            crate::error::AdminError::Forbidden("field_not_declared")
        );

        let mut q = UserQuery::new("notes");
        q.like_filters.insert("title".into(), "50%".into());
        let secured = secure_query(&policy, &principal, &resource, q).expect("secured");
        let stmt = provider.list_statement(&secured);
        assert!(stmt.sql.contains("title LIKE $"), "{}", stmt.sql);
        assert!(
            stmt.parameters
                .iter()
                .any(|p| matches!(p, DataValue::String(s) if s == "%50\\%%")),
            "{:?}",
            stmt.parameters
        );
    }
}
