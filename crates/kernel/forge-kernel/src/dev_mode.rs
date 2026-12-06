//! Dangerous development overrides (SMS/OAuth/payment dry-run, etc.).
//!
//! Defaults **off**. An override is active only when the env var is explicitly
//! truthy **and** the process bind host is loopback. Hosts should call
//! [`install_bind_context`] during boot and [`assert_safe_for_bind`] so
//! non-loopback deployments fail closed if an override env is set.

use std::sync::RwLock;

/// Well-known override env names used by product modules.
pub const ENV_SMS_DRY_RUN: &str = "FORGE_SMS_DRY_RUN";
pub const ENV_OAUTH_DRY_RUN: &str = "FORGE_OAUTH_DRY_RUN";
pub const ENV_PAYMENT_DRY_RUN: &str = "FORGE_PAYMENT_DRY_RUN";

const DANGEROUS_ENVS: &[&str] = &[ENV_SMS_DRY_RUN, ENV_OAUTH_DRY_RUN, ENV_PAYMENT_DRY_RUN];

/// `None` = not installed (treat as non-loopback → overrides off).
static LOOPBACK_BIND: RwLock<Option<bool>> = RwLock::new(None);

/// True for localhost / loopback bind hosts.
pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().trim_matches(|c| c == '[' || c == ']');
    matches!(h, "127.0.0.1" | "::1" | "localhost")
}

/// Record whether this process binds a loopback address.
pub fn install_bind_context(loopback: bool) {
    if let Ok(mut g) = LOOPBACK_BIND.write() {
        *g = Some(loopback);
    }
}

#[cfg(test)]
fn reset_bind_context_for_test(loopback: bool) {
    install_bind_context(loopback);
}

/// Whether [`install_bind_context`] recorded a loopback listen address.
pub fn is_loopback_bind() -> bool {
    LOOPBACK_BIND
        .read()
        .ok()
        .and_then(|g| *g)
        .unwrap_or(false)
}

fn env_explicitly_true(name: &str) -> bool {
    match std::env::var(name) {
        Ok(v) => {
            let t = v.trim();
            t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes")
        }
        Err(_) => false,
    }
}

/// Whether a dangerous override is active. Default **false**.
pub fn dangerous_override(env_name: &str) -> bool {
    if !env_explicitly_true(env_name) {
        return false;
    }
    is_loopback_bind()
}

pub fn sms_dry_run() -> bool {
    dangerous_override(ENV_SMS_DRY_RUN)
}

pub fn oauth_dry_run() -> bool {
    dangerous_override(ENV_OAUTH_DRY_RUN)
}

pub fn payment_dry_run() -> bool {
    dangerous_override(ENV_PAYMENT_DRY_RUN)
}

/// Fail boot when dangerous override envs are set on a non-loopback bind.
pub fn assert_safe_for_bind(loopback: bool) -> Result<(), String> {
    if loopback {
        return Ok(());
    }
    let mut set = Vec::new();
    for name in DANGEROUS_ENVS {
        if env_explicitly_true(name) {
            set.push(*name);
        }
    }
    if set.is_empty() {
        return Ok(());
    }
    Err(format!(
        "dangerous overrides {:?} cannot be enabled on non-loopback binds; unset them or bind 127.0.0.1",
        set
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn loopback_hosts() {
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("0.0.0.0"));
        assert!(!is_loopback_host("10.0.0.1"));
    }

    #[test]
    fn override_defaults_off_without_env() {
        let _g = TEST_LOCK.lock().unwrap();
        reset_bind_context_for_test(true);
        let key = "FORGE_TEST_DANGEROUS_OVERRIDE_UNSET";
        std::env::remove_var(key);
        assert!(!dangerous_override(key));
    }

    #[test]
    fn override_requires_loopback_even_when_env_set() {
        let _g = TEST_LOCK.lock().unwrap();
        let key = "FORGE_TEST_DANGEROUS_OVERRIDE_LB";
        std::env::set_var(key, "1");
        reset_bind_context_for_test(false);
        assert!(!dangerous_override(key));
        reset_bind_context_for_test(true);
        assert!(dangerous_override(key));
        std::env::remove_var(key);
    }

    #[test]
    fn assert_safe_rejects_non_loopback_with_env() {
        let _g = TEST_LOCK.lock().unwrap();
        std::env::set_var(ENV_SMS_DRY_RUN, "1");
        let err = assert_safe_for_bind(false).unwrap_err();
        assert!(err.contains(ENV_SMS_DRY_RUN));
        std::env::remove_var(ENV_SMS_DRY_RUN);
        assert!(assert_safe_for_bind(false).is_ok());
    }
}
