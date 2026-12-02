//! Authorized Admin metadata HTTP routes.

use crate::http::principal;
use crate::policy::AdminPolicy;
use crate::provider::AdminRuntime;
use forge_auth::CurrentUser;
use forge_web::{HandlerFn, Inject, Json, Path, Router, WebError};
use serde_json::json;
use std::sync::Arc;

type SharedAdmin<P> = Arc<AdminRuntime<P>>;

/// Mount `GET /admin/meta`, `/admin/meta/resources`, `/admin/meta/resources/{id}`.
pub fn mount_admin_meta<P>() -> Router
where
    P: AdminPolicy + 'static,
{
    Router::new()
        .get(
            "/admin/meta",
            HandlerFn::new(
                move |user: CurrentUser, Inject(admin): Inject<SharedAdmin<P>>| async move {
                    let doc = admin.meta_document(&principal(&user));
                    Ok::<_, WebError>(Json(doc))
                },
            ),
        )
        .get(
            "/admin/meta/resources",
            HandlerFn::new(
                move |user: CurrentUser, Inject(admin): Inject<SharedAdmin<P>>| async move {
                    let doc = admin.meta_document(&principal(&user));
                    Ok::<_, WebError>(Json(json!({
                        "schema_version": doc.schema_version,
                        "checksum": doc.checksum,
                        "data": doc.resources,
                    })))
                },
            ),
        )
        .get(
            "/admin/meta/resources/{id}",
            HandlerFn::new(
                move |Path(id): Path<String>,
                      user: CurrentUser,
                      Inject(admin): Inject<SharedAdmin<P>>| async move {
                    let resource = admin
                        .meta_resource(&principal(&user), &id)
                        .map_err(WebError::from)?;
                    Ok::<_, WebError>(Json(json!({ "data": resource })))
                },
            ),
        )
}
