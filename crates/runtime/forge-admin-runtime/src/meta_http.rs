//! Authorized Admin metadata HTTP routes.

use crate::http::{principal, SharedAdmin};
use crate::policy::AdminPolicy;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use serde_json::json;

pub fn mount_admin_meta<P>() -> Router<SharedAdmin<P>>
where
    P: AdminPolicy + 'static,
{
    Router::new()
        .route(
            "/admin/meta",
            get(
                |user: CurrentUser, State(admin): State<SharedAdmin<P>>| async move {
                    let doc = admin.meta_document(&principal(&user));
                    Ok::<_, WebError>(Json(doc))
                },
            ),
        )
        .route(
            "/admin/meta/resources",
            get(
                |user: CurrentUser, State(admin): State<SharedAdmin<P>>| async move {
                    let doc = admin.meta_document(&principal(&user));
                    Ok::<_, WebError>(Json(json!({
                        "schema_version": doc.schema_version,
                        "checksum": doc.checksum,
                        "data": doc.resources,
                    })))
                },
            ),
        )
        .route(
            "/admin/meta/resources/{id}",
            get(
                |Path(id): Path<String>,
                 user: CurrentUser,
                 State(admin): State<SharedAdmin<P>>| async move {
                    let resource = admin
                        .meta_resource(&principal(&user), &id)
                        .map_err(WebError::from)?;
                    Ok::<_, WebError>(Json(json!({ "data": resource })))
                },
            ),
        )
}
