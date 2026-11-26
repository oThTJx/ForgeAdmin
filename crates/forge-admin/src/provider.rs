use crate::error::{AdminError, AdminResult};
use crate::policy::{
    authorize_action, authorize_view, filter_find, secure_query, AdminPolicy, AdminPrincipal,
};
use crate::resource::{Record, RecordId, RecordScope, ResourceDefinition, SecuredQuery, UserQuery};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Backend for a resource — list/find apply [`SecuredQuery`] only (no raw UserQuery).
pub trait ResourceDataProvider: Send + Sync {
    fn list(&self, query: &SecuredQuery) -> AdminResult<Vec<Record>>;
    fn find(&self, id: &RecordId) -> AdminResult<Option<Record>>;
}

/// Facade: Policy → SecuredQuery → Provider.
pub struct AdminRuntime<P: AdminPolicy> {
    policy: P,
    resources: HashMap<String, ResourceDefinition>,
    providers: HashMap<String, Arc<dyn ResourceDataProvider>>,
}

impl<P: AdminPolicy> AdminRuntime<P> {
    pub fn new(policy: P) -> Self {
        Self {
            policy,
            resources: HashMap::new(),
            providers: HashMap::new(),
        }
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

    pub fn list(
        &self,
        principal: &AdminPrincipal,
        query: UserQuery,
    ) -> AdminResult<Vec<Record>> {
        let resource = self.resource(&query.resource_id)?;
        let secured = secure_query(&self.policy, principal, resource, query)?;
        let provider = self
            .providers
            .get(secured.resource_id())
            .ok_or_else(|| AdminError::ResourceNotFound(secured.resource_id().to_string()))?;
        provider.list(&secured)
    }

    pub fn view(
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
        let provider = self
            .providers
            .get(resource_id)
            .ok_or_else(|| AdminError::ResourceNotFound(resource_id.to_string()))?;
        let found = provider.find(id)?;
        filter_find(&self.policy, principal, resource, found)
    }

    pub fn run_action(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        action: &str,
        id: &RecordId,
        mutator: impl FnOnce(&mut Record) -> AdminResult<()>,
    ) -> AdminResult<Record> {
        let resource = self.resource(resource_id)?;
        let provider = self
            .providers
            .get(resource_id)
            .ok_or_else(|| AdminError::ResourceNotFound(resource_id.to_string()))?;
        let mut record = provider.find(id)?.ok_or(AdminError::RecordNotFound)?;
        authorize_action(
            &self.policy,
            principal,
            resource,
            action,
            Some(&record),
        )?;
        mutator(&mut record)?;
        Ok(record)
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
    fn list(&self, query: &SecuredQuery) -> AdminResult<Vec<Record>> {
        if matches!(query.scope(), RecordScope::None) {
            return Ok(vec![]);
        }
        let rows = self.rows.lock().expect("poison");
        let mut out: Vec<Record> = rows
            .iter()
            .filter_map(|(id, data)| {
                if query.scope().matches_record(data) {
                    Some(Record {
                        id: RecordId::new(id.clone()),
                        data: data.clone(),
                    })
                } else {
                    None
                }
            })
            .collect();
        out.sort_by(|a, b| a.id.0.cmp(&b.id.0));
        if let Some(limit) = query.limit() {
            out.truncate(limit as usize);
        }
        Ok(out)
    }

    fn find(&self, id: &RecordId) -> AdminResult<Option<Record>> {
        let rows = self.rows.lock().expect("poison");
        Ok(rows.get(&id.0).map(|data| Record {
            id: id.clone(),
            data: data.clone(),
        }))
    }
}

/// Standard `notes` resource definition.
pub fn notes_resource() -> ResourceDefinition {
    ResourceDefinition::new("notes", "notes.access")
        .action("publish", "notes.publish")
        .fields(["id", "owner_id", "title", "published"])
}
