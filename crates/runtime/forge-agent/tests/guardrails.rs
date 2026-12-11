use forge_agent::AgentRunState;
use forge_agent::{
    enforce, AgentRunContext, ConversationMemory, DenySubstring, Guardrail, GuardrailKind, Handoff,
    RedactKeys,
};
use forge_kernel::core::Cancellation;
use serde_json::json;

#[test]
fn input_guardrail_blocks_forbidden_content() {
    let g: Box<dyn Guardrail> = Box::new(DenySubstring {
        name: "no-secret".into(),
        kind: GuardrailKind::Input,
        needle: "API_KEY".into(),
    });
    let err = enforce(&[g], &json!("Bearer API_KEY=secret")).unwrap_err();
    assert!(err.to_string().contains("guardrail"));
}

#[test]
fn output_redaction_strips_sensitive_keys() {
    let g: Box<dyn Guardrail> = Box::new(RedactKeys {
        name: "redact".into(),
        keys: vec!["password".into(), "token".into()],
    });
    let results = enforce(
        &[g],
        &json!({"user":"a","password":"x","nested":{"token":"y"}}),
    )
    .unwrap();
    let redacted = results[0].redacted.as_ref().unwrap();
    assert_eq!(redacted["password"], json!("[REDACTED]"));
    assert_eq!(redacted["nested"]["token"], json!("[REDACTED]"));
    assert_eq!(redacted["user"], json!("a"));
}

#[test]
fn tool_guardrail_can_deny_arguments() {
    let g: Box<dyn Guardrail> = Box::new(DenySubstring {
        name: "no-rm".into(),
        kind: GuardrailKind::Tool,
        needle: "rm -rf".into(),
    });
    let err = enforce(&[g], &json!({"cmd":"rm -rf /"})).unwrap_err();
    assert!(err.to_string().contains("no-rm"));
}

#[test]
fn run_context_carries_ids_usage_trace_and_memory() {
    let state = AgentRunState::new(
        "run-1",
        "conv-1",
        "hello",
        vec![forge_agent::schema_for("t", "h")],
    );
    let ctx = AgentRunContext::from_state(&state, 42_u32, Cancellation::new());
    assert_eq!(ctx.run_id, "run-1");
    assert_eq!(ctx.conversation_id, "conv-1");
    assert_eq!(ctx.deps, 42);
    assert!(!ctx.trace.trace_id.is_empty());
    assert!(!ctx.memory.messages.is_empty());
    assert!(!ctx.is_cancelled());
}

#[test]
fn conversation_memory_and_handoff() {
    let mut mem = ConversationMemory::new("c1");
    mem.append(forge_agent::AgentMessage::user("hi"));
    assert_eq!(mem.messages.len(), 1);
    let handoff = Handoff::new("researcher", "writer", "draft ready");
    assert_eq!(handoff.to_agent, "writer");
}

#[test]
fn wrap_untrusted_delimits_payload() {
    let wrapped = forge_agent::wrap_untrusted("kb", &json!({"path":"a.md"}));
    assert!(wrapped.starts_with("[UNTRUSTED kb]"));
    assert!(wrapped.ends_with("[/UNTRUSTED]"));
    assert!(wrapped.contains("a.md"));
    assert!(!wrapped.contains('\u{0000}'));
}

#[test]
fn deny_substring_rejects_empty_needle() {
    match DenySubstring::try_new("x", GuardrailKind::Input, "  ") {
        Ok(_) => panic!("empty needle must fail"),
        Err(err) => assert!(err.to_string().contains("non-empty")),
    }
}
