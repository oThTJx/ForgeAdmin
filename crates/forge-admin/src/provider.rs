use crate::audit::{AuditEntry, AuditSink};
use crate::error::{AdminError, AdminResult};
use crate::policy::{
    authorize_action, authorize_view, filter_find, project_list, secure_query, AdminPolicy,
    AdminPrincipal,
};
use crate::resource::{
    ListPage, Record, RecordId, RecordScope, ResourceDefinition, SecuredQuery, SortDir, UserQuery,
};
use serde_json::{json, Value};
use std::collections::HashMap;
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

    pub fn set_audit(&mut self, sink: Arc<dyn AuditSink>) {
        self.audit = Some(sink);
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
        let found = self.provider(resource_id)?.find(id).await?;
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

    pub async fn update(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        record: Record,
    ) -> AdminResult<Record> {
        let resource = self.resource(resource_id)?;
        let provider = self.provider(resource_id)?;
        let existing = provider
            .find(&record.id)
            .await?
            .ok_or(AdminError::RecordNotFound)?;
        authorize_action(&self.policy, principal, resource, "update", Some(&existing))?;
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
    pub async fn list_audit(&self, limit: usize) -> Vec<crate::audit::AuditEntry> {
        match &self.audit {
            Some(s) => s.list_recent(limit).await,
            None => Vec::new(),
        }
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

/// In-memory notes provider used by tests and demos.
#[derive(Clone, Default)]
pub struct MemoryNotesStore {
    rows: Arc<Mutex<HashMap<String, Value>>>,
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
        self.rows.lock().expect("poison").insert(id, row);
    }

    pub fn upsert_record(&self, record: &Record) {
        self.rows
            .lock()
            .expect("poison")
            .insert(record.id.0.clone(), record.data.clone());
    }
}

impl ResourceDataProvider for MemoryNotesStore {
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
