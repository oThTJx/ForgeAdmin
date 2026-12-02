//! Umbrella feature gate for the named seeder runtime.

#[test]
fn seed_feature_reexports_registry() {
    use forge::seed::SeedRegistry;
    let registry = SeedRegistry::new();
    let _ = registry;
}
