//! Fail-closed gateway for unit tests that do not need provider I/O.
//!
//! Production hosts must wire [`forge_model::UnifiedModelGateway`] (see
//! `apps/forge-admin/server/src/wiring/ai_runtime.rs`).

use forge_module_ai_api::{
    AiError, AiFuture, AiGateway, AiStreamFuture, CallContext, MediaJobFuture, MediaJobHandle,
    ModelInvocation, OperationKind, RealtimeFuture, RealtimeInvocation,
};

/// Test-only gateway that rejects every operation.
#[derive(Debug, Default)]
pub struct NoopAiGateway;

impl AiGateway for NoopAiGateway {
    fn invoke<'a>(&'a self, _ctx: CallContext, invocation: ModelInvocation) -> AiFuture<'a> {
        Box::pin(async move {
            Err(AiError::unsupported_operation(
                invocation.request.operation_kind(),
            ))
        })
    }

    fn stream<'a>(&'a self, _ctx: CallContext, _invocation: ModelInvocation) -> AiStreamFuture<'a> {
        Box::pin(async { Err(AiError::unsupported_operation(OperationKind::Chat)) })
    }

    fn open_realtime<'a>(
        &'a self,
        _ctx: CallContext,
        _invocation: RealtimeInvocation,
    ) -> RealtimeFuture<'a> {
        Box::pin(async { Err(AiError::unsupported_operation(OperationKind::Realtime)) })
    }

    fn poll_media<'a>(&'a self, _ctx: CallContext, _handle: MediaJobHandle) -> MediaJobFuture<'a> {
        Box::pin(async {
            Err(AiError::unsupported_operation(
                OperationKind::VideoGeneration,
            ))
        })
    }
}
