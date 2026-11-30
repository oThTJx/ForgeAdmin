use crate::audit::{AuditEntry, AuditSink};
use crate::error::{AdminError, AdminResult};
use crate::policy::{
    authorize_action, authorize_view, authorize_writable_fields, filter_find, is_safe_identifier,
    merge_record_data, project_list, secure_query, AdminPolicy, AdminPrincipal,
};
use crate::resource::{
    ListPage, Record, RecordId, RecordScope, ResourceDefinition, SecuredQuery, SortDir, UserQuery,
};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub type AdminProviderFuture<'a, T> = Pin<Box<dyn Future<Output = AdminResult<T>> + Send + 'a>>;

/// Backend for a resource — list/find apply [`SecuredQuery`] only (no raw UserQuery).
///
/// Async so Postgres adapters can run real queries (Scope → SQL).
pub trait ResourceDataProvider: Send + Sync {
    fn list<'a>(&'a self, query: &'a SecuredQuery) -> AdminProviderFuture<'a, ListPage>;
    fn find<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, Option<Record>>;

    /// Scope-aware find. Providers backed by SQL should push the scope into the
    /// query; the default implementation defers to [`Self::find`] (post-filter).
    fn find_scoped<'a>(
        &'a self,
        id: &'a RecordId,
        _scope: &'a RecordScope,
    ) -> AdminProviderFuture<'a, Option<Record>> {
        self.find(id)
    }
    fn create(&self, record: Record) -> AdminProviderFuture<'_, ()>;
    fn update<'a>(&'a self, record: &'a Record) -> AdminProviderFuture<'a, ()>;
    fn delete<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, ()>;
}

/// Shared in-memory list pipeline: scope → filters → sort → total → offset/limit.
pub fn page_records(mut rows: Vec<Record>, query: &SecuredQuery) -> ListPage {
    rows.retain(|r| {
        query.scope().matches_record(&r.data)
            && query.filters().iter().all(|(k, v)| match r.data.get(k) {
                Some(Value::String(s)) => s == v,
                Some(Value::Bool(b)) => (*b && v == "true") || (!*b && v == "false"),
                Some(Value::Number(n)) => n.to_string() == *v,
                Some(other) => other.to_string().trim_matches('"') == *v,
                None => false,
            })
            && query
                .like_filters()
                .iter()
                .all(|(k, v)| contains_text(r.data.get(k), v))
    });

    if let Some((field, dir)) = query.sort() {
        rows.sort_by(|a, b| {
            let av = a.data.get(field).and_then(|v| v.as_str()).unwrap_or("");
            let bv = b.data.get(field).and_then(|v| v.as_str()).unwrap_or("");
            let ord = av.cmp(bv);
            match dir {
                SortDir::Asc => ord,
                SortDir::Desc => ord.reverse(),
            }
        });
    } else {
        rows.sort_by(|a, b| a.id.0.cmp(&b.id.0));
    }

    let total = rows.len() as u64;
    let offset = query.offset().unwrap_or(0) as usize;
    if offset > 0 {
        if offset >= rows.len() {
            rows.clear();
        } else {
            rows = rows.split_off(offset);
        }
    }
    if let Some(limit) = query.limit() {
        rows.truncate(limit as usize);
    }
    ListPage { items: rows, total }
}

/// Facade: Policy → SecuredQuery → Provider (+ optional audit).
pub struct AdminRuntime<P: AdminPolicy> {
    policy: P,
    resources: HashMap<String, ResourceDefinition>,
    providers: HashMap<String, Arc<dyn ResourceDataProvider>>,
    audit: Option<Arc<dyn AuditSink>>,
}

impl<P: AdminPolicy> AdminRuntime<P> {
    pub fn new(policy: P) -> Self {
        Self {
            policy,
            resources: HashMap::new(),
            providers: HashMap::new(),
            audit: None,
        }
    }

    pub fn with_audit(mut self, sink: Arc<dyn AuditSink>) -> Self {
        self.audit = Some(sink);
        self
    }

    pub fn audit(&self) -> Option<&Arc<dyn AuditSink>> {
        self.audit.as_ref()
    }

    async fn emit_audit(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        record_id: Option<String>,
        action: &str,
        before: Option<Value>,
        after: Option<Value>,
    ) {
        let Some(sink) = &self.audit else {
            return;
        };
        sink.append(AuditEntry::new(
            principal.user_id().map(str::to_string),
            resource_id,
            record_id,
            action,
            before,
            after,
        ))
        .await;
    }

    pub fn register(&mut self, def: ResourceDefinition, provider: Arc<dyn ResourceDataProvider>) {
        let id = def.id.clone();
        self.resources.insert(id.clone(), def);
        self.providers.insert(id, provider);
    }

    pub fn resource(&self, id: &str) -> AdminResult<&ResourceDefinition> {
        self.resources
            .get(id)
            .ok_or_else(|| AdminError::ResourceNotFound(id.to_string()))
    }

    pub fn resources(&self) -> impl Iterator<Item = &ResourceDefinition> {
        self.resources.values()
    }

    fn provider(&self, resource_id: &str) -> AdminResult<&Arc<dyn ResourceDataProvider>> {
        self.providers
            .get(resource_id)
            .ok_or_else(|| AdminError::ResourceNotFound(resource_id.to_string()))
    }

    pub async fn list(
        &self,
        principal: &AdminPrincipal,
        query: UserQuery,
    ) -> AdminResult<ListPage> {
        let resource = self.resource(&query.resource_id)?;
        let secured = secure_query(&self.policy, principal, resource, query)?;
        let mut page = self.provider(secured.resource_id())?.list(&secured).await?;
        page.items = project_list(&self.policy, principal, resource, page.items);
        Ok(page)
    }

    pub async fn view(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        id: &RecordId,
    ) -> AdminResult<Option<Record>> {
        let resource = self.resource(resource_id)?;
        match self.policy.can_access_resource(principal, resource) {
            forge_core::AuthorizationDecision::Allow => {}
            forge_core::AuthorizationDecision::Deny { reason_code } => {
                return Err(AdminError::Forbidden(reason_code));
            }
        }
        let found = {
            let scope = self.policy.record_scope(principal, resource);
            self.provider(resource_id)?.find_scoped(id, &scope).await?
        };
        filter_find(&self.policy, principal, resource, found)
    }

    pub async fn create(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        record: Record,
    ) -> AdminResult<Record> {
        let resource = self.resource(resource_id)?;
        authorize_action(&self.policy, principal, resource, "create", None)?;
        authorize_writable_fields(&self.policy, principal, resource, &record.data)?;
        authorize_view(&self.policy, principal, resource, &record)?;
        self.provider(resource_id)?.create(record.clone()).await?;
        self.emit_audit(
            principal,
            resource_id,
            Some(record.id.0.clone()),
            "create",
            None,
            Some(record.data.clone()),
        )
        .await;
        Ok(self.policy.project_record(principal, resource, record))
    }

    /// PUT semantics: replace the fields the caller is allowed to write.
    ///
    /// Writable fields absent from the body are cleared; fields the caller cannot
    /// write (undeclared or field-permission denied) are preserved from the stored
    /// unprojected row so a replace never wipes hidden columns. Fields that the
    /// caller's record scope depends on are also preserved when omitted, otherwise
    /// a legal replace would move the row out of the caller's own scope.
    pub async fn update(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        record: Record,
    ) -> AdminResult<Record> {
        self.write_replaced(principal, resource_id, &record.id, record.data)
            .await
    }

    /// PATCH: merge only keys present in `patch` onto the unprojected stored row.
    pub async fn patch(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        id: &RecordId,
        patch: Value,
    ) -> AdminResult<Record> {
        self.write_merged(principal, resource_id, id, patch).await
    }

    async fn write_merged(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        id: &RecordId,
        patch: Value,
    ) -> AdminResult<Record> {
        let resource = self.resource(resource_id)?;
        let provider = self.provider(resource_id)?;
        let existing = provider.find(id).await?.ok_or(AdminError::RecordNotFound)?;
        authorize_action(&self.policy, principal, resource, "update", Some(&existing))?;

        let patch = patch.get("data").cloned().unwrap_or(patch);
        // Only keys appearing in the request are write-authorized / applied.
        authorize_writable_fields(&self.policy, principal, resource, &patch)?;

        // Merge onto the unprojected row so hidden columns are never wiped by
        // a projected PATCH base or a partial PUT body.
        let record = Record {
            id: id.clone(),
            data: merge_record_data(existing.data.clone(), patch),
        };
        authorize_view(&self.policy, principal, resource, &record)?;
        let before = existing.data.clone();
        provider.update(&record).await?;
        self.emit_audit(
            principal,
            resource_id,
            Some(record.id.0.clone()),
            "update",
            Some(before),
            Some(record.data.clone()),
        )
        .await;
        Ok(self.policy.project_record(principal, resource, record))
    }

    async fn write_replaced(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        id: &RecordId,
        patch: Value,
    ) -> AdminResult<Record> {
        let resource = self.resource(resource_id)?;
        let provider = self.provider(resource_id)?;
        let existing = provider.find(id).await?.ok_or(AdminError::RecordNotFound)?;
        authorize_action(&self.policy, principal, resource, "update", Some(&existing))?;

        let patch = patch.get("data").cloned().unwrap_or(patch);
        authorize_writable_fields(&self.policy, principal, resource, &patch)?;
        let patch_obj = patch.as_object().cloned().unwrap_or_default();

        // Columns the caller's record scope depends on must not be cleared by an
        // omitted field, or the legal write would eject the row from its scope.
        let mut scope_keys: BTreeSet<String> = match self.policy.record_scope(principal, resource) {
            RecordScope::OwnerOnly { .. } => BTreeSet::new(),
            RecordScope::AttrBound { key, .. } => [key].into_iter().collect(),
            RecordScope::AttrsBound { attrs } => attrs.into_iter().map(|(k, _)| k).collect(),
            _ => BTreeSet::new(),
        };
        // Ownership must survive a replace even when scope is All/attr-based.
        scope_keys.insert(self.policy.owner_field().to_string());

        let mut data = existing.data.as_object().cloned().unwrap_or_default();
        for field in &resource.fields {
            if field == "id" || !is_safe_identifier(field) {
                continue;
            }
            let writable = matches!(
                self.policy.authorize_field(principal, resource, field),
                forge_core::AuthorizationDecision::Allow
            );
            if !writable {
                continue;
            }
            match patch_obj.get(field) {
                Some(value) => {
                    data.insert(field.clone(), value.clone());
                }
                None if scope_keys.contains(field) => {}
                None => {
                    data.insert(field.clone(), Value::Null);
                }
            }
        }

        let record = Record {
            id: id.clone(),
            data: Value::Object(data),
        };
        authorize_view(&self.policy, principal, resource, &record)?;
        let before = existing.data.clone();
        provider.update(&record).await?;
        self.emit_audit(
            principal,
            resource_id,
            Some(record.id.0.clone()),
            "update",
            Some(before),
            Some(record.data.clone()),
        )
        .await;
        Ok(self.policy.project_record(principal, resource, record))
    }

    pub async fn delete(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        id: &RecordId,
    ) -> AdminResult<()> {
        let resource = self.resource(resource_id)?;
        let provider = self.provider(resource_id)?;
        let existing = provider.find(id).await?.ok_or(AdminError::RecordNotFound)?;
        authorize_action(&self.policy, principal, resource, "delete", Some(&existing))?;
        let before = existing.data.clone();
        provider.delete(id).await?;
        self.emit_audit(
            principal,
            resource_id,
            Some(id.0.clone()),
            "delete",
            Some(before),
            None,
        )
        .await;
        Ok(())
    }

    pub async fn run_action(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        action: &str,
        id: &RecordId,
        mutator: impl FnOnce(&mut Record) -> AdminResult<()>,
    ) -> AdminResult<Record> {
        let resource = self.resource(resource_id)?;
        let provider = self.provider(resource_id)?;
        let mut record = provider.find(id).await?.ok_or(AdminError::RecordNotFound)?;
        authorize_action(&self.policy, principal, resource, action, Some(&record))?;
        let before = record.data.clone();
        mutator(&mut record)?;
        authorize_writable_fields(
            &self.policy,
            principal,
            resource,
            &field_delta(&before, &record.data),
        )?;
        authorize_view(&self.policy, principal, resource, &record)?;
        provider.update(&record).await?;
        self.emit_audit(
            principal,
            resource_id,
            Some(id.0.clone()),
            action,
            Some(before),
            Some(record.data.clone()),
        )
        .await;
        Ok(self.policy.project_record(principal, resource, record))
    }

    /// Recent audit rows (newest first). Empty when no sink configured.
    /// Prefer [`Self::list_audit_authorized`] for HTTP / multi-tenant surfaces.
    pub async fn list_audit(&self, limit: usize) -> Vec<crate::audit::AuditEntry> {
        match &self.audit {
            Some(s) => s.list_recent(limit).await,
            None => Vec::new(),
        }
    }

    /// Audit read with `audit.read` permission, resource access, record scope, and field projection.
    pub async fn list_audit_authorized(
        &self,
        principal: &AdminPrincipal,
        limit: usize,
    ) -> AdminResult<Vec<crate::audit::AuditEntry>> {
        if !principal.has_permission("audit.read") {
            return Err(AdminError::Forbidden("audit_read_denied"));
        }
        let limit = limit.clamp(1, 500);
        let fetch = (limit.saturating_mul(8)).clamp(limit, 2000);
        let raw = self.list_audit(fetch).await;
        let mut out = Vec::with_capacity(limit.min(raw.len()));
        for mut entry in raw {
            let Ok(resource) = self.resource(&entry.resource_id) else {
                continue;
            };
            if !self
                .policy
                .can_access_resource(principal, resource)
                .allowed()
            {
                continue;
            }
            let payload = entry.after.as_ref().or(entry.before.as_ref());
            if let Some(data) = payload {
                let record = Record {
                    id: RecordId::new(entry.record_id.clone().unwrap_or_default()),
                    data: data.clone(),
                };
                if authorize_view(&self.policy, principal, resource, &record).is_err() {
                    continue;
                }
            }
            if let Some(before) = entry.before.take() {
                let projected = self.policy.project_record(
                    principal,
                    resource,
                    Record {
                        id: RecordId::new(entry.record_id.clone().unwrap_or_default()),
                        data: before,
                    },
                );
                entry.before = Some(projected.data);
            }
            if let Some(after) = entry.after.take() {
                let projected = self.policy.project_record(
                    principal,
                    resource,
                    Record {
                        id: RecordId::new(entry.record_id.clone().unwrap_or_default()),
                        data: after,
                    },
                );
                entry.after = Some(projected.data);
            }
            out.push(entry);
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    pub fn policy(&self) -> &P {
        &self.policy
    }

    pub fn authorize_view_record(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        record: &Record,
    ) -> AdminResult<()> {
        let resource = self.resource(resource_id)?;
        authorize_view(&self.policy, principal, resource, record)
    }

    /// Refine / AdminJS style access check for a resource action.
    pub fn can(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        action: &str,
    ) -> AdminResult<bool> {
        let resource = self.resource(resource_id)?;
        match action {
            "list" | "show" | "access" => Ok(self
                .policy
                .can_access_resource(principal, resource)
                .allowed()),
            other => Ok(self.policy.can_action(principal, resource, other).allowed()),
        }
    }
}

/// Generic in-memory JSON provider — use with `forge generate resource`.
#[derive(Clone, Default)]
pub struct MemoryJsonStore {
    rows: Arc<Mutex<HashMap<String, Value>>>,
}

impl MemoryJsonStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&self, record: &Record) {
        self.rows
            .lock()
            .expect("poison")
            .insert(record.id.0.clone(), record.data.clone());
    }

    pub fn insert_json(&self, id: impl Into<String>, data: Value) {
        let id = id.into();
        self.rows.lock().expect("poison").insert(id, data);
    }
}

impl ResourceDataProvider for MemoryJsonStore {
    fn list<'a>(&'a self, query: &'a SecuredQuery) -> AdminProviderFuture<'a, ListPage> {
        Box::pin(async move {
            if matches!(query.scope(), RecordScope::None) {
                return Ok(ListPage {
                    items: vec![],
                    total: 0,
                });
            }
            let rows = self.rows.lock().expect("poison");
            let out: Vec<Record> = rows
                .iter()
                .map(|(id, data)| Record {
                    id: RecordId::new(id.clone()),
                    data: data.clone(),
                })
                .collect();
            Ok(page_records(out, query))
        })
    }

    fn find<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, Option<Record>> {
        Box::pin(async move {
            let rows = self.rows.lock().expect("poison");
            Ok(rows.get(&id.0).map(|data| Record {
                id: id.clone(),
                data: data.clone(),
            }))
        })
    }

    fn create(&self, record: Record) -> AdminProviderFuture<'_, ()> {
        Box::pin(async move {
            let mut rows = self.rows.lock().expect("poison");
            if rows.contains_key(&record.id.0) {
                return Err(AdminError::Message(format!(
                    "record already exists: {}",
                    record.id.0
                )));
            }
            rows.insert(record.id.0, record.data);
            Ok(())
        })
    }

    fn update<'a>(&'a self, record: &'a Record) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            let mut rows = self.rows.lock().expect("poison");
            if !rows.contains_key(&record.id.0) {
                return Err(AdminError::RecordNotFound);
            }
            rows.insert(record.id.0.clone(), record.data.clone());
            Ok(())
        })
    }

    fn delete<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            let mut rows = self.rows.lock().expect("poison");
            if rows.remove(&id.0).is_none() {
                return Err(AdminError::RecordNotFound);
            }
            Ok(())
        })
    }
}

/// Notes demo/test helper — thin wrapper over [`MemoryJsonStore`].
#[derive(Clone, Default)]
pub struct MemoryNotesStore {
    inner: MemoryJsonStore,
}

impl MemoryNotesStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(
        &self,
        id: impl Into<String>,
        owner_id: impl Into<String>,
        title: impl Into<String>,
        published: bool,
    ) {
        self.insert_with_attrs(id, owner_id, title, published, &[]);
    }

    /// `extra` = app-defined row fields (e.g. `[("site", "a")]`) — not framework org types.
    pub fn insert_with_attrs(
        &self,
        id: impl Into<String>,
        owner_id: impl Into<String>,
        title: impl Into<String>,
        published: bool,
        extra: &[(&str, &str)],
    ) {
        let id = id.into();
        let mut row = json!({
            "id": id,
            "owner_id": owner_id.into(),
            "title": title.into(),
            "published": published,
            "internal_score": 0,
        });
        if let Some(obj) = row.as_object_mut() {
            for (k, v) in extra {
                obj.insert((*k).into(), json!(*v));
            }
        }
        self.inner.insert_json(id, row);
    }

    pub fn upsert_record(&self, record: &Record) {
        self.inner.upsert(record);
    }
}

impl ResourceDataProvider for MemoryNotesStore {
    fn list<'a>(&'a self, query: &'a SecuredQuery) -> AdminProviderFuture<'a, ListPage> {
        self.inner.list(query)
    }

    fn find<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, Option<Record>> {
        self.inner.find(id)
    }

    fn create(&self, record: Record) -> AdminProviderFuture<'_, ()> {
        self.inner.create(record)
    }

    fn update<'a>(&'a self, record: &'a Record) -> AdminProviderFuture<'a, ()> {
        self.inner.update(record)
    }

    fn delete<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, ()> {
        self.inner.delete(id)
    }
}

/// Case-insensitive substring match on a JSON scalar (in-memory providers).
fn contains_text(value: Option<&Value>, needle: &str) -> bool {
    let hay = match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(other) => other.to_string(),
        None => return false,
    };
    hay.to_lowercase().contains(&needle.to_lowercase())
}

/// JSON object containing only keys whose values changed (or were added) from `before` → `after`.
fn field_delta(before: &Value, after: &Value) -> Value {
    let mut delta = serde_json::Map::new();
    match (before.as_object(), after.as_object()) {
        (Some(b), Some(a)) => {
            for (k, v) in a {
                if b.get(k) != Some(v) {
                    delta.insert(k.clone(), v.clone());
                }
            }
        }
        (_, Some(a)) => {
            for (k, v) in a {
                delta.insert(k.clone(), v.clone());
            }
        }
        _ => {}
    }
    Value::Object(delta)
}

/// Standard `notes` resource definition.
pub fn notes_resource() -> ResourceDefinition {
    ResourceDefinition::new("notes", "notes.access")
        .action("create", "notes.create")
        .action("update", "notes.update")
        .action("delete", "notes.delete")
        .action("publish", "notes.publish")
        .fields([
            "id",
            "owner_id",
            "title",
            "published",
            "internal_score",
            "site",
        ])
        .field_permission("internal_score", "notes.field.internal_score")
}
