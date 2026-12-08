//! Tower/Axum middleware used by the product host.

mod access_log;
mod cors;
mod rate_limit;
mod request_id;
mod security;
mod timeout;

pub use access_log::{access_log_middleware, AccessLogRecord, AccessLogSink, TracingAccessLog};
pub use cors::{cors_middleware, CorsConfig};
pub use rate_limit::{rate_limit_middleware, RateLimitConfig};
pub use request_id::{request_id_middleware, RequestId};
pub use security::security_headers_middleware;
pub use timeout::timeout_middleware;
