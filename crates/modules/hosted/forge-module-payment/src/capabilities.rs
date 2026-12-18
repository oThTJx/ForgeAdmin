use crate::{PaymentModuleRuntime, PaymentReconciler};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityContribution, CapabilityDescriptor, CapabilityError,
    CapabilityErrorCode, CapabilityInvokeContext, CapabilityInvoker, CapabilityKind,
    CapabilityPolicy, EffectClass, IdempotencyClass,
};
use forge_kernel::core::ModuleId;
use forge_module_payment_api::{
    CreatePaymentInput, CreateRefundInput, PaymentAttemptId, PaymentPrincipal, PaymentService,
};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub fn contribution(
    runtime: &PaymentModuleRuntime,
) -> Result<CapabilityContribution, CapabilityError> {
    CapabilityContribution::try_new(
        ModuleId::new(crate::MODULE_ID),
        vec![
            CapabilityBinding::new(
                descriptor(
                    "payment.create",
                    "Create a payment from a server-authoritative payable",
                    CapabilityKind::Command,
                    "payment.create",
                    EffectClass::External,
                    IdempotencyClass::Required,
                ),
                Arc::new(CreatePaymentInvoker {
                    service: runtime.service.clone(),
                }),
            ),
            CapabilityBinding::new(
                descriptor(
                    "payment.query",
                    "Read an owned payment attempt",
                    CapabilityKind::Query,
                    "payment.query",
                    EffectClass::ReadOnly,
                    IdempotencyClass::NotApplicable,
                ),
                Arc::new(QueryPaymentInvoker {
                    service: runtime.service.clone(),
                }),
            ),
            CapabilityBinding::new(
                descriptor(
                    "payment.close",
                    "Close a pending payment attempt",
                    CapabilityKind::Command,
                    "payment.close",
                    EffectClass::External,
                    IdempotencyClass::Supported,
                ),
                Arc::new(ClosePaymentInvoker {
                    service: runtime.service.clone(),
                }),
            ),
            CapabilityBinding::new(
                descriptor(
                    "payment.refund",
                    "Request an idempotent payment refund",
                    CapabilityKind::Command,
                    "payment.refund",
                    EffectClass::External,
                    IdempotencyClass::Required,
                ),
                Arc::new(RefundPaymentInvoker {
                    service: runtime.service.clone(),
                }),
            ),
            CapabilityBinding::new(
                descriptor(
                    "payment.reconcile",
                    "Reconcile a pending or unknown payment attempt",
                    CapabilityKind::Command,
                    "payment.reconcile",
                    EffectClass::External,
                    IdempotencyClass::Supported,
                ),
                Arc::new(ReconcilePaymentInvoker {
                    reconciler: runtime.reconciler.clone(),
                }),
            ),
        ],
    )
}

fn descriptor(
    id: &str,
    description: &str,
    kind: CapabilityKind,
    permission: &str,
    effect: EffectClass,
    idempotency: IdempotencyClass,
) -> CapabilityDescriptor {
    CapabilityDescriptor::builder(id)
        .version(env!("CARGO_PKG_VERSION"))
        .description(description)
        .kind(kind)
        .policy(CapabilityPolicy {
            policy: "payment".into(),
            permissions: vec![permission.into()],
            scopes: vec![],
            obligations: vec![],
        })
        .effect(effect)
        .idempotency(idempotency)
        .audit(if effect == EffectClass::ReadOnly {
            AuditClass::NotApplicable
        } else {
            AuditClass::Required
        })
        .trace(true)
        .build()
        .expect("payment capability descriptor")
}

fn principal(ctx: &CapabilityInvokeContext) -> PaymentPrincipal {
    PaymentPrincipal {
        tenant_id: ctx
            .tenant
            .as_tenant_id()
            .map(|tenant| tenant.as_str().to_string())
            .unwrap_or_else(|| "default".into()),
        payer_id: ctx
            .identity
            .user_id
            .clone()
            .unwrap_or_else(|| "capability".into()),
    }
}

fn capability_error(error: impl std::fmt::Display) -> CapabilityError {
    CapabilityError::new(CapabilityErrorCode::Unknown, error.to_string())
}

fn input_text(input: &Value, key: &str) -> Result<String, CapabilityError> {
    input
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                format!("payment input missing `{key}`"),
            )
        })
}

struct CreatePaymentInvoker {
    service: Arc<dyn PaymentService>,
}

impl CapabilityInvoker for CreatePaymentInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        Box::pin(async move {
            let input: CreatePaymentInput =
                serde_json::from_value(input).map_err(capability_error)?;
            let result = self
                .service
                .create_payment(&principal(&ctx), input)
                .await
                .map_err(capability_error)?;
            serde_json::to_value(result).map_err(capability_error)
        })
    }
}

struct QueryPaymentInvoker {
    service: Arc<dyn PaymentService>,
}

impl CapabilityInvoker for QueryPaymentInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        Box::pin(async move {
            let attempt_id = PaymentAttemptId::parse(input_text(&input, "attempt_id")?)
                .map_err(capability_error)?;
            let result = self
                .service
                .query_payment(&principal(&ctx), &attempt_id)
                .await
                .map_err(capability_error)?;
            serde_json::to_value(result).map_err(capability_error)
        })
    }
}

struct ClosePaymentInvoker {
    service: Arc<dyn PaymentService>,
}

impl CapabilityInvoker for ClosePaymentInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        Box::pin(async move {
            let attempt_id = PaymentAttemptId::parse(input_text(&input, "attempt_id")?)
                .map_err(capability_error)?;
            let result = self
                .service
                .close_payment(&principal(&ctx), &attempt_id)
                .await
                .map_err(capability_error)?;
            serde_json::to_value(result).map_err(capability_error)
        })
    }
}

struct RefundPaymentInvoker {
    service: Arc<dyn PaymentService>,
}

impl CapabilityInvoker for RefundPaymentInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        Box::pin(async move {
            let input = CreateRefundInput {
                attempt_id: PaymentAttemptId::parse(input_text(&input, "attempt_id")?)
                    .map_err(capability_error)?,
                amount_minor: input
                    .get("amount_minor")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| {
                        CapabilityError::new(
                            CapabilityErrorCode::SchemaInvalid,
                            "payment refund input missing `amount_minor`",
                        )
                    })?,
                idempotency_key: input_text(&input, "idempotency_key")?,
                reason: input
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            };
            let result = self
                .service
                .refund(&principal(&ctx), input)
                .await
                .map_err(capability_error)?;
            serde_json::to_value(result).map_err(capability_error)
        })
    }
}

struct ReconcilePaymentInvoker {
    reconciler: Arc<PaymentReconciler>,
}

impl CapabilityInvoker for ReconcilePaymentInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        Box::pin(async move {
            let attempt_id = PaymentAttemptId::parse(input_text(&input, "attempt_id")?)
                .map_err(capability_error)?;
            let tenant_id = principal(&ctx).tenant_id;
            let result = self
                .reconciler
                .reconcile(&tenant_id, &attempt_id)
                .await
                .map_err(capability_error)?;
            Ok(json!({
                "attempt": result.attempt,
                "provider_status": result.provider_status,
                "trade_state": result.trade_state,
                "provider_trade_no": result.provider_trade_no,
            }))
        })
    }
}
