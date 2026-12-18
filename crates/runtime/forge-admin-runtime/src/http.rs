//! Canonical Admin CRUD routes with the stable `data` envelope.

use crate::audit::AuditFilter;
use crate::error::AdminError;
use crate::policy::{AdminPolicy, AdminPrincipal};
use crate::provider::AdminRuntime;
use crate::resource::{Record, RecordId, UserQuery};
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use forge_auth::{CurrentUser, TenantBinding};
use forge_web_axum::WebError;
use http::{header, HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

pub type SharedAdmin<P> = Arc<AdminRuntime<P>>;

pub(crate) fn principal(user: &CurrentUser) -> AdminPrincipal {
    AdminPrincipal::from_identity(user.identity.clone(), user.permission_codes().to_vec())
}

/// Dual-shell audit visibility: control sees deployment rows only; tenant
/// shells see their own tenant rows only.
fn audit_shell_filter(user: &CurrentUser) -> AuditFilter {
    match &user.tenant {
        TenantBinding::Tenant { tenant_id } => AuditFilter::tenant_shell(tenant_id.clone()),
        TenantBinding::Global => AuditFilter::deployment_shell(),
    }
}

fn merge_audit_filter(shell: AuditFilter, client: AuditFilter) -> AuditFilter {
    AuditFilter {
        allowed_resource_ids: client.allowed_resource_ids.or(shell.allowed_resource_ids),
        resource_id: client.resource_id.or(shell.resource_id),
        record_id: client.record_id.or(shell.record_id),
        action: client.action.or(shell.action),
        actor_user_id: client.actor_user_id.or(shell.actor_user_id),
        // Shell scope is authoritative — clients cannot widen it.
        data_scope: shell.data_scope.or(client.data_scope),
        tenant_id: shell.tenant_id.or(client.tenant_id),
    }
}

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

fn if_match_version(headers: &HeaderMap) -> Result<Option<u64>, WebError> {
    let Some(raw) = headers.get(header::IF_MATCH) else {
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

fn bytes_response(status: StatusCode, headers: HeaderMap, body: Vec<u8>) -> Response {
    let Ok(mut response) = Response::builder()
        .status(status)
        .body(axum::body::Body::from(body))
    else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    *response.headers_mut() = headers;
    response
}

/// Mount canonical REST list/CRUD routes under `prefix` (e.g. `/admin/notes`).
///
/// Apply `.with_state(admin)` on the host after [`AdminRuntime`] is constructed.
pub fn mount_resource_crud<P>(
    prefix: impl AsRef<str>,
    resource_id: impl Into<String>,
) -> Router<SharedAdmin<P>>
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

    let list_rid = resource_id.clone();
    let show_rid = resource_id.clone();
    let create_rid = resource_id.clone();
    let update_rid = resource_id.clone();
    let patch_rid = resource_id.clone();
    let delete_rid = resource_id.clone();
    let export_rid = resource_id.clone();
    let import_rid = resource_id.clone();
    let recycle_rid = resource_id.clone();
    let restore_rid = resource_id.clone();
    let purge_rid = resource_id.clone();
    let batch_rid = resource_id.clone();

    Router::new()
        .route(
            &prefix,
            get({
                let rid = list_rid;
                move |user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      Query(params): Query<std::collections::BTreeMap<String, String>>| {
                    let rid = rid.clone();
                    async move {
                        let page = admin
                            .list_request(
                                &principal(&user),
                                crate::parse_list_query(&rid, &params)
                                    .map_err(|e| WebError::BadRequest(e.to_string()))?,
                            )
                            .await
                            .map_err(WebError::from)?;
                        let data: Vec<Value> = page.items.into_iter().map(|r| r.data).collect();
                        Ok::<_, WebError>(Json(json!({ "data": data, "total": page.total })))
                    }
                }
            })
            .post({
                let rid = create_rid;
                move |user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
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
                }
            }),
        )
        .route(
            &item_path,
            get({
                let rid = show_rid;
                move |Path(id): Path<String>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>| {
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
                }
            })
            .put({
                let rid = update_rid;
                move |Path(id): Path<String>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      headers: HeaderMap,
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
                }
            })
            .patch({
                let rid = patch_rid;
                move |Path(id): Path<String>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      headers: HeaderMap,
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
                }
            })
            .delete({
                let rid = delete_rid;
                move |Path(id): Path<String>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>| {
                    let rid = rid.clone();
                    async move {
                        admin
                            .delete(&principal(&user), rid.as_str(), &RecordId::new(id))
                            .await
                            .map_err(WebError::from)?;
                        Ok::<_, WebError>(Json(json!({ "data": [] })))
                    }
                }
            }),
        )
        .route(
            &export_path,
            get({
                let rid = export_rid;
                move |user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      Query(params): Query<std::collections::BTreeMap<String, String>>| {
                    let rid = rid.clone();
                    async move {
                        let query = user_query_from_params((*rid).clone(), &params)?;
                        let bytes = crate::xlsx::export_bytes(&admin, &principal(&user), query)
                            .await
                            .map_err(WebError::from)?;
                        let mut headers = HeaderMap::new();
                        headers.insert(
                            header::CONTENT_TYPE,
                            http::HeaderValue::from_static(
                                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                            ),
                        );
                        headers.insert(
                            header::CONTENT_DISPOSITION,
                            http::HeaderValue::from_static("attachment; filename=\"export.xlsx\""),
                        );
                        Ok::<_, WebError>(bytes_response(StatusCode::OK, headers, bytes))
                    }
                }
            }),
        )
        .route(
            &import_path,
            post({
                let rid = import_rid;
                move |user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      Json(body): Json<Value>| {
                    let rid = rid.clone();
                    async move {
                        let encoded = body
                            .get("content_base64")
                            .and_then(Value::as_str)
                            .ok_or_else(|| {
                                WebError::BadRequest("content_base64 required".into())
                            })?;
                        use base64::Engine;
                        let bytes = base64::engine::general_purpose::STANDARD
                            .decode(encoded)
                            .map_err(|e| WebError::BadRequest(format!("invalid base64: {e}")))?;
                        let (created, failed) = crate::xlsx::import_rows(
                            &admin,
                            &principal(&user),
                            rid.as_str(),
                            &bytes,
                        )
                        .await
                        .map_err(|e| match e {
                            AdminError::Message(m) => WebError::BadRequest(m),
                            other => WebError::from(other),
                        })?;
                        Ok::<_, WebError>(Json(json!({ "created": created, "failed": failed })))
                    }
                }
            }),
        )
        .route(
            &recycle_path,
            get({
                let rid = recycle_rid;
                move |user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      Query(params): Query<std::collections::BTreeMap<String, String>>| {
                    let rid = rid.clone();
                    async move {
                        let page = admin
                            .list_deleted(
                                &principal(&user),
                                user_query_from_params((*rid).clone(), &params)?,
                            )
                            .await
                            .map_err(recycle_err)?;
                        let data: Vec<Value> = page.items.into_iter().map(|r| r.data).collect();
                        Ok::<_, WebError>(Json(json!({ "data": data, "total": page.total })))
                    }
                }
            }),
        )
        .route(
            &restore_path,
            post({
                let rid = restore_rid;
                move |Path(id): Path<String>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>| {
                    let rid = rid.clone();
                    async move {
                        admin
                            .restore(&principal(&user), rid.as_str(), &RecordId::new(id))
                            .await
                            .map_err(recycle_err)?;
                        Ok::<_, WebError>(Json(json!({ "ok": true })))
                    }
                }
            }),
        )
        .route(
            &recycle_item_path,
            delete({
                let rid = purge_rid;
                move |Path(id): Path<String>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>| {
                    let rid = rid.clone();
                    async move {
                        admin
                            .purge(&principal(&user), rid.as_str(), &RecordId::new(id))
                            .await
                            .map_err(recycle_err)?;
                        Ok::<_, WebError>(Json(json!({ "ok": true })))
                    }
                }
            }),
        )
        .route(
            &batch_delete_path,
            post({
                let rid = batch_rid;
                move |user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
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
                }
            }),
        )
        .merge(crate::relation_http::mount_resource_relations::<P>(
            &prefix,
            resource_id.as_ref().clone(),
        ))
        .merge(crate::action_http::mount_resource_actions::<P>(
            prefix,
            resource_id.as_ref().clone(),
        ))
}

pub use crate::meta_http::mount_admin_meta;
pub use crate::saved_view_http::mount_saved_views;

pub fn mount_access_check<P>() -> Router<SharedAdmin<P>>
where
    P: AdminPolicy + 'static,
{
    Router::new().route(
        "/admin/access",
        get(
            |user: CurrentUser,
             State(admin): State<SharedAdmin<P>>,
             Query(q): Query<AccessQuery>| async move {
                let can = admin
                    .can(&principal(&user), &q.resource, &q.action)
                    .map_err(WebError::from)?;
                Ok::<_, WebError>(Json(json!({ "can": can })))
            },
        ),
    )
}

fn audit_rows_to_csv(rows: &[Value]) -> String {
    let mut out = String::from("id,at,actor_user_id,resource_id,record_id,action\n");
    for row in rows {
        let id = row.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let at = row
            .get("at")
            .and_then(|v| v.as_u64())
            .map(|n| n.to_string())
            .unwrap_or_default();
        let actor = row
            .get("actor_user_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let resource = row
            .get("resource_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let record = row.get("record_id").and_then(|v| v.as_str()).unwrap_or("");
        let action = row.get("action").and_then(|v| v.as_str()).unwrap_or("");
        out.push_str(&format!(
            "{},{},{},{},{},{}\n",
            csv_escape(id),
            csv_escape(&at),
            csv_escape(actor),
            csv_escape(resource),
            csv_escape(record),
            csv_escape(action),
        ));
    }
    out
}

fn csv_escape(raw: &str) -> String {
    if raw.contains([',', '"', '\n']) {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_string()
    }
}

pub fn mount_audit_log<P>() -> Router<SharedAdmin<P>>
where
    P: AdminPolicy + 'static,
{
    Router::new()
        .route(
            "/admin/audit",
            get(
                |user: CurrentUser,
                 State(admin): State<SharedAdmin<P>>,
                 Query(params): Query<std::collections::BTreeMap<String, String>>| async move {
                    let page = crate::parse_page_request(&params, 50, 500)
                        .map_err(|error| WebError::BadRequest(error.to_string()))?;
                    let filter = merge_audit_filter(
                        audit_shell_filter(&user),
                        AuditFilter {
                            resource_id: params.get("resource_id").cloned(),
                            record_id: params.get("record_id").cloned(),
                            action: params.get("action").cloned(),
                            actor_user_id: params.get("actor_user_id").cloned(),
                            ..AuditFilter::default()
                        },
                    );
                    let (rows, total) = admin
                        .list_audit_authorized_page_filtered(
                            &principal(&user),
                            filter,
                            page.offset() as usize,
                            page.page_size as usize,
                            500,
                        )
                        .await
                        .map_err(WebError::from)?;
                    let data: Vec<_> = rows.into_iter().map(|e| e.to_json()).collect();
                    Ok::<_, WebError>(Json(json!({
                        "data": data,
                        "total": total,
                        "page": page.page,
                        "pageSize": page.page_size,
                    })))
                },
            ),
        )
        .route(
            "/admin/audit/export",
            get(
                |user: CurrentUser,
                 State(admin): State<SharedAdmin<P>>,
                 Query(q): Query<AuditExportQuery>| async move {
                    let filter = merge_audit_filter(
                        audit_shell_filter(&user),
                        AuditFilter {
                            resource_id: q.resource_id,
                            record_id: q.record_id,
                            action: q.action,
                            actor_user_id: q.actor_user_id,
                            ..AuditFilter::default()
                        },
                    );
                    let (rows, _) = admin
                        .list_audit_authorized_page_filtered(
                            &principal(&user),
                            filter,
                            0,
                            10_000,
                            10_000,
                        )
                        .await
                        .map_err(WebError::from)?;
                    let data: Vec<_> = rows.into_iter().map(|e| e.to_json()).collect();
                    let format = q.format.as_deref().unwrap_or("csv").to_ascii_lowercase();
                    if format == "json" {
                        let body = serde_json::to_vec_pretty(&data)
                            .map_err(|e| WebError::Internal(e.to_string()))?;
                        let mut headers = HeaderMap::new();
                        headers.insert(
                            header::CONTENT_TYPE,
                            http::HeaderValue::from_static("application/json; charset=utf-8"),
                        );
                        headers.insert(
                            header::CONTENT_DISPOSITION,
                            http::HeaderValue::from_static("attachment; filename=\"audit.json\""),
                        );
                        return Ok::<_, WebError>(bytes_response(StatusCode::OK, headers, body));
                    }
                    let csv = audit_rows_to_csv(&data);
                    let mut headers = HeaderMap::new();
                    headers.insert(
                        header::CONTENT_TYPE,
                        http::HeaderValue::from_static("text/csv; charset=utf-8"),
                    );
                    headers.insert(
                        header::CONTENT_DISPOSITION,
                        http::HeaderValue::from_static("attachment; filename=\"audit.csv\""),
                    );
                    Ok(bytes_response(StatusCode::OK, headers, csv.into_bytes()))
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
struct AuditExportQuery {
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    resource_id: Option<String>,
    #[serde(default)]
    record_id: Option<String>,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    actor_user_id: Option<String>,
}

fn user_query_from_params(
    resource_id: String,
    params: &std::collections::BTreeMap<String, String>,
) -> Result<UserQuery, WebError> {
    crate::parse_list_query(&resource_id, params)
        .map(|req| req.into_user_query())
        .map_err(|e| WebError::BadRequest(e.to_string()))
}

pub(crate) fn body_to_record(mut body: Value) -> Result<Record, WebError> {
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
