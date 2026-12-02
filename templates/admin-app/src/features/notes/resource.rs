//! Notes resource registration helpers.

use forge_admin_runtime::{notes_resource, AdminResourceSpec, MemoryNotesStore};

pub fn resource() -> AdminResourceSpec {
    notes_resource()
}

pub fn store() -> MemoryNotesStore {
    MemoryNotesStore::new()
}
