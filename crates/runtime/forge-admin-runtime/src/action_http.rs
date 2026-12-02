//! Custom action HTTP routes under a resource CRUD prefix.

use crate::http::principal;
use crate::policy::AdminPolicy;
use crate::provider::AdminRuntime;
use forge_auth::CurrentUser;
use forge_web::{
    HandlerFnBody, Headers, Inject, Json, Path, Router, WebError,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

type SharedAdmin<P> = Arc<AdminRuntime<P>>;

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

fn idempotency_key(headers: &http::HeaderMap) -> Option<String> {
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

/// Mount record / page / bulk action routes under `prefix` for `resource_id`.
///
/// - `POST {prefix}/{id}/actions/{action}`
/// - `POST {prefix}/actions/{action}`
/// - `POST {prefix}/bulk-actions/{action}`
pub fn mount_resource_actions<P>(prefix: impl AsRef<str>, resource_id: impl Into<String>) -> Router
where
    P: AdminPolicy + 'static,
{
    let prefix = prefix.as_ref().trim_end_matches('/').to_string();
    let resource_id = Arc::new(resource_id.into());
    let record_path = format!("{prefix}/{{id}}/actions/{{action}}");
    let page_path = format!("{prefix}/actions/{{action}}");
    let bulk_path = format!("{prefix}/bulk-actions/{{action}}");

    let record = {
        let rid = resource_id.clone();
        HandlerFnBody::new(
            move |Path(path): Path<RecordActionPath>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Headers(headers): Headers,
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
            },
        )
    };

    let page = {
        let rid = resource_id.clone();
        HandlerFnBody::new(
            move |Path(path): Path<NamedActionPath>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Headers(headers): Headers,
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
            },
        )
    };

    let bulk = {
        let rid = resource_id.clone();
        HandlerFnBody::new(
            move |Path(path): Path<NamedActionPath>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Headers(headers): Headers,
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
            },
        )
    };

    Router::new()
        .post(record_path, record)
        .post(page_path, page)
        .post(bulk_path, bulk)
}
