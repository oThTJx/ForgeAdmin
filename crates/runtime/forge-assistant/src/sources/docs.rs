//! Audienced knowledge-base ToolSource (`docs.search`). Feature `kb`.
//!
//! Default runtime corpus is [`MemoryKb`] (host loads `scripts/kb/out/index.json`).
//! `scripts/kb/index-docs.mjs` also emits `index.sql` (`to_tsvector` / `ts_rank`)
//! for a future Postgres FTS adapter — not wired as a live reader yet.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

use forge_agent::ToolDefinition;
use forge_kernel::core::ModuleContext;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::profile::{AssistantProfile, Audience};
use crate::tool_source::{ToolCall, ToolResult, ToolSource, ToolSourceError};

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
        match (self, caller) {
            (DocAudience::Public, _) => true,
            (DocAudience::Customer, Audience::Customer | Audience::Operator) => true,
            (DocAudience::Operator, Audience::Operator) => true,
            _ => false,
        }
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
}

impl ToolSource for DocsToolSource {
    fn tools(&self, _profile: &AssistantProfile) -> Vec<ToolDefinition> {
        vec![ToolDefinition::new("docs.search", "docs.search")]
    }

    fn is_mutating(&self, _tool_name: &str) -> bool {
        false
    }

    fn invoke<'a>(
        &'a self,
        _ctx: ModuleContext,
        call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>> {
        Box::pin(async move {
            if call.name != "docs.search" {
                return Err(ToolSourceError::Invalid(format!(
                    "unknown tool {}",
                    call.name
                )));
            }
            let query = call
                .arguments
                .get("query")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let audience = call
                .arguments
                .get("audience")
                .and_then(|v| v.as_str())
                .and_then(|s| match s {
                    "operator" => Some(Audience::Operator),
                    "customer" => Some(Audience::Customer),
                    _ => None,
                })
                .ok_or_else(|| ToolSourceError::Invalid("audience required".into()))?;
            let limit = call
                .arguments
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(5) as usize;
            let hits = self.kb.search(&query, audience, limit);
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
