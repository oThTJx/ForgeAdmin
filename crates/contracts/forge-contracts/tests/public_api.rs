use forge_contracts::cache::{CacheError, CacheKey, CacheTtl};
use forge_contracts::{CompatibilityLevel, PlatformVersion, PLATFORM_API_VERSION};
use std::time::Duration;

#[test]
fn contract_crate_exposes_platform_version_and_compatibility_levels() {
    assert_eq!(PLATFORM_API_VERSION.major, 1);
    assert_eq!(CompatibilityLevel::Stable, CompatibilityLevel::Stable);
    let _ = PlatformVersion::new(1, 0, 0);
}

#[test]
fn cache_key_accepts_valid_and_rejects_empty_control_and_overlong() {
    assert_eq!(CacheKey::new("orders:42").unwrap().as_str(), "orders:42");
    assert_eq!(
        CacheKey::new("").unwrap_err(),
        CacheError::InvalidKey("empty".into())
    );
    assert_eq!(
        CacheKey::new("bad\0key").unwrap_err(),
        CacheError::InvalidKey("control character".into())
    );
    assert_eq!(
        CacheKey::new("bad\nkey").unwrap_err(),
        CacheError::InvalidKey("control character".into())
    );
    let long = "a".repeat(513);
    assert_eq!(
        CacheKey::new(long).unwrap_err(),
        CacheError::InvalidKey("too long".into())
    );
    assert!(CacheKey::new("a".repeat(512)).is_ok());
}

#[test]
fn cache_ttl_rejects_zero() {
    assert_eq!(
        CacheTtl::new(Duration::from_secs(0)).unwrap_err(),
        CacheError::InvalidTtl
    );
    assert_eq!(
        CacheTtl::new(Duration::from_secs(5)).unwrap().duration(),
        Duration::from_secs(5)
    );
}
