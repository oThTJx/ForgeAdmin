//! Recipient-kind isolation across inbox entry points (C-end plan Task 1).

use forge_module_messaging::{
    delivery_scope_key, deterministic_inbox_id, InboxFilter, InboxRecord, InboxStore,
    MemoryInboxStore,
};
use forge_module_messaging_api::{Recipient, RecipientKind};

#[tokio::test]
async fn same_id_string_is_isolated_across_the_six_entry_points() {
    let store = MemoryInboxStore::new();
    let op = Recipient::operator("shared");
    let mb = Recipient::member("shared");
    let row = InboxRecord::new(&op, "t", "b", 1);
    let row_id = row.id.clone();
    store.create(row).await.unwrap();

    assert_eq!(
        store.page(&mb, InboxFilter::page(0, 10)).await.unwrap().1,
        0
    );
    assert!(store
        .unread_counts(&mb)
        .await
        .unwrap()
        .iter()
        .all(|c| c.unread == 0));
    assert_eq!(
        store
            .mark_read(&mb, std::slice::from_ref(&row_id), 2)
            .await
            .unwrap(),
        0
    );
    assert_eq!(store.mark_all_read(&mb, 3).await.unwrap(), 0);
    assert_eq!(
        store
            .delete(&mb, std::slice::from_ref(&row_id))
            .await
            .unwrap(),
        0
    );
    // Operator row is still unread; clear_read on member must not touch it.
    assert_eq!(store.clear_read(&mb).await.unwrap(), 0);
    let (_, total, unread) = store.page(&op, InboxFilter::page(0, 10)).await.unwrap();
    assert_eq!((total, unread), (1, 1));

    // Prove operator ops still work on the real row.
    assert_eq!(
        store
            .mark_read(&op, std::slice::from_ref(&row_id), 4)
            .await
            .unwrap(),
        1
    );
    let _ = row;
}

#[test]
fn delivery_scope_key_includes_recipient_kind() {
    assert_ne!(
        delivery_scope_key(RecipientKind::Operator, "c1", "shared"),
        delivery_scope_key(RecipientKind::Member, "c1", "shared"),
    );
}

#[test]
fn deterministic_inbox_id_includes_recipient_kind() {
    assert_ne!(
        deterministic_inbox_id(RecipientKind::Operator, "c1", "shared"),
        deterministic_inbox_id(RecipientKind::Member, "c1", "shared"),
    );
}
