//! Saved view HTTP routes under `/admin/saved-views`.

use crate::http::{principal, SharedAdmin};
use crate::policy::AdminPolicy;
use crate::saved_view::{SavedViewCreate, SavedViewPatch, SavedViewStore};
use axum::extract::{Path, Query, State};
use axum::routing::{get, patch};
use axum::{Json, Router};
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

pub type SharedSavedViews = Arc<dyn SavedViewStore>;

pub struct SavedViewsState<P: AdminPolicy + 'static> {
    pub admin: SharedAdmin<P>,
    pub store: SharedSavedViews,
}

impl<P: AdminPolicy + 'static> Clone for SavedViewsState<P> {
    fn clone(&self) -> Self {
        Self {
            admin: Arc::clone(&self.admin),
            store: Arc::clone(&self.store),
        }
    }
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    resource: String,
}

async fn list_views<P: AdminPolicy + 'static>(
    user: CurrentUser,
    State(state): State<SavedViewsState<P>>,
    Query(q): Query<ListQuery>,
) -> Result<Json<serde_json::Value>, WebError> {
    let rows = state
        .admin
        .list_saved_views(state.store.as_ref(), &principal(&user), &q.resource)
        .await
        .map_err(WebError::from)?;
    Ok(Json(json!({ "data": rows })))
}

async fn create_view<P: AdminPolicy + 'static>(
    user: CurrentUser,
    State(state): State<SavedViewsState<P>>,
    Json(body): Json<SavedViewCreate>,
) -> Result<Json<serde_json::Value>, WebError> {
    let view = state
        .admin
        .create_saved_view(state.store.as_ref(), &principal(&user), body)
        .await
        .map_err(WebError::from)?;
    Ok(Json(json!({ "data": view })))
}

async fn patch_view<P: AdminPolicy + 'static>(
    Path(id): Path<String>,
    user: CurrentUser,
    State(state): State<SavedViewsState<P>>,
    Json(body): Json<SavedViewPatch>,
) -> Result<Json<serde_json::Value>, WebError> {
    let view = state
        .admin
        .patch_saved_view(state.store.as_ref(), &principal(&user), &id, body)
        .await
        .map_err(WebError::from)?;
    Ok(Json(json!({ "data": view })))
}

async fn delete_view<P: AdminPolicy + 'static>(
    Path(id): Path<String>,
    user: CurrentUser,
    State(state): State<SavedViewsState<P>>,
) -> Result<Json<serde_json::Value>, WebError> {
    state
        .admin
        .delete_saved_view(state.store.as_ref(), &principal(&user), &id)
        .await
        .map_err(WebError::from)?;
    Ok(Json(json!({ "ok": true })))
}

/// Mount saved-view CRUD endpoints. Apply `.with_state(SavedViewsState { .. })`.
pub fn mount_saved_views<P>() -> Router<SavedViewsState<P>>
where
    P: AdminPolicy + 'static,
{
    Router::new()
        .route(
            "/admin/saved-views",
            get(list_views::<P>).post(create_view::<P>),
        )
        .route(
            "/admin/saved-views/{id}",
            patch(patch_view::<P>).delete(delete_view::<P>),
        )
}
