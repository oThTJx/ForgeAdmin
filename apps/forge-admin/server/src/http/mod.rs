//! Host HTTP surface (non-CRUD handlers).

pub mod handlers;

pub use handlers::{
    docs, health, metrics, openapi, ready, realtime_ws, DbPing, MetricsDoc, OpenApiDoc,
};
