//! Inbox `seq` cursor / `list_since` (C-end plan Task 2).

use forge_module_messaging::{InboxRecord, InboxStore, MemoryInboxStore};
use forge_module_messaging_api::Recipient;

#[tokio::test]
async fn list_since_returns_strictly_increasing_seq_without_gap() {
    let store = MemoryInboxStore::new();
    let alice = Recipient::operator("alice");
    for i in 0..5 {
        store
            .create(InboxRecord::new(&alice, format!("t{i}"), "body", 10 + i))
            .await
            .unwrap();
    }
    let rows = store.list_since(&alice, None, 100).await.unwrap();
    assert_eq!(rows.len(), 5);
    let seqs: Vec<i64> = rows.iter().map(|r| r.seq).collect();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "seqs={seqs:?}");
    assert_eq!(seqs[0], 1);
}

#[tokio::test]
async fn list_since_with_after_seq_beyond_max_returns_empty_not_error() {
    let store = MemoryInboxStore::new();
    let alice = Recipient::operator("alice");
    store
        .create(InboxRecord::new(&alice, "t", "b", 1))
        .await
        .unwrap();
    let rows = store.list_since(&alice, Some(9_999), 10).await.unwrap();
    assert!(rows.is_empty());
}

#[tokio::test]
async fn list_since_with_after_seq_zero_returns_from_head() {
    let store = MemoryInboxStore::new();
    let alice = Recipient::operator("alice");
    store
        .create(InboxRecord::new(&alice, "a", "b", 1))
        .await
        .unwrap();
    store
        .create(InboxRecord::new(&alice, "c", "d", 2))
        .await
        .unwrap();
    let from_none = store.list_since(&alice, None, 10).await.unwrap();
    let from_zero = store.list_since(&alice, Some(0), 10).await.unwrap();
    assert_eq!(from_none.len(), 2);
    assert_eq!(
        from_none.iter().map(|r| r.seq).collect::<Vec<_>>(),
        from_zero.iter().map(|r| r.seq).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn list_since_respects_recipient_kind_isolation() {
    let store = MemoryInboxStore::new();
    let op = Recipient::operator("shared");
    let mb = Recipient::member("shared");
    store
        .create(InboxRecord::new(&op, "op", "b", 1))
        .await
        .unwrap();
    store
        .create(InboxRecord::new(&mb, "mb", "b", 2))
        .await
        .unwrap();
    let op_rows = store.list_since(&op, None, 10).await.unwrap();
    let mb_rows = store.list_since(&mb, None, 10).await.unwrap();
    assert_eq!(op_rows.len(), 1);
    assert_eq!(mb_rows.len(), 1);
    assert_eq!(op_rows[0].title, "op");
    assert_eq!(mb_rows[0].title, "mb");
}
