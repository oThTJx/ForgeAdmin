use forge_data::{DataError, DataResult, Row, Value};
use sqlx::postgres::{PgArguments, PgRow};
use sqlx::{Column, Postgres, Row as _, TypeInfo, ValueRef};

pub fn bind_statement<'q>(
    sql: &'q str,
    parameters: &'q [Value],
) -> DataResult<sqlx::query::Query<'q, Postgres, PgArguments>> {
    let mut query = sqlx::query(sql);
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
            "INT2" | "INT4" | "INT8" => Value::I64(
                row.try_get::<i64, _>(col.ordinal())
                    .map_err(|e| DataError::Decode(e.to_string()))?,
            ),
            "FLOAT4" | "FLOAT8" | "NUMERIC" => Value::F64(
                row.try_get::<f64, _>(col.ordinal())
                    .map_err(|e| DataError::Decode(e.to_string()))?,
            ),
            "JSON" | "JSONB" => {
                let v: serde_json::Value = row
                    .try_get(col.ordinal())
                    .map_err(|e| DataError::Decode(e.to_string()))?;
                Value::Json(v)
            }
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
    DataError::Message(err.to_string())
}
