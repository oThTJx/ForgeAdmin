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
