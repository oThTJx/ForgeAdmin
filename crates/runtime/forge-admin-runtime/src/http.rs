//! HTTP CRUD mount compatible with Refine simple-rest (`data` envelope).
//!
//! Requires `AuthSessionMiddleware` (or `CurrentUser` extractor) and
//! `Arc<AdminRuntime<P>>` bound in DI.

use crate::error::AdminError;
use crate::policy::{AdminPolicy, AdminPrincipal};
use crate::provider::AdminRuntime;
use crate::resource::{Record, RecordId, UserQuery};
use forge_auth::CurrentUser;
use forge_web::{
    HandlerFn, HandlerFnBody, Headers, Inject, Json, Path, Query, ResponseBody, Router, WebError,
    WebResponse,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

type SharedAdmin<P> = Arc<AdminRuntime<P>>;

fn principal(user: &CurrentUser) -> AdminPrincipal {
    AdminPrincipal::from_identity(user.identity.clone(), user.user.permissions.clone())
}

/// Recycle endpoints report "soft delete not enabled" as a client error.
fn recycle_err(e: AdminError) -> WebError {
    match e {
        AdminError::Message(m) => WebError::BadRequest(m),
        other => WebError::from(other),
    }
}

#[derive(Deserialize)]
struct BatchDeleteIn {
    ids: Vec<String>,
}

/// `If-Match: "3"` / `W/"3"` / `3` → expected version.
fn if_match_version(headers: &http::HeaderMap) -> Result<Option<u64>, WebError> {
    let Some(raw) = headers.get(http::header::IF_MATCH) else {
        return Ok(None);
    };
    let text = raw
        .to_str()
        .map_err(|_| WebError::BadRequest("invalid If-Match".into()))?
        .trim();
    let text = text.strip_prefix("W/").unwrap_or(text);
    text.trim_matches('"')
        .parse::<u64>()
        .map(Some)
        .map_err(|_| WebError::BadRequest("invalid If-Match".into()))
}

/// Mount Refine-compatible REST routes under `prefix` (e.g. `/admin/notes`).
pub fn mount_resource_crud<P>(prefix: impl AsRef<str>, resource_id: impl Into<String>) -> Router
where
    P: AdminPolicy + 'static,
{
    let prefix = prefix.as_ref().trim_end_matches('/').to_string();
    let resource_id = Arc::new(resource_id.into());
    let item_path = format!("{prefix}/{{id}}");
    let export_path = format!("{prefix}/export.xlsx");
    let import_path = format!("{prefix}/import");
    let recycle_path = format!("{prefix}/recycle");
    let recycle_item_path = format!("{prefix}/recycle/{{id}}");
    let restore_path = format!("{prefix}/recycle/{{id}}/restore");
    let batch_delete_path = format!("{prefix}/batch-delete");

    let list =
        {
            let rid = resource_id.clone();
            HandlerFn::new(
            move |user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Query(params): Query<std::collections::BTreeMap<String, String>>| {
                let rid = rid.clone();
                async move {
                    let page = admin
                        .list(&principal(&user), user_query_from_params((*rid).clone(), &params))
                        .await
                        .map_err(WebError::from)?;
                    let data: Vec<Value> = page.items.into_iter().map(|r| r.data).collect();
                    Ok::<_, WebError>(Json(json!({ "data": data, "total": page.total })))
                }
            },
        )
        };

    let show = {
        let rid = resource_id.clone();
        HandlerFn::new(
            move |Path(id): Path<String>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>| {
                let rid = rid.clone();
                async move {
                    let found = admin
                        .view(&principal(&user), rid.as_str(), &RecordId::new(id))
                        .await
                        .map_err(WebError::from)?;
                    match found {
                        Some(r) => Ok(Json(json!({ "data": r.data }))),
                        None => Err(WebError::NotFound),
                    }
                }
            },
        )
    };

    let create = {
        let rid = resource_id.clone();
        HandlerFnBody::new(
            move |user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Json(body): Json<Value>| {
                let rid = rid.clone();
                async move {
                    let record = body_to_record(body)?;
                    let created = admin
                        .create(&principal(&user), rid.as_str(), record)
                        .await
                        .map_err(WebError::from)?;
                    Ok::<_, WebError>(Json(json!({ "data": created.data })))
                }
            },
        )
    };

    let update = {
        let rid = resource_id.clone();
        HandlerFnBody::new(
            move |Path(id): Path<String>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Headers(headers): Headers,
                  Json(body): Json<Value>| {
                let rid = rid.clone();
                async move {
                    let if_match = if_match_version(&headers)?;
                    let mut record = body_to_record(body)?;
                    record.id = RecordId::new(id);
                    if let Some(obj) = record.data.as_object_mut() {
                        obj.insert("id".into(), json!(record.id.0));
                    }
                    let updated = admin
                        .update_guarded(&principal(&user), rid.as_str(), record, if_match)
                        .await
                        .map_err(WebError::from)?;
                    Ok::<_, WebError>(Json(json!({ "data": updated.data })))
                }
            },
        )
    };

    let patch = {
        let rid = resource_id.clone();
        HandlerFnBody::new(
            move |Path(id): Path<String>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Headers(headers): Headers,
                  Json(body): Json<Value>| {
                let rid = rid.clone();
                async move {
                    let if_match = if_match_version(&headers)?;
                    let patch = body.get("data").cloned().unwrap_or(body);
                    let updated = admin
                        .patch_guarded(
                            &principal(&user),
                            rid.as_str(),
                            &RecordId::new(id),
                            patch,
                            if_match,
                        )
                        .await
                        .map_err(WebError::from)?;
                    Ok::<_, WebError>(Json(json!({ "data": updated.data })))
                }
            },
        )
    };

    let delete = {
        let rid = resource_id.clone();
        HandlerFn::new(
            move |Path(id): Path<String>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>| {
                let rid = rid.clone();
                async move {
                    admin
                        .delete(&principal(&user), rid.as_str(), &RecordId::new(id))
                        .await
                        .map_err(WebError::from)?;
                    Ok::<_, WebError>(Json(json!({ "data": [] })))
                }
            },
        )
    };

    let export = {
        let rid = resource_id.clone();
        HandlerFn::new(
            move |user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Query(params): Query<std::collections::BTreeMap<String, String>>| {
                let rid = rid.clone();
                async move {
                    let query = user_query_from_params((*rid).clone(), &params);
                    let bytes = crate::xlsx::export_bytes(&admin, &principal(&user), query)
                        .await
                        .map_err(WebError::from)?;
                    let mut headers = http::HeaderMap::new();
                    headers.insert(
                        http::header::CONTENT_TYPE,
                        http::HeaderValue::from_static(
                            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                        ),
                    );
                    headers.insert(
                        http::header::CONTENT_DISPOSITION,
                        http::HeaderValue::from_static("attachment; filename=\"export.xlsx\""),
                    );
                    Ok::<_, WebError>(WebResponse {
                        status: http::StatusCode::OK,
                        headers,
                        body: ResponseBody::Bytes(bytes::Bytes::from(bytes)),
                    })
                }
            },
        )
    };

    let import = {
        let rid = resource_id.clone();
        HandlerFnBody::new(
            move |user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Json(body): Json<Value>| {
                let rid = rid.clone();
                async move {
                    let encoded = body
                        .get("content_base64")
                        .and_then(Value::as_str)
                        .ok_or_else(|| WebError::BadRequest("content_base64 required".into()))?;
                    use base64::Engine;
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(encoded)
                        .map_err(|e| WebError::BadRequest(format!("invalid base64: {e}")))?;
                    let (created, failed) =
                        crate::xlsx::import_rows(&admin, &principal(&user), rid.as_str(), &bytes)
                            .await
                            .map_err(|e| match e {
                                AdminError::Message(m) => WebError::BadRequest(m),
                                other => WebError::from(other),
                            })?;
                    Ok::<_, WebError>(Json(json!({ "created": created, "failed": failed })))
                }
            },
        )
    };

    let recycle_list = {
        let rid = resource_id.clone();
        HandlerFn::new(
            move |user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Query(params): Query<std::collections::BTreeMap<String, String>>| {
                let rid = rid.clone();
                async move {
                    let page = admin
                        .list_deleted(
                            &principal(&user),
                            user_query_from_params((*rid).clone(), &params),
                        )
                        .await
                        .map_err(recycle_err)?;
                    let data: Vec<Value> = page.items.into_iter().map(|r| r.data).collect();
                    Ok::<_, WebError>(Json(json!({ "data": data, "total": page.total })))
                }
            },
        )
    };

    let restore = {
        let rid = resource_id.clone();
        HandlerFn::new(
            move |Path(id): Path<String>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>| {
                let rid = rid.clone();
                async move {
                    admin
                        .restore(&principal(&user), rid.as_str(), &RecordId::new(id))
                        .await
                        .map_err(recycle_err)?;
                    Ok::<_, WebError>(Json(json!({ "ok": true })))
                }
            },
        )
    };

    let purge = {
        let rid = resource_id.clone();
        HandlerFn::new(
            move |Path(id): Path<String>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>| {
                let rid = rid.clone();
                async move {
                    admin
                        .purge(&principal(&user), rid.as_str(), &RecordId::new(id))
                        .await
                        .map_err(recycle_err)?;
                    Ok::<_, WebError>(Json(json!({ "ok": true })))
                }
            },
        )
    };

    let batch_delete = {
        let rid = resource_id.clone();
        HandlerFnBody::new(
            move |user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Json(body): Json<BatchDeleteIn>| {
                let rid = rid.clone();
                async move {
                    let (deleted, failed) = admin
                        .delete_many(&principal(&user), rid.as_str(), &body.ids)
                        .await
                        .map_err(recycle_err)?;
                    let failed: Vec<Value> = failed
                        .into_iter()
                        .map(|(id, error)| json!({ "id": id, "error": error }))
                        .collect();
                    Ok::<_, WebError>(Json(json!({ "deleted": deleted, "failed": failed })))
                }
            },
        )
    };

    Router::new()
        .get(prefix.clone(), list)
        .get(item_path.clone(), show)
        .get(export_path, export)
        .get(recycle_path, recycle_list)
        .post(import_path, import)
        .post(restore_path, restore)
        .post(batch_delete_path, batch_delete)
        .post(prefix, create)
        .put(item_path.clone(), update)
        .patch(item_path.clone(), patch)
        .delete(recycle_item_path, purge)
        .delete(item_path, delete)
}

/// `GET /admin/access?resource=notes&action=list` — Refine Access Control Provider.
pub fn mount_access_check<P>() -> Router
where
    P: AdminPolicy + 'static,
{
    Router::new().get(
        "/admin/access",
        HandlerFn::new(
            move |user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Query(q): Query<AccessQuery>| async move {
                let can = admin
                    .can(&principal(&user), &q.resource, &q.action)
                    .map_err(WebError::from)?;
                Ok::<_, WebError>(Json(json!({ "can": can })))
            },
        ),
    )
}

/// `GET /admin/audit?limit=50` — recent write audit entries (newest first).
///
/// Requires `audit.read`. Results are filtered by resource access + record scope
/// and field-projected before return.
pub fn mount_audit_log<P>() -> Router
where
    P: AdminPolicy + 'static,
{
    Router::new().get(
        "/admin/audit",
        HandlerFn::new(
            move |user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Query(q): Query<AuditQuery>| async move {
                let limit = q.limit.unwrap_or(50).clamp(1, 500) as usize;
                // Over-fetch then filter so clients can narrow without a dedicated index API.
                let fetch = if q.resource_id.is_some()
                    || q.action.is_some()
                    || q.actor_user_id.is_some()
                {
                    (limit.saturating_mul(4)).clamp(limit, 500)
                } else {
                    limit
                };
                let data: Vec<_> = admin
                    .list_audit_authorized(&principal(&user), fetch)
                    .await
                    .map_err(WebError::from)?
                    .into_iter()
                    .filter(|e| {
                        q.resource_id
                            .as_ref()
                            .map(|r| e.resource_id == *r)
                            .unwrap_or(true)
                            && q.action
                                .as_ref()
                                .map(|a| e.action == *a)
                                .unwrap_or(true)
                            && q.actor_user_id
                                .as_ref()
                                .map(|a| e.actor_user_id.as_deref() == Some(a.as_str()))
                                .unwrap_or(true)
                    })
                    .take(limit)
                    .map(|e| e.to_json())
                    .collect();
                Ok::<_, WebError>(Json(json!({ "data": data, "total": data.len() })))
            },
        ),
    )
}

#[derive(Debug, Deserialize)]
struct AccessQuery {
    resource: String,
    action: String,
}

#[derive(Debug, Deserialize)]
struct AuditQuery {
    /// Query values arrive as strings; accept string or number via custom parse below.
    #[serde(default, deserialize_with = "deserialize_opt_u64")]
    limit: Option<u64>,
    #[serde(default)]
    resource_id: Option<String>,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    actor_user_id: Option<String>,
}

fn deserialize_opt_u64<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    match value {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Number(n)) => n
            .as_u64()
            .ok_or_else(|| serde::de::Error::custom("limit out of range"))
            .map(Some),
        Some(serde_json::Value::String(s)) => {
            if s.is_empty() {
                Ok(None)
            } else {
                s.parse::<u64>()
                    .map(Some)
                    .map_err(|_| serde::de::Error::custom("invalid limit"))
            }
        }
        Some(_) => Err(serde::de::Error::custom("invalid limit")),
    }
}

/// Refine simple-rest + plain query:
/// `_start`/`_end` or `offset`/`limit`, `_sort`/`_order` or `sort`/`order`, other keys = eq filters.
fn user_query_from_params(
    resource_id: String,
    params: &std::collections::BTreeMap<String, String>,
) -> UserQuery {
    let mut q = UserQuery::new(resource_id);

    let start = params
        .get("_start")
        .or_else(|| params.get("offset"))
        .and_then(|s| s.parse::<u64>().ok());
    let end = params.get("_end").and_then(|s| s.parse::<u64>().ok());
    let limit = params
        .get("_limit")
        .or_else(|| params.get("limit"))
        .and_then(|s| s.parse::<u64>().ok());

    q.offset = start;
    q.limit = match (start, end, limit) {
        (Some(s), Some(e), _) if e >= s => Some(e - s),
        (_, _, Some(l)) => Some(l),
        _ => None,
    };

    q.sort = params.get("_sort").or_else(|| params.get("sort")).cloned();
    let order = params
        .get("_order")
        .or_else(|| params.get("order"))
        .map(|s| s.eq_ignore_ascii_case("desc"))
        .unwrap_or(false);
    q.sort_desc = order;

    const RESERVED: &[&str] = &[
        "_start", "_end", "_limit", "_sort", "_order", "offset", "limit", "sort", "order",
    ];
    for (k, v) in params {
        if RESERVED.iter().any(|r| r == k) {
            continue;
        }
        // `field_contains=value` → substring match; plain `field=value` → equality.
        if let Some(field) = k.strip_suffix("_contains") {
            if !field.is_empty() {
                q.like_filters.insert(field.to_string(), v.clone());
            }
        } else {
            q.filters.insert(k.clone(), v.clone());
        }
    }
    q
}

fn body_to_record(mut body: Value) -> Result<Record, WebError> {
    if let Some(data) = body.get("data").cloned() {
        body = data;
    }
    let obj = body
        .as_object_mut()
        .ok_or_else(|| WebError::BadRequest("JSON object required".into()))?;
    let id = obj
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    obj.insert("id".into(), json!(id));
    Ok(Record {
        id: RecordId::new(id),
        data: Value::Object(obj.clone()),
    })
}
