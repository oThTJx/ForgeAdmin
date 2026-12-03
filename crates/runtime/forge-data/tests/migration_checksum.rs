use forge_data::{
    DataError, MemoryMigrationStore, MemoryOwnedMigrationLedger, Migration, MigrationChecksum,
    MigrationOwner, MigrationStore, Migrator,
};

#[test]
fn checksum_is_sha256_of_name_and_sql() {
    let m = Migration::new(1, "init", "CREATE TABLE t(id int)");
    let checksum = m.checksum();
    assert_eq!(
        checksum,
        MigrationChecksum::compute("init", "CREATE TABLE t(id int)")
    );
    assert_eq!(checksum.to_hex().len(), 64);
    assert_ne!(
        checksum,
        MigrationChecksum::compute("init", "CREATE TABLE t(id text)")
    );
}

#[tokio::test]
async fn unchanged_sql_passes_check() {
    let store = MemoryMigrationStore::new();
    let migrator =
        Migrator::new(vec![Migration::new(1, "init", "CREATE TABLE t(id int)")]).unwrap();
    migrator.up(&store).await.unwrap();
    migrator.check(&store).await.expect("checksum ok");
}

#[tokio::test]
async fn changed_sql_returns_checksum_mismatch() {
    let store = MemoryMigrationStore::new();
    let original =
        Migrator::new(vec![Migration::new(1, "init", "CREATE TABLE t(id int)")]).unwrap();
    original.up(&store).await.unwrap();

    let changed =
        Migrator::new(vec![Migration::new(1, "init", "CREATE TABLE t(id text)")]).unwrap();
    let err = changed.check(&store).await.expect_err("must mismatch");
    assert!(
        matches!(err, DataError::ChecksumMismatch { version: 1 }),
        "{err:?}"
    );
}

#[tokio::test]
async fn missing_historical_checksum_fails_until_backfilled() {
    let store = MemoryMigrationStore::new();
    store.insert_legacy(1, "init");
    let migrator =
        Migrator::new(vec![Migration::new(1, "init", "CREATE TABLE t(id int)")]).unwrap();

    let err = migrator.check(&store).await.expect_err("missing checksum");
    assert!(
        matches!(err, DataError::MissingChecksum { version: 1 }),
        "{err:?}"
    );

    let expected = MigrationChecksum::compute("init", "CREATE TABLE t(id int)");
    store.backfill_checksum(1, expected).await.unwrap();
    migrator.check(&store).await.expect("after backfill");

    // Never overwrite an applied checksum automatically.
    let other = MigrationChecksum::compute("init", "CREATE TABLE t(id text)");
    let err = store
        .backfill_checksum(1, other)
        .await
        .expect_err("refuse overwrite");
    assert!(matches!(err, DataError::ChecksumMismatch { version: 1 }));
}

#[tokio::test]
async fn owned_ledgers_allow_same_version_under_different_owners() {
    let ledger = MemoryOwnedMigrationLedger::new();
    let orders = ledger.for_owner(MigrationOwner::extension("forge.extension.orders"));
    let crm = ledger.for_owner(MigrationOwner::extension("forge.extension.crm"));

    let orders_mig = Migrator::new(vec![Migration::new(
        100,
        "orders_init",
        "CREATE TABLE orders(id text)",
    )])
    .unwrap();
    let crm_mig = Migrator::new(vec![Migration::new(
        100,
        "crm_init",
        "CREATE TABLE crm(id text)",
    )])
    .unwrap();

    orders_mig.up(&orders).await.unwrap();
    crm_mig.up(&crm).await.unwrap();

    orders_mig.check(&orders).await.unwrap();
    crm_mig.check(&crm).await.unwrap();

    let orders_reg = orders.applied_registry().await.unwrap();
    assert_eq!(
        orders_reg[0].owner.as_ref().map(|o| o.id.as_str()),
        Some("forge.extension.orders")
    );
    assert!(!ledger.attempts().is_empty());

    let orders_tampered = Migrator::new(vec![Migration::new(
        100,
        "orders_init",
        "CREATE TABLE orders(id int)",
    )])
    .unwrap();
    assert!(matches!(
        orders_tampered.check(&orders).await.unwrap_err(),
        DataError::ChecksumMismatch { version: 100 }
    ));
    crm_mig.check(&crm).await.expect("crm ledger untouched");
}

#[test]
fn legacy_plugin_and_extension_ids_map_to_module_owners() {
    let system = MigrationOwner::from_legacy_plugin_id("forge.plugin.system").unwrap();
    assert_eq!(system.id, "forge.module.system");
    let orders = MigrationOwner::from_legacy_plugin_id("forge.plugin.orders").unwrap();
    assert_eq!(orders.id, "forge.module.orders");
    let legacy_orders = MigrationOwner::from_legacy_plugin_id("forge.extension.orders").unwrap();
    assert_eq!(legacy_orders.id, "forge.module.orders");
    assert!(MigrationOwner::from_legacy_plugin_id("forge.plugin.unknown").is_err());
}
