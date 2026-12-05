//! Governed metrics / analytics query contracts (Plan 2 Task 11 / 0.3 seam).

mod descriptor;
mod error;
mod query;

pub use descriptor::{
    DimensionDescriptor, FilterDescriptor, LocalizedText, MetricAgg, MetricDescriptor, MetricUnit,
};
pub use error::{AnalyticsError, AnalyticsResult};
pub use query::{MetricQuery, MetricResult, TimeRange};
