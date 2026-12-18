//! Declared ownership of Admin HTTP prefixes (ADR-030 default-deny foundation).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminRouteScope {
    pub owner_id: String,
    pub prefixes: Vec<String>,
}

impl AdminRouteScope {
    pub fn validate(&self) -> Result<(), String> {
        if self.owner_id.trim().is_empty() {
            return Err("admin route scope: empty owner_id".into());
        }
        if self.prefixes.is_empty() {
            return Err(format!(
                "admin route scope `{}`: no prefixes",
                self.owner_id
            ));
        }
        for prefix in &self.prefixes {
            if !prefix.starts_with("/admin/") || prefix.ends_with('/') || prefix.contains('{') {
                return Err(format!(
                    "admin route scope `{}`: invalid prefix `{prefix}`",
                    self.owner_id
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct AdminRouteScopeContribution {
    pub scopes: Vec<AdminRouteScope>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_owner_fails() {
        let scope = AdminRouteScope {
            owner_id: String::new(),
            prefixes: vec!["/admin/users".into()],
        };
        assert!(scope.validate().is_err());
    }

    #[test]
    fn valid_scope_passes() {
        let scope = AdminRouteScope {
            owner_id: "forge.module.system".into(),
            prefixes: vec!["/admin/users".into()],
        };
        assert!(scope.validate().is_ok());
    }
}
