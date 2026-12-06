//! Phase 0 Task 1 — dry-run defaults are opt-in and loopback-gated.

use forge_kernel::{
    assert_safe_for_bind, install_bind_context, oauth_dry_run, payment_dry_run, sms_dry_run,
    ENV_OAUTH_DRY_RUN, ENV_PAYMENT_DRY_RUN, ENV_SMS_DRY_RUN,
};
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

#[test]
fn dry_run_defaults_off() {
    let _g = LOCK.lock().unwrap();
    install_bind_context(true);
    std::env::remove_var(ENV_SMS_DRY_RUN);
    std::env::remove_var(ENV_OAUTH_DRY_RUN);
    std::env::remove_var(ENV_PAYMENT_DRY_RUN);
    assert!(!sms_dry_run());
    assert!(!oauth_dry_run());
    assert!(!payment_dry_run());
}

#[test]
fn dry_run_requires_loopback_when_env_set() {
    let _g = LOCK.lock().unwrap();
    std::env::set_var(ENV_SMS_DRY_RUN, "1");
    install_bind_context(false);
    assert!(!sms_dry_run());
    install_bind_context(true);
    assert!(sms_dry_run());
    std::env::remove_var(ENV_SMS_DRY_RUN);
}

#[test]
fn non_loopback_bind_rejects_dry_run_env() {
    let _g = LOCK.lock().unwrap();
    std::env::set_var(ENV_OAUTH_DRY_RUN, "true");
    let err = assert_safe_for_bind(false).unwrap_err();
    assert!(err.contains(ENV_OAUTH_DRY_RUN));
    std::env::remove_var(ENV_OAUTH_DRY_RUN);
    assert!(assert_safe_for_bind(false).is_ok());
}
