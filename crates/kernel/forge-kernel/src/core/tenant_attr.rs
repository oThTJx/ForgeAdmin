//! Canonical tenant vocabulary shared by Admin, Capability, and Assistant.

use super::authz::Identity;
use super::principal::AttrMap;

/// Identity / account attribute carrying the actor's tenant.
///
/// Admin CRUD, system handlers, AI control plane, payment admin, and Capability
/// invocation all read this single key. Never accept this from model tool args.
pub const TENANT_ATTR: &str = "tenant";

/// Row / AdminResource field used by `PermissionPolicy::enforce_tenant`.
pub const TENANT_ID_FIELD: &str = "tenant_id";

/// Trusted tenant-product instance context (`tenant_product_id`) stamped by
/// the session middleware; never accepted from request headers/payloads.
pub const TENANT_PRODUCT_ATTR: &str = "tenant_product_id";

/// Platform-operator tenant context (selected tenant in the Admin console).
///
/// Set only by the host auth middleware for wildcard (`*`) actors. It scopes
/// reads/writes to the selected tenant without changing the actor's own tenant.
pub const TENANT_CONTEXT_ATTR: &str = "tenant_context";

/// Reserved deployment-local tenant id (`FORGE_TENANT_MODE=single`).
///
/// Used for C-end registration default, payment ledger in single mode,
/// and seed fixtures — never as a silent substitute for a missing multi-mode attr.
pub const SINGLE_TENANT_ID: &str = "default";

/// Trusted tenant claim from an attr map, if present and non-empty.
pub fn attrs_tenant(attrs: &AttrMap) -> Option<&str> {
    attrs
        .get(TENANT_ATTR)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// Trusted tenant claim from an identity, if present and non-empty.
pub fn identity_tenant(identity: &Identity) -> Option<&str> {
    attrs_tenant(&identity.attrs)
}

/// Trusted platform-operator tenant context, if present and non-empty.
pub fn attrs_tenant_context(attrs: &AttrMap) -> Option<&str> {
    attrs
        .get(TENANT_CONTEXT_ATTR)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub fn identity_tenant_context(identity: &Identity) -> Option<&str> {
    attrs_tenant_context(&identity.attrs)
}

/// Trusted tenant-product instance id from attrs, if present and non-empty.
pub fn attrs_tenant_product(attrs: &AttrMap) -> Option<&str> {
    attrs
        .get(TENANT_PRODUCT_ATTR)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}
