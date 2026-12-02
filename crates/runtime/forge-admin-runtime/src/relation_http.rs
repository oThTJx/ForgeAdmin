//! Nested relation CRUD routes under `{prefix}/{id}/{relation}`.

use crate::http::{body_to_record, principal};
use crate::policy::AdminPolicy;
use crate::provider::AdminRuntime;
use forge_auth::CurrentUser;
use forge_web::{
    HandlerFn, HandlerFnBody, Inject, Json, Path, Query, Router, WebError,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

type SharedAdmin<P> = Arc<AdminRuntime<P>>;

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

#[derive(Debug, Deserialize)]
struct RelListQuery {
    #[serde(default)]
    limit: Option<u64>,
    #[serde(default)]
    offset: Option<u64>,
}

/// Mount relation list/create/update/delete under `prefix` for `resource_id`.
///
/// Write routes are always registered; runtime checks `writable` / `nested_crud`
/// on the declared [`RelationSpec`](forge_contracts::admin::RelationSpec).
pub fn mount_resource_relations<P>(prefix: impl AsRef<str>, resource_id: impl Into<String>) -> Router
where
    P: AdminPolicy + 'static,
{
    let prefix = prefix.as_ref().trim_end_matches('/').to_string();
    let resource_id = Arc::new(resource_id.into());
    let collection = format!("{prefix}/{{id}}/{{relation}}");
    let item = format!("{prefix}/{{id}}/{{relation}}/{{related_id}}");

    let list = {
        let rid = resource_id.clone();
        HandlerFn::new(
            move |Path(path): Path<RelPath>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Query(q): Query<RelListQuery>| {
                let rid = rid.clone();
                async move {
                    let page = admin
                        .list_related(
                            &principal(&user),
                            rid.as_str(),
                            &path.id,
                            &path.relation,
                            q.limit.unwrap_or(50).clamp(1, 500),
                            q.offset.unwrap_or(0),
                        )
                        .await
                        .map_err(WebError::from)?;
                    let data: Vec<Value> = page.items.into_iter().map(|r| r.data).collect();
                    Ok::<_, WebError>(Json(json!({ "data": data, "total": page.total })))
                }
            },
        )
    };

    let create = {
        let rid = resource_id.clone();
        HandlerFnBody::new(
            move |Path(path): Path<RelPath>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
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
            },
        )
    };

    let update = {
        let rid = resource_id.clone();
        HandlerFnBody::new(
            move |Path(path): Path<RelItemPath>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>,
                  Json(body): Json<Value>| {
                let rid = rid.clone();
                async move {
                    let patch = body
                        .get("data")
                        .cloned()
                        .unwrap_or(body);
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
            },
        )
    };

    let delete = {
        let rid = resource_id.clone();
        HandlerFn::new(
            move |Path(path): Path<RelItemPath>,
                  user: CurrentUser,
                  Inject(admin): Inject<SharedAdmin<P>>| {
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
            },
        )
    };

    Router::new()
        .get(collection.clone(), list)
        .post(collection, create)
        .patch(item.clone(), update)
        .delete(item, delete)
}
