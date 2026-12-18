//! Control-plane ingress policy (12-17 design §13, W6 Task 49).
//!
//! One binary serves the platform console and tenant surfaces. When an admin
//! host is configured, the control plane is reachable only through that host,
//! optionally restricted by an IP allowlist; platform administrators may also
//! be required to complete MFA. All decisions are pure functions so the policy
//! is testable without a running HTTP stack.

use ipnet::IpNet;
use std::net::IpAddr;

pub const ADMIN_HOST_ENV: &str = "FORGE_ADMIN_HOST";
pub const ADMIN_IP_ALLOWLIST_ENV: &str = "FORGE_ADMIN_IP_ALLOWLIST";
pub const ADMIN_REQUIRE_MFA_ENV: &str = "FORGE_ADMIN_REQUIRE_MFA";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlPlaneDenial {
    /// Request arrived on a non-admin host while the admin host is configured.
    TenantHost,
    /// Client address is outside the configured allowlist.
    IpNotAllowed,
}

impl ControlPlaneDenial {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TenantHost => "admin_host_required",
            Self::IpNotAllowed => "admin_ip_not_allowed",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ControlPlanePolicy {
    admin_host: Option<String>,
    ip_allowlist: Vec<IpNet>,
    require_admin_mfa: bool,
}

impl ControlPlanePolicy {
    pub fn from_env() -> Result<Self, String> {
        let admin_host = std::env::var(ADMIN_HOST_ENV).ok();
        let allowlist = std::env::var(ADMIN_IP_ALLOWLIST_ENV).unwrap_or_default();
        let require_mfa = std::env::var(ADMIN_REQUIRE_MFA_ENV)
            .map(|value| matches!(value.trim(), "1" | "true" | "yes"))
            .unwrap_or(false);
        Self::from_parts(admin_host, &allowlist, require_mfa)
    }

    pub fn from_parts(
        admin_host: Option<String>,
        ip_allowlist: &str,
        require_admin_mfa: bool,
    ) -> Result<Self, String> {
        let admin_host = admin_host
            .map(|host| normalize_host(&host))
            .filter(|host| !host.is_empty());
        let mut nets = Vec::new();
        for entry in ip_allowlist.split(',') {
            let entry = entry.trim();
            if entry.is_empty() {
                continue;
            }
            let net = if let Ok(net) = entry.parse::<IpNet>() {
                net
            } else if let Ok(address) = entry.parse::<IpAddr>() {
                IpNet::from(address)
            } else {
                return Err(format!(
                    "invalid control-plane IP allowlist entry `{entry}`"
                ));
            };
            nets.push(net);
        }
        Ok(Self {
            admin_host,
            ip_allowlist: nets,
            require_admin_mfa,
        })
    }

    pub fn is_configured(&self) -> bool {
        self.admin_host.is_some()
    }

    pub fn admin_host(&self) -> Option<&str> {
        self.admin_host.as_deref()
    }

    pub fn require_admin_mfa(&self) -> bool {
        self.require_admin_mfa
    }

    pub fn check(&self, host: &str, ip: IpAddr) -> Result<(), ControlPlaneDenial> {
        if let Some(admin_host) = self.admin_host.as_deref() {
            if normalize_host(host) != admin_host {
                return Err(ControlPlaneDenial::TenantHost);
            }
        }
        if !self.ip_allowlist.is_empty() && !self.ip_allowlist.iter().any(|net| net.contains(&ip)) {
            return Err(ControlPlaneDenial::IpNotAllowed);
        }
        Ok(())
    }

    /// Cookie domain for the admin host; `None` keeps host-only cookies.
    pub fn cookie_domain(&self, host: &str) -> Option<&str> {
        let admin_host = self.admin_host.as_deref()?;
        (normalize_host(host) == admin_host).then_some(admin_host)
    }
}

/// Lowercase, drop a trailing dot and a `:port` suffix so host comparisons do
/// not depend on how the reverse proxy spells the `Host` header.
fn normalize_host(host: &str) -> String {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.starts_with('[') {
        return host
            .split(']')
            .next()
            .unwrap_or(&host)
            .trim_start_matches('[')
            .to_string();
    }
    match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name.to_string(),
        _ => host,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn ip(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, last))
    }

    #[test]
    fn single_host_deployment_allows_everything() {
        let policy = ControlPlanePolicy::from_parts(None, "", false).unwrap();
        assert!(!policy.is_configured());
        assert_eq!(policy.check("tenant.example.com", ip(1)), Ok(()));
        assert_eq!(policy.cookie_domain("tenant.example.com"), None);
    }

    #[test]
    fn configured_host_rejects_tenant_host() {
        let policy =
            ControlPlanePolicy::from_parts(Some("admin.example.com".into()), "", false).unwrap();
        assert_eq!(policy.check("admin.example.com", ip(1)), Ok(()));
        assert_eq!(
            policy.check("tenant.example.com", ip(1)),
            Err(ControlPlaneDenial::TenantHost)
        );
    }

    #[test]
    fn host_comparison_ignores_case_port_and_trailing_dot() {
        let policy =
            ControlPlanePolicy::from_parts(Some("admin.example.com".into()), "", false).unwrap();
        for host in [
            "ADMIN.example.com",
            "admin.example.com:8443",
            "admin.example.com.",
        ] {
            assert_eq!(policy.check(host, ip(1)), Ok(()), "host {host}");
        }
    }

    #[test]
    fn allowlist_blocks_unknown_ip() {
        let policy = ControlPlanePolicy::from_parts(
            Some("admin.example.com".into()),
            "203.0.113.0/28",
            false,
        )
        .unwrap();
        assert_eq!(policy.check("admin.example.com", ip(5)), Ok(()));
        assert_eq!(
            policy.check("admin.example.com", ip(200)),
            Err(ControlPlaneDenial::IpNotAllowed)
        );
    }

    #[test]
    fn allowlist_accepts_a_bare_address() {
        let policy = ControlPlanePolicy::from_parts(None, "198.51.100.7", false).unwrap();
        assert_eq!(
            policy.check(
                "any.example.com",
                IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7))
            ),
            Ok(())
        );
        assert_eq!(
            policy.check("any.example.com", ip(1)),
            Err(ControlPlaneDenial::IpNotAllowed)
        );
    }

    #[test]
    fn cookie_domain_is_only_emitted_for_the_admin_host() {
        let policy =
            ControlPlanePolicy::from_parts(Some("admin.example.com".into()), "", false).unwrap();
        assert_eq!(
            policy.cookie_domain("admin.example.com"),
            Some("admin.example.com")
        );
        assert_eq!(policy.cookie_domain("tenant.example.com"), None);
    }

    #[test]
    fn invalid_allowlist_entry_is_an_error() {
        let error = ControlPlanePolicy::from_parts(None, "not-an-ip", false)
            .expect_err("invalid allowlist must fail closed");
        assert!(error.contains("not-an-ip"), "{error}");
    }

    #[test]
    fn mfa_requirement_is_carried() {
        let policy = ControlPlanePolicy::from_parts(None, "", true).unwrap();
        assert!(policy.require_admin_mfa());
    }
}
