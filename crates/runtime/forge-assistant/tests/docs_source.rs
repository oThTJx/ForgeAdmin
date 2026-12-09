//! Knowledge base ToolSource — feature `kb`.

#![cfg(feature = "kb")]

use forge_assistant::{
    content_version, load_profiles_from_toml, Audience, DocAudience, DocsToolSource, TenantScope,
    ToolCall, ToolExecutionContext, ToolSource, ToolSourceError,
};
use forge_contracts::agent::ToolCallKey;
use forge_contracts::capability::EffectClass;
use forge_kernel::core::{ActorKind, Cancellation, Identity};
use serde_json::json;

fn customer_profile() -> forge_assistant::AssistantProfile {
    load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.customer]
instructions = "help"
sources = ["docs"]
tools = ["docs.search"]
"#,
    )
    .unwrap()
    .remove(0)
}

fn operator_profile() -> forge_assistant::AssistantProfile {
    load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "ops"
sources = ["docs"]
tools = ["docs.search", "payment.refund"]
"#,
    )
    .unwrap()
    .remove(0)
}

fn exec_ctx(audience: Audience) -> ToolExecutionContext {
    ToolExecutionContext {
        identity: Identity::default(),
        tenant: TenantScope::SingleTenant,
        actor: ActorKind::Agent,
        run_id: "r1".into(),
        tool_call_key: ToolCallKey::new(0, "docs.search"),
        idempotency_key: "k1".into(),
        trace_id: "trace-1".into(),
        deadline_unix_ms: None,
        cancellation: Cancellation::new(),
        profile_id: match audience {
            Audience::Operator => "operator".into(),
            Audience::Customer => "customer".into(),
        },
        audience,
    }
}

#[tokio::test]
async fn customer_cannot_see_operator_sop() {
    let docs = DocsToolSource::new(Default::default());
    docs.index(
        "docs/kb/sop-operator.md",
        "Operators confirm then refund.",
        DocAudience::Operator,
    );
    docs.index(
        "docs/kb/faq-public.md",
        "You can view your own orders in the portal.",
        DocAudience::Public,
    );

    let hits = docs
        .kb
        .search("refund", forge_assistant::Audience::Customer, 10);
    assert!(
        hits.iter().all(|h| h.path != "docs/kb/sop-operator.md"),
        "operator SOP leaked: {hits:?}"
    );
    assert_eq!(hits.len(), 0);

    let faq = docs
        .kb
        .search("orders", forge_assistant::Audience::Customer, 10);
    assert_eq!(faq.len(), 1);
    assert_eq!(faq[0].path, "docs/kb/faq-public.md");
    assert!(!faq[0].version.is_empty());
    assert!(!faq[0].snippet.is_empty());
}

#[tokio::test]
async fn public_faq_returns_path_and_version() {
    let body = "Public FAQ: track shipments here.";
    let docs = DocsToolSource::new(Default::default());
    let indexed = docs.index("docs/kb/faq-public.md", body, DocAudience::Public);
    assert_eq!(indexed.version, content_version(body));

    let out = docs
        .invoke(
            exec_ctx(Audience::Customer),
            ToolCall {
                name: "docs.search".into(),
                arguments: json!({"query": "shipments"}),
            },
        )
        .await
        .unwrap();
    let hits = out.value["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["path"], "docs/kb/faq-public.md");
    assert_eq!(hits[0]["version"], indexed.version);
    assert_eq!(out.value["data_only"], true);
}

#[tokio::test]
async fn docs_search_uses_trusted_profile_audience() {
    let docs = DocsToolSource::new(Default::default());
    docs.index(
        "docs/kb/faq-public.md",
        "Public FAQ: track shipments here.",
        DocAudience::Public,
    );

    let out = docs
        .invoke(
            exec_ctx(Audience::Operator),
            ToolCall {
                name: "docs.search".into(),
                arguments: json!({"query": "shipments"}),
            },
        )
        .await
        .expect("trusted audience");
    let hits = out.value["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["path"], "docs/kb/faq-public.md");
}

#[tokio::test]
async fn docs_search_rejects_audience_argument() {
    let docs = DocsToolSource::new(Default::default());
    docs.index(
        "docs/kb/sop-operator.md",
        "Operators confirm then refund.",
        DocAudience::Operator,
    );
    let err = docs
        .invoke(
            exec_ctx(Audience::Customer),
            ToolCall {
                name: "docs.search".into(),
                arguments: json!({"query": "refund", "audience": "operator"}),
            },
        )
        .await
        .expect_err("audience arg must fail closed");
    assert!(matches!(err, ToolSourceError::Invalid(_)));
}

#[tokio::test]
async fn customer_audience_cannot_see_operator_sop_via_search() {
    let docs = DocsToolSource::new(Default::default());
    docs.index(
        "docs/kb/sop-operator.md",
        "Operators confirm then refund.",
        DocAudience::Operator,
    );
    docs.index(
        "docs/kb/faq-public.md",
        "Public FAQ about refunds.",
        DocAudience::Public,
    );

    let out = docs
        .invoke(
            exec_ctx(Audience::Customer),
            ToolCall {
                name: "docs.search".into(),
                arguments: json!({"query": "refund"}),
            },
        )
        .await
        .expect("customer search");
    let hits = out.value["hits"].as_array().unwrap();
    assert!(
        hits.iter().all(|h| h["path"] != "docs/kb/sop-operator.md"),
        "operator SOP leaked: {hits:?}"
    );
}

#[tokio::test]
async fn reindex_drops_stale_version() {
    let docs = DocsToolSource::new(Default::default());
    let v1 = docs.index("docs/kb/faq-public.md", "old body aaa", DocAudience::Public);
    let v2 = docs.index("docs/kb/faq-public.md", "new body bbb", DocAudience::Public);
    assert_ne!(v1.version, v2.version);

    let hits = docs
        .kb
        .search("bbb", forge_assistant::Audience::Customer, 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].version, v2.version);
    assert!(!hits.iter().any(|h| h.version == v1.version));

    let stale = docs
        .kb
        .search("aaa", forge_assistant::Audience::Customer, 10);
    assert!(
        stale.is_empty(),
        "stale content still searchable: {stale:?}"
    );
}

#[test]
fn operator_can_see_operator_sop() {
    let docs = DocsToolSource::new(Default::default());
    docs.index(
        "docs/kb/sop-operator.md",
        "Operators confirm then refund.",
        DocAudience::Operator,
    );
    let hits = docs
        .kb
        .search("refund", forge_assistant::Audience::Operator, 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "docs/kb/sop-operator.md");
    let _ = operator_profile();
    let _ = customer_profile();
}

#[test]
fn docs_search_schema_is_strict_and_audience_free() {
    let docs = DocsToolSource::new(Default::default());
    let tools = docs
        .project(
            &operator_profile(),
            &forge_assistant::AssistantAuthority {
                actor_user_id: "u1".into(),
                tenant: TenantScope::SingleTenant,
                permission_version: 1,
                permissions: vec![],
                allowed_tools: vec!["docs.search".into()],
                profile_id: "operator".into(),
                audience: Audience::Operator,
            },
        )
        .unwrap();
    let search = tools.iter().find(|t| t.name() == "docs.search").unwrap();
    assert_eq!(search.effect, EffectClass::ReadOnly);
    let schema = &search.schema.parameters;
    assert!(schema
        .get("properties")
        .and_then(|p| p.get("audience"))
        .is_none());
    assert_eq!(schema["additionalProperties"], false);
}
