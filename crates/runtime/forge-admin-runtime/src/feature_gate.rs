//! Tenant feature entitlement gate (ADR-030 §4.6).
//!
//! Hosted modules receive this from the host. Absent/unknown provider or
//! unconfigured gate fails closed (`false`).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub trait FeatureGate: Send + Sync {
    fn enabled<'a>(
        &'a self,
        tenant_id: &'a str,
        feature_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
}

pub type SharedFeatureGate = Arc<dyn FeatureGate>;
