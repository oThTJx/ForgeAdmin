//! OIDC login bridge: a verified ID token decides JIT provisioning through the
//! same policy SCIM uses (`jit_decide`), so both identity paths agree.

pub use forge_module_system::oidc::{
    decide_login, JitDecision, OidcLogin, OidcLoginRejection,
};

/// The policy itself lives in `forge_module_system::oidc` so SCIM and OIDC stay
/// on one implementation; this module keeps the host-facing name and tests.

#[cfg(test)]
mod tests {
    use super::*;
    use forge_auth_oidc::OidcClaims;
    use forge_kernel::core::{AttrMap, Identity};

    fn claims(email: Option<&str>) -> OidcClaims {
        let mut attrs = AttrMap::new();
        if let Some(email) = email {
            attrs.insert("email", email);
        }
        OidcClaims {
            subject: "sub-1".into(),
            email: email.map(str::to_string),
            identity: Identity {
                user_id: Some("sub-1".into()),
                entry: None,
                attrs,
                perm_version: 0,
            },
        }
    }

    #[test]
    fn a_matching_domain_provisions_into_the_bound_tenant() {
        let login = decide_login(&claims(Some("ada@acme.test")), "t1", "acme.test", false)
            .expect("provision");
        assert_eq!(login.decision, JitDecision::Provision("t1".into()));
        assert_eq!(login.email.as_deref(), Some("ada@acme.test"));
        assert_eq!(login.identity.user_id.as_deref(), Some("sub-1"));
    }

    #[test]
    fn an_existing_member_is_not_re_provisioned() {
        let login = decide_login(&claims(Some("ada@acme.test")), "t1", "acme.test", true)
            .expect("member");
        assert_eq!(login.decision, JitDecision::ExistingMember);
    }

    #[test]
    fn rejections_are_explicit_and_never_provision() {
        assert_eq!(
            decide_login(&claims(None), "t1", "acme.test", false).unwrap_err(),
            OidcLoginRejection::MissingEmail
        );
        assert_eq!(
            decide_login(&claims(Some("ada@other.test")), "t1", "acme.test", false).unwrap_err(),
            OidcLoginRejection::DomainMismatch
        );
        assert_eq!(
            decide_login(&claims(Some("ada@acme.test")), "", "acme.test", false).unwrap_err(),
            OidcLoginRejection::NoTenant
        );
        // Case-insensitive domains still match.
        assert!(decide_login(&claims(Some("ada@ACME.test")), "t1", "acme.test", false).is_ok());
    }
}
