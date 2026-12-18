//! Support impersonation planning (W6 Task 50 / 6b).
//!
//! The HTTP handlers stay thin: authorization, defaults and the audit payload
//! are decided here so they can be tested without a router, a database or a
//! clock.

use forge_auth::{ImpersonationGrant, TenantBinding};
use forge_web_axum::WebError;
use serde::Deserialize;

/// Default lifetime of one impersonation session.
pub const DEFAULT_IMPERSONATION_TTL_SECS: u64 = 900;

#[derive(Debug, Clone, Deserialize)]
pub struct ImpersonationRequest {
    pub tenant_id: String,
    #[serde(default)]
    pub tenant_product_id: Option<String>,
    pub reason: String,
    pub ticket: String,
    /// Writes are opt-in: absent means read-only.
    #[serde(default)]
    pub read_only: Option<bool>,
    #[serde(default)]
    pub ttl_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpersonationAudit {
    pub action: &'static str,
    pub actor_user_id: String,
    pub subject_tenant: String,
    pub subject_tenant_product: Option<String>,
    pub reason: String,
    pub ticket: String,
    pub read_only: bool,
    pub expires_at_unix: u64,
}

#[derive(Debug, Clone)]
pub struct ImpersonationStart {
    pub binding: TenantBinding,
    pub grant: ImpersonationGrant,
    pub audit: ImpersonationAudit,
}

pub fn plan_start(
    actor_user_id: &str,
    is_platform_admin: bool,
    request: &ImpersonationRequest,
    now_unix: u64,
) -> Result<ImpersonationStart, WebError> {
    if !is_platform_admin {
        return Err(WebError::Forbidden(
            "impersonation_platform_admin_only".into(),
        ));
    }
    let tenant_id = request.tenant_id.trim().to_string();
    if tenant_id.is_empty() {
        return Err(WebError::BadRequest(
            "impersonation_tenant_required".into(),
        ));
    }
    let binding = TenantBinding::tenant(tenant_id.clone());
    let tenant_product_id = request
        .tenant_product_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string);
    let read_only = request.read_only.unwrap_or(true);
    let ttl_secs = request.ttl_secs.unwrap_or(DEFAULT_IMPERSONATION_TTL_SECS);
    let grant = ImpersonationGrant::new(
        actor_user_id.to_string(),
        tenant_id.clone(),
        tenant_product_id.clone(),
        &request.reason,
        &request.ticket,
        read_only,
        now_unix,
        ttl_secs,
    )
    .map_err(|error| WebError::BadRequest(error.as_str().into()))?;
    let audit = ImpersonationAudit {
        action: "impersonation.start",
        actor_user_id: actor_user_id.to_string(),
        subject_tenant: tenant_id,
        subject_tenant_product: tenant_product_id,
        reason: grant.reason.clone(),
        ticket: grant.ticket.clone(),
        read_only,
        expires_at_unix: grant.expires_at_unix,
    };
    Ok(ImpersonationStart {
        binding,
        grant,
        audit,
    })
}

pub fn plan_end(grant: &ImpersonationGrant) -> ImpersonationAudit {
    ImpersonationAudit {
        action: "impersonation.end",
        actor_user_id: grant.actor_user_id.clone(),
        subject_tenant: grant.tenant_id.clone(),
        subject_tenant_product: grant.tenant_product_id.clone(),
        reason: grant.reason.clone(),
        ticket: grant.ticket.clone(),
        read_only: grant.read_only,
        expires_at_unix: grant.expires_at_unix,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(read_only: Option<bool>, ttl: Option<u64>) -> ImpersonationRequest {
        ImpersonationRequest {
            tenant_id: "acme".into(),
            tenant_product_id: Some(" acme:mall ".into()),
            reason: "support ticket".into(),
            ticket: "T-1".into(),
            read_only,
            ttl_secs: ttl,
        }
    }

    #[test]
    fn only_platform_admins_may_impersonate() {
        let error = plan_start("actor", false, &request(None, None), 1_000).unwrap_err();
        assert!(matches!(error, WebError::Forbidden(_)), "{error:?}");
    }

    #[test]
    fn writes_are_read_only_by_default_and_ttl_is_bounded() {
        let start = plan_start("actor", true, &request(None, None), 1_000).unwrap();
        assert!(start.grant.read_only);
        assert_eq!(
            start.grant.expires_at_unix,
            1_000 + DEFAULT_IMPERSONATION_TTL_SECS
        );
        assert_eq!(start.binding.as_tenant_id(), Some("acme"));

        let error = plan_start("actor", true, &request(Some(false), Some(3_601)), 0)
            .unwrap_err();
        assert!(matches!(error, WebError::BadRequest(_)), "{error:?}");
    }

    #[test]
    fn audit_payload_names_actor_subject_and_ticket() {
        let start = plan_start("actor", true, &request(Some(false), Some(60)), 1_000).unwrap();
        let audit = &start.audit;
        assert_eq!(audit.action, "impersonation.start");
        assert_eq!(audit.actor_user_id, "actor");
        assert_eq!(audit.subject_tenant, "acme");
        assert_eq!(audit.subject_tenant_product.as_deref(), Some("acme:mall"));
        assert_eq!(audit.ticket, "T-1");
        assert!(!audit.read_only);

        let end = plan_end(&start.grant);
        assert_eq!(end.action, "impersonation.end");
        assert_eq!(end.actor_user_id, "actor");
    }
}
