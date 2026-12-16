//! Host ops / AI / integrations / messaging / task / storage OpenAPI routes.

mod ai;
mod cms;
mod distribution;
mod host;
mod integrations;
mod mall;
mod marketing;
#[cfg(feature = "member")]
mod member;
mod messaging;
mod products;
mod settings;
mod storage;
mod task;

pub use ai::document_ai_admin_routes;
pub use cms::document_cms_routes;
pub use distribution::document_distribution_routes;
pub use host::document_host_ops;
pub use integrations::document_integrations_routes;
pub use mall::document_mall_routes;
pub use messaging::document_messaging_routes;
pub use products::document_product_routes;
pub use settings::document_settings_routes;
pub use storage::document_storage_routes;
pub use task::document_task_routes;

#[cfg(feature = "member")]
pub use member::document_member_routes;
