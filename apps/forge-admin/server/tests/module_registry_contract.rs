use forge_admin_server::module_registry;

#[test]
fn generated_registry_contains_each_entry_once_and_catalog_describes_it() {
    let ids = module_registry::ids();
    let unique: std::collections::BTreeSet<_> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len(), "duplicate module registry id");
    for id in ids {
        let entry = module_registry::entry(id).expect("generated entry");
        assert_eq!(entry.id, id);
        let descriptor = (entry.descriptor)();
        assert_eq!(descriptor.id.0.to_string(), id);
    }
}
