//! Provider base-URL egress checks shared by Admin write-time validation and
//! the guarded HTTP client. Hostname rebinding is enforced at connect time via
//! the guarded DNS resolver (not here), so write-time validation stays offline
//! and does not depend on live DNS for names like `example.test`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use forge_module_ai_api::{error_codes, AiError};
use url::Url;

/// Validate a provider `base_url` for outbound use.
///
/// Rejects non-http(s) schemes, the `localhost` name, and
/// private/loopback/link-local/multicast/unspecified literals (including
/// hex/decimal/IPv4-mapped forms). Hostnames that resolve to private IPs are
/// rejected later by the connect-time DNS pin.
pub fn validate_base_url(base_url: &str, allow_private: bool) -> Result<Url, AiError> {
    let url = Url::parse(base_url).map_err(|e| {
        AiError::new(
            error_codes::AI_INVALID_REQUEST,
            format!("invalid base url: {e}"),
        )
    })?;
    match url.scheme() {
        "http" | "https" => {}
        other => {
            return Err(AiError::new(
                error_codes::AI_INVALID_REQUEST,
                format!("unsupported url scheme `{other}`"),
            ));
        }
    }
    let Some(host) = url.host() else {
        return Err(AiError::new(
            error_codes::AI_INVALID_REQUEST,
            "base url missing host",
        ));
    };
    if allow_private {
        return Ok(url);
    }
    let label = url.host_str().unwrap_or("unknown");
    match host {
        url::Host::Domain(domain) => {
            if domain.eq_ignore_ascii_case("localhost") {
                return Err(blocked_host(label));
            }
            // Browser-style numeric hosts that `url` keeps as Domain.
            if let Some(ip) = parse_host_ip(domain) {
                if is_blocked_egress_ip(ip) {
                    return Err(blocked_host(label));
                }
            }
        }
        url::Host::Ipv4(v4) => {
            if is_blocked_egress_ip(IpAddr::V4(v4)) {
                return Err(blocked_host(label));
            }
        }
        url::Host::Ipv6(v6) => {
            if is_blocked_egress_ip(IpAddr::V6(v6)) {
                return Err(blocked_host(label));
            }
        }
    }
    Ok(url)
}

fn blocked_host(host: &str) -> AiError {
    AiError::new(
        error_codes::AI_INVALID_REQUEST,
        format!("private/loopback host `{host}` is not allowed"),
    )
}

/// True for loopback, private, link-local, shared (CGNAT), multicast, and unspecified.
pub fn is_blocked_egress_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => {
            // Prefer mapped/compatible embedded IPv4 (SSRF via ::ffff:127.0.0.1).
            if let Some(v4) = v6.to_ipv4_mapped().or_else(|| v6.to_ipv4()) {
                return is_blocked_v4(v4);
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_ipv6_unique_local(v6)
                || is_ipv6_link_local(v6)
        }
    }
}

fn is_blocked_v4(v4: Ipv4Addr) -> bool {
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_multicast()
        || v4.is_broadcast()
        || is_cgnat(v4)
        || is_benchmarking(v4)
}

fn is_cgnat(v4: Ipv4Addr) -> bool {
    // 100.64.0.0/10
    let octets = v4.octets();
    octets[0] == 100 && (octets[1] & 0xc0) == 64
}

fn is_benchmarking(v4: Ipv4Addr) -> bool {
    // 198.18.0.0/15
    let octets = v4.octets();
    octets[0] == 198 && (octets[1] & 0xfe) == 18
}

fn is_ipv6_unique_local(v6: Ipv6Addr) -> bool {
    // fc00::/7
    (v6.segments()[0] & 0xfe00) == 0xfc00
}

fn is_ipv6_link_local(v6: Ipv6Addr) -> bool {
    // fe80::/10
    (v6.segments()[0] & 0xffc0) == 0xfe80
}

/// Parse a host as an IP, including browser-style hex (`0x7f000001`) and
/// dotted / decimal integer forms that `IpAddr::parse` rejects.
pub fn parse_host_ip(host: &str) -> Option<IpAddr> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(ip);
    }
    parse_legacy_ipv4(host).map(IpAddr::V4)
}

fn parse_legacy_ipv4(host: &str) -> Option<Ipv4Addr> {
    if let Some(rest) = host
        .strip_prefix("0x")
        .or_else(|| host.strip_prefix("0X"))
    {
        let value = u32::from_str_radix(rest, 16).ok()?;
        return Some(Ipv4Addr::from(value));
    }
    if host.chars().all(|c| c.is_ascii_digit()) {
        let value: u32 = host.parse().ok()?;
        return Some(Ipv4Addr::from(value));
    }
    // Dotted forms with octal/hex parts (e.g. 0177.0.0.1) — reject by treating
    // leading-zero octal and 0x segments when every segment parses.
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut octets = [0u8; 4];
    for (i, part) in parts.iter().enumerate() {
        octets[i] = parse_ipv4_octet(part)?;
    }
    Some(Ipv4Addr::from(octets))
}

fn parse_ipv4_octet(part: &str) -> Option<u8> {
    if let Some(rest) = part
        .strip_prefix("0x")
        .or_else(|| part.strip_prefix("0X"))
    {
        return u8::from_str_radix(rest, 16).ok();
    }
    if part.len() > 1 && part.starts_with('0') && part.chars().all(|c| c.is_ascii_digit()) {
        return u8::from_str_radix(part, 8).ok();
    }
    part.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_hex_and_mapped_loopback_literals() {
        assert!(validate_base_url("http://0x7f000001", false).is_err());
        assert!(validate_base_url("http://2130706433", false).is_err());
        assert!(validate_base_url("http://10.0.0.5", false).is_err());
        assert!(validate_base_url("https://example.com", false).is_ok());

        assert!(
            validate_base_url("http://[::ffff:127.0.0.1]", false).is_err(),
            "IPv4-mapped loopback must be rejected"
        );
    }

    #[test]
    fn allow_private_permits_loopback() {
        assert!(validate_base_url("http://127.0.0.1:8080", true).is_ok());
    }
}
