use forge_contracts::PLATFORM_API_VERSION;
use forge_extension_api::{ContributionDescriptor, ContributionKind, Extension, ExtensionManifest};
use forge_extension_host::ExtensionHost;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;

struct SampleExtension;

impl Extension for SampleExtension {
    fn manifest(&self) -> ExtensionManifest {
        let mut m = ExtensionManifest::compiled("forge.extension.sample", "0.1.0");
        m.capabilities = vec!["menu".into()];
        m.contributions = vec![ContributionDescriptor::owned(
            "forge.extension.sample",
            ContributionKind::Menu,
            "sample.menu",
        )];
        m
    }
}

impl Module for SampleExtension {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.extension.sample")
    }

    fn register(&self, _registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        Ok(())
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

#[test]
fn extension_host_preflights_and_returns_modules() {
    let mut host = ExtensionHost::new(PLATFORM_API_VERSION);
    host.register(SampleExtension);
    let catalog = host.preflight().expect("preflight");
    assert_eq!(
        catalog.validated_extensions(),
        &["forge.extension.sample".to_string()]
    );
    assert_eq!(catalog.into_modules().len(), 1);
}

#[test]
fn kernel_crate_has_no_extension_api_dependency() {
    let kernel_toml = include_str!("../../../kernel/forge-kernel/Cargo.toml");
    assert!(
        !kernel_toml.contains("forge-extension-api"),
        "forge-kernel must not depend on forge-extension-api"
    );
}
