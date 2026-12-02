//! Secured Admin custom actions (record / bulk / page).

use crate::error::{AdminError, AdminResult};
use crate::field_validation::CompiledFieldValidator;
use crate::policy::{authorize_view, AdminPolicy, AdminPrincipal};
use crate::provider::AdminRuntime;
use crate::resource::{Record, RecordId};
use crate::validation::validate_create;
use forge_contracts::admin::{ActionKind, ActionSpec, AdminResourceSpec};
use forge_contracts::web::ValidationIssue;
use forge_data::Transaction;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub type ActionFuture<'a, T> = Pin<Box<dyn Future<Output = AdminResult<T>> + Send + 'a>>;

/// Context passed to an [`ActionHandler`].
pub struct ActionContext<'a> {
    pub principal: &'a AdminPrincipal,
    pub resource_id: &'a str,
    pub action: &'a str,
    pub record: Option<&'a Record>,
    pub records: Vec<&'a Record>,
    pub input: Value,
    pub tx: Option<&'a dyn Transaction>,
}

/// Result of a successful action invocation.
#[derive(Debug, Clone)]
pub struct ActionOutcome {
    pub result: Value,
    /// Optional after-image for audit (defaults to `result`).
    pub after: Option<Value>,
}

impl ActionOutcome {
    pub fn new(result: Value) -> Self {
        Self {
            result,
            after: None,
        }
    }

    pub fn with_after(mut self, after: Value) -> Self {
        self.after = Some(after);
        self
    }
}

pub trait ActionHandler: Send + Sync {
    fn invoke<'a>(&'a self, ctx: ActionContext<'a>) -> ActionFuture<'a, ActionOutcome>;
}

#[derive(Default)]
pub(crate) struct ActionRegistry {
    handlers: HashMap<(String, String), Arc<dyn ActionHandler>>,
    idempotency: Mutex<HashMap<String, Value>>,
}

impl ActionRegistry {
    pub fn register(&mut self, resource_id: &str, action: &str, handler: Arc<dyn ActionHandler>) {
        self.handlers
            .insert((resource_id.to_string(), action.to_string()), handler);
    }

    pub fn get(&self, resource_id: &str, action: &str) -> Option<Arc<dyn ActionHandler>> {
        self.handlers
            .get(&(resource_id.to_string(), action.to_string()))
            .cloned()
    }

    pub fn idempotency_get(&self, key: &str) -> Option<Value> {
        self.idempotency
            .lock()
            .expect("poison")
            .get(key)
            .cloned()
    }

    pub fn idempotency_put(&self, key: String, value: Value) {
        self.idempotency.lock().expect("poison").insert(key, value);
    }
}

fn action_spec<'a>(spec: &'a AdminResourceSpec, name: &str) -> AdminResult<&'a ActionSpec> {
    spec.actions
        .iter()
        .find(|a| a.name == name)
        .ok_or_else(|| AdminError::UnknownAction(name.to_string()))
}

/// Actions listed in Admin metadata for this principal (hidden if inaccessible).
pub fn visible_actions<'a>(
    spec: &'a AdminResourceSpec,
    principal: &AdminPrincipal,
) -> Vec<&'a ActionSpec> {
    spec.actions
        .iter()
        .filter(|a| {
            if !a.visible {
                return false;
            }
            match &a.permission {
                Some(code) => principal.has_permission(code),
                None => false,
            }
        })
        .collect()
}

fn authorize_action_spec(principal: &AdminPrincipal, action: &ActionSpec) -> AdminResult<()> {
    let Some(code) = action.permission.as_deref() else {
        return Err(AdminError::Forbidden("action_undeclared"));
    };
    if principal.has_permission(code) {
        Ok(())
    } else {
        Err(AdminError::Forbidden("action_denied"))
    }
}

/// Filter action input to declared writable form fields, then enforce
/// constraints on the supplied values (same field validators as create).
fn sanitize_input(
    spec: &AdminResourceSpec,
    validators: &BTreeMap<String, CompiledFieldValidator>,
    principal: &AdminPrincipal,
    input: Value,
) -> AdminResult<Value> {
    let payload = input.get("data").cloned().unwrap_or(input);
    match payload {
        Value::Null => Ok(json!({})),
        Value::Object(ref o) if o.is_empty() => Ok(json!({})),
        Value::Object(_) => {
            let out = validate_create(spec, principal, &payload)?;
            let mut issues: Vec<ValidationIssue> = Vec::new();
            if let Some(obj) = out.as_object() {
                for (key, value) in obj {
                    let Some(validator) = validators.get(key) else {
                        continue;
                    };
                    if let Err(mut found) = validator.validate(value) {
                        issues.append(&mut found);
                    }
                }
            }
            if !issues.is_empty() {
                return Err(AdminError::Validation(issues));
            }
            Ok(out)
        }
        other => Err(AdminError::BadRequest(format!(
            "action input must be a JSON object, got {other}"
        ))),
    }
}

impl<P: AdminPolicy> AdminRuntime<P> {
    pub fn register_action(
        &mut self,
        resource_id: impl Into<String>,
        action: impl Into<String>,
        handler: Arc<dyn ActionHandler>,
    ) {
        self.actions
            .register(&resource_id.into(), &action.into(), handler);
    }

    pub fn visible_actions(
        &self,
        resource_id: &str,
        principal: &AdminPrincipal,
    ) -> AdminResult<Vec<&ActionSpec>> {
        Ok(visible_actions(self.spec(resource_id)?, principal))
    }

    pub async fn invoke_record_action(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        record_id: &str,
        action_name: &str,
        input: Value,
        idempotency_key: Option<&str>,
    ) -> AdminResult<Value> {
        let spec = self.spec(resource_id)?.clone();
        let action = action_spec(&spec, action_name)?.clone();
        if action.kind != ActionKind::Record {
            return Err(AdminError::BadRequest(format!(
                "action `{action_name}` is not a record action"
            )));
        }
        authorize_action_spec(principal, &action)?;
        self.maybe_idempotent_hit(&action, idempotency_key)?;

        if let Some(key) = idempotency_key {
            if action.require_idempotency {
                if let Some(cached) = self.actions.idempotency_get(key) {
                    return Ok(cached);
                }
            }
        }

        let resource = self.resource(resource_id)?;
        let provider = self.provider(resource_id)?;
        let record = provider
            .find(&RecordId::new(record_id))
            .await?
            .ok_or(AdminError::RecordNotFound)?;
        authorize_view(self.policy(), principal, resource, &record)?;

        let empty = BTreeMap::new();
        let validators = self
            .field_validators
            .get(resource_id)
            .unwrap_or(&empty);
        let input = sanitize_input(&spec, validators, principal, input)?;
        let handler = self
            .actions
            .get(resource_id, action_name)
            .ok_or_else(|| AdminError::UnknownAction(action_name.to_string()))?;

        let outcome = self
            .dispatch_custom_action(
                principal,
                resource_id,
                &action,
                Some(&record),
                vec![],
                input,
                handler.as_ref(),
                Some(record_id),
            )
            .await?;

        self.store_idempotent(&action, idempotency_key, &outcome);
        Ok(outcome)
    }

    pub async fn invoke_bulk_action(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        action_name: &str,
        ids: &[String],
        input: Value,
        idempotency_key: Option<&str>,
    ) -> AdminResult<Value> {
        let spec = self.spec(resource_id)?.clone();
        let action = action_spec(&spec, action_name)?.clone();
        if action.kind != ActionKind::Bulk {
            return Err(AdminError::BadRequest(format!(
                "action `{action_name}` is not a bulk action"
            )));
        }
        authorize_action_spec(principal, &action)?;
        self.maybe_idempotent_hit(&action, idempotency_key)?;

        if let Some(key) = idempotency_key {
            if action.require_idempotency {
                if let Some(cached) = self.actions.idempotency_get(key) {
                    return Ok(cached);
                }
            }
        }

        let resource = self.resource(resource_id)?;
        let provider = self.provider(resource_id)?;
        let mut owned = Vec::with_capacity(ids.len());
        for id in ids {
            let record = provider
                .find(&RecordId::new(id))
                .await?
                .ok_or(AdminError::RecordNotFound)?;
            authorize_view(self.policy(), principal, resource, &record)?;
            owned.push(record);
        }
        let records: Vec<&Record> = owned.iter().collect();

        let empty = BTreeMap::new();
        let validators = self
            .field_validators
            .get(resource_id)
            .unwrap_or(&empty);
        let input = sanitize_input(&spec, validators, principal, input)?;
        let handler = self
            .actions
            .get(resource_id, action_name)
            .ok_or_else(|| AdminError::UnknownAction(action_name.to_string()))?;

        let outcome = self
            .dispatch_custom_action(
                principal,
                resource_id,
                &action,
                None,
                records,
                input,
                handler.as_ref(),
                None,
            )
            .await?;

        self.store_idempotent(&action, idempotency_key, &outcome);
        Ok(outcome)
    }

    pub async fn invoke_page_action(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        action_name: &str,
        input: Value,
        idempotency_key: Option<&str>,
    ) -> AdminResult<Value> {
        let spec = self.spec(resource_id)?.clone();
        let action = action_spec(&spec, action_name)?.clone();
        if action.kind != ActionKind::Page {
            return Err(AdminError::BadRequest(format!(
                "action `{action_name}` is not a page action"
            )));
        }
        authorize_action_spec(principal, &action)?;
        self.maybe_idempotent_hit(&action, idempotency_key)?;

        if let Some(key) = idempotency_key {
            if action.require_idempotency {
                if let Some(cached) = self.actions.idempotency_get(key) {
                    return Ok(cached);
                }
            }
        }

        let empty = BTreeMap::new();
        let validators = self
            .field_validators
            .get(resource_id)
            .unwrap_or(&empty);
        let input = sanitize_input(&spec, validators, principal, input)?;
        let handler = self
            .actions
            .get(resource_id, action_name)
            .ok_or_else(|| AdminError::UnknownAction(action_name.to_string()))?;

        let outcome = self
            .dispatch_custom_action(
                principal,
                resource_id,
                &action,
                None,
                vec![],
                input,
                handler.as_ref(),
                None,
            )
            .await?;

        self.store_idempotent(&action, idempotency_key, &outcome);
        Ok(outcome)
    }

    fn maybe_idempotent_hit(
        &self,
        action: &ActionSpec,
        idempotency_key: Option<&str>,
    ) -> AdminResult<()> {
        if action.require_idempotency && idempotency_key.is_none() {
            return Err(AdminError::BadRequest(
                "Idempotency-Key required".into(),
            ));
        }
        Ok(())
    }

    fn store_idempotent(&self, action: &ActionSpec, key: Option<&str>, outcome: &Value) {
        if action.require_idempotency {
            if let Some(key) = key {
                self.actions
                    .idempotency_put(key.to_string(), outcome.clone());
            }
        }
    }

    async fn dispatch_custom_action(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
        action: &ActionSpec,
        record: Option<&Record>,
        records: Vec<&Record>,
        input: Value,
        handler: &dyn ActionHandler,
        audit_record_id: Option<&str>,
    ) -> AdminResult<Value> {
        if action.require_audit && self.audit().is_none() {
            return Err(AdminError::Message(
                "RequireAudit obligation but no audit sink configured".into(),
            ));
        }

        if action.transactional {
            let mut tx = self.begin_uow().await?;
            let ctx = ActionContext {
                principal,
                resource_id,
                action: &action.name,
                record,
                records,
                input,
                tx: Some(tx.as_ref()),
            };
            let outcome = match handler.invoke(ctx).await {
                Ok(o) => o,
                Err(e) => {
                    let _ = tx.rollback().await;
                    return Err(e);
                }
            };
            if action.require_audit {
                if let Err(e) = self
                    .emit_audit_in(
                        tx.as_ref(),
                        principal,
                        resource_id,
                        audit_record_id.map(str::to_string),
                        &action.name,
                        record.map(|r| r.data.clone()),
                        Some(
                            outcome
                                .after
                                .clone()
                                .unwrap_or_else(|| outcome.result.clone()),
                        ),
                    )
                    .await
                {
                    let _ = tx.rollback().await;
                    return Err(e);
                }
            }
            tx.commit()
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            return Ok(outcome.result);
        }

        let ctx = ActionContext {
            principal,
            resource_id,
            action: &action.name,
            record,
            records,
            input,
            tx: None,
        };
        let outcome = handler.invoke(ctx).await?;
        if action.require_audit {
            self.emit_audit(
                principal,
                resource_id,
                audit_record_id.map(str::to_string),
                &action.name,
                record.map(|r| r.data.clone()),
                Some(
                    outcome
                        .after
                        .clone()
                        .unwrap_or_else(|| outcome.result.clone()),
                ),
            )
            .await?;
        }
        Ok(outcome.result)
    }
}
