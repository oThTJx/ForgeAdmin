//! HTTP route documentation and shared web DTOs.

mod route_doc;
mod validation;

pub use route_doc::{RouteDoc, RouteDocBuilder, RouteDocError};
pub use validation::ValidationIssue;
