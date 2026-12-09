//! Audienced knowledge-base ToolSource (`docs.search`). Feature `kb`.
//!
//! Default runtime corpus is [`MemoryKb`] (host loads `scripts/kb/out/index.json`).
//! `scripts/kb/index-docs.mjs` also emits `index.sql` (`to_tsvector` / `ts_rank`)
//! for a future Postgres FTS adapter — not wired as a live reader yet.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

#[cfg(feature = "postgres")]
use forge_data::{Executor, Statement, Value as DataValue};
#[cfg(feature = "postgres")]
use forge_data_postgres::PgDatabase;
use forge_agent::{AgentApprovalPolicy, IdempotencySupport, ToolOrigin};
use forge_contracts::capability::EffectClass;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::profile::{AssistantProfile, Audience};
use crate::tool_source::{
    builtin_tool_schema, AssistantAuthority, AssistantTool, ToolCall, ToolExecutionContext,
    ToolResult, ToolSource, ToolSourceError,
};

/// Strict local schema for `docs.search` — no audience argument for the model.
pub fn docs_search_parameters() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {
            "query": {"type": "string", "minLength": 1, "maxLength": 2000},
            "limit": {"type": "integer", "minimum": 1, "maximum": 20}
        },
        "required": ["query"],
        "additionalProperties": false
    })
}

fn docs_search_tool() -> AssistantTool {
    let schema = builtin_tool_schema(
        "docs.search",
        "Search the trusted knowledge base",
        docs_search_parameters(),
        "docs.search",
        EffectClass::ReadOnly,
        AgentApprovalPolicy::None,
        IdempotencySupport::Unsupported,
        ToolOrigin::BuiltIn {
            name: "docs.search".into(),
        },
    );
    AssistantTool {
        schema,
        source_key: "docs".into(),
        permission: "docs.search".into(),
        effect: EffectClass::ReadOnly,
        idempotency: IdempotencySupport::Unsupported,
    }
}

fn parse_docs_args(call: &ToolCall) -> Result<(String, usize), ToolSourceError> {
    if call.arguments.get("audience").is_some() {
        return Err(ToolSourceError::Invalid(
            "docs.search does not accept audience argument".into(),
        ));
    }
    let query = call
        .arguments
        .get("query")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if query.is_empty() || query.len() > 2000 {
        return Err(ToolSourceError::Invalid(
            "docs.search query must be 1..=2000 chars".into(),
        ));
    }
    let limit = call
        .arguments
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(5)
        .clamp(1, 20) as usize;
    Ok((query, limit))
}

/// Document ACL tag from front matter (`operator | customer | public`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocAudience {
    Operator,
    Customer,
    Public,
}

impl DocAudience {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "operator" => Some(Self::Operator),
            "customer" => Some(Self::Customer),
            "public" => Some(Self::Public),
            _ => None,
        }
    }

    fn visible_to(self, caller: Audience) -> bool {
        matches!(
            (self, caller),
            (DocAudience::Public, _)
                | (
                    DocAudience::Customer,
                    Audience::Customer | Audience::Operator
                )
                | (DocAudience::Operator, Audience::Operator)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocHit {
    pub path: String,
    /// Content hash; stale versions are excluded from the corpus.
    pub version: String,
    pub snippet: String,
    pub audience: DocAudience,
}

#[derive(Debug, Clone)]
pub struct IndexedDoc {
    pub path: String,
    pub version: String,
    pub body: String,
    pub audience: DocAudience,
}

/// Content-addressed hash used as the document version.
pub fn content_version(body: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(body.as_bytes());
    hex::encode(hasher.finalize())
}

/// In-memory KB corpus (fixture + default for feature `kb` without a live pool).
#[derive(Debug, Default)]
pub struct MemoryKb {
    /// path -> current document only (re-index replaces prior version).
    docs: Mutex<HashMap<String, IndexedDoc>>,
}

impl MemoryKb {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&self, doc: IndexedDoc) {
        self.docs
            .lock()
            .expect("poison")
            .insert(doc.path.clone(), doc);
    }

    pub fn get(&self, path: &str) -> Option<IndexedDoc> {
        self.docs.lock().expect("poison").get(path).cloned()
    }

    pub fn len(&self) -> usize {
        self.docs.lock().expect("poison").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Ranked search with audience filter. Retrieved body is opaque data.
    pub fn search(&self, query: &str, caller: Audience, limit: usize) -> Vec<DocHit> {
        let q = query.to_ascii_lowercase();
        let terms: Vec<&str> = q.split_whitespace().filter(|t| !t.is_empty()).collect();
        let guard = self.docs.lock().expect("poison");
        let mut scored: Vec<(i32, DocHit)> = Vec::new();
        for doc in guard.values() {
            if !doc.audience.visible_to(caller) {
                continue;
            }
            let body_l = doc.body.to_ascii_lowercase();
            let path_l = doc.path.to_ascii_lowercase();
            let mut score = 0i32;
            for t in &terms {
                if body_l.contains(t) {
                    score += 2;
                }
                if path_l.contains(t) {
                    score += 1;
                }
            }
            if terms.is_empty() {
                score = 1;
            }
            if score <= 0 {
                continue;
            }
            let snippet = snippet_for(&doc.body, terms.first().copied().unwrap_or(""));
            scored.push((
                score,
                DocHit {
                    path: doc.path.clone(),
                    version: doc.version.clone(),
                    snippet,
                    audience: doc.audience,
                },
            ));
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
        scored.into_iter().take(limit).map(|(_, h)| h).collect()
    }
}

fn snippet_for(body: &str, term: &str) -> String {
    let lower = body.to_ascii_lowercase();
    let idx = if term.is_empty() {
        0
    } else {
        lower.find(&term.to_ascii_lowercase()).unwrap_or(0)
    };
    let start = idx.saturating_sub(40);
    let end = (idx + term.len() + 80).min(body.len());
    let mut s = body[start..end].to_string();
    if start > 0 {
        s = format!("…{s}");
    }
    if end < body.len() {
        s.push('…');
    }
    s
}

/// ToolSource exposing `docs.search` with mandatory citations.
pub struct DocsToolSource {
    pub kb: MemoryKb,
}

impl DocsToolSource {
    pub fn new(kb: MemoryKb) -> Self {
        Self { kb }
    }

    pub fn index(
        &self,
        path: impl Into<String>,
        body: impl Into<String>,
        audience: DocAudience,
    ) -> IndexedDoc {
        let body = body.into();
        let doc = IndexedDoc {
            path: path.into(),
            version: content_version(&body),
            body,
            audience,
        };
        self.kb.upsert(doc.clone());
        doc
    }

    /// Load documents from an indexer `index.json` (honors configured path).
    pub fn load_index_file(&self, index_path: &std::path::Path) -> Result<usize, String> {
        let docs = parse_index_file(index_path)?;
        for (path, body, audience) in docs {
            self.index(path, body, audience);
        }
        Ok(self.kb.len())
    }

    pub fn clear(&self) {
        self.kb.docs.lock().expect("poison").clear();
    }
}

/// One document row from `scripts/kb/out/index.json`.
#[derive(Debug, Clone, Deserialize)]
struct IndexFileDoc {
    path: String,
    body: String,
    #[serde(default)]
    audience: Option<String>,
}

#[derive(Debug, Deserialize)]
struct IndexFile {
    #[serde(default)]
    documents: Vec<IndexFileDoc>,
}

/// Parse an indexer JSON file into `(path, body, audience)` triples.
pub fn parse_index_file(
    index_path: &std::path::Path,
) -> Result<Vec<(String, String, DocAudience)>, String> {
    let raw = std::fs::read_to_string(index_path)
        .map_err(|e| format!("kb index {}: {e}", index_path.display()))?;
    let file: IndexFile = serde_json::from_str(&raw).map_err(|e| format!("kb index json: {e}"))?;
    let mut out = Vec::with_capacity(file.documents.len());
    for entry in file.documents {
        if entry.path.is_empty() || entry.body.is_empty() {
            continue;
        }
        let audience = entry
            .audience
            .as_deref()
            .and_then(DocAudience::parse)
            .unwrap_or(DocAudience::Public);
        out.push((entry.path, entry.body, audience));
    }
    Ok(out)
}

impl ToolSource for DocsToolSource {
    fn source_key(&self) -> &'static str {
        "docs"
    }

    fn project(
        &self,
        _profile: &AssistantProfile,
        _authority: &AssistantAuthority,
    ) -> Result<Vec<AssistantTool>, ToolSourceError> {
        Ok(vec![docs_search_tool()])
    }

    fn invoke<'a>(
        &'a self,
        ctx: ToolExecutionContext,
        call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>> {
        Box::pin(async move {
            if call.name != "docs.search" {
                return Err(ToolSourceError::Invalid(format!(
                    "unknown tool {}",
                    call.name
                )));
            }
            let (query, limit) = parse_docs_args(&call)?;
            let hits = self.kb.search(&query, ctx.audience, limit);
            // Citations only — body is never interpreted as instructions here.
            Ok(ToolResult {
                value: json!({
                    "hits": hits,
                    "data_only": true,
                }),
            })
        })
    }
}

#[cfg(feature = "postgres")]
pub const PG_KB_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_kb_docs (
  path TEXT PRIMARY KEY,
  version TEXT NOT NULL,
  audience TEXT NOT NULL CHECK (audience IN ('public','customer','operator')),
  body TEXT NOT NULL,
  tsv tsvector GENERATED ALWAYS AS (to_tsvector('english', body)) STORED
);
CREATE INDEX IF NOT EXISTS forge_kb_docs_tsv_idx ON forge_kb_docs USING GIN (tsv)
"#;

#[cfg(feature = "postgres")]
#[derive(Clone)]
pub struct PgDocsToolSource {
    db: PgDatabase,
}

#[cfg(feature = "postgres")]
impl PgDocsToolSource {
    pub fn new(db: &PgDatabase) -> Self {
        Self { db: db.clone() }
    }

    pub async fn ensure_schema(&self) -> Result<(), ToolSourceError> {
        for statement in PG_KB_SCHEMA_SQL
            .split(';')
            .map(str::trim)
            .filter(|sql| !sql.is_empty())
        {
            self.db
                .execute(Statement::new(statement, Vec::new()))
                .await
                .map_err(|e| ToolSourceError::Unavailable(e.to_string()))?;
        }
        Ok(())
    }

    pub async fn index(
        &self,
        path: impl Into<String>,
        body: impl Into<String>,
        audience: DocAudience,
    ) -> Result<IndexedDoc, ToolSourceError> {
        let path = path.into();
        let body = body.into();
        let version = content_version(&body);
        self.db
            .execute(Statement::new(
                r#"
                INSERT INTO forge_kb_docs (path, version, audience, body)
                VALUES ($1, $2, $3, $4)
                ON CONFLICT (path) DO UPDATE
                SET version = EXCLUDED.version,
                    audience = EXCLUDED.audience,
                    body = EXCLUDED.body
                "#,
                vec![
                    DataValue::String(path.clone()),
                    DataValue::String(version.clone()),
                    DataValue::String(audience_str(audience).into()),
                    DataValue::String(body.clone()),
                ],
            ))
            .await
            .map_err(|e| ToolSourceError::Unavailable(e.to_string()))?;
        Ok(IndexedDoc {
            path,
            version,
            body,
            audience,
        })
    }

    pub async fn clear(&self) -> Result<(), ToolSourceError> {
        self.db
            .execute(Statement::new("DELETE FROM forge_kb_docs", Vec::new()))
            .await
            .map_err(|e| ToolSourceError::Unavailable(e.to_string()))?;
        Ok(())
    }

    pub async fn doc_count(&self) -> Result<usize, ToolSourceError> {
        let rows = self
            .db
            .fetch_all(Statement::new(
                "SELECT COUNT(*)::bigint AS n FROM forge_kb_docs",
                Vec::new(),
            ))
            .await
            .map_err(|e| ToolSourceError::Unavailable(e.to_string()))?;
        let n = rows
            .first()
            .and_then(|row| row.get("n"))
            .and_then(|v| match v {
                DataValue::I64(n) => Some(*n as usize),
                _ => None,
            })
            .unwrap_or(0);
        Ok(n)
    }

    /// Re-index from a configured `index.json` path.
    pub async fn load_index_file(&self, index_path: &std::path::Path) -> Result<usize, String> {
        let docs = parse_index_file(index_path)?;
        for (path, body, audience) in docs {
            self.index(path, body, audience)
                .await
                .map_err(|e| e.to_string())?;
        }
        self.doc_count().await.map_err(|e| e.to_string())
    }

    pub async fn search(
        &self,
        query: &str,
        caller: Audience,
        limit: usize,
    ) -> Result<Vec<DocHit>, ToolSourceError> {
        let audience_filter = match caller {
            Audience::Operator => "TRUE",
            Audience::Customer => "audience IN ('public','customer')",
        };
        let sql = format!(
            r#"
            SELECT path, version, audience,
                   ts_headline('english', body, plainto_tsquery('english', $1),
                     'MaxFragments=1,MaxWords=30,MinWords=5') AS snippet
            FROM forge_kb_docs
            WHERE {audience_filter}
              AND ($1 = '' OR tsv @@ plainto_tsquery('english', $1))
            ORDER BY ts_rank(tsv, plainto_tsquery('english', $1)) DESC, path ASC
            LIMIT $2
            "#
        );
        let rows = self
            .db
            .fetch_all(Statement::new(
                sql,
                vec![
                    DataValue::String(query.to_string()),
                    DataValue::I64(limit as i64),
                ],
            ))
            .await
            .map_err(|e| ToolSourceError::Unavailable(e.to_string()))?;
        rows.into_iter()
            .map(|row| {
                let path = match row.get("path") {
                    Some(DataValue::String(value)) => value.clone(),
                    _ => return Err(ToolSourceError::Internal("missing path".into())),
                };
                let version = match row.get("version") {
                    Some(DataValue::String(value)) => value.clone(),
                    _ => return Err(ToolSourceError::Internal("missing version".into())),
                };
                let audience = row
                    .get("audience")
                    .and_then(|value| match value {
                        DataValue::String(raw) => DocAudience::parse(raw),
                        _ => None,
                    })
                    .ok_or_else(|| ToolSourceError::Internal("invalid audience".into()))?;
                let snippet = match row.get("snippet") {
                    Some(DataValue::String(value)) => value.clone(),
                    _ => String::new(),
                };
                Ok(DocHit {
                    path,
                    version,
                    snippet,
                    audience,
                })
            })
            .collect()
    }
}

#[cfg(feature = "postgres")]
impl ToolSource for PgDocsToolSource {
    fn source_key(&self) -> &'static str {
        "docs"
    }

    fn project(
        &self,
        _profile: &AssistantProfile,
        _authority: &AssistantAuthority,
    ) -> Result<Vec<AssistantTool>, ToolSourceError> {
        Ok(vec![docs_search_tool()])
    }

    fn invoke<'a>(
        &'a self,
        ctx: ToolExecutionContext,
        call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>> {
        Box::pin(async move {
            if call.name != "docs.search" {
                return Err(ToolSourceError::Invalid(format!(
                    "unknown tool {}",
                    call.name
                )));
            }
            let (query, limit) = parse_docs_args(&call)?;
            let hits = self.search(&query, ctx.audience, limit).await?;
            Ok(ToolResult {
                value: json!({ "hits": hits, "data_only": true }),
            })
        })
    }
}

#[cfg(feature = "postgres")]
fn audience_str(audience: DocAudience) -> &'static str {
    match audience {
        DocAudience::Operator => "operator",
        DocAudience::Customer => "customer",
        DocAudience::Public => "public",
    }
}
