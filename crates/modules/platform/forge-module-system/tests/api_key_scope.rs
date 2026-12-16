//! API key scope coverage + pattern validation (Task 10).
//!
//! Pure-function level contracts behind `issue_key`: a scope must be a
//! publishable pattern, held by the target account, and covered by the issuer.

use forge_kernel::core::{permission_pattern_is_valid, permissions_grant};
use forge_module_system::actor_covers;

#[test]
fn scopes_must_be_covered_by_issuer() {
    let issuer = ["system.*".to_string()];
    let target = ["system.user.access".to_string()];
    assert!(permissions_grant(
        issuer.iter().map(String::as_str),
        "system.user.access"
    ));
    assert!(!permissions_grant(
        target.iter().map(String::as_str),
        "system.*"
    ));
}

#[test]
fn pattern_validation() {
    assert!(permission_pattern_is_valid("system.*"));
    assert!(permission_pattern_is_valid("system.user.*"));
    assert!(permission_pattern_is_valid("system.user.access"));
    assert!(!permission_pattern_is_valid("system.*.access"));
}

#[test]
fn issuer_must_cover_target_permissions() {
    let issuer = ["system.*".to_string()];
    let target = [
        "system.user.access".to_string(),
        "system.role.access".to_string(),
    ];
    assert!(actor_covers(
        issuer.iter().map(String::as_str),
        target.iter().map(String::as_str)
    ));

    // Target holds something outside the issuer's subtree.
    let wide_target = ["system.*".to_string(), "orders.*".to_string()];
    assert!(!actor_covers(
        issuer.iter().map(String::as_str),
        wide_target.iter().map(String::as_str)
    ));
}

#[test]
fn star_target_requires_star_issuer() {
    let target = ["*".to_string()];
    let narrow = ["system.*".to_string()];
    let star = ["*".to_string()];
    assert!(!actor_covers(
        narrow.iter().map(String::as_str),
        target.iter().map(String::as_str)
    ));
    assert!(actor_covers(
        star.iter().map(String::as_str),
        target.iter().map(String::as_str)
    ));
}

#[test]
fn issuer_without_star_cannot_cover_scope_it_lacks() {
    let issuer = ["system.user.access".to_string()];
    assert!(actor_covers(
        issuer.iter().map(String::as_str),
        ["system.user.access"]
    ));
    assert!(!actor_covers(
        issuer.iter().map(String::as_str),
        ["system.user.create"]
    ));
}

