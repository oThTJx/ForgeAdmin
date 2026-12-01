use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_plugin_api::contribution::{ContributionDescriptor, ContributionKind};
use forge_plugin_api::manifest::{PluginId, PluginManifest};
use forge_plugin_api::preflight::PreflightError;
use forge_plugin_api::{merge_admin_bag, ModuleAppBuilder, PluginBuildError, PluginModule};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};

fn noop_init<'a>(
    _ctx: &'a ModuleInitContext,
) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
    Box::pin(async { Ok(()) })
}

fn noop_shutdown<'a>(
    _ctx: &'a ModuleShutdownContext,
) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
    Box::pin(async { Ok(()) })
}

struct DupMenuA {
    registered: &'static AtomicBool,
}
struct DupMenuB {
    registered: &'static AtomicBool,
}

static REG_A: AtomicBool = AtomicBool::new(false);
static REG_B: AtomicBool = AtomicBool::new(false);

impl Module for DupMenuA {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.plugin.a")
    }
    fn register(&self, _registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        self.registered.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn initialize<'a>(
        &'a self,
        ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        noop_init(ctx)
    }
    fn shutdown<'a>(
        &'a self,
        ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        noop_shutdown(ctx)
    }
}

impl PluginModule for DupMenuA {
    fn manifest(&self) -> PluginManifest {
        let mut m = PluginManifest::native("forge.plugin.a", "0.1.0");
        m.capabilities = vec!["menu".into()];
        m
    }
    fn descriptors(&self) -> Vec<ContributionDescriptor> {
        vec![ContributionDescriptor::new(
            PluginId::new("forge.plugin.a").unwrap(),
            ContributionKind::Menu,
            "shared",
        )]
    }
}

impl Module for DupMenuB {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.plugin.b")
    }
    fn register(&self, _registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        self.registered.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn initialize<'a>(
        &'a self,
        ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        noop_init(ctx)
    }
    fn shutdown<'a>(
        &'a self,
        ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        noop_shutdown(ctx)
    }
}

impl PluginModule for DupMenuB {
    fn manifest(&self) -> PluginManifest {
        let mut m = PluginManifest::native("forge.plugin.b", "0.1.0");
        m.capabilities = vec!["menu".into()];
        m
    }
    fn descriptors(&self) -> Vec<ContributionDescriptor> {
        vec![ContributionDescriptor::new(
            PluginId::new("forge.plugin.b").unwrap(),
            ContributionKind::Menu,
            "shared",
        )]
    }
}

#[test]
fn duplicate_menu_fails_before_register() {
    REG_A.store(false, Ordering::SeqCst);
    REG_B.store(false, Ordering::SeqCst);
    let err = match ModuleAppBuilder::new()
        .plugin(DupMenuA {
            registered: &REG_A,
        })
        .plugin(DupMenuB {
            registered: &REG_B,
        })
        .build()
    {
        Err(e) => e,
        Ok(_) => panic!("duplicate menu must fail"),
    };
    assert!(matches!(
        err,
        PluginBuildError::Preflight(PreflightError::DuplicateContribution { .. })
    ));
    assert!(!REG_A.load(Ordering::SeqCst));
    assert!(!REG_B.load(Ordering::SeqCst));
}

struct MismatchPlugin {
    registered: &'static AtomicBool,
}
static REG_MISMATCH: AtomicBool = AtomicBool::new(false);

impl Module for MismatchPlugin {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.plugin.mismatch")
    }
    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        self.registered.store(true, Ordering::SeqCst);
        let owner = PluginId::new("forge.plugin.mismatch").unwrap();
        merge_admin_bag(registrar, |bag| {
            bag.push_contribution(ContributionDescriptor::route("GET", "/one").with_owner(owner.clone()));
            bag.push_contribution(ContributionDescriptor::route("GET", "/two").with_owner(owner));
        })
    }
    fn initialize<'a>(
        &'a self,
        ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        noop_init(ctx)
    }
    fn shutdown<'a>(
        &'a self,
        ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        noop_shutdown(ctx)
    }
}

impl PluginModule for MismatchPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut m = PluginManifest::native("forge.plugin.mismatch", "0.1.0");
        m.capabilities = vec!["route".into()];
        m
    }
    fn descriptors(&self) -> Vec<ContributionDescriptor> {
        vec![ContributionDescriptor::route("GET", "/one").with_owner(
            PluginId::new("forge.plugin.mismatch").unwrap(),
        )]
    }
}

#[test]
fn contribution_mismatch_fails_after_register_declaration() {
    REG_MISMATCH.store(false, Ordering::SeqCst);
    let err = match ModuleAppBuilder::new()
        .plugin(MismatchPlugin {
            registered: &REG_MISMATCH,
        })
        .build()
    {
        Err(e) => e,
        Ok(_) => panic!("mismatch must fail"),
    };
    assert!(
        REG_MISMATCH.load(Ordering::SeqCst),
        "register should run after preflight"
    );
    assert!(matches!(
        err,
        PluginBuildError::Preflight(PreflightError::ContributionMismatch { .. })
    ));
}
