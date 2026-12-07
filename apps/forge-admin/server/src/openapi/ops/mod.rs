//! Host ops / AI / integrations / messaging / task / storage OpenAPI routes.

mod ai;
mod host;
mod integrations;
#[cfg(feature = "member")]
mod member;
mod messaging;
mod storage;
mod task;

pub use ai::document_ai_policy_routes;
pub use host::document_host_ops;
pub use integrations::document_integrations_routes;
pub use messaging::document_messaging_routes;
pub use storage::document_storage_routes;
pub use task::document_task_routes;

#[cfg(feature = "member")]
pub use member::document_member_routes;
