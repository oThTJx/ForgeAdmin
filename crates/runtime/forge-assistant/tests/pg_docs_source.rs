#![cfg(feature = "postgres")]

use forge_assistant::{DocAudience, PgDocsToolSource};
use forge_data_postgres::PgDatabase;

#[tokio::test(flavor = "multi_thread")]
async fn postgres_docs_source_filters_audience_and_removes_stale_version() {
    let Some(url) = std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
    else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return;
    };
    let db = PgDatabase::connect(&url).await.expect("connect");
    let source = PgDocsToolSource::new(&db);
    source.ensure_schema().await.expect("schema");
    source
        .index(
            "docs/kb/pg-public.md",
            "Postgres searchable shipment guidance.",
            DocAudience::Public,
        )
        .await
        .expect("index public");
    source
        .index(
            "docs/kb/pg-operator.md",
            "Operator-only secret refund runbook.",
            DocAudience::Operator,
        )
        .await
        .expect("index operator");

    let customer = source
        .search("refund", forge_assistant::Audience::Customer, "", 10)
        .await
        .expect("search");
    assert!(customer
        .iter()
        .all(|hit| hit.path != "docs/kb/pg-operator.md"));

    source
        .index(
            "docs/kb/pg-public.md",
            "Replacement public text with a new hash.",
            DocAudience::Public,
        )
        .await
        .expect("reindex");
    let stale = source
        .search("shipment", forge_assistant::Audience::Customer, "", 10)
        .await
        .expect("stale search");
    assert!(stale.is_empty(), "{stale:?}");
}
