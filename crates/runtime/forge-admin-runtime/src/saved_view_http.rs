//! Saved view HTTP routes under `/admin/saved-views`.

use crate::http::principal;
use crate::policy::AdminPolicy;
use crate::provider::AdminRuntime;
use crate::saved_view::{SavedViewCreate, SavedViewPatch, SavedViewStore};
use forge_auth::CurrentUser;
use forge_web::{HandlerFn, HandlerFnBody, Inject, Json, Path, Query, Router, WebError};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

type SharedAdmin<P> = Arc<AdminRuntime<P>>;
type SharedSavedViews = Arc<dyn SavedViewStore>;

#[derive(Debug, Deserialize)]
struct ListQuery {
    resource: String,
}

/// Mount saved-view CRUD endpoints.
pub fn mount_saved_views<P>() -> Router
where
    P: AdminPolicy + 'static,
{
    Router::new()
        .get(
            "/admin/saved-views",
            HandlerFn::new(
                move |user: CurrentUser,
                      Inject(admin): Inject<SharedAdmin<P>>,
                      Inject(store): Inject<SharedSavedViews>,
                      Query(q): Query<ListQuery>| async move {
                    // Inject<Arc<dyn Trait>> yields Arc<Arc<dyn Trait>>; peel both layers.
                    let rows = admin
                        .list_saved_views(store.as_ref().as_ref(), &principal(&user), &q.resource)
                        .await
                        .map_err(WebError::from)?;
                    Ok::<_, WebError>(Json(json!({ "data": rows })))
                },
            ),
        )
        .post(
            "/admin/saved-views",
            HandlerFnBody::new(
                move |user: CurrentUser,
                      Inject(admin): Inject<SharedAdmin<P>>,
                      Inject(store): Inject<SharedSavedViews>,
                      Json(body): Json<SavedViewCreate>| async move {
                    let view = admin
                        .create_saved_view(store.as_ref().as_ref(), &principal(&user), body)
                        .await
                        .map_err(WebError::from)?;
                    Ok::<_, WebError>(Json(json!({ "data": view })))
                },
            ),
        )
        .patch(
            "/admin/saved-views/{id}",
            HandlerFnBody::new(
                move |Path(id): Path<String>,
                      user: CurrentUser,
                      Inject(admin): Inject<SharedAdmin<P>>,
                      Inject(store): Inject<SharedSavedViews>,
                      Json(body): Json<SavedViewPatch>| async move {
                    let view = admin
                        .patch_saved_view(store.as_ref().as_ref(), &principal(&user), &id, body)
                        .await
                        .map_err(WebError::from)?;
                    Ok::<_, WebError>(Json(json!({ "data": view })))
                },
            ),
        )
        .delete(
            "/admin/saved-views/{id}",
            HandlerFn::new(
                move |Path(id): Path<String>,
                      user: CurrentUser,
                      Inject(admin): Inject<SharedAdmin<P>>,
                      Inject(store): Inject<SharedSavedViews>| async move {
                    admin
                        .delete_saved_view(store.as_ref().as_ref(), &principal(&user), &id)
                        .await
                        .map_err(WebError::from)?;
                    Ok::<_, WebError>(Json(json!({ "ok": true })))
                },
            ),
        )
}
