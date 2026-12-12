//! Nested relation CRUD routes under `{prefix}/{id}/{relation}`.

use crate::http::{body_to_record, principal, SharedAdmin};
use crate::policy::AdminPolicy;
use axum::extract::{Path, Query, State};
use axum::routing::{get, patch};
use axum::{Json, Router};
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Debug, Deserialize)]
struct RelPath {
    id: String,
    relation: String,
}

#[derive(Debug, Deserialize)]
struct RelItemPath {
    id: String,
    relation: String,
    related_id: String,
}

pub fn mount_resource_relations<P>(
    prefix: impl AsRef<str>,
    resource_id: impl Into<String>,
) -> Router<SharedAdmin<P>>
where
    P: AdminPolicy + 'static,
{
    let prefix = prefix.as_ref().trim_end_matches('/').to_string();
    let resource_id = Arc::new(resource_id.into());
    let collection = format!("{prefix}/{{id}}/{{relation}}");
    let item = format!("{prefix}/{{id}}/{{relation}}/{{related_id}}");

    let list_rid = resource_id.clone();
    let create_rid = resource_id.clone();
    let update_rid = resource_id.clone();
    let delete_rid = resource_id;

    Router::new()
        .route(
            &collection,
            get({
                let rid = list_rid;
                move |Path(path): Path<RelPath>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      Query(params): Query<std::collections::BTreeMap<String, String>>| {
                    let rid = rid.clone();
                    async move {
                        let page_request = crate::parse_page_request(&params, 50, 500)
                            .map_err(|error| WebError::BadRequest(error.to_string()))?;
                        let page = admin
                            .list_related(
                                &principal(&user),
                                rid.as_str(),
                                &path.id,
                                &path.relation,
                                page_request.page_size,
                                page_request.offset(),
                            )
                            .await
                            .map_err(WebError::from)?;
                        let data: Vec<Value> = page.items.into_iter().map(|r| r.data).collect();
                        Ok::<_, WebError>(Json(json!({
                            "data": data,
                            "total": page.total,
                            "page": page_request.page,
                            "pageSize": page_request.page_size,
                        })))
                    }
                }
            })
            .post({
                let rid = create_rid;
                move |Path(path): Path<RelPath>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      Json(body): Json<Value>| {
                    let rid = rid.clone();
                    async move {
                        let record = body_to_record(body)?;
                        let created = admin
                            .create_related(
                                &principal(&user),
                                rid.as_str(),
                                &path.id,
                                &path.relation,
                                record,
                            )
                            .await
                            .map_err(WebError::from)?;
                        Ok::<_, WebError>(Json(json!({ "data": created.data })))
                    }
                }
            }),
        )
        .route(
            &item,
            patch({
                let rid = update_rid;
                move |Path(path): Path<RelItemPath>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>,
                      Json(body): Json<Value>| {
                    let rid = rid.clone();
                    async move {
                        let patch = body.get("data").cloned().unwrap_or(body);
                        let updated = admin
                            .update_related(
                                &principal(&user),
                                rid.as_str(),
                                &path.id,
                                &path.relation,
                                &path.related_id,
                                patch,
                            )
                            .await
                            .map_err(WebError::from)?;
                        Ok::<_, WebError>(Json(json!({ "data": updated.data })))
                    }
                }
            })
            .delete({
                let rid = delete_rid;
                move |Path(path): Path<RelItemPath>,
                      user: CurrentUser,
                      State(admin): State<SharedAdmin<P>>| {
                    let rid = rid.clone();
                    async move {
                        admin
                            .delete_related(
                                &principal(&user),
                                rid.as_str(),
                                &path.id,
                                &path.relation,
                                &path.related_id,
                            )
                            .await
                            .map_err(WebError::from)?;
                        Ok::<_, WebError>(Json(json!({ "ok": true })))
                    }
                }
            }),
        )
}
