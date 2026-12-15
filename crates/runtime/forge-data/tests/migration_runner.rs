use forge_data::{MemoryMigrationStore, Migration, Migrator};

#[tokio::test]
async fn migrator_applies_in_order_and_skips_applied() {
    let store = MemoryMigrationStore::new();
    let migrator = Migrator::new(vec![
        Migration::new(2, "add_notes", "CREATE TABLE notes(id text)"),
        Migration::new(1, "init", "CREATE TABLE meta(v int)"),
    ])
    .unwrap();

    let first = migrator.up(&store).await.unwrap();
    assert_eq!(first, vec![1, 2]);
    assert_eq!(
        store.executed_sql(),
        vec![
            "CREATE TABLE meta(v int)".to_string(),
            "CREATE TABLE notes(id text)".to_string(),
        ]
    );

    let second = migrator.up(&store).await.unwrap();
    assert!(second.is_empty());
    assert_eq!(store.executed_sql().len(), 2);
    assert_eq!(
        store.applied(),
        vec![(1, "init".into()), (2, "add_notes".into()),]
    );
}

#[test]
fn migrator_rejects_duplicate_versions() {
    let err = Migrator::new(vec![
        Migration::new(1, "a", "a"),
        Migration::new(1, "b", "b"),
    ])
    .err()
    .expect("duplicate versions");
    assert!(err.to_string().contains("duplicate"));
}

#[tokio::test]
async fn status_reports_pending_and_verify_fails_closed() {
    let store = MemoryMigrationStore::new();
    let first = Migrator::new(vec![Migration::new(1, "init", "SELECT 1")]).unwrap();
    first.up(&store).await.unwrap();

    let next = Migrator::new(vec![
        Migration::new(1, "init", "SELECT 1"),
        Migration::new(2, "add", "SELECT 2"),
    ])
    .unwrap();
    let status = next.status(&store).await.unwrap();
    assert_eq!(status.pending, vec![2]);
    assert!(status.drift.is_empty());
    let err = next.verify(&store).await.expect_err("pending must fail");
    assert!(matches!(
        err,
        forge_data::DataError::PendingMigrations { count: 1 }
    ));

    assert_eq!(next.up(&store).await.unwrap(), vec![2]);
    next.verify(&store).await.unwrap();
}

#[tokio::test]
async fn status_reports_checksum_drift_without_writing() {
    let store = MemoryMigrationStore::new();
    let original = Migrator::new(vec![Migration::new(1, "init", "SELECT 1")]).unwrap();
    original.up(&store).await.unwrap();

    let edited = Migrator::new(vec![Migration::new(1, "init", "SELECT 2")]).unwrap();
    let status = edited.status(&store).await.unwrap();
    assert_eq!(status.drift, vec![1]);
    assert!(status.pending.is_empty());
    let err = edited.verify(&store).await.expect_err("drift must fail");
    assert!(matches!(
        err,
        forge_data::DataError::ChecksumMismatch { version: 1 }
    ));
    assert_eq!(store.executed_sql().len(), 1);
}

#[test]
fn non_transactional_marker_is_opt_in() {
    assert!(Migration::new(1, "a", "SELECT 1").transactional);
    assert!(
        !Migration::non_transactional(2, "idx", "CREATE INDEX CONCURRENTLY i ON t(c)")
            .transactional
    );
}
