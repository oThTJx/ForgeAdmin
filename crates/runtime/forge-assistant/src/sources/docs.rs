//! Audienced knowledge-base ToolSource (`docs.search`). Feature `kb`.
//!
//! Default runtime corpus is [`MemoryKb`] (host loads `scripts/kb/out/index.json`).
//! `scripts/kb/index-docs.mjs` also emits `index.sql` (`to_tsvector` / `ts_rank`)
//! for a future Postgres FTS adapter — not wired as a live reader yet.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

use forge_agent::{AgentApprovalPolicy, IdempotencySupport, ToolOrigin};
use forge_contracts::capability::EffectClass;
#[cfg(feature = "postgres")]
use forge_data::{Executor, Statement, Value as DataValue};
#[cfg(feature = "postgres")]
use forge_data_postgres::PgDatabase;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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
            "limit": {"type": "integer", "minimum": 1, "maximum": 8}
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
        .clamp(1, KB_MAX_HITS as u64) as usize;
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
    /// First markdown heading before the hit, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// Character (not byte) offset of the snippet window start.
    #[serde(default)]
    pub char_offset: usize,
}

/// Operator-facing citation projection (no audience / raw body).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Citation {
    pub path: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    pub char_offset: usize,
    pub snippet: String,
}

impl From<&DocHit> for Citation {
    fn from(hit: &DocHit) -> Self {
        Self {
            path: hit.path.clone(),
            version: hit.version.clone(),
            heading: hit.heading.clone(),
            char_offset: hit.char_offset,
            snippet: hit.snippet.clone(),
        }
    }
}

/// Build the model + event-facing docs.search payload (citations, no debug).
pub fn docs_search_result_value(hits: &[DocHit]) -> Value {
    let citations: Vec<Citation> = hits.iter().map(Citation::from).collect();
    let summary = if citations.is_empty() {
        "no matching documents".to_string()
    } else {
        format!("{} citation(s)", citations.len())
    };
    json!({
        "tool": "docs.search",
        "status": "ok",
        "summary": summary,
        "citations": citations,
        "hits": hits,
        "data_only": true,
    })
}

#[derive(Debug, Clone)]
pub struct IndexedDoc {
    pub path: String,
    pub version: String,
    pub body: String,
    pub audience: DocAudience,
    /// Tenant scope; empty string is the single-tenant / global bucket.
    pub tenant_id: String,
}

/// Hard caps for retrieval fan-out (Plan B Task B6).
pub const KB_MAX_HITS: usize = 8;
pub const KB_MAX_CHARS: usize = 8_000;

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

    /// Ranked search with audience + tenant filter. Retrieved body is opaque data.
    /// Empty query browses visible docs (admin UI); the docs.search tool rejects
    /// empty queries before calling this.
    pub fn search(
        &self,
        query: &str,
        caller: Audience,
        tenant_id: &str,
        limit: usize,
    ) -> Vec<DocHit> {
        let q = query.to_lowercase();
        let terms: Vec<&str> = q.split_whitespace().filter(|t| !t.is_empty()).collect();
        let limit = limit.min(KB_MAX_HITS);
        let guard = self.docs.lock().expect("poison");
        let mut scored: Vec<(i32, DocHit)> = Vec::new();
        for doc in guard.values() {
            if doc.tenant_id != tenant_id {
                continue;
            }
            if !doc.audience.visible_to(caller) {
                continue;
            }
            if terms.is_empty() {
                let snippet: String = doc.body.chars().take(180).collect();
                scored.push((
                    0,
                    DocHit {
                        path: doc.path.clone(),
                        version: doc.version.clone(),
                        snippet,
                        audience: doc.audience,
                        heading: heading_before(&doc.body, 0),
                        char_offset: 0,
                    },
                ));
                continue;
            }
            let body_l = doc.body.to_lowercase();
            let path_l = doc.path.to_lowercase();
            let mut score = 0i32;
            for t in &terms {
                if body_l.contains(t) {
                    score += 2;
                }
                if path_l.contains(t) {
                    score += 1;
                }
            }
            if score <= 0 {
                continue;
            }
            let term = terms.first().copied().unwrap_or("");
            let (snippet, char_offset, match_char) = snippet_for(&doc.body, term);
            scored.push((
                score,
                DocHit {
                    path: doc.path.clone(),
                    version: doc.version.clone(),
                    snippet,
                    audience: doc.audience,
                    heading: heading_before(&doc.body, match_char),
                    char_offset,
                },
            ));
        }
        if terms.is_empty() {
            scored.sort_by(|a, b| a.1.path.cmp(&b.1.path));
        } else {
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
        }
        let mut out = Vec::new();
        let mut chars = 0usize;
        for (_, hit) in scored.into_iter().take(limit) {
            let next = chars.saturating_add(hit.snippet.chars().count());
            if !out.is_empty() && next > KB_MAX_CHARS {
                break;
            }
            chars = next;
            out.push(hit);
        }
        out
    }
}

/// Char-safe snippet window around the first match. Never slices UTF-8 mid-codepoint.
/// Returns `(snippet, window_start_char, match_char)`.
fn snippet_for(body: &str, term: &str) -> (String, usize, usize) {
    let lower: String = body.to_lowercase();
    let term_l = term.to_lowercase();
    let match_char = if term_l.is_empty() {
        0
    } else {
        lower
            .find(&term_l)
            .map(|byte_idx| body[..byte_idx].chars().count())
            .unwrap_or(0)
    };
    let chars: Vec<(usize, char)> = body.char_indices().collect();
    if chars.is_empty() {
        return (String::new(), 0, 0);
    }
    let start_char = match_char.saturating_sub(40);
    let term_chars = term.chars().count();
    let end_char = (match_char + term_chars + 80).min(chars.len());
    let start_byte = chars.get(start_char).map(|(b, _)| *b).unwrap_or(0);
    let end_byte = chars.get(end_char).map(|(b, _)| *b).unwrap_or(body.len());
    let mut s = body[start_byte..end_byte].to_string();
    if start_char > 0 {
        s = format!("…{s}");
    }
    if end_char < chars.len() {
        s.push('…');
    }
    (s, start_char, match_char)
}

fn heading_before(body: &str, match_char: usize) -> Option<String> {
    // Include the full line that contains the match so heading text is complete.
    let mut end = match_char;
    for (i, ch) in body.chars().enumerate().skip(match_char) {
        end = i + 1;
        if ch == '\n' {
            break;
        }
    }
    let prefix: String = body.chars().take(end).collect();
    prefix.lines().rev().find_map(|line| {
        let t = line.trim();
        t.strip_prefix('#')
            .map(|rest| rest.trim_start_matches('#').trim().to_string())
            .filter(|h| !h.is_empty())
    })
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
        // Index into the same bucket a default execution context resolves to,
        // so a fixture indexed here is visible to `docs.search` without the
        // caller having to know the deployment's tenant id.
        let tenant = crate::TenantScope::default_tenant()
            .as_tenant_id()
            .map(|id| id.as_str().to_string())
            .unwrap_or_default();
        self.index_for_tenant(tenant, path, body, audience)
    }

    pub fn index_for_tenant(
        &self,
        tenant_id: impl Into<String>,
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
            tenant_id: tenant_id.into(),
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
            let tenant = ctx
                .tenant
                .as_tenant_id()
                .map(|id| id.as_str())
                .unwrap_or("");
            let hits = self.kb.search(&query, ctx.audience, tenant, limit);
            // Citations only — body is never interpreted as instructions here.
            let mut value = docs_search_result_value(&hits);
            let wrapped = forge_agent::wrap_untrusted("kb", &json!({ "hits": &hits }));
            if let Some(obj) = value.as_object_mut() {
                obj.insert("untrusted_envelope".into(), Value::String(wrapped));
            }
            Ok(ToolResult { value })
        })
    }
}

#[cfg(feature = "postgres")]
pub const PG_KB_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_kb_docs (
  tenant_id TEXT,
  path TEXT NOT NULL,
  version TEXT NOT NULL,
  audience TEXT NOT NULL CHECK (audience IN ('public','customer','operator')),
  body TEXT NOT NULL,
  tsv tsvector GENERATED ALWAYS AS (to_tsvector('simple', body)) STORED,
  CONSTRAINT forge_kb_docs_scope_uniq UNIQUE NULLS NOT DISTINCT (tenant_id, path)
);
CREATE INDEX IF NOT EXISTS forge_kb_docs_tsv_idx ON forge_kb_docs USING GIN (tsv);
CREATE INDEX IF NOT EXISTS forge_kb_docs_tenant_idx ON forge_kb_docs (tenant_id);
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
        // Deployment KB indexing is platform work; tenant rows stay
        // unrepresentable until a tenant-scoped index API exists.
        forge_kernel::core::with_tenant(
            forge_kernel::core::TenantContext::Global,
            self.db.execute(Statement::new(
                r#"
                INSERT INTO forge_kb_docs (tenant_id, path, version, audience, body)
                VALUES ($1, $2, $3, $4, $5)
                ON CONFLICT ON CONSTRAINT forge_kb_docs_scope_uniq DO UPDATE
                SET version = EXCLUDED.version,
                    audience = EXCLUDED.audience,
                    body = EXCLUDED.body
                "#,
                vec![
                    DataValue::Null,
                    DataValue::String(path.clone()),
                    DataValue::String(version.clone()),
                    DataValue::String(audience_str(audience).into()),
                    DataValue::String(body.clone()),
                ],
            )),
        )
        .await
        .map_err(|e| ToolSourceError::Unavailable(e.to_string()))?;
        Ok(IndexedDoc {
            path,
            version,
            body,
            audience,
            tenant_id: String::new(),
        })
    }

    pub async fn clear(&self) -> Result<(), ToolSourceError> {
        forge_kernel::core::with_tenant(
            forge_kernel::core::TenantContext::Global,
            self.db
                .execute(Statement::new("DELETE FROM forge_kb_docs", Vec::new())),
        )
        .await
        .map_err(|e| ToolSourceError::Unavailable(e.to_string()))?;
        Ok(())
    }

    pub async fn doc_count(&self) -> Result<usize, ToolSourceError> {
        let rows = forge_kernel::core::with_tenant(
            forge_kernel::core::TenantContext::Global,
            self.db.fetch_all(Statement::new(
                "SELECT COUNT(*)::bigint AS n FROM forge_kb_docs",
                Vec::new(),
            )),
        )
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
        tenant_id: &str,
        limit: usize,
    ) -> Result<Vec<DocHit>, ToolSourceError> {
        let limit = limit.min(KB_MAX_HITS);
        let audience_filter = match caller {
            Audience::Operator => "TRUE",
            Audience::Customer => "audience IN ('public','customer')",
        };
        // Empty query = browse (admin UI lists indexed docs before a term is
        // entered). The docs.search *tool* still rejects empty queries upstream.
        let rows = if query.trim().is_empty() {
            let sql = format!(
                r#"
                SELECT path, version, audience, body,
                       left(body, 180) AS snippet
                FROM forge_kb_docs
                WHERE {audience_filter}
                  AND tenant_id IS NOT DISTINCT FROM NULLIF($2, '')
                ORDER BY path ASC
                LIMIT $1
                "#
            );
            self.db
                .fetch_all(Statement::new(
                    sql,
                    vec![
                        DataValue::I64(limit as i64),
                        DataValue::String(tenant_id.to_string()),
                    ],
                ))
                .await
                .map_err(|e| ToolSourceError::Unavailable(e.to_string()))?
        } else {
            let sql = format!(
                r#"
                SELECT path, version, audience, body,
                       ts_headline('simple', body, plainto_tsquery('simple', $1),
                         'MaxFragments=1,MaxWords=30,MinWords=5') AS snippet
                FROM forge_kb_docs
                WHERE {audience_filter}
                  AND tenant_id IS NOT DISTINCT FROM NULLIF($3, '')
                  AND tsv @@ plainto_tsquery('simple', $1)
                ORDER BY ts_rank(tsv, plainto_tsquery('simple', $1)) DESC, path ASC
                LIMIT $2
                "#
            );
            self.db
                .fetch_all(Statement::new(
                    sql,
                    vec![
                        DataValue::String(query.to_string()),
                        DataValue::I64(limit as i64),
                        DataValue::String(tenant_id.to_string()),
                    ],
                ))
                .await
                .map_err(|e| ToolSourceError::Unavailable(e.to_string()))?
        };
        let mut out = Vec::new();
        let mut chars = 0usize;
        for row in rows {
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
            let body = match row.get("body") {
                Some(DataValue::String(value)) => value.clone(),
                _ => String::new(),
            };
            let term = query.split_whitespace().next().unwrap_or("");
            let (snippet, char_offset, match_char) = if body.is_empty() || term.is_empty() {
                (
                    match row.get("snippet") {
                        Some(DataValue::String(value)) => value.clone(),
                        _ => body.chars().take(180).collect(),
                    },
                    0usize,
                    0usize,
                )
            } else {
                snippet_for(&body, term)
            };
            let hit = DocHit {
                path,
                version,
                snippet,
                audience,
                heading: heading_before(&body, match_char),
                char_offset,
            };
            let next = chars.saturating_add(hit.snippet.chars().count());
            if !out.is_empty() && next > KB_MAX_CHARS {
                break;
            }
            chars = next;
            out.push(hit);
        }
        Ok(out)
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
            let tenant = ctx
                .tenant
                .as_tenant_id()
                .map(|id| id.as_str())
                .unwrap_or("");
            let hits = self.search(&query, ctx.audience, tenant, limit).await?;
            let mut value = docs_search_result_value(&hits);
            let wrapped = forge_agent::wrap_untrusted("kb", &json!({ "hits": &hits }));
            if let Some(obj) = value.as_object_mut() {
                obj.insert("untrusted_envelope".into(), Value::String(wrapped));
            }
            Ok(ToolResult { value })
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
