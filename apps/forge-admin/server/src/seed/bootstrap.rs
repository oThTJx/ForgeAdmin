//! Single-tenant bootstrap A/B accounts (design §4.4).
//!
//! Account A = deployment membership + `is_super_admin`.
//! Account B = default-tenant Owner (single mode only).

/// Stable Owner role id (Task 30 will protect / ceiling-compute it).
pub const OWNER_ROLE_ID: &str = "owner";

/// Env-driven bootstrap identities + force-password-change flag.
#[derive(Debug, Clone)]
pub struct BootstrapAccounts {
    pub admin_user: String,
    pub admin_email: String,
    pub owner_user: String,
    pub owner_email: String,
    /// Password for account B; falls back to the admin seed password when unset.
    pub owner_password: String,
    pub force_password_change: bool,
    /// Seed account B only in single-tenant mode.
    pub seed_owner: bool,
}

impl BootstrapAccounts {
    /// Defaults matching design §4.4; `seed_owner` is caller-supplied (single=true).
    pub fn defaults(admin_password: &str, seed_owner: bool) -> Self {
        Self {
            admin_user: "admin".into(),
            admin_email: "admin@forge.local".into(),
            owner_user: "owner".into(),
            owner_email: "owner@forge.local".into(),
            owner_password: admin_password.into(),
            force_password_change: true,
            seed_owner,
        }
    }

    /// Read `FORGE_BOOTSTRAP_*` (and owner password fallback) from the process env.
    pub fn from_env(admin_password: &str, seed_owner: bool) -> Result<Self, String> {
        let mut accounts = Self::defaults(admin_password, seed_owner);
        if let Some(user) = optional_nonempty("FORGE_BOOTSTRAP_ADMIN_USER") {
            accounts.admin_user = user;
        }
        if let Some(email) = optional_nonempty("FORGE_BOOTSTRAP_ADMIN_EMAIL") {
            accounts.admin_email = email;
        }
        if let Some(user) = optional_nonempty("FORGE_BOOTSTRAP_OWNER_USER") {
            accounts.owner_user = user;
        }
        if let Some(email) = optional_nonempty("FORGE_BOOTSTRAP_OWNER_EMAIL") {
            accounts.owner_email = email;
        }
        if let Some(password) = optional_nonempty("FORGE_BOOTSTRAP_OWNER_PASSWORD") {
            accounts.owner_password = password;
        }
        if let Ok(raw) = std::env::var("FORGE_BOOTSTRAP_FORCE_PASSWORD_CHANGE") {
            accounts.force_password_change = parse_bool_flag(&raw)?;
        }
        if accounts.seed_owner
            && (accounts.admin_user == accounts.owner_user
                || accounts
                    .admin_email
                    .eq_ignore_ascii_case(&accounts.owner_email))
        {
            return Err("FORGE_BOOTSTRAP_ADMIN_* and FORGE_BOOTSTRAP_OWNER_* must differ".into());
        }
        Ok(accounts)
    }

    /// Harness default: force-password-change off so integration tests stay simple.
    pub fn for_test(admin_password: &str) -> Self {
        let mut accounts = Self::defaults(admin_password, true);
        accounts.force_password_change = false;
        accounts
    }
}

fn optional_nonempty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn parse_bool_flag(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        other => Err(format!(
            "FORGE_BOOTSTRAP_FORCE_PASSWORD_CHANGE must be bool-like, got {other}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_respect_seed_owner_flag() {
        let single = BootstrapAccounts::defaults("pw", true);
        assert!(single.seed_owner);
        assert!(single.force_password_change);
        let multi = BootstrapAccounts::defaults("pw", false);
        assert!(!multi.seed_owner);
    }

    #[test]
    fn for_test_disables_force_change() {
        let accounts = BootstrapAccounts::for_test("pw");
        assert!(!accounts.force_password_change);
        assert!(accounts.seed_owner);
    }
}
