//! In-memory metric registry + table store for tests / local snapshot.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use forge_contracts::analytics::{
    AnalyticsError, AnalyticsResult, MetricDescriptor, MetricQuery, MetricResult,
};
use forge_kernel::core::ModuleContext;

use crate::compile::compile_metric;
use crate::contribution::{authorize_metric, MetricHandler};

#[derive(Debug, Clone)]
pub struct MemoryRow {
    pub fields: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Default, Clone)]
pub struct MemoryTableStore {
    tables: Arc<RwLock<BTreeMap<String, Vec<MemoryRow>>>>,
}

impl MemoryTableStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, table: &str, row: MemoryRow) {
        let mut guard = self.tables.write().expect("memory store lock");
        guard.entry(table.to_string()).or_default().push(row);
    }

    pub fn seed_unix(
        &self,
        table: &str,
        time_field: &str,
        unix: i64,
        extra: BTreeMap<String, serde_json::Value>,
    ) {
        let mut fields = extra;
        fields.insert(time_field.to_string(), serde_json::json!(unix));
        self.insert(table, MemoryRow { fields });
    }
}

/// Registry maps metric id → (descriptor, handler).
type MetricEntry = (MetricDescriptor, Arc<dyn MetricHandler>);

#[derive(Default, Clone)]
pub struct AnalyticsRegistry {
    entries: Arc<RwLock<BTreeMap<String, MetricEntry>>>,
}

impl AnalyticsRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn install(&self, metrics: Vec<MetricDescriptor>, handler: Arc<dyn MetricHandler>) {
        let mut guard = self.entries.write().expect("registry lock");
        for m in metrics {
            guard.insert(m.id.clone(), (m, Arc::clone(&handler)));
        }
    }

    pub fn descriptors_for(&self, ctx: &ModuleContext) -> Vec<MetricDescriptor> {
        let guard = self.entries.read().expect("registry lock");
        guard
            .values()
            .filter_map(|(d, _)| authorize_metric(ctx, d).ok().map(|_| d.clone()))
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<(MetricDescriptor, Arc<dyn MetricHandler>)> {
        let guard = self.entries.read().expect("registry lock");
        guard.get(id).map(|(d, h)| (d.clone(), Arc::clone(h)))
    }

    pub fn query(&self, ctx: &ModuleContext, req: MetricQuery) -> AnalyticsResult<MetricResult> {
        let (desc, handler) = self
            .get(&req.metric)
            .ok_or_else(|| AnalyticsError::UnknownMetric(req.metric.clone()))?;
        authorize_metric(ctx, &desc)?;
        handler.query(ctx, req)
    }

    pub fn snapshot(
        &self,
        ctx: &ModuleContext,
        range: forge_contracts::analytics::TimeRange,
    ) -> AnalyticsResult<BTreeMap<String, MetricResult>> {
        let ids: Vec<String> = self
            .descriptors_for(ctx)
            .into_iter()
            .map(|d| d.id)
            .collect();
        let mut out = BTreeMap::new();
        for id in ids {
            let result = self.query(
                ctx,
                MetricQuery {
                    metric: id.clone(),
                    range: range.clone(),
                    dimensions: Vec::new(),
                    filters: Vec::new(),
                },
            )?;
            out.insert(id, result);
        }
        Ok(out)
    }
}

/// Handler that only compiles SQL (returns zero) — used by Modules at register time.
pub struct DescriptorOnlyHandler {
    descriptors: BTreeMap<String, MetricDescriptor>,
}

impl DescriptorOnlyHandler {
    pub fn new(descriptors: Vec<MetricDescriptor>) -> Self {
        Self {
            descriptors: descriptors.into_iter().map(|d| (d.id.clone(), d)).collect(),
        }
    }
}

impl MetricHandler for DescriptorOnlyHandler {
    fn query(&self, _ctx: &ModuleContext, req: MetricQuery) -> AnalyticsResult<MetricResult> {
        let desc = self
            .descriptors
            .get(&req.metric)
            .ok_or_else(|| AnalyticsError::UnknownMetric(req.metric.clone()))?;
        let compiled = compile_metric(desc, &req)?;
        Ok(MetricResult {
            metric: desc.id.clone(),
            value: serde_json::json!(0),
            row_count: 0,
            sql_hash: compiled.sql_hash,
        })
    }
}

/// Handler that evaluates compiled metrics against [`MemoryTableStore`].
pub struct MemoryMetricHandler {
    store: MemoryTableStore,
    descriptors: BTreeMap<String, MetricDescriptor>,
}

impl MemoryMetricHandler {
    pub fn new(store: MemoryTableStore, descriptors: Vec<MetricDescriptor>) -> Self {
        let map = descriptors.into_iter().map(|d| (d.id.clone(), d)).collect();
        Self {
            store,
            descriptors: map,
        }
    }
}

impl MetricHandler for MemoryMetricHandler {
    fn query(&self, _ctx: &ModuleContext, req: MetricQuery) -> AnalyticsResult<MetricResult> {
        let desc = self
            .descriptors
            .get(&req.metric)
            .ok_or_else(|| AnalyticsError::UnknownMetric(req.metric.clone()))?;
        let compiled = compile_metric(desc, &req)?;
        let guard = self.store.tables.read().expect("store");
        let rows = guard.get(&desc.source).cloned().unwrap_or_default();
        let mut matched = 0u64;
        let mut sum = 0.0f64;
        let mut count = 0u64;
        for row in &rows {
            let ts = row
                .fields
                .get(&desc.time_field)
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if ts < req.range.from_unix || ts >= req.range.to_unix {
                continue;
            }
            let mut ok = true;
            for (field, op, value) in &req.filters {
                let actual = row
                    .fields
                    .get(field)
                    .map(|v| match v {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default();
                ok = match op.as_str() {
                    "eq" | "=" => actual == *value,
                    "neq" | "!=" => actual != *value,
                    _ => false,
                };
                if !ok {
                    break;
                }
            }
            if !ok {
                continue;
            }
            matched += 1;
            count += 1;
            let sum_field = match &desc.aggregation {
                forge_contracts::analytics::MetricAgg::Sum { field }
                | forge_contracts::analytics::MetricAgg::Avg { field } => Some(field.as_str()),
                forge_contracts::analytics::MetricAgg::Count => None,
            };
            if let Some(field) = sum_field {
                let n = row
                    .fields
                    .get(field)
                    .and_then(|v| v.as_f64().or_else(|| v.as_i64().map(|i| i as f64)))
                    .unwrap_or(0.0);
                sum += n;
            }
        }
        let value = match &desc.aggregation {
            forge_contracts::analytics::MetricAgg::Count => serde_json::json!(count),
            forge_contracts::analytics::MetricAgg::Sum { .. } => {
                serde_json::json!(sum as i64)
            }
            forge_contracts::analytics::MetricAgg::Avg { .. } => {
                if count == 0 {
                    serde_json::json!(0.0)
                } else {
                    serde_json::json!(sum / count as f64)
                }
            }
        };
        Ok(MetricResult {
            metric: desc.id.clone(),
            value,
            row_count: matched,
            sql_hash: compiled.sql_hash,
        })
    }
}
