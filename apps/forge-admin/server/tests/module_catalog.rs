//! W1a: compiled registry descriptors expose a valid ModuleKind catalog shape.

use forge_admin_server::module_registry;
use forge_kernel::module::ModuleKind;
use std::collections::HashMap;

#[test]
fn compiled_module_catalog_shape_is_valid() {
    let ids = module_registry::ids();
    assert!(
        !ids.is_empty(),
        "expected at least always-on modules in the registry"
    );

    let mut seen = HashMap::new();
    for id in &ids {
        let entry = module_registry::entry(id).expect("registry entry");
        let descriptor = (entry.descriptor)();
        descriptor
            .validate()
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        assert_eq!(descriptor.id.as_str(), *id);
        assert!(
            seen.insert(id.to_string(), descriptor.module_kind)
                .is_none(),
            "duplicate registry id {id}"
        );
        match descriptor.module_kind {
            ModuleKind::Hosted => {
                assert!(
                    !descriptor.hosts.is_empty(),
                    "{id}: plugin hosts must be non-empty"
                );
                assert!(
                    descriptor.hosts.iter().all(|h| h.as_str() != *id),
                    "{id}: plugin must not host itself"
                );
            }
            ModuleKind::Platform | ModuleKind::App | ModuleKind::Internal => {
                assert!(
                    descriptor.hosts.is_empty(),
                    "{id}: non-Hosted must have empty hosts"
                );
            }
        }
    }

    assert_eq!(seen.get("forge.module.system"), Some(&ModuleKind::Platform));
    assert_eq!(seen.get("forge.module.task"), Some(&ModuleKind::Platform));
    assert_eq!(
        seen.get("forge.module.storage"),
        Some(&ModuleKind::Platform)
    );

    #[cfg(feature = "module-mall")]
    assert_eq!(seen.get("forge.module.mall"), Some(&ModuleKind::App));
    #[cfg(feature = "module-cms")]
    assert_eq!(seen.get("forge.module.cms"), Some(&ModuleKind::App));
    #[cfg(feature = "crm")]
    assert_eq!(seen.get("forge.module.crm"), Some(&ModuleKind::App));

    #[cfg(feature = "module-distribution")]
    {
        assert_eq!(
            seen.get("forge.module.distribution"),
            Some(&ModuleKind::Hosted)
        );
        let entry = module_registry::entry("forge.module.distribution").unwrap();
        let d = (entry.descriptor)();
        assert_eq!(d.hosts, vec!["forge.module.mall".into()]);
    }
}
