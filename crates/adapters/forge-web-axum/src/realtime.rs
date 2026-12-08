//! Axum WebSocket connection registry and compression helpers.

/// Exclude SSE and WebSocket upgrades from gzip compression.
pub fn should_compress(
    status: http::StatusCode,
    version: http::Version,
    headers: &http::HeaderMap,
) -> bool {
    if status == http::StatusCode::SWITCHING_PROTOCOLS {
        return false;
    }
    if headers
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("text/event-stream"))
    {
        return false;
    }
    if headers
        .get(http::header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|u| u.eq_ignore_ascii_case("websocket"))
    {
        return false;
    }
    version != http::Version::HTTP_10 && status != http::StatusCode::NO_CONTENT
}
