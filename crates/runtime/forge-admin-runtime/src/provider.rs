use crate::audit::{AuditEntry, AuditFilter, AuditSink};
use crate::error::{AdminError, AdminResult};
use crate::field_validation::CompiledFieldValidator;
use crate::policy::{
    authorize_action, authorize_view, authorize_writable_fields, filter_find, is_safe_identifier,
    merge_record_data, project_list, secure_query, AdminPolicy, AdminPrincipal,
};
use crate::resource::{
    ExecutionResource, ListPage, Record, RecordId, RecordScope, SecuredQuery, SortDir, UserQuery,
};
use crate::uow::{missing_uow, outbox_requires_uow, AdminUnitOfWork, MemoryAdminUnitOfWork};
use crate::validation::{validate_create_record, validate_update_record};
use forge_contracts::admin::{AdminResourceSpec, FieldKind, FieldVisibility};
use forge_contracts::capability::TenantScope;
use forge_data::{
    Executor, MemoryDatabase, OutboxAppender, PendingEvent, Statement, Transaction,
    Value as DataValue,
};
use forge_kernel::core::{
    identity_tenant, identity_tenant_context, permissions_grant, validate_tenant_id,
    TENANT_ID_FIELD,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub type AdminProviderFuture<'a, T> = Pin<Box<dyn Future<Output = AdminResult<T>> + Send + 'a>>;

fn principal_tenant_scope(
    principal: &crate::policy::AdminPrincipal,
) -> Result<TenantScope, crate::error::AdminError> {
    let raw = identity_tenant_context(&principal.identity).or(identity_tenant(&principal.identity));
    TenantScope::from_raw(raw).map_err(crate::error::AdminError::Message)
}

/// Upper bound for one batch request (rows are authorized individually).
pub const BATCH_LIMIT: usize = 500;

fn is_soft_deleted(resource: &AdminResourceSpec, record: &Record) -> bool {
    match resource
        .soft_delete_field
        .as_deref()
        .and_then(|f| record.data.get(f))
    {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

/// Soft-delete flags are server-owned; client payloads never set them.
fn scope_column_keys(scope: &RecordScope) -> BTreeSet<String> {
    match scope {
        RecordScope::OwnerOnly { .. } => BTreeSet::new(),
        RecordScope::AttrBound { key, .. } => [key.clone()].into_iter().collect(),
        RecordScope::AttrsBound { attrs } => attrs.iter().map(|(k, _)| k.clone()).collect(),
        RecordScope::DeptTree { key, .. } => [key.clone()].into_iter().collect(),
        RecordScope::And(a, b) => {
            let mut keys = scope_column_keys(a);
            keys.extend(scope_column_keys(b));
            keys
        }
        _ => BTreeSet::new(),
    }
}

fn strip_soft_field(resource: &AdminResourceSpec, data: &mut Value) {
    strip_named_field(data, resource.soft_delete_field.as_deref());
}

fn strip_named_field(data: &mut Value, field: Option<&str>) {
    if let (Some(field), Some(obj)) = (field, data.as_object_mut()) {
        obj.remove(field);
    }
}

/// Validate the client's expected version against the stored row.
fn resolve_version(
    resource: &AdminResourceSpec,
    existing: &Record,
    patch: &Value,
    if_match: Option<u64>,
) -> AdminResult<Option<(String, u64)>> {
    let Some(field) = resource.version_field.as_deref() else {
        return Ok(None);
    };
    let from_patch = patch.get(field).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    });
    let expected = if_match
        .or(from_patch)
        .ok_or_else(|| AdminError::Conflict(format!("{field} is required for updates")))?;
    let stored = existing
        .data
        .get(field)
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if expected != stored {
        return Err(AdminError::Conflict("version mismatch".into()));
    }
    Ok(Some((field.to_string(), stored)))
}

/// Backend for a resource   list/find apply [`SecuredQuery`] only (no raw UserQuery).
///
/// Async so Postgres adapters can run real queries (Scope   SQL).
pub trait ResourceDataProvider: Send + Sync {
    fn list<'a>(&'a self, query: &'a SecuredQuery) -> AdminProviderFuture<'a, ListPage>;
    fn find<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, Option<Record>>;

    /// Batch fetch by id. Default loops [`Self::find`]; SQL / memory stores override
    /// for a single set-based round-trip (relation expand).
    fn find_many<'a>(&'a self, ids: &'a [RecordId]) -> AdminProviderFuture<'a, Vec<Record>> {
        Box::pin(async move {
            let mut out = Vec::with_capacity(ids.len());
            let mut seen = BTreeSet::new();
            for id in ids {
                if !seen.insert(id.0.clone()) {
                    continue;
                }
                if let Some(record) = self.find(id).await? {
                    out.push(record);
                }
            }
            Ok(out)
        })
    }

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

    /// Compare-and-set update: apply only when `guard` column still equals
    /// `value`. Default implementations fall back to [`Self::update`].
    fn update_if<'a>(
        &'a self,
        record: &'a Record,
        guard: Option<(&'a str, &'a Value)>,
    ) -> AdminProviderFuture<'a, ()> {
        let _ = guard;
        self.update(record)
    }

    fn delete<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, ()>;

    /// Transaction-aware create. Default: not supported.
    fn create_in<'a>(
        &'a self,
        _tx: &'a dyn Transaction,
        _record: Record,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async {
            Err(AdminError::Message(
                "provider does not support transactional create".into(),
            ))
        })
    }

    /// Transaction-aware update. Default: not supported.
    fn update_in<'a>(
        &'a self,
        _tx: &'a dyn Transaction,
        _record: &'a Record,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async {
            Err(AdminError::Message(
                "provider does not support transactional update".into(),
            ))
        })
    }

    /// Transaction-aware delete. Default: not supported.
    fn delete_in<'a>(
        &'a self,
        _tx: &'a dyn Transaction,
        _id: &'a RecordId,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async {
            Err(AdminError::Message(
                "provider does not support transactional delete".into(),
            ))
        })
    }

    /// Transaction-aware compare-and-set update. Default: delegates to [`Self::update_in`].
    fn update_if_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        record: &'a Record,
        guard: Option<(&'a str, &'a Value)>,
    ) -> AdminProviderFuture<'a, ()> {
        let _ = guard;
        self.update_in(tx, record)
    }
}

/// Shared in-memory list pipeline: scope   filters   sort   total   offset/limit.
pub fn page_records(mut rows: Vec<Record>, query: &SecuredQuery) -> ListPage {
    rows.retain(|r| {
        query.scope().matches_record(&r.data)
            && query
                .plan()
                .filters
                .iter()
                .all(|expr| crate::field_value::record_matches_filter(&r.data, expr))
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

/// Facade: Policy   SecuredQuery   Provider (+ optional audit / unit of work).
pub struct AdminRuntime<P: AdminPolicy> {
    policy: P,
    /// Authoritative Admin specs (Plan 03).
    specs: HashMap<String, AdminResourceSpec>,
    /// Per-resource compiled field validators (Plan 01).
    pub(crate) field_validators: HashMap<String, BTreeMap<String, CompiledFieldValidator>>,
    /// Derived execution view used by policy/providers until fully migrated.
    resources: HashMap<String, ExecutionResource>,
    providers: HashMap<String, Arc<dyn ResourceDataProvider>>,
    audit: Option<Arc<dyn AuditSink>>,
    /// Object-safe transaction factory for write + audit + outbox atomicity.
    uow: Option<Arc<dyn AdminUnitOfWork>>,
    outbox: Option<Arc<dyn OutboxAppender>>,
    pub(crate) actions: crate::action::ActionRegistry,
}

impl<P: AdminPolicy> AdminRuntime<P> {
    pub fn new(policy: P) -> Self {
        Self {
            policy,
            specs: HashMap::new(),
            field_validators: HashMap::new(),
            resources: HashMap::new(),
            providers: HashMap::new(),
            audit: None,
            uow: None,
            outbox: None,
            actions: crate::action::ActionRegistry::default(),
        }
    }

    pub fn with_audit(mut self, sink: Arc<dyn AuditSink>) -> Self {
        self.audit = Some(sink);
        self
    }

    pub fn with_unit_of_work(mut self, db: MemoryDatabase) -> Self {
        self.uow = Some(Arc::new(MemoryAdminUnitOfWork::new(db)));
        self
    }

    pub fn with_transaction_factory(mut self, uow: Arc<dyn AdminUnitOfWork>) -> Self {
        self.uow = Some(uow);
        self
    }

    pub fn with_outbox(mut self, outbox: Arc<dyn OutboxAppender>) -> AdminResult<Self> {
        if self.uow.is_none() {
            return Err(outbox_requires_uow());
        }
        self.outbox = Some(outbox);
        Ok(self)
    }

    pub fn audit(&self) -> Option<&Arc<dyn AuditSink>> {
        self.audit.as_ref()
    }

    pub fn transaction_factory(&self) -> Option<&Arc<dyn AdminUnitOfWork>> {
        self.uow.as_ref()
    }

    fn enforce_write_obligations(
        &self,
        decision: &forge_kernel::core::AuthorizationDecision,
    ) -> AdminResult<()> {
        if decision.requires_audit() && self.audit.is_none() {
            return Err(AdminError::Message(
                "RequireAudit obligation but no audit sink configured".into(),
            ));
        }
        Ok(())
    }

    pub(crate) async fn emit_audit(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        record_id: Option<String>,
        action: &str,
        before: Option<Value>,
        after: Option<Value>,
    ) -> AdminResult<()> {
        let Some(sink) = &self.audit else {
            return Ok(());
        };
        sink.append(AuditEntry::new(
            principal.user_id().map(str::to_string),
            resource_id,
            record_id,
            action,
            before,
            after,
        ))
        .await
        .map_err(|e| AdminError::Message(format!("audit append failed: {e}")))
    }

    // Mirrors AuditEntry fields; keep flat args so call sites stay explicit.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn emit_audit_in(
        &self,
        tx: &dyn Transaction,
        principal: &AdminPrincipal,
        resource_id: &str,
        record_id: Option<String>,
        action: &str,
        before: Option<Value>,
        after: Option<Value>,
    ) -> AdminResult<()> {
        let Some(sink) = &self.audit else {
            return Ok(());
        };
        sink.append_in(
            tx,
            AuditEntry::new(
                principal.user_id().map(str::to_string),
                resource_id,
                record_id,
                action,
                before,
                after,
            ),
        )
        .await
        .map_err(|e| AdminError::Message(format!("audit append failed: {e}")))
    }

    pub(crate) async fn begin_uow(&self) -> AdminResult<Box<dyn Transaction>> {
        match &self.uow {
            Some(factory) => factory.begin().await,
            None => Err(missing_uow()),
        }
    }

    pub fn register(
        &mut self,
        spec: AdminResourceSpec,
        provider: Arc<dyn ResourceDataProvider>,
    ) -> AdminResult<()> {
        if spec.permissions.access.is_empty() {
            return Err(AdminError::Message(
                "admin spec requires an access permission".into(),
            ));
        }
        spec.validate()
            .map_err(|e| AdminError::Message(e.to_string()))?;
        let mut validators = BTreeMap::new();
        for field in &spec.fields {
            validators.insert(field.key.clone(), CompiledFieldValidator::compile(field)?);
        }
        let id = spec.id.clone();
        if self.specs.contains_key(&id)
            || self.resources.contains_key(&id)
            || self.providers.contains_key(&id)
        {
            return Err(AdminError::Message(format!(
                "duplicate resource registration: {id}"
            )));
        }
        let def = ExecutionResource::from_admin_spec(&spec);
        self.specs.insert(id.clone(), spec);
        self.field_validators.insert(id.clone(), validators);
        self.resources.insert(id.clone(), def);
        self.providers.insert(id, provider);
        Ok(())
    }

    /// Register definition-only metadata for audited routes that are not served
    /// by AdminRuntime CRUD (e.g. system.users). Used by audit projection.
    pub fn register_audit_resource(&mut self, spec: AdminResourceSpec) -> AdminResult<()> {
        if spec.permissions.access.is_empty() {
            return Err(AdminError::Message(
                "admin spec requires an access permission".into(),
            ));
        }
        spec.validate()
            .map_err(|e| AdminError::Message(e.to_string()))?;
        let id = spec.id.clone();
        if self.specs.contains_key(&id) || self.resources.contains_key(&id) {
            return Err(AdminError::Message(format!(
                "duplicate audit resource registration: {id}"
            )));
        }
        let def = ExecutionResource::from_admin_spec(&spec);
        self.specs.insert(id.clone(), spec);
        self.resources.insert(id, def);
        Ok(())
    }

    pub fn spec(&self, id: &str) -> AdminResult<&AdminResourceSpec> {
        self.specs
            .get(id)
            .ok_or_else(|| AdminError::ResourceNotFound(id.to_string()))
    }

    pub fn specs(&self) -> impl Iterator<Item = &AdminResourceSpec> {
        self.specs.values()
    }

    /// Authoritative registered specs (public). Prefer this over any execution view.
    pub fn resource(&self, id: &str) -> AdminResult<&AdminResourceSpec> {
        self.spec(id)
    }

    pub fn resources(&self) -> impl Iterator<Item = &AdminResourceSpec> {
        self.specs()
    }

    pub(crate) fn provider(
        &self,
        resource_id: &str,
    ) -> AdminResult<&Arc<dyn ResourceDataProvider>> {
        self.providers
            .get(resource_id)
            .ok_or_else(|| AdminError::ResourceNotFound(resource_id.to_string()))
    }

    pub async fn list(
        &self,
        principal: &AdminPrincipal,
        query: UserQuery,
    ) -> AdminResult<ListPage> {
        self.list_secured(
            principal,
            secure_query(
                &self.policy,
                principal,
                self.resource(&query.resource_id)?,
                query,
            )?,
        )
        .await
    }

    /// List using a typed unsecured request (preserves operators).
    pub async fn list_request(
        &self,
        principal: &AdminPrincipal,
        request: crate::UnsecuredQueryRequest,
    ) -> AdminResult<ListPage> {
        let resource = self.resource(&request.resource_id)?;
        let secured = crate::secure_unsecured_query(&self.policy, principal, resource, request)?;
        self.list_secured(principal, secured).await
    }

    async fn list_secured(
        &self,
        principal: &AdminPrincipal,
        mut secured: SecuredQuery,
    ) -> AdminResult<ListPage> {
        let resource = self.resource(secured.resource_id())?;
        // Soft-deleted rows are only reachable through the recycle endpoints.
        if let Some(field) = resource.soft_delete_field.as_deref() {
            secured.push_eq_filter(field, forge_data::Value::Bool(false));
        }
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
        let access = self.policy.can_access_resource(principal, resource);
        if !access.allowed() {
            return Err(AdminError::Forbidden(access.reason_code));
        }
        let found = {
            let scope = self.policy.record_scope(principal, resource);
            self.provider(resource_id)?.find_scoped(id, &scope).await?
        };
        let found = found.filter(|r| !is_soft_deleted(resource, r));
        filter_find(&self.policy, principal, resource, found)
    }

    pub async fn create(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        record: Record,
    ) -> AdminResult<Record> {
        let mut record = record;
        let resource = self.resource(resource_id)?;
        // Soft-delete + version are server-owned on create; strip before validation.
        strip_soft_field(resource, &mut record.data);
        strip_named_field(&mut record.data, resource.version_field.as_deref());
        // Tenant is never client-writable; stamp only when policy enforces it.
        if let Some(field) = self.policy.tenant_write_field_for(&resource.id) {
            strip_named_field(&mut record.data, Some(field));
        } else if resource.fields.iter().any(|f| f.key == TENANT_ID_FIELD) {
            strip_named_field(&mut record.data, Some(TENANT_ID_FIELD));
        }
        let create_spec = self.specs.get(resource_id).cloned();
        if let Some(spec) = &create_spec {
            let empty = BTreeMap::new();
            let validators = self.field_validators.get(resource_id).unwrap_or(&empty);
            record.data = validate_create_record(spec, validators, principal, &record.data)?;
            // Server-owned fields (hidden/read-only on create) keep declared defaults.
            if let Some(obj) = record.data.as_object_mut() {
                for field in &spec.fields {
                    if field.form == FieldVisibility::ReadWrite || obj.contains_key(&field.key) {
                        continue;
                    }
                    if let Some(default) = &field.default {
                        obj.insert(field.key.clone(), default.clone());
                    }
                }
            }
        }
        if let (Some(field), Some(obj)) = (
            resource.soft_delete_field.as_deref(),
            record.data.as_object_mut(),
        ) {
            obj.insert(field.to_string(), serde_json::json!(false));
        }
        // Version starts at 1; client-supplied values are ignored.
        if let (Some(field), Some(obj)) = (
            resource.version_field.as_deref(),
            record.data.as_object_mut(),
        ) {
            obj.insert(field.to_string(), serde_json::json!(1));
        }
        if let Some(field) = self.policy.tenant_write_field_for(&resource.id) {
            if resource.fields.iter().any(|f| f.key == field) {
                let effective =
                    if permissions_grant(principal.permissions.iter().map(String::as_str), "*") {
                        identity_tenant_context(&principal.identity)
                    } else {
                        identity_tenant(&principal.identity)
                    };
                let tid = effective.ok_or(AdminError::Forbidden("tenant_required"))?;
                let tid =
                    validate_tenant_id(tid).map_err(|_| AdminError::Forbidden("tenant_invalid"))?;
                if let Some(obj) = record.data.as_object_mut() {
                    obj.insert(field.to_string(), serde_json::json!(tid));
                }
            }
        }
        let decision = authorize_action(&self.policy, principal, resource, "create", None)?;
        self.enforce_write_obligations(&decision)?;
        authorize_writable_fields(&self.policy, principal, resource, &record.data)?;
        authorize_view(&self.policy, principal, resource, &record)?;
        let provider = self.provider(resource_id)?.clone();
        if self.uow.is_some() {
            let mut tx = self.begin_uow().await?;
            if let Err(e) = provider.create_in(tx.as_ref(), record.clone()).await {
                let _ = tx.rollback().await;
                return Err(e);
            }
            if let Err(e) = self
                .emit_audit_in(
                    tx.as_ref(),
                    principal,
                    resource_id,
                    Some(record.id.0.clone()),
                    "create",
                    None,
                    Some(record.data.clone()),
                )
                .await
            {
                let _ = tx.rollback().await;
                return Err(e);
            }
            if let Some(outbox) = &self.outbox {
                if let Err(e) = outbox
                    .append_in(
                        tx.as_ref(),
                        PendingEvent::new(
                            principal_tenant_scope(principal)?,
                            format!("{resource_id}.created"),
                            record.data.clone(),
                        ),
                    )
                    .await
                {
                    let _ = tx.rollback().await;
                    return Err(AdminError::Message(e.to_string()));
                }
            }
            tx.commit().await.map_err(AdminError::from)?;
        } else {
            provider.create(record.clone()).await?;
            self.emit_audit(
                principal,
                resource_id,
                Some(record.id.0.clone()),
                "create",
                None,
                Some(record.data.clone()),
            )
            .await?;
        }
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
        self.update_guarded(principal, resource_id, record, None)
            .await
    }

    /// PUT with an optional `If-Match` expected version (optimistic locking).
    pub async fn update_guarded(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        record: Record,
        if_match: Option<u64>,
    ) -> AdminResult<Record> {
        self.write_replaced(principal, resource_id, &record.id, record.data, if_match)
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
        self.patch_guarded(principal, resource_id, id, patch, None)
            .await
    }

    /// PATCH with an optional `If-Match` expected version.
    pub async fn patch_guarded(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        id: &RecordId,
        patch: Value,
        if_match: Option<u64>,
    ) -> AdminResult<Record> {
        self.write_merged(principal, resource_id, id, patch, if_match)
            .await
    }

    async fn write_merged(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        id: &RecordId,
        patch: Value,
        if_match: Option<u64>,
    ) -> AdminResult<Record> {
        let resource = self.resource(resource_id)?;
        let provider = self.provider(resource_id)?;
        let existing = provider.find(id).await?.ok_or(AdminError::RecordNotFound)?;
        if is_soft_deleted(resource, &existing) {
            return Err(AdminError::RecordNotFound);
        }
        let decision =
            authorize_action(&self.policy, principal, resource, "update", Some(&existing))?;
        self.enforce_write_obligations(&decision)?;

        let mut patch = patch.get("data").cloned().unwrap_or(patch);
        strip_soft_field(resource, &mut patch);
        let version = resolve_version(resource, &existing, &patch, if_match)?;
        strip_named_field(&mut patch, version.as_ref().map(|(f, _)| f.as_str()));
        // Only keys appearing in the request are write-authorized / applied.
        authorize_writable_fields(&self.policy, principal, resource, &patch)?;

        // Merge onto the unprojected row so hidden columns are never wiped by
        // a projected PATCH base or a partial PUT body. Spec-aware path also
        // drops hidden keys from the client patch instead of applying them.
        let update_spec = self.specs.get(resource_id).cloned();
        let empty = BTreeMap::new();
        let validators = self.field_validators.get(resource_id).unwrap_or(&empty);
        let merged = if let Some(spec) = &update_spec {
            validate_update_record(spec, validators, principal, &existing.data, &patch, false)?
        } else {
            merge_record_data(existing.data.clone(), patch)
        };
        let mut record = Record {
            id: id.clone(),
            data: merged,
        };
        if let Some((field, stored)) = &version {
            if let Some(obj) = record.data.as_object_mut() {
                obj.insert(field.clone(), json!(stored + 1));
            }
        }
        authorize_view(&self.policy, principal, resource, &record)?;
        let before = existing.data.clone();
        let guard_owned: Option<(String, Value)> = version
            .as_ref()
            .map(|(field, stored)| (field.clone(), json!(*stored)));
        let provider = provider.clone();
        if self.uow.is_some() {
            let mut tx = self.begin_uow().await?;
            let guard = guard_owned
                .as_ref()
                .map(|(field, value)| (field.as_str(), value));
            if let Err(e) = provider.update_if_in(tx.as_ref(), &record, guard).await {
                let _ = tx.rollback().await;
                return Err(e);
            }
            if let Err(e) = self
                .emit_audit_in(
                    tx.as_ref(),
                    principal,
                    resource_id,
                    Some(record.id.0.clone()),
                    "update",
                    Some(before),
                    Some(record.data.clone()),
                )
                .await
            {
                let _ = tx.rollback().await;
                return Err(e);
            }
            if let Some(outbox) = &self.outbox {
                if let Err(e) = outbox
                    .append_in(
                        tx.as_ref(),
                        PendingEvent::new(
                            principal_tenant_scope(principal)?,
                            format!("{resource_id}.updated"),
                            record.data.clone(),
                        ),
                    )
                    .await
                {
                    let _ = tx.rollback().await;
                    return Err(AdminError::Message(e.to_string()));
                }
            }
            tx.commit().await.map_err(AdminError::from)?;
        } else {
            let guard = guard_owned
                .as_ref()
                .map(|(field, value)| (field.as_str(), value));
            provider.update_if(&record, guard).await?;
            self.emit_audit(
                principal,
                resource_id,
                Some(record.id.0.clone()),
                "update",
                Some(before),
                Some(record.data.clone()),
            )
            .await?;
        }
        Ok(self.policy.project_record(principal, resource, record))
    }

    async fn write_replaced(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        id: &RecordId,
        patch: Value,
        if_match: Option<u64>,
    ) -> AdminResult<Record> {
        let resource = self.resource(resource_id)?;
        let provider = self.provider(resource_id)?;
        let existing = provider.find(id).await?.ok_or(AdminError::RecordNotFound)?;
        if is_soft_deleted(resource, &existing) {
            return Err(AdminError::RecordNotFound);
        }
        let decision =
            authorize_action(&self.policy, principal, resource, "update", Some(&existing))?;
        self.enforce_write_obligations(&decision)?;

        let mut patch = patch.get("data").cloned().unwrap_or(patch);
        strip_soft_field(resource, &mut patch);
        let version = resolve_version(resource, &existing, &patch, if_match)?;
        strip_named_field(&mut patch, version.as_ref().map(|(f, _)| f.as_str()));
        authorize_writable_fields(&self.policy, principal, resource, &patch)?;
        let patch_obj = patch.as_object().cloned().unwrap_or_default();

        // Columns the caller's record scope depends on must not be cleared by an
        // omitted field, or the legal write would eject the row from its scope.
        let mut scope_keys: BTreeSet<String> =
            scope_column_keys(&self.policy.record_scope(principal, resource));
        // Ownership must survive a replace even when scope is All/attr-based.
        scope_keys.insert(self.policy.owner_field().to_string());

        let mut data = existing.data.as_object().cloned().unwrap_or_default();
        for field_spec in &resource.fields {
            let field = field_spec.key.as_str();
            if field == "id" || !is_safe_identifier(field) {
                continue;
            }
            // Version is server-managed: skip replace/clear, set below.
            if Some(field) == version.as_ref().map(|(f, _)| f.as_str()) {
                continue;
            }
            let writable = self
                .policy
                .authorize_field(principal, resource, field)
                .allowed();
            if !writable {
                continue;
            }
            match patch_obj.get(field) {
                Some(value) => {
                    data.insert(field.to_string(), value.clone());
                }
                None if scope_keys.contains(field) => {}
                None => {
                    data.insert(field.to_string(), Value::Null);
                }
            }
        }

        let mut record = Record {
            id: id.clone(),
            data: Value::Object(data),
        };
        if let Some(spec) = self.specs.get(resource_id) {
            let empty = BTreeMap::new();
            let validators = self.field_validators.get(resource_id).unwrap_or(&empty);
            record.data = validate_update_record(
                spec,
                validators,
                principal,
                &existing.data,
                &record.data,
                true,
            )?;
        }
        if let Some((field, stored)) = &version {
            if let Some(obj) = record.data.as_object_mut() {
                obj.insert(field.clone(), json!(stored + 1));
            }
        }
        authorize_view(&self.policy, principal, resource, &record)?;
        let before = existing.data.clone();
        let guard_owned: Option<(String, Value)> = version
            .as_ref()
            .map(|(field, stored)| (field.clone(), json!(*stored)));
        let provider = provider.clone();
        if self.uow.is_some() {
            let mut tx = self.begin_uow().await?;
            let guard = guard_owned
                .as_ref()
                .map(|(field, value)| (field.as_str(), value));
            if let Err(e) = provider.update_if_in(tx.as_ref(), &record, guard).await {
                let _ = tx.rollback().await;
                return Err(e);
            }
            if let Err(e) = self
                .emit_audit_in(
                    tx.as_ref(),
                    principal,
                    resource_id,
                    Some(record.id.0.clone()),
                    "update",
                    Some(before),
                    Some(record.data.clone()),
                )
                .await
            {
                let _ = tx.rollback().await;
                return Err(e);
            }
            if let Some(outbox) = &self.outbox {
                if let Err(e) = outbox
                    .append_in(
                        tx.as_ref(),
                        PendingEvent::new(
                            principal_tenant_scope(principal)?,
                            format!("{resource_id}.updated"),
                            record.data.clone(),
                        ),
                    )
                    .await
                {
                    let _ = tx.rollback().await;
                    return Err(AdminError::Message(e.to_string()));
                }
            }
            tx.commit().await.map_err(AdminError::from)?;
        } else {
            let guard = guard_owned
                .as_ref()
                .map(|(field, value)| (field.as_str(), value));
            provider.update_if(&record, guard).await?;
            self.emit_audit(
                principal,
                resource_id,
                Some(record.id.0.clone()),
                "update",
                Some(before),
                Some(record.data.clone()),
            )
            .await?;
        }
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
        if is_soft_deleted(resource, &existing) {
            return Err(AdminError::RecordNotFound);
        }
        let decision =
            authorize_action(&self.policy, principal, resource, "delete", Some(&existing))?;
        self.enforce_write_obligations(&decision)?;
        let before = existing.data.clone();
        let soft_field = resource.soft_delete_field.clone();
        let provider = provider.clone();
        if self.uow.is_some() {
            let mut tx = self.begin_uow().await?;
            let after = if let Some(field) = soft_field {
                let mut data = existing.data;
                if let Some(obj) = data.as_object_mut() {
                    obj.insert(field, serde_json::json!(true));
                }
                let record = Record {
                    id: id.clone(),
                    data,
                };
                if let Err(e) = provider.update_in(tx.as_ref(), &record).await {
                    let _ = tx.rollback().await;
                    return Err(e);
                }
                Some(record.data)
            } else if let Err(e) = provider.delete_in(tx.as_ref(), id).await {
                let _ = tx.rollback().await;
                return Err(e);
            } else {
                None
            };
            if let Err(e) = self
                .emit_audit_in(
                    tx.as_ref(),
                    principal,
                    resource_id,
                    Some(id.0.clone()),
                    "delete",
                    Some(before),
                    after.clone(),
                )
                .await
            {
                let _ = tx.rollback().await;
                return Err(e);
            }
            if let Some(outbox) = &self.outbox {
                let payload = after.clone().unwrap_or_else(|| json!({ "id": id.0 }));
                if let Err(e) = outbox
                    .append_in(
                        tx.as_ref(),
                        PendingEvent::new(
                            principal_tenant_scope(principal)?,
                            format!("{resource_id}.deleted"),
                            payload,
                        ),
                    )
                    .await
                {
                    let _ = tx.rollback().await;
                    return Err(AdminError::Message(e.to_string()));
                }
            }
            tx.commit().await.map_err(AdminError::from)?;
        } else if let Some(field) = soft_field {
            let mut data = existing.data;
            if let Some(obj) = data.as_object_mut() {
                obj.insert(field, serde_json::json!(true));
            }
            let record = Record {
                id: id.clone(),
                data,
            };
            provider.update(&record).await?;
            self.emit_audit(
                principal,
                resource_id,
                Some(id.0.clone()),
                "delete",
                Some(before),
                Some(record.data.clone()),
            )
            .await?;
        } else {
            provider.delete(id).await?;
            self.emit_audit(
                principal,
                resource_id,
                Some(id.0.clone()),
                "delete",
                Some(before),
                None,
            )
            .await?;
        }
        Ok(())
    }

    /// Best-effort batch delete: each id goes through the same authorization,
    /// soft-delete and audit path as a single delete. Returns
    /// `(deleted, [(id, error)])`; an unauthorized/unknown row does not abort
    /// the rest.
    pub async fn delete_many(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        ids: &[String],
    ) -> AdminResult<(usize, Vec<(String, String)>)> {
        if ids.is_empty() {
            return Err(AdminError::Message("ids must not be empty".into()));
        }
        if ids.len() > BATCH_LIMIT {
            return Err(AdminError::Message(format!(
                "too many ids (max {BATCH_LIMIT})"
            )));
        }
        let mut deleted = 0;
        let mut failed = Vec::new();
        for id in ids {
            match self
                .delete(principal, resource_id, &RecordId::new(id.clone()))
                .await
            {
                Ok(()) => deleted += 1,
                Err(e) => failed.push((id.clone(), e.to_string())),
            }
        }
        Ok((deleted, failed))
    }

    /// Recycle-bin list: soft-deleted rows only (requires the resource's
    /// `delete` action and the same scope/field rules as `list`).
    pub async fn list_deleted(
        &self,
        principal: &AdminPrincipal,
        query: UserQuery,
    ) -> AdminResult<ListPage> {
        let resource = self.resource(&query.resource_id)?;
        let Some(field) = resource.soft_delete_field.clone() else {
            return Err(AdminError::Message(
                "soft delete is not enabled for this resource".into(),
            ));
        };
        let action = self.policy.can_action(principal, resource, "delete");
        if !action.allowed() {
            return Err(AdminError::Forbidden(action.reason_code));
        }
        let mut secured = secure_query(&self.policy, principal, resource, query)?;
        secured.push_eq_filter(field, forge_data::Value::Bool(true));
        let mut page = self.provider(secured.resource_id())?.list(&secured).await?;
        page.items = project_list(&self.policy, principal, resource, page.items);
        Ok(page)
    }

    /// Undo a soft delete (requires the `delete` action).
    pub async fn restore(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        id: &RecordId,
    ) -> AdminResult<()> {
        let resource = self.resource(resource_id)?;
        let Some(field) = resource.soft_delete_field.clone() else {
            return Err(AdminError::Message(
                "soft delete is not enabled for this resource".into(),
            ));
        };
        let provider = self.provider(resource_id)?;
        let existing = provider.find(id).await?.ok_or(AdminError::RecordNotFound)?;
        let decision =
            authorize_action(&self.policy, principal, resource, "delete", Some(&existing))?;
        self.enforce_write_obligations(&decision)?;
        let before = existing.data.clone();
        let mut data = existing.data;
        if let Some(obj) = data.as_object_mut() {
            obj.insert(field, serde_json::json!(false));
        }
        let record = Record {
            id: id.clone(),
            data,
        };
        provider.update(&record).await?;
        self.emit_audit(
            principal,
            resource_id,
            Some(id.0.clone()),
            "restore",
            Some(before),
            Some(record.data.clone()),
        )
        .await?;
        Ok(())
    }

    /// Permanently remove a row (recycle-bin purge; requires the `delete` action).
    pub async fn purge(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        id: &RecordId,
    ) -> AdminResult<()> {
        let resource = self.resource(resource_id)?;
        if resource.soft_delete_field.is_none() {
            return Err(AdminError::Message(
                "soft delete is not enabled for this resource".into(),
            ));
        }
        let provider = self.provider(resource_id)?;
        let existing = provider.find(id).await?.ok_or(AdminError::RecordNotFound)?;
        let decision =
            authorize_action(&self.policy, principal, resource, "delete", Some(&existing))?;
        self.enforce_write_obligations(&decision)?;
        let before = existing.data.clone();
        provider.delete(id).await?;
        self.emit_audit(
            principal,
            resource_id,
            Some(id.0.clone()),
            "purge",
            Some(before),
            None,
        )
        .await?;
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
        if is_soft_deleted(resource, &record) {
            return Err(AdminError::RecordNotFound);
        }
        let decision = authorize_action(&self.policy, principal, resource, action, Some(&record))?;
        self.enforce_write_obligations(&decision)?;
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
        .await?;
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

    pub async fn list_audit_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Vec<crate::audit::AuditEntry> {
        match &self.audit {
            Some(s) => s.list_page(offset, limit).await,
            None => Vec::new(),
        }
    }

    pub async fn audit_count(&self) -> u64 {
        match &self.audit {
            Some(s) => s.count_all().await.unwrap_or(0),
            None => 0,
        }
    }

    /// Audit read with `audit.read` permission, resource access, record scope, and field projection.
    ///
    /// Returns `(page, total)`. `total` is the sink row count when filters are empty;
    /// with filters it is the authorized match count within the scanned window.
    pub async fn list_audit_authorized(
        &self,
        principal: &AdminPrincipal,
        limit: usize,
    ) -> AdminResult<Vec<crate::audit::AuditEntry>> {
        Ok(self
            .list_audit_authorized_page(principal, 0, limit, 500)
            .await?
            .0)
    }

    /// Paginated / exportable audit read. `max_limit` caps a single response (list=500, export=10000).
    pub async fn list_audit_authorized_page(
        &self,
        principal: &AdminPrincipal,
        offset: usize,
        limit: usize,
        max_limit: usize,
    ) -> AdminResult<(Vec<crate::audit::AuditEntry>, u64)> {
        self.list_audit_authorized_page_filtered(
            principal,
            AuditFilter::default(),
            offset,
            limit,
            max_limit,
        )
        .await
    }

    /// Authorized audit page with client filters. Resource access is translated
    /// into the sink query so recent rows from denied resources cannot starve
    /// an otherwise valid page.
    pub async fn list_audit_authorized_page_filtered(
        &self,
        principal: &AdminPrincipal,
        filter: AuditFilter,
        offset: usize,
        limit: usize,
        max_limit: usize,
    ) -> AdminResult<(Vec<crate::audit::AuditEntry>, u64)> {
        if !principal.has_permission("audit.read") {
            return Err(AdminError::Forbidden("audit_read_denied"));
        }
        let max_limit = max_limit.clamp(1, 10_000);
        let limit = limit.clamp(1, max_limit);
        let offset = offset.min(10_000);

        let allowed_resources: Vec<&AdminResourceSpec> = self
            .specs
            .values()
            .filter(|resource| {
                self.policy
                    .can_access_resource(principal, resource)
                    .allowed()
            })
            .collect();
        let allowed_ids: Vec<String> = allowed_resources
            .iter()
            .map(|resource| resource.id.clone())
            .collect();
        if allowed_ids.is_empty()
            || filter
                .resource_id
                .as_ref()
                .is_some_and(|id| !allowed_ids.iter().any(|allowed| allowed == id))
        {
            return Ok((Vec::new(), 0));
        }

        let Some(sink) = &self.audit else {
            return Ok((Vec::new(), 0));
        };
        let sink_filter = AuditFilter {
            allowed_resource_ids: Some(allowed_ids),
            ..filter
        };
        let record_scope_unbounded = allowed_resources
            .iter()
            .all(|resource| self.policy.record_scope(principal, resource) == RecordScope::All);
        if record_scope_unbounded {
            let (entries, total) = sink
                .query_page(&sink_filter, offset, limit)
                .await
                .map_err(|error| AdminError::Message(format!("audit query failed: {error}")))?;
            let entries = entries
                .into_iter()
                .filter_map(|entry| self.authorize_and_project_audit(principal, entry))
                .collect();
            return Ok((entries, total));
        }

        // Record-level scopes still require row policy evaluation. The sink has
        // already removed denied resources and client-filter misses.
        let fetch = (offset.saturating_add(limit).saturating_mul(8)).clamp(limit, 10_000);
        let (raw, sink_total) = sink
            .query_page(&sink_filter, 0, fetch)
            .await
            .map_err(|error| AdminError::Message(format!("audit query failed: {error}")))?;
        let mut matched = Vec::new();
        for entry in raw {
            if let Some(entry) = self.authorize_and_project_audit(principal, entry) {
                matched.push(entry);
            }
        }
        let total = if matched.len() < fetch {
            matched.len() as u64
        } else {
            sink_total.max(matched.len() as u64)
        };
        let page = matched.into_iter().skip(offset).take(limit).collect();
        Ok((page, total))
    }

    fn authorize_and_project_audit(
        &self,
        principal: &AdminPrincipal,
        mut entry: AuditEntry,
    ) -> Option<AuditEntry> {
        let Ok(resource) = self.resource(&entry.resource_id) else {
            return None;
        };
        if !self
            .policy
            .can_access_resource(principal, resource)
            .allowed()
        {
            return None;
        }
        let payload = entry.after.as_ref().or(entry.before.as_ref());
        if let Some(data) = payload {
            let record = Record {
                id: RecordId::new(entry.record_id.clone().unwrap_or_default()),
                data: data.clone(),
            };
            if authorize_view(&self.policy, principal, resource, &record).is_err() {
                return None;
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
        Some(entry)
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

    /// AdminJS-style access check for a resource action.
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

/// Generic in-memory JSON provider (tests / thin examples).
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

    fn find_many<'a>(&'a self, ids: &'a [RecordId]) -> AdminProviderFuture<'a, Vec<Record>> {
        Box::pin(async move {
            let rows = self.rows.lock().expect("poison");
            let mut out = Vec::with_capacity(ids.len());
            let mut seen = BTreeSet::new();
            for id in ids {
                if !seen.insert(id.0.clone()) {
                    continue;
                }
                if let Some(data) = rows.get(&id.0) {
                    out.push(Record {
                        id: id.clone(),
                        data: data.clone(),
                    });
                }
            }
            Ok(out)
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

    fn update_if<'a>(
        &'a self,
        record: &'a Record,
        guard: Option<(&'a str, &'a Value)>,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            let mut rows = self.rows.lock().expect("poison");
            if !rows.contains_key(&record.id.0) {
                return Err(AdminError::RecordNotFound);
            }
            if let Some((field, expected)) = guard {
                let matches = rows
                    .get(&record.id.0)
                    .and_then(|current| current.get(field))
                    == Some(expected);
                if !matches {
                    return Err(AdminError::Conflict("version mismatch".into()));
                }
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

/// MemoryDatabase-backed provider for transactional unit-of-work tests.
#[derive(Clone)]
pub struct MemoryKvProvider {
    db: MemoryDatabase,
}

impl MemoryKvProvider {
    pub fn new(db: MemoryDatabase) -> Self {
        Self { db }
    }

    fn row_to_record(id: String, row: forge_data::Row) -> Record {
        let mut map = serde_json::Map::new();
        for (k, v) in &row.columns {
            if k == "id" {
                continue;
            }
            map.insert(k.clone(), data_value_to_json(v.clone()));
        }
        map.insert("id".into(), json!(id.clone()));
        Record {
            id: RecordId::new(id),
            data: Value::Object(map),
        }
    }
}

fn data_value_to_json(value: DataValue) -> Value {
    match value {
        DataValue::Null => Value::Null,
        DataValue::Bool(b) => Value::Bool(b),
        DataValue::I64(n) => json!(n),
        DataValue::F64(f) => json!(f),
        DataValue::String(s) => Value::String(s),
        DataValue::Json(j) => j,
    }
}

fn is_domain_key(key: &str) -> bool {
    !key.starts_with("audit:") && !key.starts_with("outbox:")
}

impl ResourceDataProvider for MemoryKvProvider {
    fn list<'a>(&'a self, query: &'a SecuredQuery) -> AdminProviderFuture<'a, ListPage> {
        Box::pin(async move {
            if matches!(query.scope(), RecordScope::None) {
                return Ok(ListPage {
                    items: vec![],
                    total: 0,
                });
            }
            let rows = self
                .db
                .fetch_all(Statement::new("SELECT", vec![]))
                .await
                .map_err(AdminError::from)?;
            let out: Vec<Record> = rows
                .into_iter()
                .filter_map(|row| {
                    let id = row.get("id").and_then(|v| match v {
                        DataValue::String(s) if is_domain_key(s) => Some(s.clone()),
                        _ => None,
                    })?;
                    Some(MemoryKvProvider::row_to_record(id, row))
                })
                .collect();
            Ok(page_records(out, query))
        })
    }

    fn find<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, Option<Record>> {
        Box::pin(async move {
            let row = self
                .db
                .fetch_one(Statement::new("GET", vec![DataValue::String(id.0.clone())]))
                .await
                .map_err(AdminError::from)?;
            Ok(row.map(|r| MemoryKvProvider::row_to_record(id.0.clone(), r)))
        })
    }

    fn create(&self, record: Record) -> AdminProviderFuture<'_, ()> {
        Box::pin(async move {
            self.db
                .execute(Statement::new(
                    "INSERT",
                    vec![
                        DataValue::String(record.id.0.clone()),
                        DataValue::Json(record.data),
                    ],
                ))
                .await
                .map_err(AdminError::from)?;
            Ok(())
        })
    }

    fn create_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        record: Record,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            tx.execute(Statement::new(
                "INSERT",
                vec![
                    DataValue::String(record.id.0.clone()),
                    DataValue::Json(record.data),
                ],
            ))
            .await
            .map_err(AdminError::from)?;
            Ok(())
        })
    }

    fn update<'a>(&'a self, record: &'a Record) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            // MemoryDatabase has no UPDATE; delete+insert.
            self.db
                .execute(Statement::new(
                    "DELETE",
                    vec![DataValue::String(record.id.0.clone())],
                ))
                .await
                .map_err(AdminError::from)?;
            self.db
                .execute(Statement::new(
                    "INSERT",
                    vec![
                        DataValue::String(record.id.0.clone()),
                        DataValue::Json(record.data.clone()),
                    ],
                ))
                .await
                .map_err(AdminError::from)?;
            Ok(())
        })
    }

    fn update_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        record: &'a Record,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            tx.execute(Statement::new(
                "DELETE",
                vec![DataValue::String(record.id.0.clone())],
            ))
            .await
            .map_err(AdminError::from)?;
            tx.execute(Statement::new(
                "INSERT",
                vec![
                    DataValue::String(record.id.0.clone()),
                    DataValue::Json(record.data.clone()),
                ],
            ))
            .await
            .map_err(AdminError::from)?;
            Ok(())
        })
    }

    fn delete<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            self.db
                .execute(Statement::new(
                    "DELETE",
                    vec![DataValue::String(id.0.clone())],
                ))
                .await
                .map_err(AdminError::from)?;
            Ok(())
        })
    }

    fn delete_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        id: &'a RecordId,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            tx.execute(Statement::new(
                "DELETE",
                vec![DataValue::String(id.0.clone())],
            ))
            .await
            .map_err(AdminError::from)?;
            Ok(())
        })
    }

    fn update_if_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        record: &'a Record,
        guard: Option<(&'a str, &'a Value)>,
    ) -> AdminProviderFuture<'a, ()> {
        Box::pin(async move {
            if let Some((field, expected)) = guard {
                let current = tx
                    .fetch_one(Statement::new(
                        "GET",
                        vec![DataValue::String(record.id.0.clone())],
                    ))
                    .await
                    .map_err(AdminError::from)?
                    .ok_or(AdminError::RecordNotFound)?;
                let matches = current
                    .get(field)
                    .map(|v| data_value_to_json(v.clone()))
                    .as_ref()
                    == Some(expected);
                if !matches {
                    return Err(AdminError::Conflict("version mismatch".into()));
                }
            }
            self.update_in(tx, record).await
        })
    }
}

/// Notes demo/test helper   thin wrapper over [`MemoryJsonStore`].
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

    /// `extra` = app-defined row fields (e.g. `[("site", "a")]`)   not framework org types.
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
            "vault_hint": "server-secret",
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

/// JSON object containing only keys whose values changed (or were added) from `before`   `after`.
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
pub fn notes_resource() -> AdminResourceSpec {
    let mut spec = AdminResourceSpec::new("notes", "notes.access")
        .named_action("create", "notes.create")
        .named_action("update", "notes.update")
        .named_action("delete", "notes.delete")
        .named_action("publish", "notes.publish")
        .text_fields([
            "id",
            "owner_id",
            "title",
            "published",
            "internal_score",
            "site",
            "vault_hint",
            "tenant_id",
        ])
        .with_field_kind("published", FieldKind::Bool)
        .with_field_kind("internal_score", FieldKind::Int)
        .field_read_permission("internal_score", "notes.field.internal_score");
    if let Some(field) = spec.fields.iter_mut().find(|f| f.key == "vault_hint") {
        *field = forge_contracts::admin::FieldSpec::text("vault_hint").hidden();
    }
    spec
}
