use forge_module_ai_api::{
    AiError, EmbeddingRequest, ModelInvocation, ModelRequest, OperationKind, RealtimeInvocation,
    RealtimeRequest, RouteKey, MODULE_ID,
};

#[test]
fn module_id_is_stable() {
    assert_eq!(MODULE_ID, "forge.module.ai");
}

#[test]
fn route_key_rejects_invalid_segments() {
    assert!(RouteKey::parse("support.reply").is_ok());
    assert!(RouteKey::parse("Support.reply").is_err());
    assert!(RouteKey::parse("support..reply").is_err());
}

#[test]
fn request_kind_mismatch_is_a_stable_error() {
    let err = AiError::route_kind_mismatch(
        RouteKey::parse("knowledge.embed").unwrap(),
        OperationKind::Embedding,
        OperationKind::Chat,
    );
    assert_eq!(err.code(), "AI_ROUTE_KIND_MISMATCH");
}

#[test]
fn route_belongs_to_invocation_not_call_context() {
    let invocation = ModelInvocation::new(
        RouteKey::parse("knowledge.embed").unwrap(),
        ModelRequest::Embedding(EmbeddingRequest::texts(vec!["a".into()])),
    );
    assert_eq!(invocation.route.as_str(), "knowledge.embed");
}

#[test]
fn realtime_route_is_bound_to_realtime_invocation() {
    let invocation = RealtimeInvocation::new(
        RouteKey::parse("assistant.operator.realtime").unwrap(),
        RealtimeRequest::default(),
    );
    assert_eq!(invocation.route.as_str(), "assistant.operator.realtime");
}
