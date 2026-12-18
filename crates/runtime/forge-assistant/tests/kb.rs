//! KB tenant isolation, char-safe snippets, and retrieval budget (Plan B Task B6).

#![cfg(feature = "kb")]

use forge_assistant::{
    Audience, DocAudience, DocsToolSource, MemoryKb, TenantScope, KB_MAX_CHARS, KB_MAX_HITS,
};

/// Tenant bucket the default execution context resolves to (single-tenant id).
fn default_tenant_id() -> String {
    TenantScope::default_tenant()
        .as_tenant_id()
        .map(|id| id.as_str().to_string())
        .unwrap_or_default()
}

#[test]
fn chinese_snippet_is_char_safe() {
    let docs = DocsToolSource::new(MemoryKb::new());
    docs.index(
        "docs/zh.md",
        "## 退款\n用户可以在门户中申请退款。详细步骤见下文。",
        DocAudience::Public,
    );
    let hits = docs
        .kb
        .search("退款", Audience::Customer, &default_tenant_id(), 5);
    assert_eq!(hits.len(), 1);
    assert!(hits[0].snippet.contains("退款"));
    assert!(hits[0].snippet.is_char_boundary(hits[0].snippet.len()));
    assert_eq!(hits[0].heading.as_deref(), Some("退款"));
}

#[test]
fn tenant_isolation_and_audience() {
    let docs = DocsToolSource::new(MemoryKb::new());
    docs.index_for_tenant(
        "tenant-a",
        "a.md",
        "Tenant A secret refund policy",
        DocAudience::Customer,
    );
    docs.index_for_tenant(
        "tenant-b",
        "b.md",
        "Tenant B secret refund policy",
        DocAudience::Customer,
    );
    docs.index_for_tenant(
        "tenant-a",
        "ops.md",
        "Operator only SOP refund",
        DocAudience::Operator,
    );

    let a = docs.kb.search("refund", Audience::Customer, "tenant-a", 10);
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].path, "a.md");

    let b = docs.kb.search("refund", Audience::Customer, "tenant-b", 10);
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].path, "b.md");

    let none = docs.kb.search("refund", Audience::Customer, "tenant-x", 10);
    assert!(none.is_empty());

    let customer = docs.kb.search("SOP", Audience::Customer, "tenant-a", 10);
    assert!(customer.is_empty());
}

#[test]
fn empty_query_browses_visible_docs_from_memory() {
    let docs = DocsToolSource::new(MemoryKb::new());
    docs.index("x.md", "hello world", DocAudience::Public);
    for query in ["", "   "] {
        let hits = docs
            .kb
            .search(query, Audience::Customer, &default_tenant_id(), 10);
        assert_eq!(hits.len(), 1, "empty query browses visible docs");
        assert_eq!(hits[0].path, "x.md");
    }
}

#[test]
fn retrieval_budget_caps_hits_and_chars() {
    let docs = DocsToolSource::new(MemoryKb::new());
    for i in 0..20 {
        let body = format!("token-{i} {}", "字".repeat(2_000));
        docs.index(format!("doc-{i}.md"), body, DocAudience::Public);
    }
    let hits = docs
        .kb
        .search("token", Audience::Customer, &default_tenant_id(), 20);
    assert!(hits.len() <= KB_MAX_HITS);
    let total: usize = hits.iter().map(|h| h.snippet.chars().count()).sum();
    assert!(total <= KB_MAX_CHARS + 2_100); // first hit may exceed alone
}
