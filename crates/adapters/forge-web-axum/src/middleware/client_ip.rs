//! Resolve the client IP only from headers a deployment explicitly trusts.

use http::HeaderMap;
use std::net::{IpAddr, SocketAddr};

/// Return the request peer IP, or the first well-formed address from
/// `X-Forwarded-For` / `X-Real-IP` when the edge proxy is trusted.
///
/// Forwarded values are parsed as `IpAddr`; arbitrary strings never become
/// limiter or lockout keys.
pub fn trusted_client_ip(
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
    trust_forwarded: bool,
) -> Option<IpAddr> {
    if trust_forwarded {
        for name in ["x-forwarded-for", "x-real-ip"] {
            if let Some(value) = headers.get(name).and_then(|value| value.to_str().ok()) {
                let candidate = value.split(',').next().unwrap_or(value).trim();
                if let Ok(ip) = candidate.parse::<IpAddr>() {
                    return Some(ip);
                }
            }
        }
    }
    peer.map(|addr| addr.ip())
}

#[cfg(test)]
mod tests {
    use super::trusted_client_ip;
    use http::{HeaderMap, HeaderValue};

    fn peer() -> Option<std::net::SocketAddr> {
        Some("127.0.0.1:4321".parse().unwrap())
    }

    #[test]
    fn untrusted_forwarded_headers_fall_back_to_peer() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.9"));
        assert_eq!(
            trusted_client_ip(&headers, peer(), false)
                .unwrap()
                .to_string(),
            "127.0.0.1"
        );
    }

    #[test]
    fn trusted_forwarded_headers_are_validated() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.9, 10.0.0.1"),
        );
        assert_eq!(
            trusted_client_ip(&headers, peer(), true)
                .unwrap()
                .to_string(),
            "203.0.113.9"
        );

        headers.insert("x-forwarded-for", HeaderValue::from_static("not-an-ip"));
        headers.insert("x-real-ip", HeaderValue::from_static("2001:db8::1"));
        assert_eq!(
            trusted_client_ip(&headers, peer(), true)
                .unwrap()
                .to_string(),
            "2001:db8::1"
        );
    }
}
