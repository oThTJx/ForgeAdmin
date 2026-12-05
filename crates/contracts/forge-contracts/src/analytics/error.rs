//! Analytics contract errors.

use thiserror::Error;

pub type AnalyticsResult<T> = Result<T, AnalyticsError>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AnalyticsError {
    #[error("forbidden")]
    Forbidden,
    #[error("unknown metric: {0}")]
    UnknownMetric(String),
    #[error("invalid query: {0}")]
    Invalid(String),
    #[error("internal: {0}")]
    Internal(String),
}
