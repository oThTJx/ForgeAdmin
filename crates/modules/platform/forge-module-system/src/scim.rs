//! SCIM provisioning, JIT tenant binding and MFA policy (W7-5).
//!
//! These are the pure decisions behind the SCIM endpoint and SSO callbacks:
//! idempotent by external id, deactivation always revokes sessions, JIT only
//! provisions inside the tenant that owns the IdP, and MFA treats platform
//! administrators as a separate decision from members.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScimUser {
    pub external_id: String,
    pub user_name: String,
    pub email: String,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScimError {
    MissingExternalId,
    MissingTenant,
}

impl ScimError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingExternalId => "scim_external_id_required",
            Self::MissingTenant => "scim_tenant_required",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScimPlan {
    pub action: &'static str,
    pub external_id: String,
    pub must_revoke_sessions: bool,
}

/// Decide what a SCIM upsert should do. Replaying the same payload is safe: the
/// action is derived from current state, never from a counter.
pub fn plan_scim_user(
    existing: &[ScimUser],
    incoming: &ScimUser,
) -> Result<ScimPlan, ScimError> {
    if incoming.external_id.trim().is_empty() {
        return Err(ScimError::MissingExternalId);
    }
    let known = existing
        .iter()
        .find(|user| user.external_id == incoming.external_id);
    let action = if known.is_none() {
        if incoming.active {
            "create"
        } else {
            "deactivate"
        }
    } else if incoming.active {
        "update"
    } else {
        "deactivate"
    };
    Ok(ScimPlan {
        action,
        external_id: incoming.external_id.clone(),
        must_revoke_sessions: !incoming.active,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JitDecision {
    Provision(String),
    ExistingMember,
    RejectDomain,
    RejectNoTenant,
}

/// JIT provisioning is bound to the tenant that owns the IdP and its verified
/// domain; anything else is rejected rather than provisioned into a guess.
pub fn jit_decide(
    bound_tenant: &str,
    verified_domain: &str,
    email: &str,
    already_member: bool,
) -> JitDecision {
    if bound_tenant.trim().is_empty() {
        return JitDecision::RejectNoTenant;
    }
    let Some((_, domain)) = email.rsplit_once('@') else {
        return JitDecision::RejectDomain;
    };
    if !verified_domain.eq_ignore_ascii_case(domain) {
        return JitDecision::RejectDomain;
    }
    if already_member {
        JitDecision::ExistingMember
    } else {
        JitDecision::Provision(bound_tenant.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MfaPolicy {
    pub members_required: bool,
    pub platform_admins_required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MfaRequirement {
    None,
    /// Members must enrol a factor before using the tenant surface.
    MemberEnrollment,
    /// Platform administrators use the separate deployment-level step-up.
    PlatformAdminStepUp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScimRecord {
    pub tenant_id: String,
    pub external_id: String,
    pub user_id: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScimOutcome {
    pub action: &'static str,
    pub user_id: String,
    pub revoke_sessions: bool,
}

/// Tenant-scoped SCIM directory. Applying the same payload twice updates the
/// same member instead of creating a duplicate, and deactivation reports that
/// sessions must be revoked.
#[derive(Debug, Default)]
pub struct MemoryScimDirectory {
    rows: std::collections::BTreeMap<(String, String), ScimRecord>,
    next_user: u64,
}

impl MemoryScimDirectory {
    pub fn apply(
        &mut self,
        tenant_id: &str,
        payload: &ScimUser,
    ) -> Result<ScimOutcome, ScimError> {
        let tenant_id = tenant_id.trim();
        if tenant_id.is_empty() {
            return Err(ScimError::MissingTenant);
        }
        let existing: Vec<ScimUser> = self
            .rows
            .iter()
            .filter(|((tenant, _), _)| tenant == tenant_id)
            .map(|((_, external_id), record)| ScimUser {
                external_id: external_id.clone(),
                user_name: String::new(),
                email: String::new(),
                active: record.active,
            })
            .collect();
        let plan = plan_scim_user(&existing, payload)?;
        let key = (tenant_id.to_string(), payload.external_id.clone());
        let user_id = match self.rows.get(&key) {
            Some(record) => record.user_id.clone(),
            None => {
                self.next_user = self.next_user.saturating_add(1);
                format!("scim-{tenant_id}-{}", self.next_user)
            }
        };
        self.rows.insert(
            key,
            ScimRecord {
                tenant_id: tenant_id.to_string(),
                external_id: payload.external_id.clone(),
                user_id: user_id.clone(),
                active: payload.active,
            },
        );
        Ok(ScimOutcome {
            action: plan.action,
            user_id,
            revoke_sessions: plan.must_revoke_sessions,
        })
    }

    pub fn record(&self, tenant_id: &str, external_id: &str) -> Option<&ScimRecord> {
        self.rows
            .get(&(tenant_id.to_string(), external_id.to_string()))
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Async seam used by the HTTP endpoint; a Pg implementation and the in-memory
/// one are interchangeable.
pub type ScimFuture<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = crate::catalog::CatalogResult<ScimOutcome>> + Send + 'a>>;

pub trait ScimStore: Send + Sync {
    fn scim_apply<'a>(&'a self, tenant_id: &'a str, payload: &'a ScimUser) -> ScimFuture<'a>;
}

/// In-memory `ScimStore` for tests and single-process hosts.
#[derive(Debug, Default)]
pub struct MemoryScimStore {
    directory: std::sync::Mutex<MemoryScimDirectory>,
}

impl ScimStore for MemoryScimStore {
    fn scim_apply<'a>(&'a self, tenant_id: &'a str, payload: &'a ScimUser) -> ScimFuture<'a> {
        Box::pin(async move {
            let mut directory = self.directory.lock().expect("scim directory");
            directory
                .apply(tenant_id, payload)
                .map_err(|error| error.as_str().to_string())
        })
    }
}

impl MfaPolicy {
    pub fn requirement(&self, is_platform_admin: bool) -> MfaRequirement {
        if is_platform_admin {
            if self.platform_admins_required {
                MfaRequirement::PlatformAdminStepUp
            } else {
                MfaRequirement::None
            }
        } else if self.members_required {
            MfaRequirement::MemberEnrollment
        } else {
            MfaRequirement::None
        }
    }
}
