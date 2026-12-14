use crate::{
    ClientContext, CreatePaymentInput, PayableRef, PayableSnapshot, PaymentAttemptDetail,
    PaymentAttemptId, PaymentAttemptView, PaymentError, PaymentFuture, PaymentMethodView,
    PaymentPrincipal, PaymentRefundDetail, PaymentRefundId, PaymentRefundStatus, PaymentResult,
    VerifiedSettlement,
};
use std::collections::BTreeMap;
use std::sync::Arc;

pub trait PayableResolver: Send + Sync {
    fn source(&self) -> &str;

    fn resolve<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        payable_id: &'a str,
    ) -> PaymentFuture<'a, PayableSnapshot>;
}

#[derive(Clone, Default)]
pub struct PayableResolverRegistry {
    resolvers: BTreeMap<String, Arc<dyn PayableResolver>>,
}

impl PayableResolverRegistry {
    pub fn new(resolvers: Vec<Arc<dyn PayableResolver>>) -> Result<Self, PaymentError> {
        let mut by_source = BTreeMap::new();
        for resolver in resolvers {
            let source = resolver.source().to_string();
            if by_source.insert(source.clone(), resolver).is_some() {
                return Err(PaymentError::Conflict(format!(
                    "duplicate payable resolver `{source}`"
                )));
            }
        }
        Ok(Self {
            resolvers: by_source,
        })
    }

    pub fn require(&self, source: &str) -> Result<Arc<dyn PayableResolver>, PaymentError> {
        self.resolvers.get(source).cloned().ok_or_else(|| {
            PaymentError::InvalidRequest(format!("unknown payable source `{source}`"))
        })
    }

    pub fn resolve<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        payable: &'a PayableRef,
    ) -> PaymentFuture<'a, PayableSnapshot> {
        Box::pin(async move {
            let resolver = self.require(&payable.source)?;
            resolver.resolve(principal, &payable.payable_id).await
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettlementOutcome {
    Applied,
    AlreadyApplied,
}

pub trait PaymentSettlementSink: Send + Sync {
    fn source(&self) -> &str;

    fn payment_settled<'a>(
        &'a self,
        event: VerifiedSettlement,
    ) -> PaymentFuture<'a, SettlementOutcome>;
}

#[derive(Clone, Default)]
pub struct SettlementSinkRegistry {
    sinks: BTreeMap<String, Arc<dyn PaymentSettlementSink>>,
}

impl SettlementSinkRegistry {
    pub fn new(sinks: Vec<Arc<dyn PaymentSettlementSink>>) -> Result<Self, PaymentError> {
        let mut by_source = BTreeMap::new();
        for sink in sinks {
            let source = sink.source().to_string();
            if by_source.insert(source.clone(), sink).is_some() {
                return Err(PaymentError::Conflict(format!(
                    "duplicate settlement sink `{source}`"
                )));
            }
        }
        Ok(Self { sinks: by_source })
    }

    pub fn require(&self, source: &str) -> Result<Arc<dyn PaymentSettlementSink>, PaymentError> {
        self.sinks.get(source).cloned().ok_or_else(|| {
            PaymentError::InvalidRequest(format!("unknown settlement source `{source}`"))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateRefundInput {
    pub attempt_id: PaymentAttemptId,
    pub amount_minor: i64,
    pub idempotency_key: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PaymentRefundView {
    pub id: PaymentRefundId,
    pub attempt_id: PaymentAttemptId,
    pub status: PaymentRefundStatus,
    pub amount_minor: i64,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorRefundOutcome {
    pub refund: PaymentRefundDetail,
    /// True when the idempotency key already identified this refund and no
    /// provider call or state change occurred.
    pub replayed: bool,
}

pub trait PaymentService: Send + Sync {
    fn list_payment_methods<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        client: &'a ClientContext,
    ) -> PaymentFuture<'a, Vec<PaymentMethodView>>;

    fn create_payment<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        input: CreatePaymentInput,
    ) -> PaymentFuture<'a, PaymentResult>;

    fn query_payment<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        attempt_id: &'a PaymentAttemptId,
    ) -> PaymentFuture<'a, PaymentAttemptView>;

    fn close_payment<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        attempt_id: &'a PaymentAttemptId,
    ) -> PaymentFuture<'a, PaymentAttemptView>;

    fn refund<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        input: CreateRefundInput,
    ) -> PaymentFuture<'a, PaymentRefundView>;

    fn query_refund<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        refund_id: &'a PaymentRefundId,
    ) -> PaymentFuture<'a, PaymentRefundView>;
}

pub trait PaymentOperatorService: Send + Sync {
    fn attempt_detail<'a>(
        &'a self,
        tenant_id: &'a str,
        attempt_id: &'a PaymentAttemptId,
    ) -> PaymentFuture<'a, PaymentAttemptDetail>;

    fn refund_as_operator<'a>(
        &'a self,
        tenant_id: &'a str,
        input: CreateRefundInput,
    ) -> PaymentFuture<'a, OperatorRefundOutcome>;

    /// Compensate a verified capture that arrived after the attempt expired.
    fn refund_late_capture<'a>(
        &'a self,
        tenant_id: &'a str,
        input: CreateRefundInput,
    ) -> PaymentFuture<'a, OperatorRefundOutcome>;

    fn refund_detail<'a>(
        &'a self,
        tenant_id: &'a str,
        refund_id: &'a PaymentRefundId,
    ) -> PaymentFuture<'a, PaymentRefundDetail>;
}
