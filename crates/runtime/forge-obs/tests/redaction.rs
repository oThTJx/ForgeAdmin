use forge_obs::Redactor;
use serde_json::json;

#[test]
fn cookies_passwords_and_api_keys_are_redacted() {
    let redactor = Redactor::new().with_secret_field("custom_secret");
    let input = json!({
        "password": "p@ss",
        "api_key": "sk-live",
        "cookie": "session=abc",
        "authorization": "Bearer tok",
        "custom_secret": "x",
        "user": "alice",
        "nested": { "token": "t", "ok": true }
    });
    let out = redactor.redact_value(&input);
    assert_eq!(out["password"], json!("[REDACTED]"));
    assert_eq!(out["api_key"], json!("[REDACTED]"));
    assert_eq!(out["cookie"], json!("[REDACTED]"));
    assert_eq!(out["authorization"], json!("[REDACTED]"));
    assert_eq!(out["custom_secret"], json!("[REDACTED]"));
    assert_eq!(out["user"], json!("alice"));
    assert_eq!(out["nested"]["token"], json!("[REDACTED]"));
    assert_eq!(out["nested"]["ok"], json!(true));
}

#[test]
fn prompt_content_omitted_when_trace_content_disabled() {
    let redactor = Redactor::new().trace_content(false);
    let input = json!({
        "run_id": "r1",
        "prompt": "system secret instructions",
        "messages": [{ "role": "user", "content": "hi" }],
        "tool_input": { "q": "leak" },
        "meta": { "model": "x" }
    });
    let out = redactor.redact_value(&input);
    assert_eq!(out["run_id"], json!("r1"));
    assert!(out.get("prompt").is_none());
    assert!(out.get("messages").is_none());
    assert!(out.get("tool_input").is_none());
    assert_eq!(out["meta"]["model"], json!("x"));
}
