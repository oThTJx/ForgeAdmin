//! Custom action HTTP routes under a resource CRUD prefix.

use crate::http::{principal, SharedAdmin};
use crate::policy::AdminPolicy;
use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use http::HeaderMap;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Debug, Deserialize)]
struct RecordActionPath {
    id: String,
    action: String,
}

#[derive(Debug, Deserialize)]
struct NamedActionPath {
    action: String,
}

#[derive(Debug, Deserialize)]
struct BulkBody {
    #[serde(default)]
    ids: Vec<String>,
    #[serde(default)]
    input: Value,
    #[serde(flatten)]
    extra: Value,
}

fn idempotency_key(headers: &HeaderMap) -> Option<String> {
    headers
        .get("idempotency-key")
        .or_else(|| headers.get("Idempotency-Key"))
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn bulk_ids_and_input(body: BulkBody) -> (Vec<String>, Value) {
    let ids = if body.ids.is_empty() {
        body.extra
            .get("ids")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        body.ids
    };
    let input = if body.input.is_null() {
        body.extra
            .get("input")
            .cloned()
            .or_else(|| {
                let mut m = serde_json::Map::new();
                if let Some(obj) = body.extra.as_object() {
                    for (k, v) in obj {
                        if k != "ids" {
                            m.insert(k.clone(), v.clone());
                        }
                    }
                }
                if m.is_empty() {
                    None
                } else {
                    Some(Value::Object(m))
                }
            })
            .unwrap_or(Value::Object(Default::default()))
    } else {
        body.input
    };
    (ids, input)
}

pub fn mount_resource_actions<P>(
    prefix: impl AsRef<str>,
    resource_id: impl Into<String>,
) -> Router<SharedAdmin<P>>
where
    P: AdminPolicy + 'static,
{
    let prefix = prefix.as_ref().trim_end_matches('/').to_string();
    let resource_id = Arc::new(resource_id.into());
    let record_path = format!("{prefix}/{{id}}/actions/{{action}}");
    let page_path = format!("{prefix}/actions/{{action}}");
    let bulk_path = format!("{prefix}/bulk-actions/{{action}}");

    let record_rid = resource_id.clone();
    let page_rid = resource_id.clone();
    let bulk_rid = resource_id;

    Router::new()
        .route(
            &record_path,
            post({
                let rid = record_rid;
                move |Path(path): Path<RecordActionPath>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      headers: HeaderMap,
                      Json(body): Json<Value>| {
                    let rid = rid.clone();
                    async move {
                        let key = idempotency_key(&headers);
                        let result = admin
                            .invoke_record_action(
                                &principal(&user),
                                rid.as_str(),
                                &path.id,
                                &path.action,
                                body,
                                key.as_deref(),
                            )
                            .await
                            .map_err(WebError::from)?;
                        Ok::<_, WebError>(Json(json!({ "data": result })))
                    }
                }
            }),
        )
        .route(
            &page_path,
            post({
                let rid = page_rid;
                move |Path(path): Path<NamedActionPath>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      headers: HeaderMap,
                      Json(body): Json<Value>| {
                    let rid = rid.clone();
                    async move {
                        let key = idempotency_key(&headers);
                        let result = admin
                            .invoke_page_action(
                                &principal(&user),
                                rid.as_str(),
                                &path.action,
                                body,
                                key.as_deref(),
                            )
                            .await
                            .map_err(WebError::from)?;
                        Ok::<_, WebError>(Json(json!({ "data": result })))
                    }
                }
            }),
        )
        .route(
            &bulk_path,
            post({
                let rid = bulk_rid;
                move |Path(path): Path<NamedActionPath>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      headers: HeaderMap,
                      Json(body): Json<BulkBody>| {
                    let rid = rid.clone();
                    async move {
                        let key = idempotency_key(&headers);
                        let (ids, input) = bulk_ids_and_input(body);
                        let result = admin
                            .invoke_bulk_action(
                                &principal(&user),
                                rid.as_str(),
                                &path.action,
                                &ids,
                                input,
                                key.as_deref(),
                            )
                            .await
                            .map_err(WebError::from)?;
                        Ok::<_, WebError>(Json(json!({ "data": result })))
                    }
                }
            }),
        )
}
