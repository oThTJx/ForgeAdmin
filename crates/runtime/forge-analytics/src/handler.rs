//! analytics.query / analytics.snapshot Capability bindings.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_contracts::analytics::{MetricQuery, TimeRange};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityDescriptor, CapabilityError, CapabilityErrorCode,
    CapabilityInvokeContext, CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass,
    IdempotencyClass, ModuleContextBridge,
};
use forge_kernel::core::{ActorKind, ModuleContext};
use serde_json::{json, Value};

use crate::registry::AnalyticsRegistry;
use crate::timezone::{day_bounds_unix, timezone_offset_secs};

#[derive(Clone)]
pub struct AnalyticsCapabilitySet {
    pub registry: AnalyticsRegistry,
}

impl AnalyticsCapabilitySet {
    pub fn new(registry: AnalyticsRegistry) -> Self {
        Self { registry }
    }

    pub fn bindings(self: &Arc<Self>) -> Vec<CapabilityBinding> {
        vec![
            CapabilityBinding::new(
                query_descriptor(),
                Arc::new(QueryInvoker {
                    inner: Arc::clone(self),
                }),
            ),
            CapabilityBinding::new(
                snapshot_descriptor(),
                Arc::new(SnapshotInvoker {
                    inner: Arc::clone(self),
                }),
            ),
        ]
    }
}

fn query_descriptor() -> CapabilityDescriptor {
    CapabilityDescriptor::builder("analytics.query")
        .version("0.3.0")
        .description("Run an analytics query")
        .kind(CapabilityKind::Query)
        .policy(CapabilityPolicy {
            policy: "analytics.read".into(),
            permissions: vec!["analytics.query".into()],
            scopes: vec![],
            obligations: vec![],
        })
        .effect(EffectClass::ReadOnly)
        .idempotency(IdempotencyClass::NotApplicable)
        .audit(AuditClass::BestEffort)
        .trace(true)
        .build()
        .expect("analytics.query")
}

fn snapshot_descriptor() -> CapabilityDescriptor {
    CapabilityDescriptor::builder("analytics.snapshot")
        .version("0.3.0")
        .description("Fetch an analytics snapshot")
        .kind(CapabilityKind::Query)
        .policy(CapabilityPolicy {
            policy: "analytics.read".into(),
            permissions: vec!["analytics.snapshot".into()],
            scopes: vec![],
            obligations: vec![],
        })
        .effect(EffectClass::ReadOnly)
        .idempotency(IdempotencyClass::NotApplicable)
        .audit(AuditClass::BestEffort)
        .trace(true)
        .build()
        .expect("analytics.snapshot")
}

pub struct SnapshotRequest {
    pub now_unix: i64,
    pub timezone: String,
}

fn to_capability_err(e: forge_contracts::analytics::AnalyticsError) -> CapabilityError {
    let code = match e {
        forge_contracts::analytics::AnalyticsError::Forbidden => CapabilityErrorCode::PolicyUnknown,
        forge_contracts::analytics::AnalyticsError::UnknownMetric(_) => {
            CapabilityErrorCode::Unknown
        }
        forge_contracts::analytics::AnalyticsError::Invalid(_) => {
            CapabilityErrorCode::SchemaInvalid
        }
        forge_contracts::analytics::AnalyticsError::Internal(_) => CapabilityErrorCode::Unknown,
    };
    CapabilityError::new(code, e.to_string())
}

struct QueryInvoker {
    inner: Arc<AnalyticsCapabilitySet>,
}

impl CapabilityInvoker for QueryInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        Box::pin(async move {
            let mctx = ModuleContext::from_invoke(ctx, ActorKind::User);
            let req: MetricQuery = serde_json::from_value(input).map_err(|e| {
                CapabilityError::new(
                    CapabilityErrorCode::SchemaInvalid,
                    format!("analytics.query input: {e}"),
                )
            })?;
            let result = self
                .inner
                .registry
                .query(&mctx, req)
                .map_err(to_capability_err)?;
            serde_json::to_value(result).map_err(|e| {
                CapabilityError::new(CapabilityErrorCode::SchemaInvalid, e.to_string())
            })
        })
    }
}

struct SnapshotInvoker {
    inner: Arc<AnalyticsCapabilitySet>,
}

impl CapabilityInvoker for SnapshotInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        Box::pin(async move {
            let mctx = ModuleContext::from_invoke(ctx, ActorKind::User);
            let timezone = input
                .get("timezone")
                .and_then(|v| v.as_str())
                .unwrap_or("UTC")
                .to_string();
            let now_unix = input
                .get("now_unix")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| {
                    CapabilityError::new(
                        CapabilityErrorCode::SchemaInvalid,
                        "analytics.snapshot requires now_unix",
                    )
                })?;
            let offset = timezone_offset_secs(&timezone)
                .map_err(|e| CapabilityError::new(CapabilityErrorCode::SchemaInvalid, e))?;
            let (from_unix, to_unix) = day_bounds_unix(now_unix, offset);
            let range = TimeRange::new(from_unix, to_unix, timezone);
            let snap = self
                .inner
                .registry
                .snapshot(&mctx, range)
                .map_err(to_capability_err)?;
            Ok(json!({ "metrics": snap }))
        })
    }
}
