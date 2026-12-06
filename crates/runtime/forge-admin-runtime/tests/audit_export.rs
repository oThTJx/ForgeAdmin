//! Audit sink paging + count (Task 11).

use forge_admin_runtime::{append_audit, AuditSink, MemoryAuditLog};

#[tokio::test]
async fn memory_audit_pages_and_counts() {
    let log = MemoryAuditLog::shared();
    for i in 0..12 {
        append_audit(
            &*log,
            Some("admin"),
            "system.users",
            Some(&format!("u{i}")),
            "update",
            None,
            None,
        )
        .await
        .unwrap();
    }
    assert_eq!(log.count_all().await.unwrap(), 12);
    let page = log.list_page(0, 5).await;
    assert_eq!(page.len(), 5);
    let page2 = log.list_page(5, 5).await;
    assert_eq!(page2.len(), 5);
    let page3 = log.list_page(10, 5).await;
    assert_eq!(page3.len(), 2);
    // Newest first: first page starts at last inserted.
    assert_eq!(page[0].record_id.as_deref(), Some("u11"));
    assert_eq!(page3[1].record_id.as_deref(), Some("u0"));
}
