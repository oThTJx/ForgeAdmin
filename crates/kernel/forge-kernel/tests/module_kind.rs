use forge_kernel::module::{ModuleDescriptor, ModuleError, ModuleKind};

#[test]
fn default_kind_is_internal() {
    let d = ModuleDescriptor::new("forge.module.sample");
    assert_eq!(d.module_kind, ModuleKind::Internal);
    assert!(d.hosts.is_empty());
    d.validate().expect("internal with no hosts");
}

#[test]
fn valid_hosted_with_host() {
    let d = ModuleDescriptor::new("forge.module.distribution")
        .module_kind(ModuleKind::Hosted)
        .hosted_by(["forge.module.mall"]);
    d.validate().expect("hosted with host");
    assert_eq!(d.hosts.len(), 1);
}

#[test]
fn hosted_without_host_fails() {
    let err = ModuleDescriptor::new("forge.module.distribution")
        .module_kind(ModuleKind::Hosted)
        .validate()
        .expect_err("hosted needs hosts");
    assert!(matches!(err, ModuleError::HostedMissingHosts { .. }));
}

#[test]
fn non_hosted_with_host_fails() {
    let err = ModuleDescriptor::new("forge.module.mall")
        .module_kind(ModuleKind::App)
        .hosted_by(["forge.module.cms"])
        .validate()
        .expect_err("app must not declare hosts");
    assert!(matches!(err, ModuleError::HostsOnNonHosted { .. }));
}

#[test]
fn hosted_self_host_fails() {
    let err = ModuleDescriptor::new("forge.module.distribution")
        .module_kind(ModuleKind::Hosted)
        .hosted_by(["forge.module.distribution"])
        .validate()
        .expect_err("self-host forbidden");
    assert!(matches!(err, ModuleError::HostedSelfHost { .. }));
}

#[test]
fn module_kind_display() {
    assert_eq!(ModuleKind::Platform.to_string(), "platform");
    assert_eq!(ModuleKind::App.to_string(), "app");
    assert_eq!(ModuleKind::Hosted.to_string(), "hosted");
    assert_eq!(ModuleKind::Internal.to_string(), "internal");
}
