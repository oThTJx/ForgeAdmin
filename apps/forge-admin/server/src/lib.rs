//! Library surface for host integration tests and schema tooling.

pub mod openapi_catalog;

pub use openapi_catalog::{
    collect_host_admin_resources, document_admin_specs_crud, record_schema_from_spec,
};
