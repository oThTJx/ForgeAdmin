use forge_kernel::module::{ModuleDescriptor, ModuleError, ModuleKind};

#[test]
fn default_kind_is_internal() {
    let d = ModuleDescriptor::new("forge.module.sample");
    assert_eq!(d.module_kind, ModuleKind::Internal);
    assert!(d.hosts.is_empty());
    d.validate().expect("internal with no hosts");
}

#[test]
fn valid_plugin_with_host() {
    let d = ModuleDescriptor::new("forge.module.distribution")
        .module_kind(ModuleKind::Plugin)
        .hosted_by(["forge.module.mall"]);
    d.validate().expect("plugin with host");
    assert_eq!(d.hosts.len(), 1);
}

#[test]
fn plugin_without_host_fails() {
    let err = ModuleDescriptor::new("forge.module.distribution")
        .module_kind(ModuleKind::Plugin)
        .validate()
        .expect_err("plugin needs hosts");
    assert!(matches!(err, ModuleError::PluginMissingHosts { .. }));
}

#[test]
fn non_plugin_with_host_fails() {
    let err = ModuleDescriptor::new("forge.module.mall")
        .module_kind(ModuleKind::App)
        .hosted_by(["forge.module.cms"])
        .validate()
        .expect_err("app must not declare hosts");
    assert!(matches!(err, ModuleError::HostsOnNonPlugin { .. }));
}

#[test]
fn plugin_self_host_fails() {
    let err = ModuleDescriptor::new("forge.module.distribution")
        .module_kind(ModuleKind::Plugin)
        .hosted_by(["forge.module.distribution"])
        .validate()
        .expect_err("self-host forbidden");
    assert!(matches!(err, ModuleError::PluginSelfHost { .. }));
}

#[test]
fn module_kind_display() {
    assert_eq!(ModuleKind::Platform.to_string(), "platform");
    assert_eq!(ModuleKind::App.to_string(), "app");
    assert_eq!(ModuleKind::Plugin.to_string(), "plugin");
    assert_eq!(ModuleKind::Internal.to_string(), "internal");
}
