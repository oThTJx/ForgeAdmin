//! Fixture stub: dictionary CRUD Module shape (not compiled into the workspace).
//! Real Modules use AdminResourceContribution / ResourceProviderContribution.

pub const MODULE_ID: &str = "forge.module.dictionary";

pub fn catalog_descriptor_note() -> &'static str {
    "provides admin.dictionary seam; contributes AdminResource + ResourceProvider"
}
