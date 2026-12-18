use crate::error::JobResult;
use forge_kernel::context::JobContext;
use forge_kernel::core::{AuthorizationDecision, Identity};
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

/// Optional principal for job permission checks (ADR-002 Action dimension).
#[derive(Debug, Clone, Default)]
pub struct JobPrincipal {
    pub identity: Identity,
    pub permissions: Vec<String>,
}

impl JobPrincipal {
    pub fn new(
        user_id: impl Into<String>,
        permissions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            identity: Identity {
                user_id: Some(user_id.into()),
                entry: None,
                attrs: forge_kernel::core::AttrMap::new(),
                perm_version: 0,
            },
            permissions: permissions.into_iter().map(Into::into).collect(),
        }
    }

    pub fn anonymous() -> Self {
        Self::default()
    }

    pub fn has_permission(&self, code: &str) -> bool {
        forge_kernel::core::permissions_grant(self.permissions.iter().map(String::as_str), code)
    }
}

#[derive(Debug, Clone)]
pub struct JobDefinition {
    pub name: String,
    /// When `Some`, Worker requires matching permission on `JobPrincipal`.
    pub permission: Option<String>,
    pub max_attempts: u32,
    /// When false, a failed attempt is terminal (no re-enqueue).
    pub retryable: bool,
    /// Crash-safe delivery cap. `None` derives from `max_attempts`; a value
    /// below 1 is clamped to 1.
    pub max_deliveries: Option<u32>,
    /// When `Some`, a handler that exceeds this duration is cancelled and
    /// treated as a normal failure (retry/dead-letter policy applies).
    pub timeout: Option<Duration>,
}

impl JobDefinition {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            permission: None,
            max_attempts: 1,
            retryable: false,
            max_deliveries: None,
            timeout: None,
        }
    }

    pub fn permission(mut self, code: impl Into<String>) -> Self {
        self.permission = Some(code.into());
        self
    }

    pub fn max_attempts(mut self, n: u32) -> Self {
        self.max_attempts = n.max(1);
        self
    }

    pub fn max_deliveries(mut self, deliveries: u32) -> Self {
        self.max_deliveries = Some(deliveries.max(1));
        self
    }

    pub fn effective_max_deliveries(&self) -> u32 {
        self.max_deliveries
            .unwrap_or_else(|| self.max_attempts.saturating_add(2).max(2))
    }

    pub fn retryable(mut self, yes: bool) -> Self {
        self.retryable = yes;
        self
    }

    pub fn timeout(mut self, limit: Duration) -> Self {
        self.timeout = Some(limit);
        self
    }
}

pub struct JobInvokeContext<'a> {
    pub job: &'a JobContext,
    pub principal: &'a JobPrincipal,
    pub payload: Value,
    /// Trusted tenant of the dequeued envelope.
    pub tenant: forge_contracts::capability::TenantScope,
    /// Trusted TenantProduct binding of the dequeued envelope, if any.
    pub tenant_product_id: Option<String>,
}

pub type JobFuture<'a> = Pin<Box<dyn Future<Output = JobResult<Value>> + Send + 'a>>;

pub trait JobHandler: Send + Sync {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a>;
}

#[derive(Clone)]
pub struct RegisteredJob {
    pub def: JobDefinition,
    pub handler: Arc<dyn JobHandler>,
}

#[derive(Default, Clone)]
pub struct JobRegistry {
    jobs: HashMap<String, RegisteredJob>,
}

impl JobRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        def: JobDefinition,
        handler: Arc<dyn JobHandler>,
    ) -> crate::error::JobResult<()> {
        if self.jobs.contains_key(&def.name) {
            return Err(crate::error::JobError::DuplicateJob(def.name));
        }
        self.jobs
            .insert(def.name.clone(), RegisteredJob { def, handler });
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&RegisteredJob> {
        self.jobs.get(name)
    }

    /// Registered job definitions (sorted by name) for admin surfaces.
    pub fn definitions(&self) -> Vec<JobDefinition> {
        let mut defs: Vec<_> = self.jobs.values().map(|j| j.def.clone()).collect();
        defs.sort_by(|a, b| a.name.cmp(&b.name));
        defs
    }

    pub fn can_enqueue(&self, principal: &JobPrincipal, job_name: &str) -> AuthorizationDecision {
        let Some(job) = self.jobs.get(job_name) else {
            return AuthorizationDecision::deny("job_unknown");
        };
        match &job.def.permission {
            None => AuthorizationDecision::allow(),
            Some(code) if principal.has_permission(code) => AuthorizationDecision::allow(),
            Some(_) => AuthorizationDecision::deny("job_permission_denied"),
        }
    }
}
