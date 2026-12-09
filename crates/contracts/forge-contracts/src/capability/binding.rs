//! Atomic Capability descriptor + invoker binding.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_kernel::core::{ActorKind, Identity, ModuleContext};
use serde_json::Value;

use super::descriptor::CapabilityDescriptor;
use super::error::{CapabilityError, CapabilityErrorCode, CapabilityResult};
use super::tenant::TenantScope;

/// Invocation context passed to a Capability invoker.
#[derive(Debug, Clone)]
pub struct CapabilityInvokeContext {
    pub identity: Identity,
    pub tenant: TenantScope,
    pub trace_id: Option<String>,
    pub idempotency_key: Option<String>,
    pub run_id: Option<String>,
    pub tool_call_key: Option<String>,
}

impl CapabilityInvokeContext {
    pub fn new(identity: Identity, tenant: TenantScope) -> Self {
        Self {
            identity,
            tenant,
            trace_id: None,
            idempotency_key: None,
            run_id: None,
            tool_call_key: None,
        }
    }
}

/// Bridge CapabilityInvokeContext → ModuleContext (contracts side; Kernel stays free of this crate).
pub trait ModuleContextBridge {
    fn from_invoke(ctx: CapabilityInvokeContext, actor: ActorKind) -> ModuleContext;
}

impl ModuleContextBridge for ModuleContext {
    fn from_invoke(ctx: CapabilityInvokeContext, actor: ActorKind) -> ModuleContext {
        ModuleContext {
            identity: ctx.identity,
            tenant: ctx.tenant.as_tenant_id().cloned(),
            trace_id: ctx.trace_id.unwrap_or_default(),
            actor,
        }
    }
}

/// JSON Projection-boundary invoker (typed handlers live inside Modules).
pub trait CapabilityInvoker: Send + Sync {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>>;
}

/// Atomic pair: descriptor is never registered without an invoker.
#[derive(Clone)]
pub struct CapabilityBinding {
    descriptor: CapabilityDescriptor,
    invoker: Arc<dyn CapabilityInvoker>,
}

impl std::fmt::Debug for CapabilityBinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CapabilityBinding")
            .field("descriptor", &self.descriptor)
            .field("invoker", &"Arc<dyn CapabilityInvoker>")
            .finish()
    }
}

impl CapabilityBinding {
    /// Paired constructor. Absent invoker fails closed with `BindingMissing`.
    pub fn try_new(
        descriptor: CapabilityDescriptor,
        invoker: Option<Arc<dyn CapabilityInvoker>>,
    ) -> CapabilityResult<Self> {
        let invoker = invoker.ok_or_else(|| {
            CapabilityError::new(
                CapabilityErrorCode::BindingMissing,
                format!("capability `{}` binding requires an invoker", descriptor.id),
            )
        })?;
        Ok(Self {
            descriptor,
            invoker,
        })
    }

    /// Infallible paired constructor when the invoker is already present.
    pub fn new(descriptor: CapabilityDescriptor, invoker: Arc<dyn CapabilityInvoker>) -> Self {
        Self {
            descriptor,
            invoker,
        }
    }

    pub fn descriptor(&self) -> &CapabilityDescriptor {
        &self.descriptor
    }

    pub fn invoker(&self) -> &Arc<dyn CapabilityInvoker> {
        &self.invoker
    }
}
