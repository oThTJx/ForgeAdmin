use crate::error::{DataError, DataResult};
use crate::executor::{ExecutionResult, Executor, Transaction};
use crate::value::{Row, Statement, Value};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// In-memory store for contract tests (not a SQL engine).
///
/// Statement conventions:
/// - `INSERT` + params `[String key, Json object]`
/// - `GET` / `SELECT` + params `[String key]`
/// - `DELETE` + params `[String key]`
///
/// Transactions capture a generation at `begin`. Concurrent commits that race
/// the generation fail instead of silently replacing the whole map.
#[derive(Clone, Default)]
pub struct MemoryDatabase {
    inner: Arc<Mutex<HashMap<String, Row>>>,
    generation: Arc<AtomicU64>,
}

impl MemoryDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&self) -> MemoryTransaction {
        let snap = self.inner.lock().expect("poison").clone();
        MemoryTransaction {
            db: self.clone(),
            staging: Mutex::new(snap),
            open: Mutex::new(true),
            begin_generation: self.generation.load(Ordering::SeqCst),
        }
    }
}

fn apply(map: &mut HashMap<String, Row>, statement: Statement) -> DataResult<ExecutionResult> {
    let sql = statement.sql.trim();
    if sql.starts_with("INSERT") {
        let key = match statement.parameters.first() {
            Some(Value::String(s)) => s.clone(),
            _ => return Err(DataError::Message("INSERT requires string key".into())),
        };
        let mut row = Row::default();
        row.insert("id", Value::String(key.clone()));
        if let Some(Value::Json(json)) = statement.parameters.get(1) {
            if let Some(obj) = json.as_object() {
                for (k, v) in obj {
                    row.insert(k.clone(), json_to_value(v));
                }
            }
        }
        map.insert(key, row);
        return Ok(ExecutionResult { rows_affected: 1 });
    }
    if sql.starts_with("DELETE") {
        let key = match statement.parameters.first() {
            Some(Value::String(s)) => s.clone(),
            _ => return Err(DataError::Message("DELETE requires string key".into())),
        };
        let removed = map.remove(&key).is_some();
        return Ok(ExecutionResult {
            rows_affected: u64::from(removed),
        });
    }
    Err(DataError::Message(format!("unsupported statement: {sql}")))
}

fn json_to_value(v: &serde_json::Value) -> Value {
    match v {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::I64(i)
            } else {
                Value::F64(n.as_f64().unwrap_or(0.0))
            }
        }
        serde_json::Value::String(s) => Value::String(s.clone()),
        other => Value::Json(other.clone()),
    }
}

fn fetch(map: &HashMap<String, Row>, statement: Statement) -> DataResult<Option<Row>> {
    let sql = statement.sql.trim();
    if sql.starts_with("GET") || sql.starts_with("SELECT") {
        let key = match statement.parameters.first() {
            Some(Value::String(s)) => s.clone(),
            _ => {
                return Err(DataError::Message(
                    "GET/SELECT requires string key param".into(),
                ))
            }
        };
        return Ok(map.get(&key).cloned());
    }
    Err(DataError::Message(format!("unsupported fetch: {sql}")))
}

impl Executor for MemoryDatabase {
    fn execute<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<ExecutionResult>> + Send + 'a>> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            apply(&mut guard, statement)
        })
    }

    fn fetch_one<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Option<Row>>> + Send + 'a>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            fetch(&guard, statement)
        })
    }

    fn fetch_all<'a>(
        &'a self,
        _statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            Ok(guard.values().cloned().collect())
        })
    }
}

pub struct MemoryTransaction {
    db: MemoryDatabase,
    staging: Mutex<HashMap<String, Row>>,
    open: Mutex<bool>,
    begin_generation: u64,
}

impl Drop for MemoryTransaction {
    fn drop(&mut self) {
        // Discard staged writes if the caller forgot commit/rollback (incl. panic).
        if let Ok(mut open) = self.open.lock() {
            *open = false;
        }
    }
}

impl Executor for MemoryTransaction {
    fn execute<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<ExecutionResult>> + Send + 'a>> {
        Box::pin(async move {
            if !*self.open.lock().expect("poison") {
                return Err(DataError::Transaction("closed".into()));
            }
            let mut guard = self.staging.lock().expect("poison");
            apply(&mut guard, statement)
        })
    }

    fn fetch_one<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Option<Row>>> + Send + 'a>> {
        Box::pin(async move {
            if !*self.open.lock().expect("poison") {
                return Err(DataError::Transaction("closed".into()));
            }
            let guard = self.staging.lock().expect("poison");
            fetch(&guard, statement)
        })
    }

    fn fetch_all<'a>(
        &'a self,
        _statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>> {
        Box::pin(async move {
            let guard = self.staging.lock().expect("poison");
            Ok(guard.values().cloned().collect())
        })
    }
}

impl Transaction for MemoryTransaction {
    fn commit<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            let mut open = self.open.lock().expect("poison");
            if !*open {
                return Err(DataError::Transaction("closed".into()));
            }
            let mut map = self.db.inner.lock().expect("poison");
            let current = self.db.generation.load(Ordering::SeqCst);
            if current != self.begin_generation {
                return Err(DataError::Transaction(
                    "concurrent commit: memory transaction generation conflict".into(),
                ));
            }
            let staging = self.staging.lock().expect("poison").clone();
            *map = staging;
            self.db.generation.fetch_add(1, Ordering::SeqCst);
            *open = false;
            Ok(())
        })
    }

    fn rollback<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            *self.open.lock().expect("poison") = false;
            Ok(())
        })
    }
}
