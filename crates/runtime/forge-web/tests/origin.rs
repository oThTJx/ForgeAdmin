use forge_web::{OriginPolicy, WebError};
use http::HeaderValue;

#[test]
fn same_origin_matching_host_succeeds() {
    let policy = OriginPolicy::same_origin();
    policy
        .check(
            Some(&HeaderValue::from_static("https://admin.example.com")),
            Some(&HeaderValue::from_static("admin.example.com")),
        )
        .unwrap();
    policy
        .check(
            Some(&HeaderValue::from_static("http://127.0.0.1:5180")),
            Some(&HeaderValue::from_static("127.0.0.1:5180")),
        )
        .unwrap();
}

#[test]
fn same_origin_missing_or_foreign_fails() {
    let policy = OriginPolicy::same_origin();
    assert!(matches!(
        policy.check(None, Some(&HeaderValue::from_static("admin.example.com"))),
        Err(WebError::Forbidden(_))
    ));
    assert!(matches!(
        policy.check(
            Some(&HeaderValue::from_static("https://evil.example")),
            Some(&HeaderValue::from_static("admin.example.com")),
        ),
        Err(WebError::Forbidden(_))
    ));
}

#[test]
fn explicit_https_origin_succeeds() {
    let policy = OriginPolicy::allow(["https://admin.example.com".into()]).unwrap();
    policy
        .check(
            Some(&HeaderValue::from_static("https://admin.example.com")),
            Some(&HeaderValue::from_static("ignored.example")),
        )
        .unwrap();
}

#[test]
fn malformed_origins_fail_config() {
    assert!(OriginPolicy::allow(["not-a-url".into()]).is_err());
    assert!(OriginPolicy::allow(["/relative".into()]).is_err());
    assert!(OriginPolicy::allow(["https://ok.example".into()]).is_ok());
}
