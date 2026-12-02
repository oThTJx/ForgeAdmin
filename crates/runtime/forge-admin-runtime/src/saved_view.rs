//! Authorized saved list views (columns / filters / sort).

use crate::error::{AdminError, AdminResult};
use crate::policy::{AdminPolicy, AdminPrincipal};
use crate::provider::AdminRuntime;
use crate::resource::ResourceDefinition;
use crate::validation::{validate_sort_field};
use forge_contracts::admin::{AdminResourceSpec, FieldVisibility, ADMIN_SPEC_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Permission required to create or update a shared saved view.
pub const SAVED_VIEW_SHARE_PERMISSION: &str = "admin.saved_views.share";

pub type SavedViewFuture<'a, T> = Pin<Box<dyn Future<Output = AdminResult<T>> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedViewVisibility {
    Private,
    Shared,
}

/// Persisted saved list view (no raw SQL).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    pub id: String,
    pub resource_id: String,
    pub name: String,
    pub owner_user_id: String,
    pub visibility: SavedViewVisibility,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default)]
    pub filters: Value,
    #[serde(default)]
    pub sort: Vec<String>,
    pub schema_version: u32,
    pub created_at_unix: u64,
    pub updated_at_unix: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SavedViewCreate {
    pub resource_id: String,
    pub name: String,
    #[serde(default)]
    pub visibility: Option<SavedViewVisibility>,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default)]
    pub filters: Value,
    #[serde(default)]
    pub sort: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SavedViewPatch {
    pub name: Option<String>,
    pub visibility: Option<SavedViewVisibility>,
    pub columns: Option<Vec<String>>,
    pub filters: Option<Value>,
    pub sort: Option<Vec<String>>,
}

/// Persistence for saved views.
pub trait SavedViewStore: Send + Sync {
    fn list_for_resource<'a>(
        &'a self,
        resource_id: &'a str,
    ) -> SavedViewFuture<'a, Vec<SavedView>>;

    fn get<'a>(&'a self, id: &'a str) -> SavedViewFuture<'a, Option<SavedView>>;

    fn upsert<'a>(&'a self, view: SavedView) -> SavedViewFuture<'a, SavedView>;

    fn delete<'a>(&'a self, id: &'a str) -> SavedViewFuture<'a, bool>;

    /// Drop every view bound to a resource (resource unregister / delete).
    fn delete_by_resource<'a>(&'a self, resource_id: &'a str) -> SavedViewFuture<'a, u64>;
}

#[derive(Default)]
pub struct MemorySavedViewStore {
    inner: Mutex<Vec<SavedView>>,
}

impl MemorySavedViewStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }
}

impl SavedViewStore for MemorySavedViewStore {
    fn list_for_resource<'a>(
        &'a self,
        resource_id: &'a str,
    ) -> SavedViewFuture<'a, Vec<SavedView>> {
        let rows: Vec<SavedView> = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|v| v.resource_id == resource_id)
            .cloned()
            .collect();
        Box::pin(async move { Ok(rows) })
    }

    fn get<'a>(&'a self, id: &'a str) -> SavedViewFuture<'a, Option<SavedView>> {
        let found = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|v| v.id == id)
            .cloned();
        Box::pin(async move { Ok(found) })
    }

    fn upsert<'a>(&'a self, view: SavedView) -> SavedViewFuture<'a, SavedView> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = guard.iter_mut().find(|v| v.id == view.id) {
            *slot = view.clone();
        } else {
            guard.push(view.clone());
        }
        Box::pin(async move { Ok(view) })
    }

    fn delete<'a>(&'a self, id: &'a str) -> SavedViewFuture<'a, bool> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.len();
        guard.retain(|v| v.id != id);
        let removed = guard.len() != before;
        Box::pin(async move { Ok(removed) })
    }

    fn delete_by_resource<'a>(&'a self, resource_id: &'a str) -> SavedViewFuture<'a, u64> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.len();
        guard.retain(|v| v.resource_id != resource_id);
        let n = (before - guard.len()) as u64;
        Box::pin(async move { Ok(n) })
    }
}

/// Validate columns / filters / sort against the live spec + principal.
pub fn validate_saved_view_query(
    spec: &AdminResourceSpec,
    principal: &AdminPrincipal,
    columns: &[String],
    filters: &Value,
    sort: &[String],
) -> AdminResult<()> {
    for key in columns {
        validate_column_field(spec, principal, key)?;
    }
    for field in filter_field_names(filters)? {
        validate_filter_field(spec, principal, &field)?;
    }
    for entry in sort {
        let field = sort_field_name(entry);
        validate_sort_field(spec, principal, field)?;
    }
    Ok(())
}

/// Re-project a stored view for the current principal.
///
/// Returns [`AdminError::Forbidden`] when any referenced field is now hidden
/// or denied — callers must not surface that payload to the UI.
pub fn project_saved_view(
    spec: &AdminResourceSpec,
    principal: &AdminPrincipal,
    view: &SavedView,
) -> AdminResult<SavedView> {
    validate_saved_view_query(spec, principal, &view.columns, &view.filters, &view.sort)?;
    Ok(view.clone())
}

fn validate_column_field(
    spec: &AdminResourceSpec,
    principal: &AdminPrincipal,
    key: &str,
) -> AdminResult<()> {
    let Some(field) = spec.field_map().get(key).copied() else {
        return Err(AdminError::Forbidden("field_not_declared"));
    };
    if field.list == FieldVisibility::Hidden {
        return Err(AdminError::Forbidden("field_hidden"));
    }
    match &field.read_permission {
        Some(code) if !principal.has_permission(code) => {
            Err(AdminError::Forbidden("field_denied"))
        }
        _ => Ok(()),
    }
}

fn validate_filter_field(
    spec: &AdminResourceSpec,
    principal: &AdminPrincipal,
    key: &str,
) -> AdminResult<()> {
    let Some(field) = spec.field_map().get(key).copied() else {
        return Err(AdminError::Forbidden("field_not_declared"));
    };
    if !field.filterable || field.list == FieldVisibility::Hidden {
        return Err(AdminError::Forbidden("field_not_filterable"));
    }
    match &field.read_permission {
        Some(code) if !principal.has_permission(code) => {
            Err(AdminError::Forbidden("field_denied"))
        }
        _ => Ok(()),
    }
}

fn sort_field_name(entry: &str) -> &str {
    entry.strip_prefix('-').unwrap_or(entry)
}

fn filter_field_names(filters: &Value) -> AdminResult<Vec<String>> {
    match filters {
        Value::Null => Ok(Vec::new()),
        Value::Object(map) => Ok(map.keys().cloned().collect()),
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                let Some(field) = item.get("field").and_then(|v| v.as_str()) else {
                    return Err(AdminError::BadRequest(
                        "filter entries must include a field".into(),
                    ));
                };
                out.push(field.to_string());
            }
            Ok(out)
        }
        _ => Err(AdminError::BadRequest(
            "filters must be an object, array, or null".into(),
        )),
    }
}

fn actor_id(principal: &AdminPrincipal) -> AdminResult<&str> {
    principal
        .user_id()
        .ok_or(AdminError::Forbidden("missing_user_id"))
}

fn can_see_view(principal: &AdminPrincipal, view: &SavedView) -> bool {
    match view.visibility {
        SavedViewVisibility::Private => {
            principal.user_id().is_some_and(|id| id == view.owner_user_id)
        }
        SavedViewVisibility::Shared => true,
    }
}

fn require_share_permission(
    principal: &AdminPrincipal,
    visibility: SavedViewVisibility,
) -> AdminResult<()> {
    if visibility == SavedViewVisibility::Shared
        && !principal.has_permission(SAVED_VIEW_SHARE_PERMISSION)
    {
        return Err(AdminError::Forbidden("saved_view_share_denied"));
    }
    Ok(())
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl<P: AdminPolicy> AdminRuntime<P> {
    pub async fn list_saved_views(
        &self,
        store: &dyn SavedViewStore,
        principal: &AdminPrincipal,
        resource_id: &str,
    ) -> AdminResult<Vec<SavedView>> {
        let spec = self.spec(resource_id)?.clone();
        let def = ResourceDefinition::from_admin_spec(&spec);
        if !self
            .policy()
            .can_access_resource(principal, &def)
            .allowed()
        {
            return Err(AdminError::Forbidden("resource_access_denied"));
        }
        let rows = store.list_for_resource(resource_id).await?;
        let mut out = Vec::new();
        for view in rows {
            if !can_see_view(principal, &view) {
                continue;
            }
            match project_saved_view(&spec, principal, &view) {
                Ok(v) => out.push(v),
                // Skip views the caller can no longer project (stale hidden fields).
                Err(AdminError::Forbidden(_)) => continue,
                Err(e) => return Err(e),
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        Ok(out)
    }

    pub async fn create_saved_view(
        &self,
        store: &dyn SavedViewStore,
        principal: &AdminPrincipal,
        input: SavedViewCreate,
    ) -> AdminResult<SavedView> {
        let spec = self.spec(&input.resource_id)?.clone();
        let def = ResourceDefinition::from_admin_spec(&spec);
        if !self
            .policy()
            .can_access_resource(principal, &def)
            .allowed()
        {
            return Err(AdminError::Forbidden("resource_access_denied"));
        }
        let visibility = input.visibility.unwrap_or(SavedViewVisibility::Private);
        require_share_permission(principal, visibility)?;
        validate_saved_view_query(
            &spec,
            principal,
            &input.columns,
            &input.filters,
            &input.sort,
        )?;
        let now = now_unix();
        let view = SavedView {
            id: Uuid::new_v4().to_string(),
            resource_id: input.resource_id,
            name: input.name,
            owner_user_id: actor_id(principal)?.to_string(),
            visibility,
            columns: input.columns,
            filters: input.filters,
            sort: input.sort,
            schema_version: ADMIN_SPEC_VERSION,
            created_at_unix: now,
            updated_at_unix: now,
        };
        store.upsert(view).await
    }

    pub async fn patch_saved_view(
        &self,
        store: &dyn SavedViewStore,
        principal: &AdminPrincipal,
        id: &str,
        patch: SavedViewPatch,
    ) -> AdminResult<SavedView> {
        let existing = store
            .get(id)
            .await?
            .ok_or_else(|| AdminError::Message(format!("saved view not found: {id}")))?;
        if existing.owner_user_id != actor_id(principal)? {
            return Err(AdminError::Forbidden("saved_view_not_owner"));
        }
        let spec = self.spec(&existing.resource_id)?.clone();
        let visibility = patch.visibility.unwrap_or(existing.visibility);
        require_share_permission(principal, visibility)?;
        let columns = patch.columns.unwrap_or_else(|| existing.columns.clone());
        let filters = patch.filters.unwrap_or_else(|| existing.filters.clone());
        let sort = patch.sort.unwrap_or_else(|| existing.sort.clone());
        validate_saved_view_query(&spec, principal, &columns, &filters, &sort)?;
        let view = SavedView {
            id: existing.id,
            resource_id: existing.resource_id,
            name: patch.name.unwrap_or(existing.name),
            owner_user_id: existing.owner_user_id,
            visibility,
            columns,
            filters,
            sort,
            schema_version: ADMIN_SPEC_VERSION,
            created_at_unix: existing.created_at_unix,
            updated_at_unix: now_unix(),
        };
        store.upsert(view).await
    }

    pub async fn delete_saved_view(
        &self,
        store: &dyn SavedViewStore,
        principal: &AdminPrincipal,
        id: &str,
    ) -> AdminResult<()> {
        let existing = store
            .get(id)
            .await?
            .ok_or_else(|| AdminError::Message(format!("saved view not found: {id}")))?;
        if existing.owner_user_id != actor_id(principal)? {
            return Err(AdminError::Forbidden("saved_view_not_owner"));
        }
        store.delete(id).await?;
        Ok(())
    }

    pub async fn invalidate_saved_views_for_resource(
        &self,
        store: &dyn SavedViewStore,
        resource_id: &str,
    ) -> AdminResult<u64> {
        store.delete_by_resource(resource_id).await
    }

    /// Project one view; fails closed when fields became hidden/denied.
    pub fn project_saved_view_for(
        &self,
        principal: &AdminPrincipal,
        view: &SavedView,
    ) -> AdminResult<SavedView> {
        let spec = self.spec(&view.resource_id)?;
        project_saved_view(spec, principal, view)
    }
}
