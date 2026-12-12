use forge_data::{DataError, DataResult, Row, Value};
use sqlx::postgres::{PgArguments, PgRow};
use sqlx::{Column, Postgres, Row as _, TypeInfo, ValueRef};
use time::format_description::well_known::Rfc3339;

pub fn bind_statement<'q>(
    sql: &'q str,
    parameters: &'q [Value],
) -> DataResult<sqlx::query::Query<'q, Postgres, PgArguments>> {
    // The SQL is constructed by the trusted query compiler; user values are
    // always bound, never interpolated. SQLx 0.9 requires this explicit audit.
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()));
    for p in parameters {
        query = match p {
            Value::Null => query.bind(Option::<String>::None),
            Value::Bool(b) => query.bind(*b),
            Value::I64(i) => query.bind(*i),
            Value::F64(f) => query.bind(*f),
            Value::String(s) => query.bind(s.as_str()),
            Value::Json(j) => query.bind(sqlx::types::Json(j)),
        };
    }
    Ok(query)
}

pub fn row_from_pg(row: &PgRow) -> DataResult<Row> {
    let mut out = Row::default();
    for col in row.columns() {
        let name = col.name().to_string();
        let raw = row
            .try_get_raw(col.ordinal())
            .map_err(|e| DataError::Decode(format!("column {name}: {e}")))?;
        if raw.is_null() {
            out.insert(name, Value::Null);
            continue;
        }
        let type_name = col.type_info().name();
        let value = match type_name {
            "BOOL" => Value::Bool(
                row.try_get::<bool, _>(col.ordinal())
                    .map_err(|e| DataError::Decode(e.to_string()))?,
            ),
            "INT2" => {
                let v: i16 = row
                    .try_get(col.ordinal())
                    .map_err(|e| DataError::Decode(e.to_string()))?;
                Value::I64(i64::from(v))
            }
            "INT4" => {
                let v: i32 = row
                    .try_get(col.ordinal())
                    .map_err(|e| DataError::Decode(e.to_string()))?;
                Value::I64(i64::from(v))
            }
            "INT8" | "OID" => Value::I64(
                row.try_get::<i64, _>(col.ordinal())
                    .map_err(|e| DataError::Decode(e.to_string()))?,
            ),
            "FLOAT4" => {
                let v: f32 = row
                    .try_get(col.ordinal())
                    .map_err(|e| DataError::Decode(e.to_string()))?;
                Value::F64(f64::from(v))
            }
            "FLOAT8" => Value::F64(
                row.try_get::<f64, _>(col.ordinal())
                    .map_err(|e| DataError::Decode(e.to_string()))?,
            ),
            "NUMERIC" => {
                // Prefer exact decimal text; fall back to f64 when feature unavailable paths fail.
                if let Ok(d) = row.try_get::<rust_decimal::Decimal, _>(col.ordinal()) {
                    Value::String(d.normalize().to_string())
                } else {
                    let v: f64 = row
                        .try_get(col.ordinal())
                        .map_err(|e| DataError::Decode(format!("{name}/NUMERIC: {e}")))?;
                    Value::F64(v)
                }
            }
            "JSON" | "JSONB" => {
                let v: serde_json::Value = row
                    .try_get(col.ordinal())
                    .map_err(|e| DataError::Decode(e.to_string()))?;
                Value::Json(v)
            }
            "UUID" => {
                let v: uuid::Uuid = row
                    .try_get(col.ordinal())
                    .map_err(|e| DataError::Decode(format!("{name}/UUID: {e}")))?;
                Value::String(v.to_string())
            }
            "TIMESTAMPTZ" => {
                let v: time::OffsetDateTime = row
                    .try_get(col.ordinal())
                    .map_err(|e| DataError::Decode(format!("{name}/TIMESTAMPTZ: {e}")))?;
                Value::String(
                    v.format(&Rfc3339)
                        .map_err(|e| DataError::Decode(format!("{name}/TIMESTAMPTZ: {e}")))?,
                )
            }
            "TIMESTAMP" => {
                let v: time::PrimitiveDateTime = row
                    .try_get(col.ordinal())
                    .map_err(|e| DataError::Decode(format!("{name}/TIMESTAMP: {e}")))?;
                Value::String(v.to_string())
            }
            "DATE" => {
                let v: time::Date = row
                    .try_get(col.ordinal())
                    .map_err(|e| DataError::Decode(format!("{name}/DATE: {e}")))?;
                Value::String(v.to_string())
            }
            "TEXT" | "VARCHAR" | "BPCHAR" | "NAME" | "CITEXT" => Value::String(
                row.try_get::<String, _>(col.ordinal())
                    .map_err(|e| DataError::Decode(format!("{name}/{type_name}: {e}")))?,
            ),
            _ => Value::String(
                row.try_get::<String, _>(col.ordinal())
                    .map_err(|e| DataError::Decode(format!("{name}/{type_name}: {e}")))?,
            ),
        };
        out.insert(name, value);
    }
    Ok(out)
}

pub fn map_sqlx(err: sqlx::Error) -> DataError {
    match &err {
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("23505") => DataError::UniqueViolation(err.to_string()),
            Some("23503") => DataError::ForeignKeyViolation(err.to_string()),
            Some("08000" | "08001" | "08003" | "08004" | "08006" | "57P01" | "57P02" | "57P03") => {
                DataError::Unavailable(err.to_string())
            }
            _ => DataError::Message(err.to_string()),
        },
        sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed => {
            DataError::Unavailable(err.to_string())
        }
        sqlx::Error::Io(_) | sqlx::Error::Tls(_) => DataError::Unavailable(err.to_string()),
        _ => DataError::Message(err.to_string()),
    }
}
