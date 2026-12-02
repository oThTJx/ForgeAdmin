//! Admin host template library (`app`).

pub mod app;
pub mod config;
pub mod database;
pub mod features;
pub mod http;
pub mod routes;

pub use app::{build, run};
