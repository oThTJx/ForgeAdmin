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
async fn owned_ledgers_allow_same_version_under_different_owners() {
    let ledger = MemoryOwnedMigrationLedger::new();
    let orders = ledger.for_owner(MigrationOwner::module("forge.module.orders"));
    let crm = ledger.for_owner(MigrationOwner::module("forge.module.crm"));

    let orders_mig = Migrator::new(vec![Migration::new(
        1,
        "orders_baseline",
        "CREATE TABLE orders(id text)",
    )])
    .unwrap();
    let crm_mig = Migrator::new(vec![Migration::new(
        1,
        "crm_baseline",
        "CREATE TABLE crm(id text)",
    )])
    .unwrap();

    orders_mig.up(&orders).await.unwrap();
    crm_mig.up(&crm).await.unwrap();

    orders_mig.check(&orders).await.unwrap();
    crm_mig.check(&crm).await.unwrap();

    let orders_reg = orders.applied_registry().await.unwrap();
    assert_eq!(orders_reg[0].owner.id, "forge.module.orders");
    assert!(!ledger.attempts().is_empty());

    let orders_tampered = Migrator::new(vec![Migration::new(
        1,
        "orders_baseline",
        "CREATE TABLE orders(id int)",
    )])
    .unwrap();
    assert!(matches!(
        orders_tampered.check(&orders).await.unwrap_err(),
        DataError::ChecksumMismatch { version: 1 }
    ));
    crm_mig.check(&crm).await.expect("crm ledger untouched");
}

#[test]
fn owner_kind_rejects_removed_extension_namespace() {
    assert!(forge_data::MigrationOwnerKind::parse("host").is_ok());
    assert!(forge_data::MigrationOwnerKind::parse("module").is_ok());
    assert!(forge_data::MigrationOwnerKind::parse("extension").is_err());
}
