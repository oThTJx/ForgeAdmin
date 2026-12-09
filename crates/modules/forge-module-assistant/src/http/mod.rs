//! HTTP surfaces owned by `forge.module.assistant`.

pub mod customer;
pub mod kb;
pub mod operator;

pub use customer::{customer_routes, CustomerSessionSigner, CUSTOMER_SESSION_SECRET_ENV};
pub use kb::{kb_routes, KbGateway, PERMISSION_KB};
pub use operator::{operator_routes, PERMISSION_APPROVAL_REVIEW, PERMISSION_CHAT};
