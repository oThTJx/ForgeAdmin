//! Control-plane ingress middleware (W6 Task 49/5b).
//!
//! Applies [`ControlPlanePolicy`] to every request: a non-admin host or an
//! address outside the allowlist is rejected with 403 before any route runs.
//! The client address comes from `ConnectInfo` when the server provides it,
//! otherwise from `X-Forwarded-For` only when `trust_forwarded` is enabled.

use crate::control_plane::{ControlPlaneDenial, ControlPlanePolicy};
use axum::extract::{ConnectInfo, Request};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

pub(super) async fn control_plane_middleware(
    policy: ControlPlanePolicy,
    trust_forwarded: bool,
    req: Request,
    next: Next,
) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|conn| conn.0.ip());
    match decide(&policy, req.headers(), peer, trust_forwarded) {
        Ok(()) => next.run(req).await,
        Err(denial) => (http::StatusCode::FORBIDDEN, denial.as_str()).into_response(),
    }
}

/// Attach the policy as the outermost request layer.
pub(super) fn apply(
    router: axum::Router,
    policy: ControlPlanePolicy,
    trust_forwarded: bool,
) -> axum::Router {
    let cookie_policy = policy.clone();
    router
        // Inner layer: scope the session cookie to the admin host on the way out.
        .layer(axum::middleware::from_fn(move |req, next| {
            let policy = cookie_policy.clone();
            async move { cookie_domain_middleware(policy, req, next).await }
        }))
        // Outer layer: deny non-admin host / disallowed address before routing.
        .layer(axum::middleware::from_fn(move |req, next| {
            let policy = policy.clone();
            async move { control_plane_middleware(policy, trust_forwarded, req, next).await }
        }))
}

/// Append `Domain=` to `Set-Cookie` responses served from the admin host.
///
/// Host-only cookies are kept for tenant hosts and for deployments without a
/// configured admin host, so a tenant surface can never read the console
/// cookie.
pub(super) async fn cookie_domain_middleware(
    policy: ControlPlanePolicy,
    req: Request,
    next: Next,
) -> Response {
    let domain = req
        .headers()
        .get(http::header::HOST)
        .and_then(|value| value.to_str().ok())
        .and_then(|host| policy.cookie_domain(host).map(str::to_string));
    let mut response = next.run(req).await;
    let Some(domain) = domain else {
        return response;
    };
    let cookies: Vec<_> = response
        .headers()
        .get_all(http::header::SET_COOKIE)
        .iter()
        .cloned()
        .collect();
    if cookies.is_empty() {
        return response;
    }
    let headers = response.headers_mut();
    headers.remove(http::header::SET_COOKIE);
    for cookie in cookies {
        let text = cookie.to_str().unwrap_or_default();
        let rewritten = if text.contains("Domain=") {
            text.to_string()
        } else {
            format!("{text}; Domain={domain}")
        };
        if let Ok(value) = http::HeaderValue::from_str(&rewritten) {
            headers.append(http::header::SET_COOKIE, value);
        } else {
            headers.append(http::header::SET_COOKIE, cookie);
        }
    }
    response
}

pub(super) fn decide(
    policy: &ControlPlanePolicy,
    headers: &http::HeaderMap,
    peer: Option<IpAddr>,
    trust_forwarded: bool,
) -> Result<(), ControlPlaneDenial> {
    let host = headers
        .get(http::header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let ip = peer
        .or_else(|| trust_forwarded.then(|| forwarded_ip(headers)).flatten())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    policy.check(host, ip)
}

fn forwarded_ip(headers: &http::HeaderMap) -> Option<IpAddr> {
    let value = headers.get("x-forwarded-for")?.to_str().ok()?;
    value
        .split(',')
        .next()
        .and_then(|first| first.trim().parse::<IpAddr>().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::get;
    use axum::Router;
    use std::net::Ipv4Addr;
    use tower::ServiceExt;

    fn ip(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, last))
    }

    fn app(policy: ControlPlanePolicy, trust_forwarded: bool) -> Router {
        Router::new()
            .route("/admin/settings", get(|| async { "ok" }))
            .layer(axum::middleware::from_fn(move |req, next| {
                let policy = policy.clone();
                async move { control_plane_middleware(policy, trust_forwarded, req, next).await }
            }))
    }

    fn request(host: &str, peer: IpAddr) -> Request<Body> {
        let mut request = Request::builder()
            .uri("/admin/settings")
            .header(http::header::HOST, host)
            .body(Body::empty())
            .unwrap();
        request.extensions_mut().insert(ConnectInfo(SocketAddr::new(
            peer,
            40000,
        )));
        request
    }

    #[tokio::test]
    async fn tenant_host_is_rejected_when_admin_host_is_configured() {
        let policy =
            ControlPlanePolicy::from_parts(Some("admin.example.com".into()), "", false).unwrap();
        let response = app(policy, false)
            .oneshot(request("tenant.example.com", ip(1)))
            .await
            .unwrap();
        assert_eq!(response.status(), http::StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn admin_host_outside_the_allowlist_is_rejected() {
        let policy = ControlPlanePolicy::from_parts(
            Some("admin.example.com".into()),
            "198.51.100.0/24",
            false,
        )
        .unwrap();
        let response = app(policy, false)
            .oneshot(request("admin.example.com", ip(9)))
            .await
            .unwrap();
        assert_eq!(response.status(), http::StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn allowlisted_admin_request_passes() {
        let policy = ControlPlanePolicy::from_parts(
            Some("admin.example.com".into()),
            "203.0.113.0/28",
            false,
        )
        .unwrap();
        let response = app(policy, false)
            .oneshot(request("admin.example.com", ip(3)))
            .await
            .unwrap();
        assert_eq!(response.status(), http::StatusCode::OK);
    }

    #[tokio::test]
    async fn unconfigured_policy_passes_any_host() {
        let policy = ControlPlanePolicy::from_parts(None, "", false).unwrap();
        let response = app(policy, false)
            .oneshot(request("tenant.example.com", ip(1)))
            .await
            .unwrap();
        assert_eq!(response.status(), http::StatusCode::OK);
    }

    #[tokio::test]
    async fn session_cookie_is_scoped_to_the_admin_host() {
        let policy =
            ControlPlanePolicy::from_parts(Some("admin.example.com".into()), "", false).unwrap();
        let router = Router::new()
            .route("/admin/settings", get(cookie_handler))
            .layer(axum::middleware::from_fn(move |req, next| {
                let policy = policy.clone();
                async move { cookie_domain_middleware(policy, req, next).await }
            }));
        let response = router
            .oneshot(request("admin.example.com", ip(1)))
            .await
            .unwrap();
        let cookie = response
            .headers()
            .get(http::header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();
        assert!(cookie.contains("Domain=admin.example.com"), "{cookie}");
    }

    #[tokio::test]
    async fn tenant_host_keeps_a_host_only_cookie() {
        let policy =
            ControlPlanePolicy::from_parts(Some("admin.example.com".into()), "", false).unwrap();
        let router = Router::new()
            .route("/admin/settings", get(cookie_handler))
            .layer(axum::middleware::from_fn(move |req, next| {
                let policy = policy.clone();
                async move { cookie_domain_middleware(policy, req, next).await }
            }));
        let response = router
            .oneshot(request("tenant.example.com", ip(1)))
            .await
            .unwrap();
        let cookie = response
            .headers()
            .get(http::header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();
        assert!(!cookie.contains("Domain="), "{cookie}");
    }

    async fn cookie_handler() -> axum::response::Response {
        let mut response = axum::response::Response::new(axum::body::Body::from("ok"));
        response.headers_mut().insert(
            http::header::SET_COOKIE,
            http::HeaderValue::from_static("forge_session=tok; Path=/; HttpOnly"),
        );
        response
    }

    #[tokio::test]
    async fn forwarded_address_is_ignored_unless_trusted() {
        let policy = ControlPlanePolicy::from_parts(None, "198.51.100.0/24", false).unwrap();
        let mut request = request("any.example.com", ip(1));
        request
            .headers_mut()
            .insert("x-forwarded-for", "198.51.100.7".parse().unwrap());
        let response = app(policy.clone(), false).oneshot(request).await.unwrap();
        assert_eq!(response.status(), http::StatusCode::FORBIDDEN);

        // No peer address (server without ConnectInfo): the forwarded value is
        // the only source and is honoured only when trusted.
        let mut trusted = Request::builder()
            .uri("/admin/settings")
            .header(http::header::HOST, "any.example.com")
            .body(Body::empty())
            .unwrap();
        trusted
            .headers_mut()
            .insert("x-forwarded-for", "198.51.100.7".parse().unwrap());
        let response = app(policy, true).oneshot(trusted).await.unwrap();
        assert_eq!(response.status(), http::StatusCode::OK);
    }
}
