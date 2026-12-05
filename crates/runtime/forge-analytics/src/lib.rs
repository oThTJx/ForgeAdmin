//! Governed metrics: compile MetricDescriptor → parameterized SQL, snapshot/query.
//!
//! Registers `analytics.query` and `analytics.snapshot` as Query capabilities.
//! The model never emits SQL; only this crate compiles descriptors.

mod compile;
mod contribution;
mod handler;
mod pg;
mod registry;
mod timezone;

pub use compile::{compile_metric, CompiledMetricSql};
pub use contribution::{MetricContribution, MetricHandler};
pub use handler::{AnalyticsCapabilitySet, SnapshotRequest};
pub use pg::PgMetricExecutor;
pub use registry::{
    AnalyticsRegistry, DescriptorOnlyHandler, MemoryMetricHandler, MemoryRow, MemoryTableStore,
};
pub use timezone::{day_bounds_unix, timezone_offset_secs, SECS_PER_DAY};

use forge_contracts::admin::AdminResourceSpec;
use forge_contracts::analytics::{
    LocalizedText, MetricAgg, MetricDescriptor, MetricUnit,
};
use forge_contracts::capability::CapabilityPolicy;

/// Derive baseline count / new metrics from an Admin resource when a Module
/// declares none. `new` uses `created_at` when present.
pub fn baseline_metrics_from_resource(spec: &AdminResourceSpec) -> Vec<MetricDescriptor> {
    let access = spec.permissions.access.clone();
    let policy = CapabilityPolicy {
        policy: format!("{}.analytics", spec.id),
        permissions: vec![access],
        scopes: Vec::new(),
        obligations: Vec::new(),
    };
    let table = spec
        .migrations
        .first()
        .map(|m| m.owner_id.clone())
        .unwrap_or_else(|| spec.id.replace('.', "_"));
    let has_created = spec.fields.iter().any(|f| f.key == "created_at");
    let mut out = Vec::new();
    out.push(MetricDescriptor {
        id: format!("{}.count", spec.id),
        title: LocalizedText::new(format!("{} count", spec.id)),
        synonyms: vec!["count".into(), "total".into()],
        unit: MetricUnit::Count,
        aggregation: MetricAgg::Count,
        time_field: if has_created {
            "created_at".into()
        } else {
            "id".into()
        },
        source: table.clone(),
        dimensions: Vec::new(),
        filters: Vec::new(),
        policy: policy.clone(),
    });
    if has_created {
        out.push(MetricDescriptor {
            id: format!("{}.new", spec.id),
            title: LocalizedText::new(format!("{} new", spec.id)),
            synonyms: vec!["new".into(), "created".into()],
            unit: MetricUnit::Count,
            aggregation: MetricAgg::Count,
            time_field: "created_at".into(),
            source: table,
            dimensions: Vec::new(),
            filters: Vec::new(),
            policy,
        });
    }
    out
}
