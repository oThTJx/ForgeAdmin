//! Typed Admin relation loading and nested CRUD.

use crate::error::{AdminError, AdminResult};
use crate::policy::{
    authorize_action, authorize_writable_fields, filter_find, AdminPolicy, AdminPrincipal,
};
use crate::provider::{AdminProviderFuture, AdminRuntime, ResourceDataProvider, BATCH_LIMIT};
use crate::resource::{ListPage, Record, RecordId, UserQuery};
use forge_contracts::admin::{RelationKind, RelationSpec};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Which relation to expand on a list/detail payload.
#[derive(Debug, Clone)]
pub struct RelationLoadPlan {
    pub name: String,
    /// Optional page size for has-many expansions (ignored for belongs-to).
    pub limit: Option<u64>,
}

impl RelationLoadPlan {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            limit: None,
        }
    }

    pub fn with_limit(mut self, limit: u64) -> Self {
        self.limit = Some(limit);
        self
    }
}

/// Optional provider hook for set-based relation loads. Default is unused;
/// [`AdminRuntime`] batches via [`ResourceDataProvider::find_many`].
pub trait RelationDataProvider: ResourceDataProvider {
    fn load_relations<'a>(
        &'a self,
        _records: &'a mut [Record],
        _plans: &'a [RelationLoadPlan],
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

fn relation_spec<'a>(
    spec: &'a forge_contracts::admin::AdminResourceSpec,
    name: &str,
) -> AdminResult<&'a RelationSpec> {
    spec.relations
        .iter()
        .find(|r| r.name == name)
        .ok_or_else(|| AdminError::Message(format!("unknown relation: {name}")))
}

fn json_key(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn attach_relation(record: &mut Record, name: &str, payload: Value) {
    let obj = record
        .data
        .as_object_mut()
        .expect("record data must be an object");
    let entry = obj
        .entry("_relations".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Some(map) = entry.as_object_mut() {
        map.insert(name.to_string(), payload);
    }
}

impl<P: AdminPolicy> AdminRuntime<P> {
    pub fn relation_spec(&self, resource_id: &str, name: &str) -> AdminResult<&RelationSpec> {
        relation_spec(self.spec(resource_id)?, name)
    }

    /// Expand declared relations onto `records` in place (batched for belongs-to).
    pub async fn expand_relations(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        records: &mut [Record],
        plans: &[RelationLoadPlan],
    ) -> AdminResult<()> {
        let parent_spec = self.spec(resource_id)?.clone();
        for plan in plans {
            let rel = relation_spec(&parent_spec, &plan.name)?.clone();
            if !rel.readable {
                return Err(AdminError::Forbidden("relation_not_readable"));
            }
            match rel.kind {
                RelationKind::BelongsTo | RelationKind::HasOne => {
                    self.expand_belongs_to(principal, records, &rel).await?;
                }
                RelationKind::HasMany | RelationKind::ManyToMany => {
                    for record in records.iter_mut() {
                        let page = self
                            .list_related(
                                principal,
                                resource_id,
                                &record.id.0,
                                &rel.name,
                                plan.limit.unwrap_or(50),
                                0,
                            )
                            .await?;
                        let items: Vec<Value> = page.items.into_iter().map(|r| r.data).collect();
                        attach_relation(
                            record,
                            &rel.name,
                            json!({ "data": items, "total": page.total }),
                        );
                    }
                }
            }
        }
        Ok(())
    }

    async fn expand_belongs_to(
        &self,
        principal: &AdminPrincipal,
        records: &mut [Record],
        rel: &RelationSpec,
    ) -> AdminResult<()> {
        let target_spec = self.spec(&rel.target_resource)?.clone();
        let target_def = self.resource(&rel.target_resource)?.clone();
        let provider = self.provider(&rel.target_resource)?.clone();

        let mut unique: BTreeSet<String> = BTreeSet::new();
        for record in records.iter() {
            if let Some(key) = json_key(record.data.get(&rel.local_key)) {
                unique.insert(key);
            }
        }
        if unique.len() > BATCH_LIMIT {
            return Err(AdminError::BadRequest(format!(
                "too many relation keys (max {BATCH_LIMIT})"
            )));
        }
        let ids: Vec<RecordId> = unique.into_iter().map(RecordId::new).collect();
        let loaded = provider.find_many(&ids).await?;

        let mut by_key: BTreeMap<String, Record> = BTreeMap::new();
        for record in loaded {
            if let Some(allowed) = filter_find(self.policy(), principal, &target_def, Some(record))?
            {
                let key = json_key(allowed.data.get(&rel.remote_key))
                    .unwrap_or_else(|| allowed.id.0.clone());
                by_key.insert(key, allowed);
            }
        }

        let label_field = rel
            .label_field
            .clone()
            .or_else(|| target_spec.identity.label_field.clone());

        for record in records.iter_mut() {
            let payload = match json_key(record.data.get(&rel.local_key)) {
                Some(key) => match by_key.get(&key) {
                    Some(related) => {
                        let mut obj = Map::new();
                        obj.insert(rel.remote_key.clone(), json!(related.id.0));
                        if let Some(label) = label_field
                            .as_ref()
                            .and_then(|f| related.data.get(f).cloned())
                        {
                            obj.insert("label".into(), label);
                        }
                        for (k, v) in related.data.as_object().into_iter().flatten() {
                            obj.entry(k.clone()).or_insert_with(|| v.clone());
                        }
                        Value::Object(obj)
                    }
                    None => Value::Null,
                },
                None => Value::Null,
            };
            attach_relation(record, &rel.name, payload);
        }
        Ok(())
    }

    async fn require_parent_visible(
        &self,
        principal: &AdminPrincipal,
        parent_resource: &str,
        parent_id: &str,
    ) -> AdminResult<Record> {
        match self
            .view(principal, parent_resource, &RecordId::new(parent_id))
            .await
        {
            Ok(Some(record)) => Ok(record),
            // Unauthorized and missing look the same to the caller.
            Ok(None) | Err(AdminError::Forbidden(_)) => Err(AdminError::RecordNotFound),
            Err(e) => Err(e),
        }
    }

    /// List related rows for a parent id (has-many / nested collection).
    pub async fn list_related(
        &self,
        principal: &AdminPrincipal,
        parent_resource: &str,
        parent_id: &str,
        relation: &str,
        limit: u64,
        offset: u64,
    ) -> AdminResult<ListPage> {
        let rel = self.relation_spec(parent_resource, relation)?.clone();
        if !rel.readable {
            return Err(AdminError::Forbidden("relation_not_readable"));
        }
        self.require_parent_visible(principal, parent_resource, parent_id)
            .await?;

        let mut query = UserQuery::new(rel.target_resource.clone());
        query.limit = Some(limit);
        query.offset = Some(offset);
        query
            .filters
            .insert(rel.remote_key.clone(), parent_id.to_string());
        self.list(principal, query).await
    }

    /// Create a related child under a visible parent (requires writable relation).
    pub async fn create_related(
        &self,
        principal: &AdminPrincipal,
        parent_resource: &str,
        parent_id: &str,
        relation: &str,
        mut record: Record,
    ) -> AdminResult<Record> {
        let rel = self.relation_spec(parent_resource, relation)?.clone();
        if !rel.writable && !rel.nested_crud {
            return Err(AdminError::Forbidden("relation_not_writable"));
        }
        let parent = self
            .require_parent_visible(principal, parent_resource, parent_id)
            .await?;
        let parent_def = self.resource(parent_resource)?;
        authorize_action(
            self.policy(),
            principal,
            parent_def,
            "update",
            Some(&parent),
        )?;

        let target = self.resource(&rel.target_resource)?.clone();
        authorize_action(self.policy(), principal, &target, "create", None)?;
        if let Some(obj) = record.data.as_object_mut() {
            obj.insert(rel.remote_key.clone(), json!(parent_id));
        }
        authorize_writable_fields(self.policy(), principal, &target, &record.data)?;
        self.create(principal, &rel.target_resource, record).await
    }

    pub async fn update_related(
        &self,
        principal: &AdminPrincipal,
        parent_resource: &str,
        parent_id: &str,
        relation: &str,
        related_id: &str,
        patch: Value,
    ) -> AdminResult<Record> {
        let rel = self.relation_spec(parent_resource, relation)?.clone();
        if !rel.writable && !rel.nested_crud {
            return Err(AdminError::Forbidden("relation_not_writable"));
        }
        let parent = self
            .require_parent_visible(principal, parent_resource, parent_id)
            .await?;
        let parent_def = self.resource(parent_resource)?;
        authorize_action(
            self.policy(),
            principal,
            parent_def,
            "update",
            Some(&parent),
        )?;

        let child = match self
            .view(principal, &rel.target_resource, &RecordId::new(related_id))
            .await
        {
            Ok(Some(r)) => r,
            Ok(None) | Err(AdminError::Forbidden(_)) => return Err(AdminError::RecordNotFound),
            Err(e) => return Err(e),
        };
        if json_key(child.data.get(&rel.remote_key)).as_deref() != Some(parent_id) {
            return Err(AdminError::RecordNotFound);
        }
        self.patch(
            principal,
            &rel.target_resource,
            &RecordId::new(related_id),
            patch,
        )
        .await
    }

    pub async fn delete_related(
        &self,
        principal: &AdminPrincipal,
        parent_resource: &str,
        parent_id: &str,
        relation: &str,
        related_id: &str,
    ) -> AdminResult<()> {
        let rel = self.relation_spec(parent_resource, relation)?.clone();
        if !rel.writable && !rel.nested_crud {
            return Err(AdminError::Forbidden("relation_not_writable"));
        }
        let parent = self
            .require_parent_visible(principal, parent_resource, parent_id)
            .await?;
        let parent_def = self.resource(parent_resource)?;
        authorize_action(
            self.policy(),
            principal,
            parent_def,
            "update",
            Some(&parent),
        )?;

        let child = match self
            .view(principal, &rel.target_resource, &RecordId::new(related_id))
            .await
        {
            Ok(Some(r)) => r,
            Ok(None) | Err(AdminError::Forbidden(_)) => return Err(AdminError::RecordNotFound),
            Err(e) => return Err(e),
        };
        if json_key(child.data.get(&rel.remote_key)).as_deref() != Some(parent_id) {
            return Err(AdminError::RecordNotFound);
        }
        self.delete(principal, &rel.target_resource, &RecordId::new(related_id))
            .await
    }
}

/// Build a belongs-to relation pointing at `target` with optional label field.
pub fn belongs_to_labeled(
    local_key: impl Into<String>,
    target: impl Into<String>,
    remote_key: impl Into<String>,
    label_field: impl Into<String>,
) -> RelationSpec {
    let mut rel = RelationSpec::belongs_to(local_key, target, remote_key);
    rel.label_field = Some(label_field.into());
    rel
}

/// Build a writable has-many relation.
pub fn has_many_writable(
    name: impl Into<String>,
    local_key: impl Into<String>,
    target: impl Into<String>,
    remote_key: impl Into<String>,
) -> RelationSpec {
    let mut rel = RelationSpec::has_many(name, local_key, target, remote_key);
    rel.writable = true;
    rel.nested_crud = true;
    rel
}
