//! Fixture shape: no-CRUD refund approval Command (not compiled into the workspace).
//!
//! Live product reference for Command + CapabilityContribution:
//! `crates/modules/hosted/forge-module-distribution` (`distribution.accrue`).
//! This fixture adds the **approval / Destructive** obligations authors must copy.

use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityContribution, CapabilityDescriptor,
    CapabilityInvokeContext, CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass,
    IdempotencyClass, ModuleContextBridge,
};
use forge_kernel::core::{ActorKind, ModuleContext};
use forge_kernel::module::{Module, ModuleDescriptor, ModuleRegistrar, ModuleResult};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.refunds";
pub const CAPABILITY_ID: &str = "refunds.approve";

/// Policy surface — never open the handler span when this permission is missing.
fn policy() -> CapabilityPolicy {
    CapabilityPolicy {
        policy: "refunds.approve".into(),
        permissions: vec!["payment.refund".into()],
        scopes: vec![],
        obligations: vec![],
    }
}

fn descriptor() -> CapabilityDescriptor {
    CapabilityDescriptor::builder(CAPABILITY_ID)
        .version("0.1.0")
        .description("Approve a refund request")
        .kind(CapabilityKind::Command)
        .policy(policy())
        .effect(EffectClass::Destructive)
        .idempotency(IdempotencyClass::Required)
        .audit(AuditClass::Required)
        .trace(true)
        .build()
        .expect("refunds.approve descriptor")
}

/// Invoker must refuse before side effects when Agent/Admin approval is absent.
/// Product wiring: `ApprovalRequirement` on the Agent tool projection maps from
/// `EffectClass::Destructive` — do not call ledger/DB until approval is recorded.
struct ApproveInvoker;

impl CapabilityInvoker for ApproveInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        _input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, forge_contracts::capability::CapabilityError>> + Send + 'a>>
    {
        Box::pin(async move {
            // Policy / approval gates run *before* this body in Agent/Admin projections.
            let _mctx = ModuleContext::from_invoke(ctx, ActorKind::User);
            Ok(json!({ "status": "approved_stub" }))
        })
    }
}

fn bindings() -> Vec<CapabilityBinding> {
    vec![CapabilityBinding::new(
        descriptor(),
        Arc::new(ApproveInvoker),
    )]
}

pub struct RefundsModule;

impl RefundsModule {
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version("0.1.0")
            .expect("semver")
            .provides("refunds.commands")
    }
}

impl Module for RefundsModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        // Atomic CapabilityContribution — descriptor + invoker together (ADR-022).
        // Intentionally not CRUD: do not contribute an Admin resource.
        let contrib = CapabilityContribution::try_new(MODULE_ID, bindings())
            .map_err(|e| forge_kernel::module::ModuleError::Message(e.to_string()))?;
        registrar.contribute_merge(contrib, |dst, src| dst.merge(src))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destructive_command_requires_idempotency_and_audit() {
        let d = descriptor();
        assert_eq!(d.effect, EffectClass::Destructive);
        assert_eq!(d.idempotency, IdempotencyClass::Required);
        assert_eq!(d.audit, AuditClass::Required);
        assert_eq!(d.kind, CapabilityKind::Command);
    }

    #[test]
    fn contribution_carries_binding() {
        let contrib = CapabilityContribution::try_new(MODULE_ID, bindings()).unwrap();
        assert!(contrib
            .entries()
            .iter()
            .any(|e| e.binding.descriptor().id == CAPABILITY_ID));
    }
}

