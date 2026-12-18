//! Knowledge-base operator API.

use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_assistant::{Audience, DocHit, DocsToolSource, PgDocsToolSource};
use forge_auth::has_permission;
use forge_auth::CurrentUser;
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::runtime::AssistantRuntimeSlot;

pub const PERMISSION_KB: &str = "kb.manage";

/// Process-local KB gateway bound when `[assistant.knowledge]` is enabled.
#[derive(Clone)]
pub struct KbGateway {
    pub enabled: bool,
    pub tool: String,
    pub index_path: PathBuf,
    pub store: KbStore,
    last_rebuild_at: Arc<Mutex<Option<u64>>>,
    last_error: Arc<Mutex<Option<String>>>,
}

#[derive(Clone)]
pub enum KbStore {
    Memory(Arc<DocsToolSource>),
    Pg(Box<PgDocsToolSource>),
}

impl KbGateway {
    pub fn memory(
        enabled: bool,
        tool: impl Into<String>,
        index_path: PathBuf,
        docs: Arc<DocsToolSource>,
    ) -> Self {
        Self {
            enabled,
            tool: tool.into(),
            index_path,
            store: KbStore::Memory(docs),
            last_rebuild_at: Arc::new(Mutex::new(None)),
            last_error: Arc::new(Mutex::new(None)),
        }
    }

    pub fn pg(
        enabled: bool,
        tool: impl Into<String>,
        index_path: PathBuf,
        docs: PgDocsToolSource,
    ) -> Self {
        Self {
            enabled,
            tool: tool.into(),
            index_path,
            store: KbStore::Pg(Box::new(docs)),
            last_rebuild_at: Arc::new(Mutex::new(None)),
            last_error: Arc::new(Mutex::new(None)),
        }
    }

    async fn doc_count(&self) -> Result<usize, String> {
        match &self.store {
            KbStore::Memory(docs) => Ok(docs.kb.len()),
            KbStore::Pg(docs) => docs.doc_count().await.map_err(|e| e.to_string()),
        }
    }

    pub async fn rebuild(&self) -> Result<usize, String> {
        if !self.enabled {
            return Err("knowledge base disabled in profile".into());
        }
        if !self.index_path.exists() {
            let msg = format!("index not found: {}", self.index_path.display());
            *self.last_error.lock().expect("poison") = Some(msg.clone());
            return Err(msg);
        }
        let count = match &self.store {
            KbStore::Memory(docs) => {
                docs.clear();
                docs.load_index_file(&self.index_path)?
            }
            KbStore::Pg(docs) => {
                docs.clear().await.map_err(|e| e.to_string())?;
                docs.load_index_file(&self.index_path).await?
            }
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        *self.last_rebuild_at.lock().expect("poison") = Some(now);
        *self.last_error.lock().expect("poison") = None;
        Ok(count)
    }

    pub async fn search(
        &self,
        query: &str,
        audience: Audience,
        limit: usize,
    ) -> Result<Vec<DocHit>, String> {
        match &self.store {
            KbStore::Memory(docs) => Ok(docs.kb.search(query, audience, "", limit)),
            KbStore::Pg(docs) => docs
                .search(query, audience, "", limit)
                .await
                .map_err(|e| e.to_string()),
        }
    }

    pub async fn status_json(&self) -> serde_json::Value {
        let count = self.doc_count().await.unwrap_or(0);
        json!({
            "enabled": self.enabled,
            "tool": self.tool,
            "index": self.index_path.display().to_string(),
            "index_exists": self.index_path.exists(),
            "document_count": count,
            "last_rebuild_at": *self.last_rebuild_at.lock().expect("poison"),
            "last_error": self.last_error.lock().expect("poison").clone(),
        })
    }
}

fn require_kb(user: &CurrentUser) -> Result<(), WebError> {
    // Shared KB is deployment-scoped (ADR-031): permission alone is not enough
    // once every session carries a tenant (`default` in single). Require the
    // platform wildcard or `is_super_admin`.
    if has_permission(user, PERMISSION_KB)
        && (has_permission(user, "*") || user.user.is_super_admin)
    {
        Ok(())
    } else {
        Err(WebError::Forbidden("kb.manage is platform-scoped".into()))
    }
}

fn gateway(slot: &AssistantRuntimeSlot) -> Result<&KbGateway, WebError> {
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    state
        .kb
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("knowledge base not initialized".into()))
}

/// `GET /admin/kb/status`
pub async fn kb_status(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
) -> Result<Json<serde_json::Value>, WebError> {
    require_kb(&user)?;
    Ok(Json(gateway(&slot)?.status_json().await))
}

/// `POST /admin/kb/rebuild`
pub async fn kb_rebuild(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
) -> Result<Json<serde_json::Value>, WebError> {
    require_kb(&user)?;
    let gw = gateway(&slot)?;
    let count = gw.rebuild().await.map_err(WebError::BadRequest)?;
    Ok(Json(json!({
        "ok": true,
        "document_count": count,
        "index": gw.index_path.display().to_string(),
    })))
}

#[derive(Debug, Deserialize)]
pub struct KbSearchQuery {
    pub q: Option<String>,
    pub audience: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
struct Citation {
    path: String,
    version: String,
    snippet: String,
    audience: String,
}

/// `GET /admin/kb/search?q=&audience=operator|customer&limit=`
pub async fn kb_search(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Query(query): Query<KbSearchQuery>,
) -> Result<Json<serde_json::Value>, WebError> {
    require_kb(&user)?;
    let audience = match query.audience.as_deref().unwrap_or("operator") {
        "operator" => Audience::Operator,
        "customer" => Audience::Customer,
        other => {
            return Err(WebError::BadRequest(format!(
                "audience must be operator|customer, got {other}"
            )))
        }
    };
    let q = query.q.unwrap_or_default();
    let limit = query.limit.unwrap_or(10).clamp(1, 50);
    let hits = gateway(&slot)?
        .search(&q, audience, limit)
        .await
        .map_err(WebError::Internal)?;
    let citations: Vec<Citation> = hits
        .into_iter()
        .map(|h| Citation {
            path: h.path,
            version: h.version,
            snippet: h.snippet,
            audience: match h.audience {
                forge_assistant::DocAudience::Operator => "operator".into(),
                forge_assistant::DocAudience::Customer => "customer".into(),
                forge_assistant::DocAudience::Public => "public".into(),
            },
        })
        .collect();
    Ok(Json(json!({
        "query": q,
        "audience": match audience {
            Audience::Operator => "operator",
            Audience::Customer => "customer",
        },
        "citations": citations,
    })))
}

/// Protected KB operator routes backed by the deferred runtime slot.
pub fn kb_routes(slot: AssistantRuntimeSlot) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/kb/status")
        .route(Method::POST, "/admin/kb/rebuild")
        .route(Method::GET, "/admin/kb/search");
    let router = Router::new()
        .route("/admin/kb/status", get(kb_status))
        .route("/admin/kb/rebuild", post(kb_rebuild))
        .route("/admin/kb/search", get(kb_search))
        .with_state(slot);
    RouterContribution::new(router, catalog)
}
