use std::collections::BTreeMap;

use forge_model::{
    compile_prompt, PromptBinding, PromptDefinition, PromptFragment, PromptMessageTemplate,
    PromptStatus, PromptStore, PromptVarType, PromptVariable, PromptVersion,
};
use forge_module_ai_api::{ChatItem, ContentPart, MessageRole};
use serde_json::json;

fn base_definition(locale: Option<&str>, allow_extra: bool) -> PromptDefinition {
    PromptDefinition {
        key: "assistant.system".into(),
        owner: "platform".into(),
        locale: locale.map(str::to_string),
        variables: vec![
            PromptVariable {
                name: "product".into(),
                required: true,
                default: None,
                var_type: PromptVarType::String,
            },
            PromptVariable {
                name: "tone".into(),
                required: false,
                default: Some("neutral".into()),
                var_type: PromptVarType::String,
            },
        ],
        output_schema: Some(json!({"type":"object"})),
        active_version: None,
        allow_extra,
    }
}

fn draft_version(version: &str) -> PromptVersion {
    PromptVersion {
        prompt_key: "assistant.system".into(),
        version: version.into(),
        status: PromptStatus::Draft,
        messages: vec![
            PromptMessageTemplate {
                role: MessageRole::System,
                content: "You help {{ product }}. Tone={{ tone }}. {{> policy }}".into(),
            },
            PromptMessageTemplate {
                role: MessageRole::User,
                content: "Task: {{ task }}".into(),
            },
        ],
        fragments: vec![PromptFragment {
            id: "policy".into(),
            content: "No secrets.".into(),
        }],
        content_hash: String::new(),
        created_by: "tester".into(),
        output_schema: Some(json!({"type":"object","properties":{"ok":{"type":"boolean"}}})),
        published_at_unix_ms: None,
    }
}

#[test]
fn renders_variables_fragments_and_retains_schema() {
    let mut store = PromptStore::new();
    store.upsert_definition(base_definition(None, true));
    store.put_draft(draft_version("1")).unwrap();
    store.publish("assistant.system", "1", 1_700_000_000_000).unwrap();

    let mut vars = BTreeMap::new();
    vars.insert("product".into(), json!("Forge"));
    vars.insert("task".into(), json!("summarize"));

    let compiled = compile_prompt(
        &store,
        &PromptBinding {
            prompt_key: "assistant.system".into(),
            version: None,
        },
        &vars,
        None,
    )
    .unwrap();

    assert_eq!(compiled.key, "assistant.system");
    assert_eq!(compiled.version, "1");
    assert!(!compiled.content_hash.is_empty());
    assert_eq!(
        compiled.output_schema,
        Some(json!({"type":"object","properties":{"ok":{"type":"boolean"}}}))
    );
    match &compiled.items[0] {
        ChatItem::Message { role, content } => {
            assert_eq!(*role, MessageRole::System);
            match &content[0] {
                ContentPart::Text { text } => {
                    assert_eq!(text, "You help Forge. Tone=neutral. No secrets.");
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        other => panic!("unexpected {other:?}"),
    }
    match &compiled.items[1] {
        ChatItem::Message {
            content: parts, ..
        } => match &parts[0] {
            ContentPart::Text { text } => assert_eq!(text, "Task: summarize"),
            other => panic!("unexpected {other:?}"),
        },
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn missing_required_and_unknown_variables_fail() {
    let mut store = PromptStore::new();
    store.upsert_definition(base_definition(None, false));
    store.put_draft(draft_version("1")).unwrap();
    store.publish("assistant.system", "1", 1).unwrap();

    let err = compile_prompt(
        &store,
        &PromptBinding {
            prompt_key: "assistant.system".into(),
            version: None,
        },
        &BTreeMap::new(),
        None,
    )
    .unwrap_err();
    assert_eq!(err.code(), "AI_PROMPT_VARIABLE_MISSING");

    let mut vars = BTreeMap::new();
    vars.insert("product".into(), json!("Forge"));
    vars.insert("extra".into(), json!("nope"));
    let err = compile_prompt(
        &store,
        &PromptBinding {
            prompt_key: "assistant.system".into(),
            version: None,
        },
        &vars,
        None,
    )
    .unwrap_err();
    assert_eq!(err.code(), "AI_PROMPT_VALIDATION_FAILED");
    assert!(err.message().contains("unknown"));
}

#[test]
fn locale_fallback_order() {
    let mut store = PromptStore::new();
    store.upsert_definition(base_definition(None, true));
    store.upsert_definition(PromptDefinition {
        locale: Some("zh".into()),
        active_version: Some("zh1".into()),
        ..base_definition(Some("zh"), true)
    });
    store.upsert_definition(PromptDefinition {
        locale: Some("zh-CN".into()),
        active_version: Some("zhcn1".into()),
        ..base_definition(Some("zh-CN"), true)
    });

    let mut zh = draft_version("zh1");
    zh.prompt_key = "assistant.system".into();
    zh.messages[0].content = "zh {{ product }}".into();
    store.put_draft(zh).unwrap();
    store.publish("assistant.system", "zh1", 1).unwrap();

    let mut zhcn = draft_version("zhcn1");
    zhcn.messages[0].content = "zh-CN {{ product }}".into();
    store.put_draft(zhcn).unwrap();
    store.publish("assistant.system", "zhcn1", 2).unwrap();

    let mut vars = BTreeMap::new();
    vars.insert("product".into(), json!("Forge"));
    vars.insert("task".into(), json!("x"));

    let exact = compile_prompt(
        &store,
        &PromptBinding {
            prompt_key: "assistant.system".into(),
            version: None,
        },
        &vars,
        Some("zh-CN"),
    )
    .unwrap();
    assert_eq!(exact.locale.as_deref(), Some("zh-CN"));
    assert_eq!(exact.version, "zhcn1");

    // Remove exact locale definition to force language fallback.
    let mut store2 = PromptStore::new();
    store2.upsert_definition(base_definition(None, true));
    store2.upsert_definition(PromptDefinition {
        locale: Some("zh".into()),
        active_version: Some("zh1".into()),
        ..base_definition(Some("zh"), true)
    });
    let mut zh = draft_version("zh1");
    zh.messages[0].content = "zh {{ product }}".into();
    store2.put_draft(zh).unwrap();
    store2.publish("assistant.system", "zh1", 1).unwrap();

    let lang = compile_prompt(
        &store2,
        &PromptBinding {
            prompt_key: "assistant.system".into(),
            version: None,
        },
        &vars,
        Some("zh-CN"),
    )
    .unwrap();
    assert_eq!(lang.locale.as_deref(), Some("zh"));
    assert_eq!(lang.version, "zh1");
}

#[test]
fn published_versions_are_immutable() {
    let mut store = PromptStore::new();
    store.upsert_definition(base_definition(None, true));
    store.put_draft(draft_version("1")).unwrap();
    store.publish("assistant.system", "1", 10).unwrap();

    let err = store.put_draft(draft_version("1")).unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
    assert!(err.message().contains("immutable"));

    let published = store.get_version("assistant.system", "1").unwrap();
    assert_eq!(published.status, PromptStatus::Published);
    assert_eq!(published.published_at_unix_ms, Some(10));
}

#[test]
fn rejects_expressions_and_undeclared_fragments() {
    let mut store = PromptStore::new();
    store.upsert_definition(base_definition(None, true));
    let mut version = draft_version("1");
    version.messages[0].content = "Hello {{ product + 1 }}".into();
    store.put_draft(version).unwrap();
    store.publish("assistant.system", "1", 1).unwrap();

    let mut vars = BTreeMap::new();
    vars.insert("product".into(), json!("Forge"));
    vars.insert("task".into(), json!("x"));
    let err = compile_prompt(
        &store,
        &PromptBinding {
            prompt_key: "assistant.system".into(),
            version: None,
        },
        &vars,
        None,
    )
    .unwrap_err();
    assert_eq!(err.code(), "AI_PROMPT_VALIDATION_FAILED");
    assert!(err.message().contains("unsupported"));

    let mut store = PromptStore::new();
    store.upsert_definition(base_definition(None, true));
    let mut version = draft_version("2");
    version.messages[0].content = "{{> missing }}".into();
    store.put_draft(version).unwrap();
    store.publish("assistant.system", "2", 2).unwrap();
    let err = compile_prompt(
        &store,
        &PromptBinding {
            prompt_key: "assistant.system".into(),
            version: Some("2".into()),
        },
        &vars,
        None,
    )
    .unwrap_err();
    assert!(err.message().contains("unknown prompt fragment"));
}
